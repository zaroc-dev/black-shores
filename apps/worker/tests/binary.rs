//! The worker executable against a stub server: signals, crashes and configuration
//! refusals. The server side of the lease is covered by the server's DB tests.
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::post,
};
use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path as FsPath, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
struct Stub {
    leases: Arc<Mutex<usize>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

async fn claim(State(s): State<Stub>) -> Json<Value> {
    s.calls.lock().unwrap().push("claim".into());
    let take = {
        let mut left = s.leases.lock().unwrap();
        let take = *left > 0;
        *left = left.saturating_sub(1);
        take
    };
    Json(if take {
        json!({"lease": {
            "runId": "run-1", "issueId": "issue-1", "epoch": 1,
            "expiresAt": "2026-01-01T00:00:30Z", "adapterOrigin": "fake",
            "manifest": {"schema": 1, "requirements": {"runtime": "fake"},
                         "instructions": "$(touch pwned)"},
            "manifestDigest": "0".repeat(64)
        }})
    } else {
        json!({"lease": null})
    })
}

async fn run_call(State(s): State<Stub>, Path((_, action)): Path<(String, String)>) -> Json<Value> {
    s.calls.lock().unwrap().push(action.clone());
    Json(match action.as_str() {
        "heartbeat" => json!({"expiresAt": "2026-01-01T00:00:30Z", "stopRequested": false}),
        "complete" => json!({"run": {"state": "succeeded"}}),
        _ => json!({}),
    })
}

async fn stub(leases: usize) -> (String, Stub) {
    let s = Stub {
        leases: Arc::new(Mutex::new(leases)),
        ..Stub::default()
    };
    let app = Router::new()
        .route("/api/worker/claim", post(claim))
        .route("/api/worker/runs/{run}/{action}", post(run_call))
        .with_state(s.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), s)
}

/// Kills a spawned worker if a test fails before it exits.
struct Spawned(Child);

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Dirs {
    root: PathBuf,
}

