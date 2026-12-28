//! The executor's reporting rules against a stub server that can fence or refuse.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use black_shores_worker as bw;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Default)]
struct Stub {
    leased: Arc<Mutex<bool>>,
    /// Fence every event whose sequence is at least this.
    fence_events_from: Option<i64>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Stub {
    fn calls(&self, action: &str) -> Vec<Value> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .filter(|(a, _)| a == action)
            .map(|(_, b)| b.clone())
            .collect()
    }
}

async fn claim(State(s): State<Stub>) -> Json<Value> {
    let mut leased = s.leased.lock().unwrap();
    if *leased {
        return Json(json!({"lease": null}));
    }
    *leased = true;
    Json(json!({"lease": {
        "runId": "run-1", "issueId": "issue-1", "epoch": 1,
        "expiresAt": "2026-01-01T00:00:30Z", "adapterOrigin": "fake",
        "manifest": {"schema": 1, "requirements": {"runtime": "fake"}},
        "manifestDigest": "0".repeat(64)
    }}))
}

async fn run_call(
    State(s): State<Stub>,
    Path((_, action)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    s.calls.lock().unwrap().push((action.clone(), body.clone()));
    if action == "events"
        && s.fence_events_from
            .is_some_and(|from| body["seq"].as_i64() >= Some(from))
    {
        let fenced = json!({"error": "stale_epoch", "state": "stopped", "currentEpoch": 2});
        return (StatusCode::CONFLICT, Json(fenced)).into_response();
    }
    Json(match action.as_str() {
        "heartbeat" => json!({"expiresAt": "2026-01-01T00:00:30Z", "stopRequested": false}),
        "complete" => {
            let state = if body["exitCode"] == 0 {
                "succeeded"
            } else {
                "failed"
            };
            json!({"run": {"state": state}})
        }
        _ => json!({}),
    })
    .into_response()
}

async fn serve(stub: Stub) -> String {
    let app = Router::new()
        .route("/api/worker/claim", post(claim))
        .route("/api/worker/runs/{run}/{action}", post(run_call))
        .with_state(stub);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bs-exec-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn worker(base: &str, scenario: bw::Scenario, state_dir: PathBuf) -> bw::Worker {
    bw::Worker {
        client: bw::Client::new(base, "bs_tok_synthetic"),
        runtime: Arc::new(bw::FakeRuntime { scenario }),
        launcher: Arc::new(bw::TrustedFixtureLauncher),
        config: bw::Config {
            state_dir,
            heartbeat_every: Duration::from_millis(100),
            lease_timeout: Duration::from_secs(2),
            kill_grace: Duration::from_millis(300),
        },
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fenced_exit_event_stops_all_further_reporting() {
    let stub = Stub {
        fence_events_from: Some(2),
        ..Stub::default()
    };
    let base = serve(stub.clone()).await;
    let dir = temp("fenced");
    let out = worker(&base, bw::Scenario::Report, dir.clone())
        .poll_once()
        .await
        .unwrap();
    assert_eq!(
        out,
        Some(bw::Outcome::Fenced {
            run_id: "run-1".into(),
            state: "stopped".into()
        })
    );
    assert!(
        stub.calls("outputs").is_empty(),
        "uploaded after the lease ended"
    );
    assert!(
        stub.calls("complete").is_empty(),
        "completed after the lease ended"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_task_reports_its_exit_code_without_partial_outputs() {
    let stub = Stub::default();
    let base = serve(stub.clone()).await;
    let dir = temp("failed");
    let out = worker(&base, bw::Scenario::Fail(3), dir.clone())
        .poll_once()
        .await
        .unwrap();
    assert_eq!(
        out,
        Some(bw::Outcome::Reported {
            run_id: "run-1".into(),
            state: "failed".into()
        })
    );
    assert!(stub.calls("outputs").is_empty(), "uploaded a partial file");
    let complete = stub.calls("complete");
    assert_eq!(complete.len(), 1);
    assert_eq!(complete[0]["exitCode"], 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_after_claiming_is_reported_instead_of_left_to_expire() {
    let stub = Stub::default();
    let base = serve(stub.clone()).await;
    // A state "directory" that is a file: scratch creation fails after the claim.
    let root = temp("refused");
    let not_a_dir = root.join("state");
    std::fs::write(&not_a_dir, "x").unwrap();
    let out = worker(&base, bw::Scenario::Report, not_a_dir)
        .poll_once()
        .await
        .unwrap();
    assert!(matches!(out, Some(bw::Outcome::Refused { .. })), "{out:?}");
    let events = stub.calls("events");
    assert_eq!(events.len(), 1);
    assert!(
        events[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("Refused before start")
    );
    let complete = stub.calls("complete");
    assert_eq!(complete.len(), 1);
    assert_eq!(complete[0]["exitCode"], bw::REFUSED_EXIT_CODE);
    assert!(stub.calls("outputs").is_empty());
    let _ = std::fs::remove_dir_all(root);
}
