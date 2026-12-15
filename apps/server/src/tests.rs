use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(path: &str, body: Value, status: u16) -> Value {
    let req = Request::builder()
        .method(if body.is_null() { "GET" } else { "POST" })
        .uri(format!("/api/{path}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = api::router().oneshot(req).await.unwrap();
    let code = res.status();
    if status == 200 && path.contains("/files/") {
        assert_eq!(res.headers()["x-content-type-options"], "nosniff");
        assert!(
            res.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        assert_eq!(
            res.headers()["content-type"],
            if path.ends_with(".md") {
                "text/markdown"
            } else {
                "text/html"
            }
        );
    }
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(code, status, "{path}: {}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8(bytes.to_vec()).unwrap()))
}
async fn get(path: &str) -> Value {
    call(path, Value::Null, 200).await
}
async fn post(path: &str, body: Value) -> Value {
    call(path, body, 200).await
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn concurrent_start_and_restart() -> Result<()> {
    assert_eq!(ready().await.0, StatusCode::SERVICE_UNAVAILABLE);
    tokio::try_join!(migrate(), migrate())?;
    fake::drain().await?;
    assert_eq!(ready().await.0, StatusCode::OK);
    let db = connect().await?;
    assert_eq!(
        db.query("SELECT version FROM schema_migrations", &[])
            .await?
            .len(),
        2
    );
    assert_eq!(
        get("projects").await["projects"].as_array().unwrap().len(),
        2
    );
    assert_eq!(get("projects/WEB").await["name"], "Atlas");
    let feed = get("artifacts").await;
    assert_eq!(feed["artifacts"].as_array().unwrap().len(), 2);
    board_flow().await;
    review_flow().await?;
    report_flow().await;
    Ok(())
}
async fn board_flow() {
    let board = get("projects/WEB/board").await;
    let find = |id: &str| {
        board["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap()
    };
    assert_eq!(find("launch")["childIds"], json!(["copy", "palette"]));
    assert_eq!(find("palette")["assignee"]["id"], "fake");
    let moving = json!({"idempotencyKey":"reorder","expectedVersion":1,"scopeId":find("labels")["scopeId"],"status":"todo","action":"reorder","nextSiblingId":"mobile"});
    for (project, parent) in [("WEB", "palette"), ("SHOP", "launch")] {
        call(&format!("projects/{project}/issues"),json!({
            "idempotencyKey":"invalid-parent","expectedVersion":1,"title":"Invalid","parentId":parent
        }),400).await;
    }
    let mut bad = moving.clone();
    bad["nextSiblingId"] = json!("copy");
    assert_eq!(
        call("issues/labels/move", bad, 409).await["error"],
        "invalid_anchor"
    );
    post("issues/labels/move", moving).await;
    assert!(
        get("issues/labels").await["position"].as_f64().unwrap()
            < find("mobile")["position"].as_f64().unwrap()
    );
    let create = json!({"idempotencyKey":"create","expectedVersion":1,"title":"Improve layout","priority":"urgent"});
    let (a, b) = tokio::join!(
        post("projects/WEB/issues", create.clone()),
        post("projects/WEB/issues", create.clone())
    );
    assert_eq!(a, b);
    let i = &a["issue"];
    assert_eq!(i["key"], "WEB-7");
    let mut conflict = create;
    conflict["title"] = json!("Other");
    assert_eq!(
        call("projects/WEB/issues", conflict, 409).await["error"],
        "idempotency_conflict"
    );
    let path = format!("issues/{}", i["id"].as_str().unwrap());
    let mut authorize = json!({
        "idempotencyKey":"queue","expectedVersion":1,"scopeId":"wrong",
        "action":"authorize","status":"todo"
    });
    let move_path = format!("{path}/move");
    assert_eq!(
        call(&move_path, authorize.clone(), 409).await["error"],
        "stale_scope"
    );
    authorize["scopeId"] = i["scopeId"].clone();
    assert_eq!(post(&move_path, authorize).await["issue"]["status"], "todo");
    let priority = json!({"idempotencyKey":"rank","expectedVersion":2,"priority":"low"});
    assert_eq!(
        post(&format!("{path}/priority"), priority).await["issue"]["priority"],
        "low"
    );
    let assign = json!({"idempotencyKey":"assign","expectedVersion":3,"profileId":"fake","scopeId":i["scopeId"]});
    let job = post(&format!("{path}/assign"), assign.clone()).await;
    assert_eq!(post(&format!("{path}/assign"), assign).await, job);
    assert_eq!(get(&format!("{path}/run")).await["run"]["state"], "running");
    let move_body = json!({"idempotencyKey":"move","expectedVersion":4,"scopeId":i["scopeId"],"status":"in_progress","action":"reorder"});
    assert_eq!(
        call(&format!("{path}/move"), move_body, 409).await["error"],
        "active_run"
    );
}
async fn review_flow() -> Result<()> {
    let path = "issues/dashboard/reviews";
    let v1 = get("issues/dashboard/artifacts").await["artifacts"][0]["revisions"][0].clone();
    let url = v1["files"][0]["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/");
    let old = get(url).await;
    assert!(old.as_str().unwrap().contains("240px"));
    let change = json!({"idempotencyKey":"change","expectedVersion":2,"revisionId":v1["id"],"verdict":"request_changes","feedback":"Narrow sidebar"});
    let first = live_request(path, Some(&change)).await?;
    assert_eq!(first["issue"]["activeRun"], true);
    // Recreate the server after dispatch. No background task or client survives.
    migrate().await?;
    let db = connect().await?;
    db.execute(
        "UPDATE run SET started_at=now()-interval '3 seconds' WHERE state='running'",
        &[],
    )
    .await?;
    let (recovered, ()) = tokio::try_join!(live_request("issues/dashboard", None), fake::drain())?;
    assert_eq!(recovered["status"], "in_review");
    assert_eq!(recovered["version"], 4);
    assert_eq!(post(path, change).await, first);
    let history = get("issues/dashboard/artifacts").await;
    let revisions = &history["artifacts"][0]["revisions"];
    assert_eq!(revisions.as_array().unwrap().len(), 2);
    assert_eq!(revisions[0]["reviews"][0]["feedback"], "Narrow sidebar");
    assert_eq!(revisions[1]["previousId"], v1["id"]);
    assert_eq!(get(url).await, old);
    let new_url = revisions[1]["files"][0]["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/");
    assert!(get(new_url).await.as_str().unwrap().contains("132px"));
    assert_eq!(
        get(&format!(
            "revisions/{}",
            revisions[1]["id"].as_str().unwrap()
        ))
        .await,
        revisions[1]
    );
    assert!(
        db.execute("UPDATE revision SET summary='modified'", &[])
            .await
            .is_err()
    );
    let mut accept = json!({"idempotencyKey":"accept","expectedVersion":2,"revisionId":v1["id"],"verdict":"accept"});
    assert_eq!(
        call(path, accept.clone(), 409).await,
        json!({"error":"stale_version","currentVersion":4})
    );
    accept["expectedVersion"] = json!(4);
    assert_eq!(
        call(path, accept.clone(), 409).await["currentRevisionId"],
        revisions[1]["id"]
    );
    accept["revisionId"] = revisions[1]["id"].clone();
    let complete = "issues/dashboard/complete";
    assert_eq!(
        call(
            complete,
            json!({"expectedVersion":4,"idempotencyKey":"early"}),
            409
        )
        .await["error"],
        "completion_blocked"
    );
    let accepted = post(path, accept.clone()).await;
    assert_eq!(accepted["issue"]["status"], "in_review");
    assert_eq!(
        post(
            complete,
            json!({"expectedVersion":5,"idempotencyKey":"done"})
        )
        .await["issue"]["status"],
        "done"
    );
    assert_eq!(post(path, accept.clone()).await, accepted);
    db.execute("UPDATE actor SET disabled_at=now() WHERE id='owner'", &[])
        .await?;
    call(path, accept, 403).await;
    db.execute("UPDATE actor SET disabled_at=NULL WHERE id='owner'", &[])
        .await?;
    assert_eq!(
        db.query("SELECT FROM assignment WHERE issue_id='dashboard'", &[])
            .await?
            .len(),
        2
    );
    assert_eq!(
        db.query(
            "SELECT FROM domain_event WHERE kind='revision.accepted'",
            &[]
        )
        .await?
        .len(),
        1
    );
    Ok(())
}

async fn report_flow() {
    assert_eq!(get("conversations").await["primaryId"], "primary");
    assert_eq!(
        get("decisions").await["decisions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let artifact = get("issues/shopping/artifacts").await["artifacts"][0].clone();
    assert_eq!(artifact["kind"], "markdown");
    let revision = &artifact["revisions"][0];
    assert!(revision.get("sourceCommit").is_none());
    let file = &revision["files"][0];
    assert_eq!(file["mediaType"], "text/markdown");
    let url = file["url"].as_str().unwrap().trim_start_matches("/api/");
    assert!(
        get(url)
            .await
            .as_str()
            .unwrap()
            .starts_with("# Shopping report")
    );
    call(&url.replace("report.md", "index.html"), Value::Null, 404).await;
    let path = "issues/shopping/reviews";
    let mut feedback = json!({"idempotencyKey":"note","expectedVersion":2,"revisionId":revision["id"],"verdict":"feedback","feedback":"Check basket totals","actor":"specialist"});
    call(path, feedback.clone(), 400).await;
    feedback.as_object_mut().unwrap().remove("actor");
    post(path, feedback).await;
    post(path,json!({"idempotencyKey":"basket","expectedVersion":3,"revisionId":revision["id"],"verdict":"accept"})).await;
    assert_eq!(
        post(
            "issues/shopping/complete",
            json!({"idempotencyKey":"complete-report","expectedVersion":4})
        )
        .await["issue"]["status"],
        "done"
    );
}

// Start the same server and adapter as main on an ephemeral loopback port.
// Dropping both futures after the response simulates an interrupted process.
async fn live_request(path: &str, body: Option<&Value>) -> Result<Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let request = async {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let method = if body.is_some() { "POST" } else { "GET" };
        let payload = body.map(Value::to_string).unwrap_or_default();
        let http = format!(
            "{method} /api/{path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
            payload.len()
        );
        stream.write_all(http.as_bytes()).await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        Ok(serde_json::from_str(
            response.split_once("\r\n\r\n").unwrap().1,
        )?)
    };
    tokio::select! {
        result=serve(listener)=>{result?;Err("server exited early".into())},
        response=timeout(Duration::from_secs(10),request)=>response?,
    }
}
