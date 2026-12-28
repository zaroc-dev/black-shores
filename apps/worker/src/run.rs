//! Lease execution: one claimed run from launch to terminal report or fence.
use crate::{
    client::{Client, ClientError},
    runtime::{Launcher, Refusal, Runtime, Task},
};
use black_shores_protocol as p;
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{process::Child, sync::watch};

/// Exit code reported for a leased run the worker refused to start ("cannot execute").
pub const REFUSED_EXIT_CODE: i32 = 126;

/// Exclusive ownership of a worker state directory for the life of one worker process.
/// The orphan sweep stops every task under the directory, so two workers sharing one
/// would stop each other's tasks; the second worker is refused instead.
pub struct StateLock {
    _file: std::fs::File,
}

impl StateLock {
    pub fn acquire(state_dir: &Path) -> std::io::Result<Self> {
        use std::os::fd::AsRawFd as _;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(state_dir.join(".worker.lock"))?;
        // SAFETY: flock on a descriptor this function owns; released when it closes.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "state directory is in use by another worker",
            ));
        }
        Ok(Self { _file: file })
    }
}

#[derive(Clone)]
pub struct Config {
    /// Parent of each run's private scratch directory.
    pub state_dir: PathBuf,
    /// How often a held lease is renewed. Must be well under the server lease.
    pub heartbeat_every: Duration,
    /// Without a successful heartbeat for this long, assume the lease is lost and stop.
    pub lease_timeout: Duration,
    /// Grace between SIGTERM and SIGKILL for the task process group.
    pub kill_grace: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            state_dir: std::env::temp_dir().join("black-shores-worker"),
            heartbeat_every: Duration::from_secs(p::LEASE_SECONDS / 3),
            // Stop locally before the server can reassign the run.
            lease_timeout: Duration::from_secs(p::LEASE_SECONDS * 2 / 3),
            kill_grace: Duration::from_secs(2),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The server accepted the terminal report (`succeeded` or `failed`).
    Reported { run_id: String, state: String },
    /// The server fenced or refused the lease (for example `stopped`, `lost`,
    /// `forbidden`); the task group was stopped and nothing more was written.
    Fenced { run_id: String, state: String },
    /// The server stayed unreachable past the local lease timeout; the task group was
    /// stopped. Uploaded outputs stay with the server for reconciliation.
    LeaseLost { run_id: String },
    /// The runtime or launcher refused to start the leased run; nothing ran.
    Refused { run_id: String, reason: String },
    /// The worker was asked to shut down; the task group was stopped and the lease is
    /// left to expire so the server reconciles the run as lost.
    Interrupted { run_id: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkerError {
    Client(ClientError),
    /// This worker can never execute its runtime here, so it does not claim at all.
    Refused(Refusal),
}

impl From<ClientError> for WorkerError {
    fn from(e: ClientError) -> Self {
        WorkerError::Client(e)
    }
}

pub struct Worker {
    pub client: Client,
    pub runtime: Arc<dyn Runtime>,
    pub launcher: Arc<dyn Launcher>,
    pub config: Config,
}

fn new_key(prefix: &str) -> String {
    let mut bytes = [0u8; 12];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}-{hex}")
}

/// Retry a request whose outcome is unknown, unchanged, until `budget` elapses. The
/// server deduplicates every worker write, so a resend cannot apply twice.
async fn retry<T, F, Fut>(budget: Duration, mut call: F) -> Result<T, ClientError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ClientError>>,
{
    let start = Instant::now();
    let mut wait = Duration::from_millis(100);
    loop {
        match call().await {
            Err(ClientError::Transport(e)) if start.elapsed() < budget => {
                eprintln!("worker: request pending ({e}); retrying");
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(2));
            }
            other => return other,
        }
    }
}

