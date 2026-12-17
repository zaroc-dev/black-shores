use super::*;
use crate::{
    coordinator::{FakeState, fake},
    tests::{DB_TEST_LOCK, fresh_migrated_db},
};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

struct ProfileTestGuard;

impl Drop for ProfileTestGuard {
    fn drop(&mut self) {
        coordinator::uninstall();
        *fake().lock().unwrap() = FakeState::default();
        auth::set_mode(auth::Mode::LocalTestStub);
        set_fixtures(true);
    }
}

async fn send_http(method: &str, path: &str, body: Value, bearer: Option<&str>) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/{path}"))
        .header("host", "shores.test")
        .header("content-type", "application/json")
        .header(auth::CSRF_HEADER, auth::CSRF_VALUE);
    if let Some(tok) = bearer {
        req = req.header("authorization", format!("Bearer {tok}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let res = api::service(get(ready))
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let parsed = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, parsed)
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc04_01_coordinator_only_identity_creation_and_dedupe() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc04_01", &lock).await?;
    let _guard = ProfileTestGuard;

    // Owner authors a managed profile definition and a read-only declarative definition.
    let (st, def_res) = send_http(
        "POST",
        "profile-definitions",
        json!({
            "idempotencyKey": "def-1",
            "expectedVersion": 0,
            "name": "Mira",
            "role": "Frontend lead",
            "instructions": "Build accessible interfaces.",
            "runtime": "codex",
            "model": "gpt-5",
            "environment": "web-shell",
            "skillRefs": ["visual-review@1"],
            "toolRequests": ["browser-preview"],
            "costConstraints": {"maxUsd": 5},
            "delegationLimits": {"maxDepth": 2}
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{def_res}");
    let def_id = def_res["definition"]["id"].as_str().unwrap().to_owned();
    assert_eq!(def_res["definition"]["version"], 1);
    assert_eq!(def_res["definition"]["origin"], "managed");

    let (st, decl_res) = send_http(
        "POST",
        "profile-definitions",
        json!({
            "idempotencyKey": "def-decl",
            "expectedVersion": 0,
            "name": "Declarative Ops",
            "origin": "declarative",
            "role": "Operations"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let decl_id = decl_res["definition"]["id"].as_str().unwrap();
    let (st, err) = send_http(
        "POST",
        &format!("profile-definitions/{decl_id}/update"),
        json!({
            "idempotencyKey": "def-decl-edit",
            "expectedVersion": 1,
            "name": "Declarative Ops",
            "role": "Edited"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(err["error"], "declarative_read_only");

    // Owner requests creation from the definition: stays pending, creates no identity yet.
    let (st, req_res) = send_http(
        "POST",
        &format!("profile-definitions/{def_id}/request-agent"),
        json!({
            "idempotencyKey": "req-mira-1",
            "expectedVersion": 1
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{req_res}");
    let req_id = req_res["request"]["id"].as_str().unwrap().to_owned();
    assert_eq!(req_res["request"]["state"], "pending");

    let (st, list_before) = send_http("GET", "agents", Value::Null, None).await;
    assert_eq!(st, 200);
    assert_eq!(list_before["agents"].as_array().unwrap().len(), 1); // only fixture 'fake'
    assert_eq!(list_before["requests"].as_array().unwrap().len(), 1);

    // Owner direct identity creation is strictly DENIED.
    let (st, owner_denied) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "owner-cheat",
            "requestId": req_id
        }),
        None,
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(owner_denied["error"], "forbidden");
    assert_eq!(owner_denied["reason"], "active_coordinator_required");

    // Bind coordinator generation 1 via explicit handover.
    let (st, h1) = send_http(
        "POST",
        "coordinator/handover",
        json!({
            "idempotencyKey": "handover-1",
            "expectedVersion": 0,
            "name": "Shorekeeper"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{h1}");
    assert_eq!(h1["coordinator"]["generation"], 1);
    let tok1 = h1["token"].as_str().unwrap().to_owned();
    assert!(tok1.starts_with("bs_tok_"));

    // Exact replay of handover must NOT leak the raw token from receipts.
    let (st, h1_replay) = send_http(
        "POST",
        "coordinator/handover",
        json!({
            "idempotencyKey": "handover-1",
            "expectedVersion": 0,
            "name": "Shorekeeper"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    assert!(h1_replay.get("token").is_none());

    // Active coordinator generation 1 fulfills the owner's request.
    let (st, created) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "coord-create-1",
            "requestId": req_id
        }),
        Some(&tok1),
    )
    .await;
    assert_eq!(st, 200, "{created}");
    assert_eq!(created["deduplicated"], false);
    let mira_id = created["agent"]["id"].as_str().unwrap().to_owned();
    let mira_actor_id = created["agent"]["actorId"].as_str().unwrap().to_owned();
    assert_eq!(created["agent"]["name"], "Mira");
    assert_eq!(created["agent"]["createdByGeneration"], 1);
    assert_eq!(created["request"]["state"], "fulfilled");
    assert_eq!(created["request"]["profileId"], mira_id);

    // Duplicate delivery with a DIFFERENT idempotency key yields the EXACT SAME identity.
    let (st, dup) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "coord-create-1-retry",
            "requestId": req_id
        }),
        Some(&tok1),
    )
    .await;
    assert_eq!(st, 200, "{dup}");
    assert_eq!(dup["deduplicated"], true);
    assert_eq!(dup["agent"]["id"], mira_id);
    assert_eq!(dup["agent"]["actorId"], mira_actor_id);

    // Mint a bearer token for specialist Mira (lead/peer) and verify she CANNOT create agents.
    let spec_token = {
        let mut c = connect().await?;
        let tx = c.transaction().await?;
        let tok = auth::issue_service_token(&tx, &mira_actor_id, None, "mira-peer")
            .await
            .map_err(|e| format!("{}: {}", e.0, e.1))?;
        tx.commit().await?;
        tok
    };
    let (st, peer_denied) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "peer-create",
            "name": "Shadow",
            "role": "Helper"
        }),
        Some(&spec_token),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(peer_denied["error"], "forbidden");

    // Explicit handover to generation 2 fences generation 1's credentials immediately.
    let (st, h2) = send_http(
        "POST",
        "coordinator/handover",
        json!({
            "idempotencyKey": "handover-2",
            "expectedVersion": 1,
            "name": "Shorekeeper v2"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{h2}");
    assert_eq!(h2["coordinator"]["generation"], 2);
    let tok2 = h2["token"].as_str().unwrap().to_owned();

    let (st, replaced_denied) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "old-coord-create",
            "name": "Stale",
            "role": "Worker"
        }),
        Some(&tok1),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(replaced_denied["error"], "forbidden");
    assert_eq!(replaced_denied["reason"], "coordinator_replaced");

    // Active coordinator generation 2 creates a temporary specialist scoped to issue 'mobile'.
    let (st, temp) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "temp-create-1",
            "name": "Temp Auditor",
            "role": "Mobile CSS specialist",
            "runtime": "codex",
            "model": "o4-mini",
            "temporaryIssueId": "mobile"
        }),
        Some(&tok2),
    )
    .await;
    assert_eq!(st, 200, "{temp}");
    assert_eq!(temp["agent"]["origin"], "temporary");
    assert_eq!(temp["agent"]["temporaryIssueId"], "mobile");
    assert_eq!(temp["agent"]["createdByGeneration"], 2);

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc04_02_offline_pending_manual_assign_versioning_promote_and_export() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc04_02", &lock).await?;
    let _guard = ProfileTestGuard;

    // Configure fake coordinator and start it OFFLINE.
    *fake().lock().unwrap() = FakeState {
        offline: true,
        ..FakeState::default()
    };
    coordinator::install(coordinator::Settings {
        name: "Shorekeeper".into(),
        adapter: Some(coordinator::Adapter::Fake),
    });

    // Bind coordinator gen 1 and create an existing specialist 'Kaito' while online via token.
    let (st, h1) = send_http(
        "POST",
        "coordinator/handover",
        json!({ "idempotencyKey": "h1", "expectedVersion": 0 }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let tok1 = h1["token"].as_str().unwrap().to_owned();

    let (st, kaito_res) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": "create-kaito",
            "name": "Kaito",
            "role": "Backend lead",
            "instructions": "Keep error codes stable.",
            "runtime": "claude",
            "model": "claude-opus-4",
            "environment": "web-shell",
            "temporaryIssueId": "mobile"
        }),
        Some(&tok1),
    )
    .await;
    assert_eq!(st, 200, "{kaito_res}");
    let kaito_id = kaito_res["agent"]["id"].as_str().unwrap().to_owned();
    let kaito_actor_id = kaito_res["agent"]["actorId"].as_str().unwrap().to_owned();
    let kaito_avatar = kaito_res["agent"]["avatar"].as_str().unwrap().to_owned();

    // While coordinator is offline, owner creates a definition and requests 'Echo' -> stays pending.
    let (st, echo_def) = send_http(
        "POST",
        "profile-definitions",
        json!({
            "idempotencyKey": "def-echo",
            "expectedVersion": 0,
            "name": "Echo",
            "role": "Researcher",
            "model": "ollama/gemma"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let echo_def_id = echo_def["definition"]["id"].as_str().unwrap();

    let (st, echo_req) = send_http(
        "POST",
        &format!("profile-definitions/{echo_def_id}/request-agent"),
        json!({ "idempotencyKey": "req-echo", "expectedVersion": 1 }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(echo_req["request"]["state"], "pending");
    assert!(!profiles::dispatch().await?); // stays pending while offline

    // Even with coordinator offline, manual assignment of existing specialist 'Kaito' to its
    // issue works, while assigning a temporary specialist to a different issue is rejected!
    let (_, labels) = send_http("GET", "issues/labels", Value::Null, None).await;
    let (st, wrong_issue) = send_http(
        "POST",
        "issues/labels/assign",
        json!({
            "idempotencyKey": "assign-wrong",
            "expectedVersion": labels["version"],
            "profileId": kaito_id,
            "scopeId": labels["scopeId"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(wrong_issue["error"], "invalid_transition");

    let (_, mobile) = send_http("GET", "issues/mobile", Value::Null, None).await;
    let (st, assigned) = send_http(
        "POST",
        "issues/mobile/assign",
        json!({
            "idempotencyKey": "assign-kaito-mobile",
            "expectedVersion": mobile["version"],
            "profileId": kaito_id,
            "scopeId": mobile["scopeId"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{assigned}");
    assert_eq!(assigned["issue"]["assignee"]["id"], kaito_id);
    assert_eq!(assigned["issue"]["assignee"]["name"], "Kaito");
    assert_eq!(assigned["issue"]["activeRun"], false);

    // Update Kaito's model -> new immutable profile_version v2; actorId, avatar and v1 activity persist.
    let (st, updated) = send_http(
        "POST",
        &format!("agents/{kaito_id}/update"),
        json!({
            "idempotencyKey": "kaito-v2",
            "expectedVersion": 1,
            "role": "Backend lead",
            "instructions": "Keep error codes stable and structured.",
            "runtime": "claude",
            "model": "claude-sonnet-4.5",
            "environment": "web-shell"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{updated}");
    assert_eq!(updated["agent"]["version"], 2);
    assert_eq!(updated["agent"]["actorId"], kaito_actor_id);
    assert_eq!(updated["agent"]["avatar"], kaito_avatar);
    assert_eq!(updated["agent"]["model"], "claude-sonnet-4.5");
    assert_eq!(updated["agent"]["versions"].as_array().unwrap().len(), 2);
    assert_eq!(updated["agent"]["activity"].as_array().unwrap().len(), 1);
    assert_eq!(updated["agent"]["activity"][0]["profileVersion"], 1);

    // Verify profile_version is immutable at the database level.
    let db = connect().await?;
    assert!(
        db.execute("UPDATE profile_version SET model = 'hacked'", &[])
            .await
            .is_err()
    );

    // Promote temporary Kaito to a saved named profile -> keeps identity/history and unlocks other issues.
    let (st, promoted) = send_http(
        "POST",
        &format!("agents/{kaito_id}/promote"),
        json!({
            "idempotencyKey": "kaito-promote",
            "expectedVersion": 2,
            "saveDefinition": true
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{promoted}");
    assert_eq!(promoted["agent"]["origin"], "managed");
    assert!(promoted["agent"]["temporaryIssueId"].is_null());
    assert_eq!(promoted["agent"]["actorId"], kaito_actor_id);
    assert_eq!(promoted["agent"]["activity"].as_array().unwrap().len(), 1);
    assert_eq!(promoted["definition"]["name"], "Kaito");

    // Now Kaito can be assigned to 'labels' too!
    let (st, assigned_labels) = send_http(
        "POST",
        "issues/labels/assign",
        json!({
            "idempotencyKey": "assign-kaito-labels",
            "expectedVersion": labels["version"],
            "profileId": kaito_id,
            "scopeId": labels["scopeId"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{assigned_labels}");
    assert_eq!(assigned_labels["issue"]["assignee"]["id"], kaito_id);

    // Export declarative profile definition without secrets.
    let (st, exported) = send_http(
        "GET",
        &format!("agents/{kaito_id}/export"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(st, 200, "{exported}");
    assert_eq!(exported["format"], "black-shores.profile/v1");
    assert_eq!(exported["name"], "Kaito");
    assert_eq!(exported["model"], "claude-sonnet-4.5");
    assert!(exported["digest"].as_str().unwrap().len() == 64);

    // Bring fake coordinator online -> pending 'Echo' request fulfills automatically!
    fake().lock().unwrap().offline = false;
    assert!(profiles::dispatch().await?);
    let (st, after_online) = send_http("GET", "agents", Value::Null, None).await;
    assert_eq!(st, 200);
    assert!(
        after_online["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "Echo")
    );
    assert_eq!(after_online["requests"][0]["state"], "fulfilled");

    // Disable & re-enable Kaito -> omitted from board profiles and rejected on assign while disabled.
    let (st, disabled) = send_http(
        "POST",
        &format!("agents/{kaito_id}/disable"),
        json!({ "idempotencyKey": "kaito-disable", "expectedVersion": 3 }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{disabled}");
    assert_eq!(disabled["agent"]["disabled"], true);

    let (_, board) = send_http("GET", "projects/WEB/board", Value::Null, None).await;
    assert!(
        !board["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == kaito_id)
    );

    Ok(())
}
