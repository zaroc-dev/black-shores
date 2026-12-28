use super::*;
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

struct AuthorityTestGuard;

impl Drop for AuthorityTestGuard {
    fn drop(&mut self) {
        coordinator::uninstall();
        auth::set_mode(auth::Mode::LocalTestStub);
        set_fixtures(true);
    }
}

pub(crate) async fn send_http(
    method: &str,
    path: &str,
    body: Value,
    bearer: Option<&str>,
) -> (u16, Value) {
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

pub(crate) async fn handover_coordinator(
    name: &str,
    key: &str,
    expected_gen: i32,
) -> (String, String, i32) {
    let (st, res) = send_http(
        "POST",
        "coordinator/handover",
        json!({
            "idempotencyKey": key,
            "expectedVersion": expected_gen,
            "name": name
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "handover failed: {res}");
    (
        res["coordinator"]["actorId"].as_str().unwrap().to_owned(),
        res["token"].as_str().unwrap().to_owned(),
        res["coordinator"]["generation"].as_i64().unwrap() as i32,
    )
}

async fn create_specialist_with_token(
    coord_token: &str,
    name: &str,
    key: &str,
) -> (String, String, String) {
    let (st, res) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": key,
            "expectedVersion": 0,
            "name": name,
            "role": format!("{name} role")
        }),
        Some(coord_token),
    )
    .await;
    assert_eq!(st, 200, "create agent failed: {res}");
    let profile_id = res["agent"]["id"].as_str().unwrap().to_owned();
    let actor_id = res["agent"]["actorId"].as_str().unwrap().to_owned();

    let mut c = connect().await.unwrap();
    let tx = c.transaction().await.unwrap();
    let tok = auth::issue_service_token(&tx, &actor_id, None, &format!("{name}-tok"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (profile_id, actor_id, tok)
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_01_policy_matrix_non_escalation_and_point_of_use_revocation() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_01", &lock).await?;
    let _guard = AuthorityTestGuard;

    let (_coord_id, coord_tok, _gen) = handover_coordinator("Coord One", "ho-1", 0).await;
    let (_spec_prof, _spec_actor, spec_tok) =
        create_specialist_with_token(&coord_tok, "Spec Alpha", "ag-alpha").await;

    // Fetch SHOP project and verify conservative starting policy.
    let (st, proj) = send_http("GET", "projects/SHOP", Value::Null, None).await;
    assert_eq!(st, 200);
    assert_eq!(proj["policy"]["version"], 1);
    assert_eq!(proj["policy"]["rules"]["create_agent"], "deny");
    assert_eq!(proj["policy"]["rules"]["merge"], "ask");
    assert_eq!(proj["policy"]["rules"]["vault_write"], "deny");

    // Unknown action always evaluates to denied.
    let (st, unk) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "action": "future_unlisted_action",
            "targetDigest": "sha256:unk"
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(unk["outcome"], "denied");
    assert_eq!(unk["reason"], "policy_denied");

    // Owner updates project policy to allow create_agent (still must NOT escalate specialists!).
    let proj_ver = proj["version"].as_i64().unwrap();
    let (st, updated) = send_http(
        "POST",
        "projects/SHOP/policy",
        json!({
            "idempotencyKey": "pol-1",
            "expectedVersion": proj_ver,
            "rules": {
                "create_agent": "allow",
                "merge": "ask"
            }
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{updated}");
    assert_eq!(updated["project"]["policy"]["version"], 2);
    assert_eq!(
        updated["project"]["policy"]["rules"]["create_agent"],
        "allow"
    );

    // Non-escalation: specialist is still denied create_agent even though project rule is "allow".
    let (st, esc_req) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "action": "create_agent",
            "targetDigest": "sha256:spec-esc"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(esc_req["outcome"], "denied");
    assert_eq!(esc_req["reason"], "specialist_cannot_escalate");

    let (st, esc_exec) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "action": "create_agent",
            "targetDigest": "sha256:spec-esc"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(esc_exec["error"], "specialist_cannot_escalate");

    // Accepting an artifact review grants NO merge authority.
    let (st, board) = send_http("GET", "projects/SHOP/board", Value::Null, None).await;
    assert_eq!(st, 200);
    let issue = board["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == "SHOP-1")
        .unwrap();
    let issue_id = issue["id"].as_str().unwrap();
    let (st, exec_no_dec) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "merge",
            "targetDigest": "sha256:commit-1"
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(exec_no_dec["error"], "decision_required");

    // Request + approve merge, then tighten policy to deny before execution -> point-of-use revocation.
    let (st, req_merge) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "merge",
            "targetDigest": "sha256:commit-1",
            "targetSummary": "Merge SHOP-1 commit-1",
            "consequence": "Merges commit-1 into main."
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{req_merge}");
    assert_eq!(req_merge["outcome"], "pending");
    let dec_id = req_merge["decision"]["id"].as_str().unwrap().to_owned();

    let (st, resolved) = send_http(
        "POST",
        &format!("decisions/{dec_id}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:commit-1",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{resolved}");
    assert_eq!(resolved["decision"]["status"], "approved");

    // Owner tightens policy: merge -> deny.
    let next_ver = updated["project"]["version"].as_i64().unwrap();
    let (st, tightened) = send_http(
        "POST",
        "projects/SHOP/policy",
        json!({
            "idempotencyKey": "pol-2",
            "expectedVersion": next_ver,
            "rules": { "merge": "deny" }
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{tightened}");
    assert_eq!(tightened["project"]["policy"]["version"], 3);

    // Executing the previously approved decision now fails at point of use!
    let (st, rev_err) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "merge",
            "targetDigest": "sha256:commit-1",
            "decisionId": dec_id
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 403, "{rev_err}");
    assert_eq!(rev_err["error"], "policy_revoked");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_02_inbox_decisions_single_resolution_exact_target_and_revocation() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_02", &lock).await?;
    let _guard = AuthorityTestGuard;

    let (_coord_id, coord_tok, _gen) = handover_coordinator("Coord Two", "ho-2", 0).await;

    let (st, created) = send_http(
        "POST",
        "projects/SHOP/issues",
        json!({
            "idempotencyKey": "iss-dec-1",
            "expectedVersion": 1,
            "title": "Deploy staging service"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{created}");
    let issue = &created["issue"];
    let issue_id = issue["id"].as_str().unwrap().to_owned();
    let issue_scope_id = issue["scopeId"].as_str().unwrap().to_owned();
    let issue_ver = issue["version"].as_i64().unwrap();

    // Coordinator requests deploy pinned to commit A.
    let (st, req) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "deploy",
            "targetDigest": "sha256:commit-a",
            "targetSummary": "Deploy commit A",
            "consequence": "Rolls out commit A to staging."
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{req}");
    let dec_id = req["decision"]["id"].as_str().unwrap().to_owned();

    // GET /api/decisions lists the persistent decision.
    let (st, list) = send_http("GET", "decisions", Value::Null, None).await;
    assert_eq!(st, 200);
    assert!(
        list["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == dec_id && d["status"] == "pending")
    );

    // Resolving with wrong digest fails.
    let (st, bad_dig) = send_http(
        "POST",
        &format!("decisions/{dec_id}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:commit-wrong",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(bad_dig["error"], "stale_target_digest");

    // Owner approves from Web.
    let (st, ok_web) = send_http(
        "POST",
        &format!("decisions/{dec_id}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:commit-a",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{ok_web}");
    assert_eq!(ok_web["decision"]["resolvedSurface"], "web");

    // Second resolution from Discord fails with already_resolved referencing web.
    let (st, dup) = send_http(
        "POST",
        &format!("decisions/{dec_id}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "decline",
            "targetDigest": "sha256:commit-a",
            "surface": "discord"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(dup["error"], "already_resolved");
    assert_eq!(dup["resolvedSurface"], "web");

    // Executing with swapped commit B fails with stale_target_digest.
    let (st, swap) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "deploy",
            "targetDigest": "sha256:commit-b",
            "decisionId": dec_id
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(swap["error"], "stale_target_digest");

    // Executing with matching commit A succeeds.
    let (st, exec_ok) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "deploy",
            "targetDigest": "sha256:commit-a",
            "decisionId": dec_id
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{exec_ok}");
    assert_eq!(exec_ok["execution"]["targetDigest"], "sha256:commit-a");

    // Updating the issue scope invalidates the old scope-pinned approval.
    let (st, upd) = send_http(
        "POST",
        &format!("issues/{issue_id}/update"),
        json!({
            "idempotencyKey": "scope-bump-1",
            "expectedVersion": issue_ver,
            "scopeId": issue_scope_id,
            "title": issue["title"],
            "description": "Updated scope description",
            "acceptanceCriteria": "New criteria"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{upd}");

    let (st, stale_scope) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "issueId": issue_id,
            "action": "deploy",
            "targetDigest": "sha256:commit-a",
            "decisionId": dec_id
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(stale_scope["error"], "stale_scope");

    // Revoking an approved decision blocks subsequent execution.
    let (st, req2) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "action": "publish",
            "targetDigest": "sha256:pkg-1"
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200);
    let dec2 = req2["decision"]["id"].as_str().unwrap().to_owned();
    let (st, _) = send_http(
        "POST",
        &format!("decisions/{dec2}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:pkg-1",
            "surface": "discord"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let (st, rev2) = send_http(
        "POST",
        &format!("decisions/{dec2}/revoke"),
        json!({
            "expectedVersion": 2,
            "reason": "Hold release"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{rev2}");
    assert_eq!(rev2["decision"]["status"], "revoked");

    let (st, exec_rev) = send_http(
        "POST",
        "actions/execute",
        json!({
            "projectKey": "SHOP",
            "action": "publish",
            "targetDigest": "sha256:pkg-1",
            "decisionId": dec2
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(exec_rev["error"], "decision_revoked");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_03_event_history_replay_and_coordinator_recovery_without_private_chat() -> Result<()>
{
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_03", &lock).await?;
    let _guard = AuthorityTestGuard;

    // Create a private Home conversation message with a distinctive secret phrase.
    *coordinator::fake().lock().unwrap() = coordinator::FakeState::default();
    coordinator::install(coordinator::Settings {
        name: "Shorekeeper".into(),
        adapter: Some(coordinator::Adapter::Fake),
    });
    let secret = "SECRET_HOME_TRANSCRIPT_42";
    let (st, convs) = send_http("GET", "conversations", Value::Null, None).await;
    assert_eq!(st, 200, "{convs}");
    let primary_id = convs["primaryId"].as_str().unwrap().to_owned();
    let (st, sent_msg) = send_http(
        "POST",
        &format!("conversations/{primary_id}/messages"),
        json!({
            "idempotencyKey": "conv-priv-1",
            "text": format!("Owner private note: {secret}")
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{sent_msg}");

    let (_c1_id, c1_tok, _g1) = handover_coordinator("Coord Gen1", "ho-g1", 0).await;
    let (_sp, _sa, spec_tok) = create_specialist_with_token(&c1_tok, "Spec View", "ag-view").await;

    // Trigger operational events.
    let (st, req) = send_http(
        "POST",
        "actions/request",
        json!({
            "projectKey": "SHOP",
            "action": "push",
            "targetDigest": "sha256:push-1"
        }),
        Some(&c1_tok),
    )
    .await;
    assert_eq!(st, 200, "{req}");

    // Read durable events from cursor 0: strictly monotonic, includes decision.created, no private chat.
    let (st, ev1) = send_http("GET", "events?cursor=0&limit=500", Value::Null, None).await;
    assert_eq!(st, 200, "{ev1}");
    let events = ev1["events"].as_array().unwrap();
    assert!(!events.is_empty());
    let mut prev_seq = 0i64;
    for e in events {
        let seq = e["seq"].as_i64().unwrap();
        assert!(seq > prev_seq, "non-monotonic seq {seq} <= {prev_seq}");
        prev_seq = seq;
    }
    assert!(events.iter().any(|e| e["kind"] == "decision.created"));
    assert!(
        !ev1.to_string().contains(secret),
        "private Home chat leaked into workspace_event!"
    );

    // Acknowledge cursor for consumer and verify incremental replay.
    let next_cursor = ev1["nextCursor"].as_i64().unwrap();
    let (st, ack) = send_http(
        "POST",
        "events/ack",
        json!({ "consumerId": "coord-sync", "cursor": next_cursor }),
        Some(&c1_tok),
    )
    .await;
    assert_eq!(st, 200, "{ack}");
    assert_eq!(ack["lastSeq"], next_cursor);

    // Resolve the decision -> produces one more event after acknowledged cursor.
    let dec_id = req["decision"]["id"].as_str().unwrap();
    let (st, _) = send_http(
        "POST",
        &format!("decisions/{dec_id}/resolve"),
        json!({
            "expectedVersion": 1,
            "choice": "decline",
            "targetDigest": "sha256:push-1",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    let (st, ev2) = send_http("GET", "events?consumerId=coord-sync", Value::Null, None).await;
    assert_eq!(st, 200, "{ev2}");
    let delta = ev2["events"].as_array().unwrap();
    assert_eq!(delta.len(), 1);
    assert_eq!(delta[0]["kind"], "decision.resolved");
    assert!(delta[0]["seq"].as_i64().unwrap() > next_cursor);

    // Handover to new coordinator generation and reconstruct state via snapshot.
    let (_c2_id, c2_tok, g2) = handover_coordinator("Coord Gen2", "ho-g2", 1).await;
    assert_eq!(g2, 2);

    let (st, snap) = send_http("GET", "coordinator/snapshot", Value::Null, Some(&c2_tok)).await;
    assert_eq!(st, 200, "{snap}");
    assert_eq!(snap["coordinator"]["generation"], 2);
    assert!(snap["cursor"].as_i64().unwrap() >= delta[0]["seq"].as_i64().unwrap());
    assert!(!snap["projects"].as_array().unwrap().is_empty());
    assert!(
        !snap.to_string().contains(secret),
        "private Home chat leaked into coordinator snapshot!"
    );

    // Specialist cannot read coordinator snapshot.
    let (st, _) = send_http("GET", "coordinator/snapshot", Value::Null, Some(&spec_tok)).await;
    assert_eq!(st, 403);
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_04_lead_delegation_two_member_threshold_and_dispatch_recheck() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_04", &lock).await?;
    let _guard = AuthorityTestGuard;

    let (_coord_id, coord_tok, _gen) = handover_coordinator("Coord Deleg", "ho-deleg", 0).await;
    let (lead_prof, _lead_act, lead_tok) =
        create_specialist_with_token(&coord_tok, "Lead Dev", "ag-lead").await;
    let (sub_a_prof, _sub_a_act, sub_a_tok) =
        create_specialist_with_token(&coord_tok, "Sub Alpha", "ag-suba").await;
    let (sub_b_prof, _sub_b_act, _sub_b_tok) =
        create_specialist_with_token(&coord_tok, "Sub Beta", "ag-subb").await;
    let (sub_c_prof, _sub_c_act, _sub_c_tok) =
        create_specialist_with_token(&coord_tok, "Sub Gamma", "ag-subc").await;

    // Create a fresh issue and assign Lead Dev to it to create a primary assignment.
    let (st, created) = send_http(
        "POST",
        "projects/SHOP/issues",
        json!({
            "idempotencyKey": "iss-deleg-1",
            "expectedVersion": 1,
            "title": "Delegated feature"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{created}");
    let issue_id = created["issue"]["id"].as_str().unwrap().to_owned();
    let scope_id = created["issue"]["scopeId"].as_str().unwrap().to_owned();
    let issue_ver = created["issue"]["version"].as_i64().unwrap();

    let (st, assigned) = send_http(
        "POST",
        &format!("issues/{issue_id}/assign"),
        json!({
            "idempotencyKey": "asg-lead-1",
            "expectedVersion": issue_ver,
            "profileId": lead_prof,
            "scopeId": scope_id
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{assigned}");

    // Look up the primary assignment id.
    let c = connect().await?;
    let primary_id: String = c
        .query_one(
            "SELECT id FROM assignment WHERE issue_id = $1 AND profile_id = $2 ORDER BY created_at DESC LIMIT 1",
            &[&issue_id, &lead_prof],
        )
        .await?
        .get(0);

    // Owner cannot set roster (coordinator-only).
    let (st, _) = send_http(
        "POST",
        &format!("assignments/{primary_id}/roster"),
        json!({
            "expectedRosterVersion": 1,
            "memberProfileIds": [sub_a_prof, sub_b_prof]
        }),
        None,
    )
    .await;
    assert_eq!(st, 403);

    // Roster with only 1 member fails the 2-member delegation threshold.
    let (st, r1) = send_http(
        "POST",
        &format!("assignments/{primary_id}/roster"),
        json!({
            "expectedRosterVersion": 1,
            "memberProfileIds": [sub_a_prof]
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{r1}");
    assert_eq!(r1["rosterVersion"], 2);

    let (st, d_fail) = send_http(
        "POST",
        &format!("assignments/{primary_id}/delegate"),
        json!({
            "targetProfileId": sub_a_prof,
            "instructions": "Do part A"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(d_fail["error"], "roster_threshold_unmet");

    // Expand roster to 2 members: SubA and SubB.
    let (st, r2) = send_http(
        "POST",
        &format!("assignments/{primary_id}/roster"),
        json!({
            "expectedRosterVersion": 2,
            "memberProfileIds": [sub_a_prof, sub_b_prof]
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{r2}");
    assert_eq!(r2["rosterVersion"], 3);

    // Delegating to unrostered SubC is rejected.
    let (st, unrost) = send_http(
        "POST",
        &format!("assignments/{primary_id}/delegate"),
        json!({
            "targetProfileId": sub_c_prof,
            "instructions": "Unauthorized target"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(unrost["error"], "target_not_in_roster");

    // Delegate immediately to SubA (dispatched) and schedule pending handoff to SubB.
    let (st, d_a) = send_http(
        "POST",
        &format!("assignments/{primary_id}/delegate"),
        json!({
            "targetProfileId": sub_a_prof,
            "instructions": "Build module A",
            "dispatchNow": true
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 200, "{d_a}");
    let child_a_id = d_a["childAssignment"]["id"].as_str().unwrap().to_owned();
    assert_eq!(d_a["childAssignment"]["delegationState"], "dispatched");

    let (st, d_b) = send_http(
        "POST",
        &format!("assignments/{primary_id}/delegate"),
        json!({
            "targetProfileId": sub_b_prof,
            "instructions": "Build module B",
            "dispatchNow": false
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 200, "{d_b}");
    let child_b_id = d_b["childAssignment"]["id"].as_str().unwrap().to_owned();
    assert_eq!(d_b["childAssignment"]["delegationState"], "pending_handoff");

    // Child SubA cannot sub-delegate (depth limit = 1).
    let (st, sub_del) = send_http(
        "POST",
        &format!("assignments/{child_a_id}/delegate"),
        json!({
            "targetProfileId": sub_b_prof,
            "instructions": "Attempt nested delegation"
        }),
        Some(&sub_a_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(sub_del["error"], "delegation_depth_exceeded");

    // Coordinator shrinks roster below 2 before SubB is dispatched -> dispatch recheck holds SubB
    // while already-dispatched SubA remains dispatched.
    let (st, r3) = send_http(
        "POST",
        &format!("assignments/{primary_id}/roster"),
        json!({
            "expectedRosterVersion": 3,
            "memberProfileIds": [sub_a_prof]
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{r3}");

    let (st, disp_err) = send_http(
        "POST",
        &format!("assignments/{child_b_id}/dispatch"),
        json!({}),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 409, "{disp_err}");
    assert_eq!(disp_err["error"], "roster_threshold_unmet");

    let state_a: String = c
        .query_one(
            "SELECT delegation_state FROM assignment WHERE id = $1",
            &[&child_a_id],
        )
        .await?
        .get(0);
    let state_b: String = c
        .query_one(
            "SELECT delegation_state FROM assignment WHERE id = $1",
            &[&child_b_id],
        )
        .await?
        .get(0);
    assert_eq!(state_a, "dispatched");
    assert_eq!(state_b, "pending_handoff");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_05_direct_peer_messaging_acl_dedupe_and_revocation() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_05", &lock).await?;
    let _guard = AuthorityTestGuard;

    let (_coord_id, coord_tok, _gen) = handover_coordinator("Coord Msg", "ho-msg", 0).await;
    let (lead_prof, _lead_act, lead_tok) =
        create_specialist_with_token(&coord_tok, "Msg Lead", "ag-mlead").await;
    let (peer_prof, peer_act, peer_tok) =
        create_specialist_with_token(&coord_tok, "Msg Peer", "ag-mpeer").await;
    let (_outsider_prof, outsider_act, _outsider_tok) =
        create_specialist_with_token(&coord_tok, "Msg Outsider", "ag-mout").await;

    let (st, created) = send_http(
        "POST",
        "projects/SHOP/issues",
        json!({
            "idempotencyKey": "iss-msg-1",
            "expectedVersion": 1,
            "title": "Peer messaging issue"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{created}");
    let issue_id = created["issue"]["id"].as_str().unwrap().to_owned();
    let scope_id = created["issue"]["scopeId"].as_str().unwrap().to_owned();
    let issue_ver = created["issue"]["version"].as_i64().unwrap();

    let (st, _) = send_http(
        "POST",
        &format!("issues/{issue_id}/assign"),
        json!({
            "idempotencyKey": "asg-mlead",
            "expectedVersion": issue_ver,
            "profileId": lead_prof,
            "scopeId": scope_id
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    let c = connect().await?;
    let primary_id: String = c
        .query_one(
            "SELECT id FROM assignment WHERE issue_id = $1 AND profile_id = $2 ORDER BY created_at DESC LIMIT 1",
            &[&issue_id, &lead_prof],
        )
        .await?
        .get(0);
    let (st, _) = send_http(
        "POST",
        &format!("assignments/{primary_id}/roster"),
        json!({
            "expectedRosterVersion": 1,
            "memberProfileIds": [peer_prof]
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200);

    // Default policy has message_specialist = "deny".
    let (st, denied) = send_http(
        "POST",
        &format!("issues/{issue_id}/messages"),
        json!({
            "idempotencyKey": "dm-1",
            "recipientActorId": peer_act,
            "body": "Please double-check the schema"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(denied["error"], "policy_denied");

    // Owner enables message_specialist = "allow".
    let (st, proj) = send_http("GET", "projects/SHOP", Value::Null, None).await;
    assert_eq!(st, 200);
    let (st, _) = send_http(
        "POST",
        "projects/SHOP/policy",
        json!({
            "idempotencyKey": "pol-msg",
            "expectedVersion": proj["version"],
            "rules": { "message_specialist": "allow" }
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    // Outsider without issue access cannot be messaged.
    let (st, no_acc) = send_http(
        "POST",
        &format!("issues/{issue_id}/messages"),
        json!({
            "idempotencyKey": "dm-out",
            "recipientActorId": outsider_act,
            "body": "Unauthorized ping"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(no_acc["error"], "issue_access_denied");

    let counts_before: (i64, i64, i64, i64) = {
        let row = c
            .query_one(
                "SELECT (SELECT count(*) FROM assignment),
                        (SELECT count(*) FROM run),
                        (SELECT count(*) FROM decision_request),
                        (SELECT count(*) FROM review)",
                &[],
            )
            .await?;
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };

    // Lead sends message to rostered Peer.
    let (st, sent1) = send_http(
        "POST",
        &format!("issues/{issue_id}/messages"),
        json!({
            "idempotencyKey": "dm-1",
            "recipientActorId": peer_act,
            "body": "Please double-check the schema"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 200, "{sent1}");
    assert_eq!(sent1["deduplicated"], false);
    let msg_id = sent1["message"]["id"].as_str().unwrap().to_owned();

    // Retry with same idempotencyKey deduplicates cleanly.
    let (st, sent2) = send_http(
        "POST",
        &format!("issues/{issue_id}/messages"),
        json!({
            "idempotencyKey": "dm-1",
            "recipientActorId": peer_act,
            "body": "Please double-check the schema"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 200, "{sent2}");
    assert_eq!(sent2["deduplicated"], true);
    assert_eq!(sent2["message"]["id"], msg_id);

    // Zero implicit assignments, runs, decisions or reviews were created.
    let counts_after: (i64, i64, i64, i64) = {
        let row = c
            .query_one(
                "SELECT (SELECT count(*) FROM assignment),
                        (SELECT count(*) FROM run),
                        (SELECT count(*) FROM decision_request),
                        (SELECT count(*) FROM review)",
                &[],
            )
            .await?;
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    assert_eq!(counts_before, counts_after);

    // Peer can read the thread while active.
    let (st, msgs) = send_http(
        "GET",
        &format!("issues/{issue_id}/messages"),
        Value::Null,
        Some(&peer_tok),
    )
    .await;
    assert_eq!(st, 200, "{msgs}");
    assert_eq!(msgs["messages"].as_array().unwrap().len(), 1);

    // Revoke Peer's access to the issue -> Peer can no longer read messages, and Lead cannot send to Peer.
    let (st, rev) = send_http(
        "POST",
        &format!("issues/{issue_id}/access/revoke"),
        json!({ "actorId": peer_act }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{rev}");

    let (st, peer_read_denied) = send_http(
        "GET",
        &format!("issues/{issue_id}/messages"),
        Value::Null,
        Some(&peer_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(peer_read_denied["error"], "issue_access_denied");

    let (st, send_revoked) = send_http(
        "POST",
        &format!("issues/{issue_id}/messages"),
        json!({
            "idempotencyKey": "dm-after-revoke",
            "recipientActorId": peer_act,
            "body": "Can you still see this?"
        }),
        Some(&lead_tok),
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(send_revoked["error"], "issue_access_denied");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc05_06_authenticated_mcp_bridge_derives_actor_and_enforces_domain_rules() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc05_06", &lock).await?;
    let _guard = AuthorityTestGuard;

    let (coord_id, coord_tok, _gen) = handover_coordinator("MCP Coord", "ho-mcp-1", 0).await;
    let (_sp, _sa, spec_tok) = create_specialist_with_token(&coord_tok, "MCP Spec", "ag-mcp").await;

    // Under required auth, unauthenticated MCP call is rejected with 401.
    auth::set_mode(auth::Mode::Required);
    let (st, unauth) = send_http(
        "POST",
        "mcp",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        None,
    )
    .await;
    assert_eq!(st, 401, "{unauth}");

    // Coordinator initializes MCP and lists tools.
    let (st, init) = send_http(
        "POST",
        "mcp",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{init}");
    assert_eq!(init["result"]["authenticatedActor"]["id"], coord_id);
    assert_eq!(init["result"]["authenticatedActor"]["kind"], "coordinator");

    let (st, tools) = send_http(
        "POST",
        "mcp",
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{tools}");
    assert!(tools["result"]["tools"].as_array().unwrap().len() >= 15);

    // Coordinator creates a pending decision via MCP action.request.
    let (st, call_ok) = send_http(
        "POST",
        "mcp",
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "action.request",
                "arguments": {
                    "projectKey": "SHOP",
                    "action": "create_pr",
                    "targetDigest": "sha256:mcp-pr-1",
                    "targetSummary": "Open PR via MCP"
                }
            }
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "{call_ok}");
    assert_eq!(call_ok["result"]["isError"], false);
    assert_eq!(call_ok["result"]["structuredContent"]["outcome"], "pending");

    // Specialist cannot spoof actorId="owner" or coordinator identity through MCP agent.create.
    let (st, spoof) = send_http(
        "POST",
        "mcp",
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "agent.create",
                "arguments": {
                    "actor": "owner",
                    "actorId": coord_id,
                    "idempotencyKey": "spoof-1",
                    "expectedVersion": 0,
                    "name": "Spoofed Agent",
                    "role": "Hacker"
                }
            }
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "{spoof}");
    assert_eq!(spoof["result"]["isError"], true);
    assert_eq!(spoof["result"]["structuredContent"]["status"], 403);

    // Handover replaces coordinator -> old coordinator token is fenced on MCP too.
    auth::set_mode(auth::Mode::LocalTestStub);
    let (_c2, _c2_tok, _g2) = handover_coordinator("MCP Coord Gen2", "ho-mcp-2", 1).await;
    auth::set_mode(auth::Mode::Required);

    let (st, fenced) = send_http(
        "POST",
        "mcp",
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "coordinator.snapshot", "arguments": {} }
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 403, "{fenced}");
    assert_eq!(fenced["reason"], "coordinator_replaced");
    Ok(())
}