impl Dirs {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("bs-worker-bin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("state")).unwrap();
        let tok = root.join("token");
        std::fs::write(&tok, "bs_tok_synthetic\n").unwrap();
        std::fs::set_permissions(&tok, std::fs::Permissions::from_mode(0o600)).unwrap();
        Self { root }
    }
    fn state(&self) -> PathBuf {
        self.root.join("state")
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        // A failed test may leave fixture descendants behind its killed worker.
        if let Ok(lock) = black_shores_worker::StateLock::acquire(&self.state()) {
            black_shores_worker::sweep_orphans(&self.state(), &lock);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn worker(base: &str, dirs: &Dirs, env: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_black-shores-worker"));
    cmd.env_clear()
        .env("BS_WORKER_SERVER", base)
        .env("BS_WORKER_TOKEN_FILE", dirs.root.join("token"))
        .env("BS_WORKER_STATE_DIR", dirs.state())
        .env("BS_WORKER_POLL_SECONDS", "0.1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd
}

async fn exit_within(child: &mut Child, limit: Duration) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        assert!(start.elapsed() < limit, "worker did not exit");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn fixture_pids(state: &FsPath) -> (i32, i32, PathBuf) {
    for _ in 0..400 {
        for entry in std::fs::read_dir(state).unwrap().flatten() {
            let read = |n: &str| {
                std::fs::read_to_string(entry.path().join(n))
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok())
            };
            if let (Some(t), Some(c)) = (read("task.pid"), read("child.pid")) {
                return (t, c, entry.path());
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("hanging fixture never started");
}

fn gone(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}

async fn wait_gone(pid: i32) -> bool {
    for _ in 0..200 {
        if gone(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

fn signal(child: &Child, sig: i32) {
    // SAFETY: plain signal delivery to the worker this test spawned.
    unsafe {
        libc::kill(child.id() as i32, sig);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sigterm_stops_the_task_group_and_reports_nothing() {
    let (base, stub) = stub(1).await;
    let dirs = Dirs::new("term");
    let mut w = Spawned(
        worker(&base, &dirs, &[("BS_WORKER_SCENARIO", "hang")])
            .spawn()
            .unwrap(),
    );
    let (task, child, scratch) = fixture_pids(&dirs.state()).await;
    // The manifest's text never reaches a shell.
    assert!(!scratch.join("pwned").exists());
    assert_eq!(
        std::fs::metadata(&scratch).unwrap().permissions().mode() & 0o777,
        0o700
    );
    signal(&w.0, libc::SIGTERM);
    let status = exit_within(&mut w.0, Duration::from_secs(10)).await;
    assert!(status.success(), "{status:?}");
    assert!(
        wait_gone(task).await && wait_gone(child).await,
        "task group survived SIGTERM"
    );
    assert!(!scratch.exists());
    let calls = stub.calls();
    assert!(
        !calls.iter().any(|c| c == "outputs" || c == "complete"),
        "{calls:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_worker_stops_tasks_orphaned_by_a_crash() {
    let (base, stub) = stub(1).await;
    let dirs = Dirs::new("crash");
    let mut w = Spawned(
        worker(&base, &dirs, &[("BS_WORKER_SCENARIO", "hang")])
            .spawn()
            .unwrap(),
    );
    let (task, child, scratch) = fixture_pids(&dirs.state()).await;
    signal(&w.0, libc::SIGKILL);
    let _ = exit_within(&mut w.0, Duration::from_secs(5)).await;
    // The direct task dies with the worker (parent-death signal)...
    assert!(wait_gone(task).await, "task survived its worker");
    // ...but a backgrounded descendant can outlive it without a PID namespace.
    let orphan_survived = !gone(child);

    let mut again = Spawned(
        worker(&base, &dirs, &[("BS_WORKER_ONCE", "1")])
            .spawn()
            .unwrap(),
    );
    let status = exit_within(&mut again.0, Duration::from_secs(10)).await;
    assert!(status.success(), "{status:?}");
    assert!(wait_gone(child).await, "orphan survived the restart sweep");
    assert!(!scratch.exists());
    assert!(
        orphan_survived,
        "the sweep is only needed while descendants can escape"
    );
    let calls = stub.calls();
    assert!(
        !calls.iter().any(|c| c == "outputs" || c == "complete"),
        "{calls:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unsafe_configuration_and_real_adapters_are_refused_before_claiming() {
    let (base, stub) = stub(1).await;
    let dirs = Dirs::new("refuse");
    let code = |cmd: &mut Command| cmd.output().unwrap().status.code();

    assert_eq!(
        code(&mut worker("http://192.0.2.10:8080", &dirs, &[])),
        Some(2)
    );
    assert_eq!(
        code(&mut worker("https://shores.test", &dirs, &[])),
        Some(2)
    );
    assert_eq!(
        code(&mut worker(
            &base,
            &dirs,
            &[("BS_WORKER_SCENARIO", "rm -rf")]
        )),
        Some(2)
    );

    let real = worker(
        &base,
        &dirs,
        &[("BS_WORKER_RUNTIME", "cli"), ("BS_WORKER_CLI", "/bin/true")],
    )
    .output()
    .unwrap();
    assert_eq!(real.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&real.stderr).contains("isolation_unverified"));

    // Two workers never share a state directory (each one's sweep would stop the
    // other's tasks): the second refuses to start.
    {
        let _held = black_shores_worker::StateLock::acquire(&dirs.state()).unwrap();
        let shared = worker(&base, &dirs, &[]).output().unwrap();
        assert_eq!(shared.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&shared.stderr).contains("in use"));
    }

    std::fs::set_permissions(
        dirs.root.join("token"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    assert_eq!(code(&mut worker(&base, &dirs, &[])), Some(2));
    assert!(stub.calls().is_empty(), "{:?}", stub.calls());
}
