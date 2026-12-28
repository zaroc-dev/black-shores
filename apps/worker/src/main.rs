//! `black-shores-worker`: an outbound worker process. It only opens connections to the
//! server; nothing connects to it.
//!
//! Configuration (environment):
//! - `BS_WORKER_SERVER`: server base URL. Plain HTTP is accepted only for a loopback
//!   host; this build has no TLS, so a remote server needs a local tunnel.
//! - `BS_WORKER_TOKEN_FILE`: file holding the worker token shown once at registration.
//!   It must not be readable by group or others.
//! - `BS_WORKER_STATE_DIR`: private parent of per-run scratch directories, owned by
//!   exactly one worker process (a second worker on the same directory exits with 2).
//! - `BS_WORKER_RUNTIME`: `fake` (default) runs trusted synthetic fixtures; `cli` names a
//!   real provider CLI (`BS_WORKER_CLI`) and is refused until the isolation trial passes.
//! - `BS_WORKER_SCENARIO`: fake fixture: `report` (default), `app`, `silent`, `hang` or
//!   `fail-N`.
//! - `BS_WORKER_POLL_SECONDS`: idle wait between claims (default 5).
//! - `BS_WORKER_ONCE=1`: handle at most one claim, then exit.
//!
//! Exit codes: 0 after shutdown or a single run, 2 for invalid configuration, 3 when the
//! runtime is refused (`isolation_unverified`), 1 for any other failure.
use black_shores_worker::{
    Client, Config, FakeRuntime, Outcome, ProviderCli, Refusal, Runtime, Scenario, StateLock,
    TrustedFixtureLauncher, Worker, WorkerError, sweep_orphans,
};
use std::{
    os::unix::fs::PermissionsExt as _, path::PathBuf, process::ExitCode, sync::Arc, time::Duration,
};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};

struct Fail(u8, String);

fn config_error(msg: impl Into<String>) -> Fail {
    Fail(2, msg.into())
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn required(name: &str) -> Result<String, Fail> {
    var(name).ok_or_else(|| config_error(format!("{name} is required")))
}

/// Accept `http://` only for loopback hosts: the token must never cross a network in
/// clear text, and this build carries no TLS client.
fn server_url(raw: &str) -> Result<String, Fail> {
    let rest = raw.strip_prefix("http://").ok_or_else(|| {
        config_error("BS_WORKER_SERVER must be http:// to a loopback host; tunnel a remote server")
    })?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err(config_error("BS_WORKER_SERVER must not carry credentials"));
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !loopback {
        return Err(config_error(format!(
            "refusing plaintext HTTP to non-loopback host {host:?}"
        )));
    }
    Ok(format!("http://{authority}"))
}

fn token(path: &str) -> Result<String, Fail> {
    let meta =
        std::fs::metadata(path).map_err(|e| config_error(format!("BS_WORKER_TOKEN_FILE: {e}")))?;
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(config_error(
            "BS_WORKER_TOKEN_FILE must not be readable by group or others (chmod 600)",
        ));
    }
    let tok = std::fs::read_to_string(path)
        .map_err(|e| config_error(format!("BS_WORKER_TOKEN_FILE: {e}")))?;
    let tok = tok.trim().to_owned();
    if tok.is_empty() {
        return Err(config_error("BS_WORKER_TOKEN_FILE is empty"));
    }
    Ok(tok)
}

fn runtime() -> Result<Arc<dyn Runtime>, Fail> {
    match var("BS_WORKER_RUNTIME").as_deref().unwrap_or("fake") {
        "fake" => {
            let raw = var("BS_WORKER_SCENARIO").unwrap_or_else(|| "report".into());
            let scenario = Scenario::parse(&raw)
                .ok_or_else(|| config_error(format!("unknown BS_WORKER_SCENARIO {raw:?}")))?;
            Ok(Arc::new(FakeRuntime { scenario }))
        }
        "cli" => Ok(Arc::new(ProviderCli {
            program: required("BS_WORKER_CLI")?.into(),
            args: vec![],
        })),
        other => Err(config_error(format!("unknown BS_WORKER_RUNTIME {other:?}"))),
    }
}

fn build() -> Result<(Worker, Duration, bool), Fail> {
    let base = server_url(&required("BS_WORKER_SERVER")?)?;
    let tok = token(&required("BS_WORKER_TOKEN_FILE")?)?;
    let state_dir = PathBuf::from(required("BS_WORKER_STATE_DIR")?);
    std::fs::create_dir_all(&state_dir)
        .and_then(|()| std::fs::set_permissions(&state_dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| config_error(format!("BS_WORKER_STATE_DIR: {e}")))?;
    let poll = match var("BS_WORKER_POLL_SECONDS") {
        None => Duration::from_secs(5),
        Some(raw) => raw
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s > 0.0 && *s <= 3600.0)
            .map(Duration::from_secs_f64)
            .ok_or_else(|| config_error("BS_WORKER_POLL_SECONDS must be within (0, 3600]"))?,
    };
    let once = var("BS_WORKER_ONCE").as_deref() == Some("1");
    let worker = Worker {
        client: Client::new(&base, &tok),
        runtime: runtime()?,
        launcher: Arc::new(TrustedFixtureLauncher),
        config: Config {
            state_dir,
            ..Config::default()
        },
    };
    Ok((worker, poll, once))
}

async fn serve() -> Result<(), Fail> {
    let (worker, poll, once) = build()?;
    // One worker per state directory: the sweep below would stop a sibling's tasks.
    let lock = StateLock::acquire(&worker.config.state_dir)
        .map_err(|e| config_error(format!("BS_WORKER_STATE_DIR: {e}")))?;
    let orphans = sweep_orphans(&worker.config.state_dir, &lock);
    if orphans > 0 {
        eprintln!("worker: stopped {orphans} task process(es) left by a previous worker");
    }
    let (stop_tx, mut stop) = watch::channel(false);
    let mut term = signal(SignalKind::terminate()).map_err(|e| Fail(1, e.to_string()))?;
    let mut int = signal(SignalKind::interrupt()).map_err(|e| Fail(1, e.to_string()))?;
    tokio::spawn(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
        let _ = stop_tx.send(true);
    });
    loop {
        match worker.poll_once_until(&mut stop).await {
            Ok(Some(outcome)) => {
                eprintln!("worker: {outcome:?}");
                if matches!(outcome, Outcome::Interrupted { .. }) || once {
                    return Ok(());
                }
            }
            Ok(None) if once || *stop.borrow() => return Ok(()),
            Ok(None) => {}
            Err(WorkerError::Refused(Refusal::IsolationUnverified)) => {
                return Err(Fail(
                    3,
                    "isolation_unverified: real adapters stay disabled until the isolation trial passes".into(),
                ));
            }
            Err(e) => eprintln!("worker: {e:?}; retrying"),
        }
        tokio::select! {
            _ = tokio::time::sleep(poll) => {}
            _ = stop.wait_for(|s| *s) => return Ok(()),
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail(code, msg)) => {
            eprintln!("black-shores-worker: {msg}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::server_url;

    #[test]
    fn plaintext_is_loopback_only() {
        for ok in [
            "http://127.0.0.1:8080",
            "http://localhost:3000/",
            "http://[::1]:9/x",
        ] {
            assert!(server_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://example.test",
            "http://10.0.0.2:8080",
            "https://shores.test",
            "http://user@127.0.0.1:1",
            "ftp://127.0.0.1",
            "http://127.0.0.1.example.test",
        ] {
            assert!(server_url(bad).is_err(), "{bad}");
        }
    }
}
