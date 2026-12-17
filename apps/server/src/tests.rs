use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

pub(crate) async fn call(path: &str, body: Value, status: u16) -> Value {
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
pub(crate) async fn get(path: &str) -> Value {
    call(path, Value::Null, 200).await
}
pub(crate) async fn post(path: &str, body: Value) -> Value {
    call(path, body, 200).await
}
pub(crate) async fn post_raw(path: &str, raw: &str, status: u16) -> Value {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/{path}"))
        .header("Content-Type", "application/json")
        .body(Body::from(raw.to_owned()))
        .unwrap();
    let res = api::router().oneshot(req).await.unwrap();
    let code = res.status();
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(code, status, "{path}: {}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn parse_bind_addr_enforces_loopback() {
    assert_eq!(parse_bind_addr(None).unwrap().to_string(), "127.0.0.1:3210");
    assert_eq!(
        parse_bind_addr(Some("127.0.0.1:4321")).unwrap().to_string(),
        "127.0.0.1:4321"
    );
    assert_eq!(
        parse_bind_addr(Some("127.0.0.1:0")).unwrap().to_string(),
        "127.0.0.1:0"
    );
    assert_eq!(
        parse_bind_addr(Some("[::1]:4321")).unwrap().to_string(),
        "[::1]:4321"
    );
    for bad in [
        "",
        "0.0.0.0:3210",
        "192.168.1.5:3210",
        "[::]:3210",
        "[::ffff:127.0.0.1]:3210",
        "localhost:3210",
        "http://127.0.0.1:3210",
    ] {
        assert!(parse_bind_addr(Some(bad)).is_err(), "should reject {bad}");
    }
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn concurrent_start_and_restart() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    assert_eq!(ready().await.0, StatusCode::SERVICE_UNAVAILABLE);
    tokio::try_join!(migrate(), migrate())?;
    fake::drain().await?;
    assert_eq!(ready().await.0, StatusCode::OK);
    let db = connect().await?;
    assert_eq!(
        db.query("SELECT version FROM schema_migrations", &[])
            .await?
            .len(),
        LATEST_MIGRATION as usize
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
pub(crate) async fn live_request(path: &str, body: Option<&Value>) -> Result<Value> {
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

pub(crate) async fn live_request_status(
    path: &str,
    body: Option<&Value>,
    expected_status: u16,
    extra_headers: &str,
) -> Result<Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let request = async {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        let method = if body.is_some() { "POST" } else { "GET" };
        let payload = body.map(Value::to_string).unwrap_or_default();
        let http = format!(
            "{method} /api/{path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\n\r\n{payload}",
            payload.len()
        );
        stream.write_all(http.as_bytes()).await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        let expected_prefix = format!("HTTP/1.1 {expected_status}");
        assert!(
            response.starts_with(&expected_prefix),
            "expected {expected_prefix} for {path}, got: {response}"
        );
        let raw_body = response.split_once("\r\n\r\n").unwrap().1;
        Ok(serde_json::from_str(raw_body).unwrap_or_else(|_| Value::String(raw_body.to_owned())))
    };
    tokio::select! {
        result=serve(listener)=>{result?;Err("server exited early".into())},
        response=timeout(Duration::from_secs(10),request)=>response?,
    }
}

// Serialize database tests across the process because TEST_DB is process-global.
// Hold the guard for the full test lifetime, declared before DbGuard so Rust's
// reverse drop order resets TEST_DB before releasing the lock.
pub(crate) static DB_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) struct DbGuard;

impl Drop for DbGuard {
    fn drop(&mut self) {
        *TEST_DB.write().unwrap() = None;
    }
}

pub(crate) async fn fresh_migrated_db(
    name: &str,
    _lock: &tokio::sync::MutexGuard<'_, ()>,
) -> Result<DbGuard> {
    let admin = connect_db("postgres").await?;
    admin
        .execute(&format!("DROP DATABASE IF EXISTS {name}"), &[])
        .await?;
    admin
        .execute(&format!("CREATE DATABASE {name}"), &[])
        .await?;
    drop(admin);
    *TEST_DB.write().unwrap() = Some(name.to_owned());
    let guard = DbGuard;
    migrate().await?;
    Ok(guard)
}

pub(crate) async fn fresh_empty_workspace_db(
    name: &str,
    _lock: &tokio::sync::MutexGuard<'_, ()>,
) -> Result<DbGuard> {
    let admin = connect_db("postgres").await?;
    admin
        .execute(&format!("DROP DATABASE IF EXISTS {name}"), &[])
        .await?;
    admin
        .execute(&format!("CREATE DATABASE {name}"), &[])
        .await?;
    drop(admin);
    *TEST_DB.write().unwrap() = Some(name.to_owned());
    let guard = DbGuard;

    let m001 = include_str!("../migrations/001_workspace.sql");
    let m002 = include_str!("../migrations/002_review.sql");
    let (schema_and_triggers, _) = m002
        .split_once("WITH w AS (INSERT INTO workspace(name)")
        .expect("002 seed marker");
    let (_, after_add_scope) = m002
        .split_once("CREATE FUNCTION add_scope(")
        .expect("002 add_scope marker");
    let (add_scope_body, _) = after_add_scope
        .split_once("SELECT add_scope(")
        .expect("002 add_scope call marker");
    let (_, views_body) = m002
        .split_once("CREATE VIEW project_json AS")
        .expect("002 views marker");

    let mut client = connect().await?;
    let tx = client.transaction().await?;
    tx.batch_execute(
        "CREATE TABLE schema_migrations (
             version integer PRIMARY KEY,
             applied_at timestamptz NOT NULL DEFAULT now()
         );",
    )
    .await?;
    tx.batch_execute(m001).await?;
    tx.batch_execute(schema_and_triggers).await?;
    tx.batch_execute(
        "WITH w AS (INSERT INTO workspace(name) VALUES ('Empty Workspace') RETURNING id)
         INSERT INTO actor(id, workspace_id, kind, name)
         SELECT 'owner', w.id, 'human', 'Owner' FROM w;
         UPDATE workspace SET owner_actor_id = 'owner'
          WHERE id = (SELECT workspace_id FROM actor WHERE id = 'owner');
         CREATE VIEW local_workspace AS SELECT id FROM workspace WHERE owner_actor_id = 'owner';",
    )
    .await?;
    tx.batch_execute(&format!("CREATE FUNCTION add_scope({add_scope_body}"))
        .await?;
    tx.batch_execute(&format!("CREATE VIEW project_json AS{views_body}"))
        .await?;
    tx.batch_execute("INSERT INTO schema_migrations(version) VALUES (1), (2);")
        .await?;
    tx.commit().await?;

    // Readiness must stay unavailable until newest migration 6 is applied.
    assert_eq!(ready().await.0, StatusCode::SERVICE_UNAVAILABLE);

    // Apply production migrations 003 to 006 against the empty workspace.
    migrate().await?;
    Ok(guard)
}

fn expected_starting_policy_rules() -> Value {
    json!({
        "propose_issue": "allow",
        "start_self_proposed": "ask",
        "run_authorized": "allow",
        "create_agent": "deny",
        "change_lead_roster": "deny",
        "message_specialist": "deny",
        "new_provider": "ask",
        "wake_host": "ask",
        "api_spend": "ask",
        "push": "ask",
        "create_pr": "ask",
        "merge": "ask",
        "publish": "ask",
        "deploy": "ask",
        "vault_write": "deny"
    })
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_01_migration_policy_and_project_dto() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_01", &_db_lock).await?;
    assert_eq!(ready().await.0, StatusCode::OK);
    let db = connect().await?;
    let versions: Vec<i32> = db
        .query(
            "SELECT version FROM schema_migrations ORDER BY version",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(versions, (1..=LATEST_MIGRATION).collect::<Vec<_>>());

    let web = get("projects/WEB").await;
    assert_eq!(web["key"], "WEB");
    assert_eq!(web["name"], "Atlas");
    assert_eq!(web["version"], 1);
    assert_eq!(web["description"], "");
    assert_eq!(web["archivedAt"], Value::Null);
    assert_eq!(web["policy"]["version"], 1);
    assert!(web["policy"]["id"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(web["policy"]["rules"], expected_starting_policy_rules());

    let shop = get("projects/SHOP").await;
    assert_eq!(shop["policy"]["version"], 1);
    assert_eq!(shop["policy"]["rules"], expected_starting_policy_rules());
    assert_ne!(web["policy"]["id"], shop["policy"]["id"]);

    // Immutable project_policy_version trigger rejects UPDATE and DELETE.
    assert!(
        db.execute(
            "UPDATE project_policy_version SET rules = '{}'::jsonb WHERE id = $1",
            &[&web["policy"]["id"].as_str().unwrap()],
        )
        .await
        .is_err()
    );
    assert!(
        db.execute(
            "DELETE FROM project_policy_version WHERE id = $1",
            &[&web["policy"]["id"].as_str().unwrap()],
        )
        .await
        .is_err()
    );

    // Same-project composite FK rejects pointing WEB's current_policy_id to SHOP's policy.
    assert!(
        db.execute(
            "UPDATE project SET current_policy_id = $1 WHERE key = 'WEB'",
            &[&shop["policy"]["id"].as_str().unwrap()],
        )
        .await
        .is_err()
    );

    // Immutable planning_event table exists and rejects UPDATE and DELETE.
    db.execute(
        "INSERT INTO planning_event(workspace_id, aggregate_kind, aggregate_id, version, actor_id, kind, payload, correlation_id)
         SELECT id, 'project', $1, 99, 'owner', 'project.created', '{}'::jsonb, 'corr-imm'
         FROM local_workspace",
        &[&web["id"].as_str().unwrap()],
    )
    .await?;
    assert!(
        db.execute(
            "UPDATE planning_event SET kind = 'tampered' WHERE correlation_id = 'corr-imm'",
            &[],
        )
        .await
        .is_err()
    );
    assert!(
        db.execute(
            "DELETE FROM planning_event WHERE correlation_id = 'corr-imm'",
            &[],
        )
        .await
        .is_err()
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_02_empty_workspace_and_projects_query() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_empty_workspace_db("test_pc02a_02", &_db_lock).await?;
    assert_eq!(ready().await.0, StatusCode::OK);
    assert_eq!(get("projects").await, json!({"projects": []}));
    assert_eq!(
        get("projects?includeArchived=true").await,
        json!({"projects": []})
    );
    for bad in [
        "projects?includeArchived=false",
        "projects?includeArchived=",
        "projects?includeArchived",
        "projects?includeArchived=TRUE",
        "projects?includeArchived=true&includeArchived=true",
        "projects?foo=bar",
        "projects?includeArchived=true&foo=bar",
        "projects?",
    ] {
        assert_eq!(
            call(bad, Value::Null, 400).await,
            json!({"error": "invalid_input"}),
            "expected 400 for {bad}"
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_03_create_project_idempotency_and_events() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_03", &_db_lock).await?;
    let db = connect().await?;
    let runs_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let actors_before: i64 = db
        .query_one("SELECT count(*) FROM actor", &[])
        .await?
        .get(0);
    let profiles_before: i64 = db
        .query_one("SELECT count(*) FROM profile", &[])
        .await?
        .get(0);
    let issues_before: i64 = db
        .query_one("SELECT count(*) FROM issue", &[])
        .await?
        .get(0);
    let domain_events_before: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);

    let create_body = json!({
        "idempotencyKey": "p-create-1",
        "expectedVersion": 0,
        "key": "APP",
        "name": "  Core App  "
    });
    let (a, b) = tokio::join!(
        post("projects", create_body.clone()),
        post("projects", create_body.clone())
    );
    assert_eq!(a, b);
    let p = &a["project"];
    let pid = p["id"].as_str().unwrap();
    assert_eq!(p["key"], "APP");
    assert_eq!(p["name"], "Core App");
    assert_eq!(p["description"], "");
    assert_eq!(p["archivedAt"], Value::Null);
    assert_eq!(p["version"], 1);
    assert_eq!(p["policy"]["version"], 1);
    assert_eq!(p["policy"]["rules"], expected_starting_policy_rules());

    // Exact DB row counts and no unintended side effects.
    assert_eq!(
        db.query_one("SELECT count(*) FROM project WHERE key = 'APP'", &[])
            .await?
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM project_policy_version WHERE project_id = $1::text::uuid",
            &[&pid],
        )
        .await?
        .get::<_, i64>(0),
        1
    );
    let pe = db
        .query(
            "SELECT aggregate_kind, aggregate_id, version, actor_id, kind, correlation_id
             FROM planning_event WHERE aggregate_id = $1",
            &[&pid],
        )
        .await?;
    assert_eq!(pe.len(), 1);
    assert_eq!(pe[0].get::<_, &str>(0), "project");
    assert_eq!(pe[0].get::<_, &str>(1), pid);
    assert_eq!(pe[0].get::<_, i32>(2), 1);
    assert_eq!(pe[0].get::<_, &str>(3), "owner");
    assert_eq!(pe[0].get::<_, &str>(4), "project.created");
    assert_eq!(pe[0].get::<_, &str>(5), "p-create-1");
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'p-create-1'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM actor", &[])
            .await?
            .get::<_, i64>(0),
        actors_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM profile", &[])
            .await?
            .get::<_, i64>(0),
        profiles_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get::<_, i64>(0),
        issues_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        domain_events_before
    );

    // Semantic property-order-equivalent JSON replays original receipt.
    let reordered =
        r#"{"name":"  Core App  ","key":"APP","expectedVersion":0,"idempotencyKey":"p-create-1"}"#;
    assert_eq!(post_raw("projects", reordered, 200).await, a);

    // Omitted vs explicit empty description with same key -> 409 idempotency_conflict.
    let explicit_empty = json!({
        "idempotencyKey": "p-create-1",
        "expectedVersion": 0,
        "key": "APP",
        "name": "  Core App  ",
        "description": ""
    });
    assert_eq!(
        call("projects", explicit_empty, 409).await,
        json!({"error": "idempotency_conflict"})
    );

    // Changed expectedVersion or name with same key -> 409 idempotency_conflict.
    let mut diff_ver = create_body.clone();
    diff_ver["expectedVersion"] = json!(1);
    assert_eq!(
        call("projects", diff_ver, 409).await,
        json!({"error": "idempotency_conflict"})
    );
    let mut diff_name = create_body;
    diff_name["name"] = json!("Different App");
    assert_eq!(
        call("projects", diff_name, 409).await,
        json!({"error": "idempotency_conflict"})
    );

    // Explicit description persists and appears on GET.
    let with_desc = post(
        "projects",
        json!({
            "idempotencyKey": "p-create-2",
            "expectedVersion": 0,
            "key": "DOC",
            "name": "Docs",
            "description": "Line 1\nLine 2"
        }),
    )
    .await;
    assert_eq!(with_desc["project"]["description"], "Line 1\nLine 2");
    assert_eq!(get("projects/DOC").await, with_desc["project"]);

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_04_project_validation_and_duplicate_key() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_04", &_db_lock).await?;
    let db = connect().await?;
    let projects_before: i64 = db
        .query_one("SELECT count(*) FROM project", &[])
        .await?
        .get(0);

    // Exact key regex ^[A-Z][A-Z0-9]{0,9}$ with no normalization.
    for (idx, bad_key) in [
        "",
        "web",
        " WEB",
        "WEB ",
        "1WEB",
        "WEB-1",
        "A1234567890",
        "WÉB",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(
            call(
                "projects",
                json!({
                    "idempotencyKey": format!("bad-key-{idx}"),
                    "expectedVersion": 0,
                    "key": bad_key,
                    "name": "Valid"
                }),
                400,
            )
            .await,
            json!({"error": "invalid_input"}),
            "expected 400 for key {bad_key:?}"
        );
    }

    // Invalid names, description bounds, null description, unknown fields, expectedVersion != 0, bad idempotencyKey.
    let over_name = "é".repeat(201);
    let over_desc = "é".repeat(20_001);
    let over_idem = "k".repeat(201);
    for (idx, body) in [
        json!({"idempotencyKey": "bad-n1", "expectedVersion": 0, "key": "VAL", "name": ""}),
        json!({"idempotencyKey": "bad-n2", "expectedVersion": 0, "key": "VAL", "name": "   \t\n"}),
        json!({"idempotencyKey": "bad-n3", "expectedVersion": 0, "key": "VAL", "name": over_name}),
        json!({"idempotencyKey": "bad-d1", "expectedVersion": 0, "key": "VAL", "name": "Ok", "description": over_desc}),
        json!({"idempotencyKey": "bad-d2", "expectedVersion": 0, "key": "VAL", "name": "Ok", "description": null}),
        json!({"idempotencyKey": "bad-u1", "expectedVersion": 0, "key": "VAL", "name": "Ok", "actor": "owner"}),
        json!({"idempotencyKey": "bad-u2", "expectedVersion": 0, "key": "VAL", "name": "Ok", "role": "admin"}),
        json!({"idempotencyKey": "bad-u3", "expectedVersion": 0, "key": "VAL", "name": "Ok", "extra": 1}),
        json!({"idempotencyKey": "bad-v1", "expectedVersion": 1, "key": "VAL", "name": "Ok"}),
        json!({"idempotencyKey": "bad-v2", "expectedVersion": -1, "key": "VAL", "name": "Ok"}),
        json!({"idempotencyKey": "   ", "expectedVersion": 0, "key": "VAL", "name": "Ok"}),
        json!({"idempotencyKey": over_idem, "expectedVersion": 0, "key": "VAL", "name": "Ok"}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call("projects", body, 400).await,
            json!({"error": "invalid_input"}),
            "expected 400 for invalid case {idx}"
        );
    }

    // Duplicate seeded key -> 409 duplicate_project_key.
    assert_eq!(
        call(
            "projects",
            json!({
                "idempotencyKey": "dup-web",
                "expectedVersion": 0,
                "key": "WEB",
                "name": "Duplicate Web"
            }),
            409,
        )
        .await,
        json!({"error": "duplicate_project_key"})
    );

    // Atomic rollback: none of the rejected requests wrote projects, policies, events, or receipts.
    assert_eq!(
        db.query_one("SELECT count(*) FROM project", &[])
            .await?
            .get::<_, i64>(0),
        projects_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        0
    );

    // Valid boundary cases: 1-char key, 10-char key, 200 Unicode char name, 20,000 Unicode char description.
    let exact_200_name = "é".repeat(200);
    let p_a = post(
        "projects",
        json!({
            "idempotencyKey": "ok-a",
            "expectedVersion": 0,
            "key": "A",
            "name": exact_200_name
        }),
    )
    .await;
    assert_eq!(
        p_a["project"]["name"].as_str().unwrap().chars().count(),
        200
    );

    let exact_20k_desc = "é".repeat(20_000);
    let p_ten = post(
        "projects",
        json!({
            "idempotencyKey": "ok-ten",
            "expectedVersion": 0,
            "key": "Z987654321",
            "name": "Ten Char Key",
            "description": exact_20k_desc
        }),
    )
    .await;
    assert_eq!(
        p_ten["project"]["description"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        20_000
    );

    // Duplicate of newly created key -> 409 duplicate_project_key.
    assert_eq!(
        call(
            "projects",
            json!({
                "idempotencyKey": "dup-a",
                "expectedVersion": 0,
                "key": "A",
                "name": "Again"
            }),
            409,
        )
        .await,
        json!({"error": "duplicate_project_key"})
    );

    // Issue creation increments project version and records project planning_event without fabricating dummy issues.
    let a_id = p_a["project"]["id"].as_str().unwrap();
    let issue_req = json!({
        "idempotencyKey": "issue-in-a",
        "expectedVersion": 1,
        "title": "First issue in A",
        "description": "Body"
    });
    let created_issue = post("projects/A/issues", issue_req.clone()).await;
    assert_eq!(created_issue["issue"]["key"], "A-1");
    assert_eq!(get("projects/A").await["version"], 2);
    let a_events = db
        .query(
            "SELECT version, kind, payload, correlation_id FROM planning_event
             WHERE aggregate_kind = 'project' AND aggregate_id = $1 ORDER BY version",
            &[&a_id],
        )
        .await?;
    assert_eq!(a_events.len(), 2);
    assert_eq!(a_events[0].get::<_, i32>(0), 1);
    assert_eq!(a_events[0].get::<_, &str>(1), "project.created");
    assert_eq!(a_events[1].get::<_, i32>(0), 2);
    assert_eq!(a_events[1].get::<_, &str>(1), "project.issue_created");
    assert_eq!(a_events[1].get::<_, Value>(2), issue_req);
    assert_eq!(a_events[1].get::<_, &str>(3), "issue-in-a");
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue WHERE project_id = $1::text::uuid",
            &[&a_id],
        )
        .await?
        .get::<_, i64>(0),
        1
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_05_update_project_and_stale_replay() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_05", &_db_lock).await?;
    let db = connect().await?;

    let create_req = json!({
        "idempotencyKey": "cr-app",
        "expectedVersion": 0,
        "key": "APP",
        "name": "Initial",
        "description": "v1"
    });
    let created = post("projects", create_req.clone()).await;
    let pid = created["project"]["id"].as_str().unwrap().to_owned();
    let policy = created["project"]["policy"].clone();

    let upd1_req = json!({
        "idempotencyKey": "upd-1",
        "expectedVersion": 1,
        "name": "  Renamed  ",
        "description": "v2"
    });
    let updated1 = post("projects/APP/update", upd1_req.clone()).await;
    assert_eq!(updated1["project"]["id"], pid);
    assert_eq!(updated1["project"]["key"], "APP");
    assert_eq!(updated1["project"]["name"], "Renamed");
    assert_eq!(updated1["project"]["description"], "v2");
    assert_eq!(updated1["project"]["version"], 2);
    assert_eq!(updated1["project"]["policy"], policy);

    // Validation failures on update: omitted description, unknown fields, over-long key target, unknown target.
    for bad in [
        json!({"idempotencyKey": "u-bad-1", "expectedVersion": 2, "name": "No Desc"}),
        json!({"idempotencyKey": "u-bad-2", "expectedVersion": 2, "name": "Ok", "description": "", "key": "OTHER"}),
        json!({"idempotencyKey": "u-bad-3", "expectedVersion": 2, "name": "Ok", "description": "", "actor": "owner"}),
        json!({"idempotencyKey": "u-bad-4", "expectedVersion": 2, "name": "   ", "description": ""}),
        json!({"idempotencyKey": "u-bad-5", "expectedVersion": 2, "name": "Ok", "description": "x".repeat(20_001)}),
    ] {
        assert_eq!(
            call("projects/APP/update", bad, 400).await,
            json!({"error": "invalid_input"})
        );
    }
    let long_target = format!("projects/{}/update", "A".repeat(201));
    assert_eq!(
        call(
            &long_target,
            json!({"idempotencyKey": "u-long", "expectedVersion": 1, "name": "Ok", "description": ""}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "projects/NOPE/update",
            json!({"idempotencyKey": "u-miss", "expectedVersion": 1, "name": "Ok", "description": ""}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );

    // Stale version returns 409 stale_version with currentVersion and rolls back atomically.
    assert_eq!(
        call(
            "projects/APP/update",
            json!({
                "idempotencyKey": "upd-stale",
                "expectedVersion": 1,
                "name": "Stale",
                "description": "nope"
            }),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 2})
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM planning_event WHERE aggregate_id = $1",
            &[&pid],
        )
        .await?
        .get::<_, i64>(0),
        2
    );

    // Second update advances to version 3.
    let updated2 = post(
        "projects/APP/update",
        json!({
            "idempotencyKey": "upd-2",
            "expectedVersion": 2,
            "name": "Final",
            "description": ""
        }),
    )
    .await;
    assert_eq!(updated2["project"]["version"], 3);
    assert_eq!(updated2["project"]["name"], "Final");
    assert_eq!(updated2["project"]["description"], "");

    // Original create and update #1 receipts still replay unchanged after subsequent edits.
    assert_eq!(post("projects", create_req).await, created);
    assert_eq!(post("projects/APP/update", upd1_req).await, updated1);
    let reordered_upd1 =
        r#"{"description":"v2","name":"  Renamed  ","expectedVersion":1,"idempotencyKey":"upd-1"}"#;
    assert_eq!(
        post_raw("projects/APP/update", reordered_upd1, 200).await,
        updated1
    );

    // Reusing upd-1 key on a different target project -> 409 idempotency_conflict.
    assert_eq!(
        call(
            "projects/WEB/update",
            json!({
                "idempotencyKey": "upd-1",
                "expectedVersion": 1,
                "name": "  Renamed  ",
                "description": "v2"
            }),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );

    let events = db
        .query(
            "SELECT version, kind FROM planning_event WHERE aggregate_id = $1 ORDER BY version",
            &[&pid],
        )
        .await?;
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].get::<_, &str>(1), "project.created");
    assert_eq!(events[1].get::<_, &str>(1), "project.updated");
    assert_eq!(events[2].get::<_, &str>(1), "project.updated");

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_06_archive_guards_and_active_run() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_06", &_db_lock).await?;
    let db = connect().await?;

    // Reject unknown fields and over-long/missing targets.
    assert_eq!(
        call(
            "projects/WEB/archive",
            json!({"idempotencyKey": "arch-extra", "expectedVersion": 1, "extra": true}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    let long_arch = format!("projects/{}/archive", "A".repeat(201));
    assert_eq!(
        call(
            &long_arch,
            json!({"idempotencyKey": "arch-long", "expectedVersion": 1}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "projects/NOPE/archive",
            json!({"idempotencyKey": "arch-miss", "expectedVersion": 1}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );

    // Seeded WEB has a running run on dashboard -> 409 active_run with rollback.
    assert_eq!(
        call(
            "projects/WEB/archive",
            json!({"idempotencyKey": "arch-active", "expectedVersion": 1}),
            409,
        )
        .await,
        json!({"error": "active_run"})
    );
    assert_eq!(get("projects/WEB").await["archivedAt"], Value::Null);
    assert_eq!(get("projects/WEB").await["version"], 1);
    assert_eq!(
        db.query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get::<_, i64>(0),
        0
    );

    // Drain seeded running runs so dashboard is in_review with revision v1.
    fake::drain().await?;

    // Perform a pre-archive update to later verify receipt replay after archive.
    let pre_upd_req = json!({
        "idempotencyKey": "upd-pre-archive",
        "expectedVersion": 1,
        "name": "Atlas Pre",
        "description": "Retained"
    });
    let pre_upd = post("projects/WEB/update", pre_upd_req.clone()).await;
    assert_eq!(pre_upd["project"]["version"], 2);

    // Archive succeeds once no running runs remain.
    let arch_req = json!({"idempotencyKey": "arch-web", "expectedVersion": 2});
    let archived = post("projects/WEB/archive", arch_req.clone()).await;
    assert!(archived["project"]["archivedAt"].as_str().is_some());
    assert_eq!(archived["project"]["version"], 3);

    // Default GET /api/projects excludes archived; includeArchived=true includes it; single/history reads work.
    let active_list = get("projects").await;
    let active_keys: Vec<&str> = active_list["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap())
        .collect();
    assert_eq!(active_keys, vec!["SHOP"]);

    let all_list = get("projects?includeArchived=true").await;
    let all_keys: Vec<&str> = all_list["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap())
        .collect();
    assert_eq!(all_keys, vec!["WEB", "SHOP"]);

    assert_eq!(get("projects/WEB").await, archived["project"]);
    assert_eq!(get("projects/WEB/board").await["project"]["key"], "WEB");
    let dash = get("issues/dashboard").await;
    let dash_artifacts = get("issues/dashboard/artifacts").await;
    let rev = &dash_artifacts["artifacts"][0]["revisions"][0];
    let file_url = rev["files"][0]["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/");
    assert!(get(file_url).await.as_str().unwrap().contains("240px"));

    let mobile = get("issues/mobile").await;
    let assignments_before: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let issues_before: i64 = db
        .query_one("SELECT count(*) FROM issue", &[])
        .await?
        .get(0);
    let receipts_before: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);

    // Archived guards reject metadata mutations, issue creation, assign, and request_changes dispatch.
    for (path, body) in [
        (
            "projects/WEB/update",
            json!({"idempotencyKey": "g-upd", "expectedVersion": 3, "name": "Nope", "description": ""}),
        ),
        (
            "projects/WEB/archive",
            json!({"idempotencyKey": "g-arch2", "expectedVersion": 3}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "g-create", "expectedVersion": 3, "title": "Blocked"}),
        ),
        (
            "issues/mobile/priority",
            json!({"idempotencyKey": "g-prio", "expectedVersion": mobile["version"], "priority": "urgent"}),
        ),
        (
            "issues/mobile/move",
            json!({
                "idempotencyKey": "g-move",
                "expectedVersion": mobile["version"],
                "scopeId": mobile["scopeId"],
                "status": "backlog",
                "action": "withdraw"
            }),
        ),
        (
            "issues/mobile/assign",
            json!({
                "idempotencyKey": "g-assign",
                "expectedVersion": mobile["version"],
                "scopeId": mobile["scopeId"],
                "profileId": "fake"
            }),
        ),
        (
            "issues/dashboard/reviews",
            json!({
                "idempotencyKey": "g-reqchg",
                "expectedVersion": dash["version"],
                "revisionId": rev["id"],
                "verdict": "request_changes",
                "feedback": "Cannot dispatch"
            }),
        ),
    ] {
        assert_eq!(
            call(path, body, 409).await,
            json!({"error": "archived_project"}),
            "expected archived_project for {path}"
        );
    }

    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        assignments_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get::<_, i64>(0),
        issues_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        receipts_before
    );

    // Non-dispatching owner review on retained evidence still works.
    let fb = post(
        "issues/dashboard/reviews",
        json!({
            "idempotencyKey": "retained-fb",
            "expectedVersion": dash["version"],
            "revisionId": rev["id"],
            "verdict": "feedback",
            "feedback": "Retained evidence note"
        }),
    )
    .await;
    assert_eq!(fb["issue"]["status"], "in_review");

    // Previously executed receipts replay after archive without reapplying archive/version gates.
    assert_eq!(post("projects/WEB/update", pre_upd_req).await, pre_upd);
    assert_eq!(post("projects/WEB/archive", arch_req).await, archived);

    // Worker finishing an existing run is allowed even if project row has archived_at set.
    let shop_issue = post(
        "projects/SHOP/issues",
        json!({"idempotencyKey": "shop-i1", "expectedVersion": 1, "title": "In-flight worker test"}),
    )
    .await;
    let shop_issue_id = shop_issue["issue"]["id"].as_str().unwrap();
    let assigned = post(
        &format!("issues/{shop_issue_id}/assign"),
        json!({
            "idempotencyKey": "shop-assign-1",
            "expectedVersion": 1,
            "scopeId": shop_issue["issue"]["scopeId"],
            "profileId": "fake"
        }),
    )
    .await;
    let run_id: String = db
        .query_one(
            "SELECT id FROM run WHERE issue_id = $1 AND state = 'running'",
            &[&shop_issue_id],
        )
        .await?
        .get(0);
    db.execute(
        "UPDATE project SET archived_at = now() WHERE key = 'SHOP'",
        &[],
    )
    .await?;
    let finished = commands::submit(
        "specialist",
        "finish",
        shop_issue_id,
        json!({
            "idempotencyKey": run_id,
            "expectedVersion": assigned["issue"]["version"],
            "runId": run_id
        }),
    )
    .await
    .expect("worker finish must be allowed even on archived project");
    assert_eq!(finished["issue"]["status"], "in_review");

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_07_restore_project() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02a_07", &_db_lock).await?;
    let db = connect().await?;

    let created = post(
        "projects",
        json!({
            "idempotencyKey": "res-create",
            "expectedVersion": 0,
            "key": "RES",
            "name": "Restorable"
        }),
    )
    .await;
    let pid = created["project"]["id"].as_str().unwrap().to_owned();

    let arch_req = json!({"idempotencyKey": "res-arch", "expectedVersion": 1});
    let archived = post("projects/RES/archive", arch_req.clone()).await;
    assert!(archived["project"]["archivedAt"].as_str().is_some());

    // Envelope-only validation, bounds, missing target, stale version.
    assert_eq!(
        call(
            "projects/RES/restore",
            json!({"idempotencyKey": "res-extra", "expectedVersion": 2, "actor": "owner"}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    let long_res = format!("projects/{}/restore", "R".repeat(201));
    assert_eq!(
        call(
            &long_res,
            json!({"idempotencyKey": "res-long", "expectedVersion": 2}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "projects/NOPE/restore",
            json!({"idempotencyKey": "res-miss", "expectedVersion": 2}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            "projects/RES/restore",
            json!({"idempotencyKey": "res-stale", "expectedVersion": 1}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 2})
    );

    // Restore archived project -> version 3, archivedAt null, back in active list.
    let restore_req = json!({"idempotencyKey": "res-ok", "expectedVersion": 2});
    let restored = post("projects/RES/restore", restore_req.clone()).await;
    assert_eq!(restored["project"]["archivedAt"], Value::Null);
    assert_eq!(restored["project"]["version"], 3);

    let active_keys: Vec<String> = get("projects").await["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap().to_owned())
        .collect();
    assert!(active_keys.contains(&"RES".to_owned()));

    // Restoring an already-active project with a new key is rejected cleanly.
    assert_eq!(
        call(
            "projects/RES/restore",
            json!({"idempotencyKey": "res-again", "expectedVersion": 3}),
            409,
        )
        .await,
        json!({"error": "invalid_transition"})
    );

    // Original archive and restore receipts still replay cleanly after restore.
    assert_eq!(post("projects/RES/archive", arch_req).await, archived);
    assert_eq!(post("projects/RES/restore", restore_req).await, restored);

    // Mutations and issue creation/assignment work again after restore.
    let updated = post(
        "projects/RES/update",
        json!({
            "idempotencyKey": "res-upd",
            "expectedVersion": 3,
            "name": "Restored Active",
            "description": "Back online"
        }),
    )
    .await;
    assert_eq!(updated["project"]["version"], 4);

    let issue = post(
        "projects/RES/issues",
        json!({
            "idempotencyKey": "res-issue",
            "expectedVersion": 4,
            "title": "Post-restore task"
        }),
    )
    .await;
    let issue_id = issue["issue"]["id"].as_str().unwrap();
    let assigned = post(
        &format!("issues/{issue_id}/assign"),
        json!({
            "idempotencyKey": "res-assign",
            "expectedVersion": 1,
            "scopeId": issue["issue"]["scopeId"],
            "profileId": "fake"
        }),
    )
    .await;
    assert_eq!(assigned["issue"]["status"], "in_progress");

    let kinds: Vec<String> = db
        .query(
            "SELECT kind FROM planning_event WHERE aggregate_id = $1 ORDER BY version",
            &[&pid],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(
        kinds,
        vec![
            "project.created",
            "project.archived",
            "project.restored",
            "project.updated",
            "project.issue_created"
        ]
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02a_08_restart_serve_and_disabled_owner() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_empty_workspace_db("test_pc02a_08", &_db_lock).await?;
    let db = connect().await?;

    // Real serve path: ready endpoint and empty project collection.
    assert_eq!(
        live_request_status("ready", None, 200, "").await?,
        Value::String("ready".to_owned())
    );
    assert_eq!(
        live_request("projects", None).await?,
        json!({"projects": []})
    );

    // Create project through live serve, then simulate restart (new migrate + new serve).
    let create_req = json!({
        "idempotencyKey": "live-create",
        "expectedVersion": 0,
        "key": "LIVE",
        "name": "Live Project",
        "description": "Persisted across restarts"
    });
    let created = live_request("projects", Some(&create_req)).await?;
    assert_eq!(created["project"]["key"], "LIVE");

    migrate().await?;
    assert_eq!(
        live_request("projects/LIVE", None).await?,
        created["project"]
    );

    let upd_req = json!({
        "idempotencyKey": "live-upd",
        "expectedVersion": 1,
        "name": "Live Updated",
        "description": "After restart"
    });
    let updated = live_request("projects/LIVE/update", Some(&upd_req)).await?;
    assert_eq!(updated["project"]["version"], 2);

    let arch_req = json!({"idempotencyKey": "live-arch", "expectedVersion": 2});
    let archived = live_request("projects/LIVE/archive", Some(&arch_req)).await?;
    assert!(archived["project"]["archivedAt"].as_str().is_some());

    let res_req = json!({"idempotencyKey": "live-res", "expectedVersion": 3});
    let restored = live_request("projects/LIVE/restore", Some(&res_req)).await?;
    assert_eq!(restored["project"]["archivedAt"], Value::Null);
    assert_eq!(restored["project"]["version"], 4);

    // Replay original create receipt over a fresh restarted serve instance.
    assert_eq!(live_request("projects", Some(&create_req)).await?, created);

    // Disable owner -> reads and receipt replays must all return 403 forbidden even with spoofed headers.
    db.execute(
        "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
        &[],
    )
    .await?;
    let spoof = "X-Actor: owner\r\nX-Role: owner\r\n";
    for read_path in [
        "projects",
        "projects?includeArchived=true",
        "projects?invalid=1",
        "projects/LIVE",
    ] {
        assert_eq!(
            live_request_status(read_path, None, 403, spoof).await?,
            json!({"error": "forbidden"}),
            "expected 403 for read {read_path}"
        );
    }
    for (replay_path, replay_body) in [
        ("projects", &create_req),
        ("projects/LIVE/update", &upd_req),
        ("projects/LIVE/archive", &arch_req),
        ("projects/LIVE/restore", &res_req),
    ] {
        assert_eq!(
            live_request_status(replay_path, Some(replay_body), 403, spoof).await?,
            json!({"error": "forbidden"}),
            "expected 403 for replay {replay_path}"
        );
    }

    // Re-enable owner -> receipt replay succeeds again.
    db.execute(
        "UPDATE actor SET disabled_at = NULL WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(live_request("projects", Some(&create_req)).await?, created);

    // Planning mutations created no runs, no issues, no domain_events, and no extra identities/profiles.
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM actor", &[])
            .await?
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM profile", &[])
            .await?
            .get::<_, i64>(0),
        0
    );

    Ok(())
}