/// Resolve once shutdown is requested, without holding the watch guard across awaits.
async fn stopped(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

/// A task group id is only usable when it names a real group other than init's.
/// `killpg(0, ..)` would signal the worker's own group and negative values are
/// rejected by the kernel, so neither may ever reach a signal call.
fn valid_group(pgid: i32) -> bool {
    pgid > 1
}

fn group_alive(pgid: i32) -> bool {
    // SAFETY: signal 0 only checks for existence and permission.
    valid_group(pgid) && unsafe { libc::killpg(pgid, 0) == 0 }
}

/// Returns whether a signal was sent. Invalid group ids are never signalled.
fn signal_group(pgid: i32, signal: i32) -> bool {
    // SAFETY: the group was created for this task by `process_group(0)` and is
    // checked above never to be 0 (our own group), 1 or negative.
    valid_group(pgid) && unsafe { libc::killpg(pgid, signal) == 0 }
}

/// Stop every process in the task group: SIGTERM, then SIGKILL after the grace period.
/// The leader is reaped so the group cannot linger as a zombie.
pub(crate) async fn stop_group(child: &mut Child, pgid: i32, grace: Duration) {
    if !valid_group(pgid) {
        // No group to signal: stop and reap the direct child only.
        let _ = child.start_kill();
        let _ = child.wait().await;
        return;
    }
    signal_group(pgid, libc::SIGTERM);
    if tokio::time::timeout(grace, child.wait()).await.is_err() {
        signal_group(pgid, libc::SIGKILL);
        let _ = child.wait().await;
    }
    let deadline = Instant::now() + grace;
    while group_alive(pgid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if group_alive(pgid) {
        signal_group(pgid, libc::SIGKILL);
    }
}

fn scratch_name(run: &str, epoch: i64) -> String {
    let safe: String = run
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(64)
        .collect();
    format!("run-{safe}-{epoch}")
}

/// Read a retained output only if it is a regular file (never a symlink) within the size
/// limit and valid UTF-8, as the server's trusted file types require.
fn read_output(scratch: &Path, name: &str) -> Option<String> {
    let path = scratch.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() == 0 || meta.len() as usize > p::MAX_OUTPUT_BYTES {
        return None;
    }
    String::from_utf8(std::fs::read(path).ok()?).ok()
}

impl Worker {
    /// Claim at most one run and drive it to a terminal outcome.
    pub async fn poll_once(&self) -> Result<Option<Outcome>, WorkerError> {
        let (_keep, mut never) = watch::channel(false);
        self.poll_once_until(&mut never).await
    }

    /// As `poll_once`, but stop the task group and return `Interrupted` as soon as
    /// `shutdown` becomes true. No claim is made once shutdown was requested.
    pub async fn poll_once_until(
        &self,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<Option<Outcome>, WorkerError> {
        // Never take a lease this worker cannot run: a real adapter has no verified
        // sandbox until the isolation trial passes.
        self.launcher
            .permits(self.runtime.origin())
            .map_err(WorkerError::Refused)?;
        let stopping = *shutdown.borrow();
        if stopping {
            return Ok(None);
        }
        let key = new_key("claim");
        let claim = retry(self.config.lease_timeout, || self.client.claim(&key)).await?;
        let Some(lease) = claim.lease else {
            return Ok(None);
        };
        let scratch = self
            .config
            .state_dir
            .join(scratch_name(&lease.run_id, lease.epoch));
        let outcome = self.execute(&lease, &scratch, shutdown).await;
        let _ = std::fs::remove_dir_all(&scratch);
        if let Outcome::Refused { reason, .. } = &outcome {
            self.report_refusal(&lease, reason).await;
        }
        Ok(Some(outcome))
    }

    /// A refusal after claiming still holds the lease. Report it at once, as a failed
    /// exit with the conventional "cannot execute" code, instead of letting the lease
    /// expire into `lost`. Nothing ran, so there are no outputs.
    async fn report_refusal(&self, lease: &p::Lease, reason: &str) {
        let message: String = format!("Refused before start: {reason}")
            .chars()
            .take(500)
            .collect();
        let note = p::EventRequest {
            epoch: lease.epoch,
            seq: 1,
            kind: "log".into(),
            message,
        };
        let budget = self.config.lease_timeout;
        if retry(budget, || self.client.event(&lease.run_id, &note))
            .await
            .is_err()
        {
            return;
        }
        let done = p::CompleteRequest {
            epoch: lease.epoch,
            exit_code: REFUSED_EXIT_CODE,
            summary: Some("Refused before start".into()),
        };
        let _ = retry(budget, || self.client.complete(&lease.run_id, &done)).await;
    }

    async fn execute(
        &self,
        lease: &p::Lease,
        scratch: &Path,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Outcome {
        let run = lease.run_id.clone();
        let epoch = lease.epoch;
        let fenced = |state: String| Outcome::Fenced {
            run_id: run.clone(),
            state,
        };
        let refused = |reason: String| Outcome::Refused {
            run_id: run.clone(),
            reason,
        };
        if lease.adapter_origin != self.runtime.origin().as_str() {
            return refused(format!("lease origin {:?}", lease.adapter_origin));
        }
        if let Err(e) = std::fs::create_dir_all(scratch)
            .and_then(|()| {
                std::fs::set_permissions(scratch, std::fs::Permissions::from_mode(0o700))
            })
            .and_then(|()| {
                std::fs::write(scratch.join("manifest.json"), lease.manifest.to_string())
            })
        {
            return refused(format!("scratch: {e}"));
        }
        let task = Task {
            scratch,
            manifest: &lease.manifest,
        };
        let command = match self.runtime.command(&task) {
            Ok(c) => c,
            Err(r) => return refused(r.to_string()),
        };
        let mut child = match self
            .launcher
            .launch(self.runtime.origin(), command, scratch)
        {
            Ok(c) => c,
            Err(r) => return refused(r.to_string()),
        };
        // A child that already exited has no id; `stop_group` then signals nothing.
        let pgid = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .unwrap_or(0);
        let grace = self.config.kill_grace;
        let mut seq = 0;
        let mut event = |message: &str| {
            seq += 1;
            p::EventRequest {
                epoch,
                seq,
                kind: "progress".into(),
                message: message.into(),
            }
        };
        if let Err(ClientError::Fenced { state }) =
            self.client.event(&run, &event("Task started")).await
        {
            stop_group(&mut child, pgid, grace).await;
            return fenced(state);
        }

        let mut last_ok = Instant::now();
        let mut tick = tokio::time::interval(self.config.heartbeat_every);
        tick.tick().await;
        let status = loop {
            tokio::select! {
                status = child.wait() => break status,
                () = stopped(shutdown) => {
                    stop_group(&mut child, pgid, grace).await;
                    return Outcome::Interrupted { run_id: run.clone() };
                }
                _ = tick.tick() => {
                    let beat = p::HeartbeatRequest { epoch, message: Some("Running".into()) };
                    match self.client.heartbeat(&run, &beat).await {
                        Ok(_) => last_ok = Instant::now(),
                        Err(ClientError::Fenced { state }) => {
                            stop_group(&mut child, pgid, grace).await;
                            return fenced(state);
                        }
                        Err(ClientError::Rejected { error, .. }) => {
                            stop_group(&mut child, pgid, grace).await;
                            return fenced(error);
                        }
                        Err(ClientError::Transport(e)) => {
                            eprintln!("worker: heartbeat pending ({e})");
                            if last_ok.elapsed() >= self.config.lease_timeout {
                                stop_group(&mut child, pgid, grace).await;
                                return Outcome::LeaseLost { run_id: run.clone() };
                            }
                        }
                    }
                }
            }
        };
        // Descendants the leader left behind stop with the group.
        if group_alive(pgid) {
            stop_group(&mut child, pgid, grace).await;
        }
        let code = match status {
            Ok(s) => s.code().unwrap_or_else(|| {
                use std::os::unix::process::ExitStatusExt as _;
                128 + s.signal().unwrap_or(0)
            }),
            Err(_) => -1,
        };
        let budget = self.config.lease_timeout;
        match self
            .client
            .event(&run, &event(&format!("Task exited with code {code}")))
            .await
        {
            Ok(_) | Err(ClientError::Transport(_)) => {}
            // The lease ended while the task finished: write nothing more.
            Err(ClientError::Fenced { state }) => return fenced(state),
            Err(ClientError::Rejected { error, .. }) => return fenced(error),
        }
        // A failed task's files are partial by definition: report the exit code only.
        let outputs: &[(&str, &str)] = if code == 0 { p::OUTPUT_FILES } else { &[] };
        for (name, media) in outputs {
            let Some(content) = read_output(scratch, name) else {
                continue;
            };
            let req = p::OutputRequest {
                epoch,
                name: (*name).to_owned(),
                media_type: (*media).to_owned(),
                content,
            };
            match retry(budget, || self.client.output(&run, &req)).await {
                Ok(_) => {}
                Err(ClientError::Fenced { state }) => return fenced(state),
                Err(ClientError::Rejected { error, .. }) => return fenced(error),
                Err(ClientError::Transport(_)) => {
                    return Outcome::LeaseLost {
                        run_id: run.clone(),
                    };
                }
            }
        }
        let done = p::CompleteRequest {
            epoch,
            exit_code: code,
            summary: Some("Fixture run".into()),
        };
        match retry(budget, || self.client.complete(&run, &done)).await {
            Ok(v) => Outcome::Reported {
                run_id: run.clone(),
                state: v["run"]["state"].as_str().unwrap_or_default().to_owned(),
            },
            Err(ClientError::Fenced { state }) => fenced(state),
            Err(ClientError::Rejected { error, .. }) => fenced(error),
            Err(ClientError::Transport(_)) => Outcome::LeaseLost {
                run_id: run.clone(),
            },
        }
    }
}

/// Stop tasks a previous worker process left behind (for example after a crash or
/// SIGKILL) and discard their scratch directories. A trusted fixture never leaves its
/// `run-*` scratch directory, so a process of this user whose working directory is
/// inside one is an orphan. Returns the number of processes signalled.
///
/// The caller must hold the directory's [`StateLock`]: without it another live
/// worker's tasks would look like orphans. The fixture launcher cannot contain
/// descendants across a worker crash; the isolated launcher from the PC-06 trial
/// supplies a PID namespace that dies with the worker.
pub fn sweep_orphans(state_dir: &Path, _held: &StateLock) -> usize {
    let Ok(root) = state_dir.canonicalize() else {
        return 0;
    };
    let me = std::process::id();
    let mut killed = 0;
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(cwd) = std::fs::read_link(entry.path().join("cwd")) else {
            continue;
        };
        let in_scratch = cwd.strip_prefix(&root).ok().is_some_and(|rel| {
            rel.components().next().is_some_and(|first| {
                first
                    .as_os_str()
                    .to_str()
                    .is_some_and(|n| n.starts_with("run-"))
            })
        });
        if in_scratch {
            // SAFETY: plain signal delivery to a process this user owns.
            if unsafe { libc::kill(pid as i32, libc::SIGKILL) } == 0 {
                killed += 1;
            }
        }
    }
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| n.starts_with("run-")) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    killed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_group_ids_are_never_signalled() {
        // Signal 0 is harmless; an unguarded killpg(0, 0) would report our own group.
        for pgid in [0, 1, -1, -42, i32::MIN] {
            assert!(!signal_group(pgid, 0), "{pgid}");
            assert!(!group_alive(pgid), "{pgid}");
        }
    }

    #[test]
    fn a_state_directory_has_one_worker() {
        let dir = std::env::temp_dir().join(format!("bs-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = StateLock::acquire(&dir).unwrap();
        let second = StateLock::acquire(&dir);
        assert_eq!(
            second.err().map(|e| e.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
        drop(first);
        assert!(StateLock::acquire(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
