use crate::{
    Result, api, connect, fake, migrate, ready,
    tests::{
        DB_TEST_LOCK, call, fresh_empty_workspace_db, fresh_migrated_db, get, live_request,
        live_request_status, post, post_raw,
    },
};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn post_any(path: &str, body: Value) -> (u16, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/{path}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = api::router().oneshot(req).await.unwrap();
    let code = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    (code, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_01_scope_update_material_edits_and_migration() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02c_01", &_db_lock).await?;
    fake::drain().await?;
    let db = connect().await?;

    // Create a fresh issue with initial title, description, and acceptance criteria.
    let created = post(
        "projects/WEB/issues",
        json!({
            "idempotencyKey": "c1-create",
            "expectedVersion": 1,
            "title": "Initial Title",
            "description": "Initial Desc",
            "acceptanceCriteria": "Initial Criteria"
        }),
    )
    .await;
    let issue_id = created["issue"]["id"].as_str().unwrap().to_owned();
    let s1 = created["issue"]["scopeId"].as_str().unwrap().to_owned();
    let update_path = format!("issues/{issue_id}/update");

    // Move to todo then blocked so we can verify update returns backlog and clears blockedReason.
    post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-auth-1",
            "expectedVersion": 1,
            "scopeId": s1,
            "status": "todo",
            "action": "authorize"
        }),
    )
    .await;
    let blocked = post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-block-1",
            "expectedVersion": 2,
            "scopeId": s1,
            "status": "blocked",
            "action": "block",
            "reason": "Waiting on requirements"
        }),
    )
    .await;
    assert_eq!(blocked["issue"]["status"], "blocked");
    assert_eq!(blocked["issue"]["blockedReason"], "Waiting on requirements");

    let s1_digest: Vec<u8> = db
        .query_one("SELECT digest FROM scope_version WHERE id = $1", &[&s1])
        .await?
        .get(0);
    let assignments_before: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let reviews_before: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);

    // 1. Material TITLE-only edit creates immutable scope_version #2 with digest including title,
    // sets backlog, clears blockedReason, increments version, and leaves old scope untouched.
    let upd_title = post(
        &update_path,
        json!({
            "idempotencyKey": "c1-upd-title",
            "expectedVersion": 3,
            "scopeId": s1,
            "title": "  Updated Title  ",
            "description": "Initial Desc",
            "acceptanceCriteria": "Initial Criteria"
        }),
    )
    .await;
    let i_after_title = &upd_title["issue"];
    let s2 = i_after_title["scopeId"].as_str().unwrap().to_owned();
    assert_ne!(s2, s1);
    assert_eq!(i_after_title["title"], "Updated Title");
    assert_eq!(i_after_title["description"], "Initial Desc");
    assert_eq!(i_after_title["acceptanceCriteria"], "Initial Criteria");
    assert_eq!(i_after_title["status"], "backlog");
    assert_eq!(i_after_title["blockedReason"], Value::Null);
    assert_eq!(i_after_title["version"], 4);
    assert_eq!(i_after_title["dependencyIds"], json!([]));

    // Verify migration 5, readiness, legacy nullable scope_version.title, and new title snapshots.
    assert_eq!(ready().await.0, StatusCode::OK);
    let versions: Vec<i32> = db
        .query(
            "SELECT version FROM schema_migrations ORDER BY version",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(versions, (1..=crate::LATEST_MIGRATION).collect::<Vec<_>>());

    // Legacy seeded scope_version row was not mutated (title NULL, immutable trigger untouched).
    let legacy_title: Option<String> = db
        .query_one(
            "SELECT s.title FROM issue i JOIN scope_version s ON s.id = i.current_scope_id WHERE i.id = 'dashboard'",
            &[],
        )
        .await?
        .get(0);
    assert_eq!(legacy_title, None);

    // Verify s1 and s2 rows in scope_version, including title snapshot and digest formula.
    let s1_row = db
        .query_one(
            "SELECT number, title, description, acceptance_criteria, digest FROM scope_version WHERE id = $1",
            &[&s1],
        )
        .await?;
    assert_eq!(s1_row.get::<_, i32>(0), 1);
    assert_eq!(
        s1_row.get::<_, Option<String>>(1).as_deref(),
        Some("Initial Title")
    );
    assert_eq!(s1_row.get::<_, &str>(2), "Initial Desc");
    assert_eq!(s1_row.get::<_, &str>(3), "Initial Criteria");
    assert_eq!(s1_row.get::<_, Vec<u8>>(4), s1_digest);

    let s2_row = db
        .query_one(
            "SELECT number, title, description, acceptance_criteria, digest,
                    sha256(convert_to(jsonb_build_array('Updated Title'::text, 'Initial Desc'::text, 'Initial Criteria'::text)::text, 'UTF8'))
             FROM scope_version WHERE id = $1",
            &[&s2],
        )
        .await?;
    assert_eq!(s2_row.get::<_, i32>(0), 2);
    assert_eq!(
        s2_row.get::<_, Option<String>>(1).as_deref(),
        Some("Updated Title")
    );
    assert_eq!(s2_row.get::<_, &str>(2), "Initial Desc");
    assert_eq!(s2_row.get::<_, &str>(3), "Initial Criteria");
    let s2_digest: Vec<u8> = s2_row.get(4);
    let expected_s2_digest: Vec<u8> = s2_row.get(5);
    assert_ne!(s2_digest, s1_digest);
    assert_eq!(s2_digest, expected_s2_digest);

    // Immutable trigger still blocks UPDATE/DELETE on scope_version.
    assert!(
        db.execute(
            "UPDATE scope_version SET title = 'tampered' WHERE id = $1",
            &[&s2]
        )
        .await
        .is_err()
    );
    assert!(
        db.execute("DELETE FROM scope_version WHERE id = $1", &[&s1])
            .await
            .is_err()
    );

    // 2. Material DESCRIPTION-only edit creates scope_version #3.
    post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-auth-2",
            "expectedVersion": 4,
            "scopeId": s2,
            "status": "todo",
            "action": "authorize"
        }),
    )
    .await;
    let upd_desc = post(
        &update_path,
        json!({
            "idempotencyKey": "c1-upd-desc",
            "expectedVersion": 5,
            "scopeId": s2,
            "title": "Updated Title",
            "description": "Updated Desc",
            "acceptanceCriteria": "Initial Criteria"
        }),
    )
    .await;
    let s3 = upd_desc["issue"]["scopeId"].as_str().unwrap().to_owned();
    assert_ne!(s3, s2);
    assert_eq!(upd_desc["issue"]["status"], "backlog");
    assert_eq!(upd_desc["issue"]["version"], 6);
    let s3_row = db
        .query_one(
            "SELECT number, title, description, acceptance_criteria, digest FROM scope_version WHERE id = $1",
            &[&s3],
        )
        .await?;
    assert_eq!(s3_row.get::<_, i32>(0), 3);
    assert_eq!(
        s3_row.get::<_, Option<String>>(1).as_deref(),
        Some("Updated Title")
    );
    assert_eq!(s3_row.get::<_, &str>(2), "Updated Desc");
    assert_eq!(s3_row.get::<_, &str>(3), "Initial Criteria");
    let s3_digest: Vec<u8> = s3_row.get(4);
    assert_ne!(s3_digest, s2_digest);

    // 3. Material ACCEPTANCE CRITERIA-only edit creates scope_version #4.
    let upd_crit = post(
        &update_path,
        json!({
            "idempotencyKey": "c1-upd-crit",
            "expectedVersion": 6,
            "scopeId": s3,
            "title": "Updated Title",
            "description": "Updated Desc",
            "acceptanceCriteria": "Updated Criteria"
        }),
    )
    .await;
    let s4 = upd_crit["issue"]["scopeId"].as_str().unwrap().to_owned();
    assert_ne!(s4, s3);
    assert_eq!(upd_crit["issue"]["status"], "backlog");
    assert_eq!(upd_crit["issue"]["version"], 7);
    let s4_row = db
        .query_one(
            "SELECT number, digest FROM scope_version WHERE id = $1",
            &[&s4],
        )
        .await?;
    assert_eq!(s4_row.get::<_, i32>(0), 4);
    let s4_digest: Vec<u8> = s4_row.get(1);
    assert_ne!(s4_digest, s3_digest);

    // 4. Unchanged edit (including title that trims to same stored value):
    // increments version/event, sets backlog, clears blockedReason, does NOT create duplicate scope.
    post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-auth-3",
            "expectedVersion": 7,
            "scopeId": s4,
            "status": "todo",
            "action": "authorize"
        }),
    )
    .await;
    post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-block-2",
            "expectedVersion": 8,
            "scopeId": s4,
            "status": "blocked",
            "action": "block",
            "reason": "Hold"
        }),
    )
    .await;
    let de_before_noop: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_noop: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_noop: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let unchanged_req = json!({
        "idempotencyKey": "c1-upd-noop",
        "expectedVersion": 9,
        "scopeId": s4,
        "title": "  Updated Title  ",
        "description": "Updated Desc",
        "acceptanceCriteria": "Updated Criteria"
    });
    let unchanged = post(&update_path, unchanged_req.clone()).await;
    assert_eq!(unchanged["issue"]["version"], 10);
    assert_eq!(unchanged["issue"]["scopeId"], s4);
    assert_eq!(unchanged["issue"]["status"], "backlog");
    assert_eq!(unchanged["issue"]["blockedReason"], Value::Null);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM scope_version WHERE issue_id = $1",
            &[&issue_id],
        )
        .await?
        .get::<_, i64>(0),
        4
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_noop
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_noop + 1
    );
    let noop_events: Vec<(String, i32, String, String)> = db
        .query(
            "SELECT issue_id, version, actor_id, kind
             FROM domain_event WHERE correlation_id = 'c1-upd-noop' ORDER BY event_id",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    assert_eq!(
        noop_events,
        vec![(
            issue_id.clone(),
            10,
            "owner".to_owned(),
            "issue.updated".to_owned(),
        )]
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_noop + 1
    );
    let noop_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result
             FROM command_receipt WHERE idempotency_key = 'c1-upd-noop'",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    assert_eq!(
        noop_receipts,
        vec![(
            "owner".to_owned(),
            "issue.update".to_owned(),
            "c1-upd-noop".to_owned(),
            unchanged.clone(),
        )]
    );
    // Identical replay of unchanged edit returns exact receipt with zero additional effects.
    assert_eq!(post(&update_path, unchanged_req).await, unchanged);
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_noop + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_noop + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_noop
    );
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
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        reviews_before
    );
    assert_eq!(get(&format!("issues/{issue_id}")).await, unchanged["issue"]);

    // 5. Reorder and epic membership changes NEVER create scope versions or alter digest.
    let epic_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "c1-epic", "expectedVersion": 2, "title": "Scope Epic"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let epic_set = post(
        &format!("issues/{issue_id}/epic"),
        json!({"idempotencyKey": "c1-set-epic", "expectedVersion": 10, "epicId": epic_id}),
    )
    .await;
    assert_eq!(epic_set["issue"]["scopeId"], s4);
    assert_eq!(epic_set["issue"]["version"], 11);
    let reordered = post(
        &format!("issues/{issue_id}/move"),
        json!({
            "idempotencyKey": "c1-reorder",
            "expectedVersion": 11,
            "scopeId": s4,
            "status": "backlog",
            "action": "reorder"
        }),
    )
    .await;
    assert_eq!(reordered["issue"]["scopeId"], s4);
    assert_eq!(reordered["issue"]["version"], 12);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM scope_version WHERE issue_id = $1",
            &[&issue_id],
        )
        .await?
        .get::<_, i64>(0),
        4
    );
    assert_eq!(
        db.query_one("SELECT digest FROM scope_version WHERE id = $1", &[&s4])
            .await?
            .get::<_, Vec<u8>>(0),
        s4_digest
    );

    // Zero automatic assignments, runs, or reviews created by any scope edits.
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
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        reviews_before
    );

    // 6. Validation bounds, unknown fields, missing target, stale version, stale scope, active run, archived project.
    let de_before_err: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_err: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_err: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);

    let over_title = "é".repeat(201);
    let over_text = "é".repeat(20_001);
    let over_id = "s".repeat(201);
    for (idx, body) in [
        json!({"idempotencyKey": "c1-b1", "expectedVersion": 12, "scopeId": s4, "title": "", "description": "", "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b2", "expectedVersion": 12, "scopeId": s4, "title": "   \t\n", "description": "", "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b3", "expectedVersion": 12, "scopeId": s4, "title": over_title, "description": "", "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b4", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": over_text, "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b5", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": over_text}),
        json!({"idempotencyKey": "c1-b6", "expectedVersion": 12, "scopeId": over_id, "title": "Ok", "description": "", "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b7", "expectedVersion": 12, "scopeId": "   ", "title": "Ok", "description": "", "acceptanceCriteria": ""}),
        json!({"idempotencyKey": "c1-b8", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": ""}),
        json!({"idempotencyKey": "c1-b9", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": "", "actor": "owner"}),
        json!({"idempotencyKey": "c1-b10", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": "", "role": "admin"}),
        json!({"idempotencyKey": "c1-b11", "expectedVersion": 12, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": "", "status": "done"}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&update_path, body, 400).await,
            json!({"error": "invalid_input"}),
            "update invalid case {idx}"
        );
    }
    assert_eq!(
        call(
            &format!("issues/{}/update", "x".repeat(201)),
            json!({"idempotencyKey": "c1-long-target", "expectedVersion": 1, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": ""}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "issues/nonexistent-issue/update",
            json!({"idempotencyKey": "c1-missing", "expectedVersion": 1, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": ""}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            &update_path,
            json!({"idempotencyKey": "c1-stale-ver", "expectedVersion": 11, "scopeId": s4, "title": "Ok", "description": "", "acceptanceCriteria": ""}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 12})
    );
    assert_eq!(
        call(
            &update_path,
            json!({"idempotencyKey": "c1-stale-scope", "expectedVersion": 12, "scopeId": s1, "title": "Ok", "description": "", "acceptanceCriteria": ""}),
            409,
        )
        .await,
        json!({"error": "stale_scope"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_err
    );

    // Exact Unicode boundary lengths succeed.
    let exact_200 = "é".repeat(200);
    let exact_20k = "é".repeat(20_000);
    let boundary = post(
        &update_path,
        json!({
            "idempotencyKey": "c1-boundary",
            "expectedVersion": 12,
            "scopeId": s4,
            "title": format!("  {exact_200}  "),
            "description": exact_20k,
            "acceptanceCriteria": exact_20k
        }),
    )
    .await;
    let s5 = boundary["issue"]["scopeId"].as_str().unwrap().to_owned();
    assert_eq!(
        boundary["issue"]["title"].as_str().unwrap().chars().count(),
        200
    );
    assert_eq!(
        boundary["issue"]["description"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        20_000
    );
    assert_eq!(
        boundary["issue"]["acceptanceCriteria"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        20_000
    );

    // Active run rejects POST /api/issues/{id}/update cleanly with 409 active_run and zero ledger changes.
    let assigned = post(
        &format!("issues/{issue_id}/assign"),
        json!({"idempotencyKey": "c1-assign", "expectedVersion": 13, "scopeId": s5, "profileId": "fake"}),
    )
    .await;
    assert_eq!(assigned["issue"]["activeRun"], true);
    let issue_before_active_upd = get(&format!("issues/{issue_id}")).await;
    let de_before_active_upd: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_active_upd: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_active_upd: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let asg_before_active_upd: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before_active_upd: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let revs_before_active_upd: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            &update_path,
            json!({
                "idempotencyKey": "c1-active-upd",
                "expectedVersion": 14,
                "scopeId": s5,
                "title": "Blocked By Run",
                "description": "",
                "acceptanceCriteria": ""
            }),
            409,
        )
        .await,
        json!({"error": "active_run"})
    );
    assert_eq!(
        get(&format!("issues/{issue_id}")).await,
        issue_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before_active_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        revs_before_active_upd
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'c1-active-upd'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // Drain run, archive project, verify archived_project blocks update atomically.
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let issue_before_arch_upd = get(&format!("issues/{issue_id}")).await;
    let v_after_drain = issue_before_arch_upd["version"].as_i64().unwrap();
    let web_ver = get("projects/WEB").await["version"].as_i64().unwrap();
    post(
        "projects/WEB/archive",
        json!({"idempotencyKey": "c1-archive", "expectedVersion": web_ver}),
    )
    .await;
    let de_before_arch_upd: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_arch_upd: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_arch_upd: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let asg_before_arch_upd: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before_arch_upd: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let revs_before_arch_upd: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            &update_path,
            json!({
                "idempotencyKey": "c1-arch-upd",
                "expectedVersion": v_after_drain,
                "scopeId": s5,
                "title": "Blocked By Archive",
                "description": "",
                "acceptanceCriteria": ""
            }),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(
        get(&format!("issues/{issue_id}")).await,
        issue_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before_arch_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        revs_before_arch_upd
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'c1-arch-upd'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // Board and single-issue reads expose empty dependencyIds array (never null).
    let board = get("projects/WEB/board").await;
    let board_issue = board["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == issue_id)
        .unwrap();
    assert_eq!(board_issue["dependencyIds"], json!([]));
    assert_eq!(get("issues/dashboard").await["dependencyIds"], json!([]));

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_02_stale_scope_reviews_and_completion_integrity() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02c_02", &_db_lock).await?;
    fake::drain().await?;
    let mut db = connect().await?;

    // Seeded dashboard is in_review on scope s1 with Dashboard rev1.
    let dash = get("issues/dashboard").await;
    let s1 = dash["scopeId"].as_str().unwrap().to_owned();
    assert_eq!(dash["status"], "in_review");
    let dash_artifacts = get("issues/dashboard/artifacts").await;
    let rev1_id = dash_artifacts["artifacts"][0]["revisions"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let rev1_run_id = dash_artifacts["artifacts"][0]["revisions"][0]["runId"]
        .as_str()
        .unwrap()
        .to_owned();
    let rev1_url = dash_artifacts["artifacts"][0]["revisions"][0]["files"][0]["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/")
        .to_owned();
    let rev1_html = get(&rev1_url).await;
    assert!(rev1_html.as_str().unwrap().contains("240px"));

    // Accept Dashboard rev1 under s1.
    let acc1 = post(
        "issues/dashboard/reviews",
        json!({
            "idempotencyKey": "c2-acc-rev1",
            "expectedVersion": dash["version"],
            "revisionId": rev1_id,
            "verdict": "accept"
        }),
    )
    .await;
    let v_after_acc1 = acc1["issue"]["version"].as_i64().unwrap();

    // Add a second required artifact ("Spec") produced by the same s1 run and accepted under s1.
    // This exercises the stale-artifact-head scenario even after a fresh s2 run updates "Dashboard".
    let spec_rev1_id: String = {
        let tx = db.transaction().await?;
        let spec_rev1_id: String = tx
            .query_one("SELECT gen_random_uuid()::text", &[])
            .await?
            .get(0);
        let spec_art_id: String = tx
            .query_one(
                "INSERT INTO artifact(issue_id, name, kind, required, current_revision_id)
                 VALUES ('dashboard', 'Spec', 'html', true, $1)
                 RETURNING id",
                &[&spec_rev1_id],
            )
            .await?
            .get(0);
        tx.execute(
            "INSERT INTO revision(id, issue_id, artifact_id, number, run_id, producer_id, previous_id, manifest_digest, summary)
             VALUES ($1, 'dashboard', $2, 1, $3, 'specialist', NULL, sha256('spec-v1'::bytea), 'Spec v1')",
            &[&spec_rev1_id, &spec_art_id, &rev1_run_id],
        )
        .await?;
        tx.execute(
            "INSERT INTO review(revision_id, actor_id, verdict, feedback)
             VALUES ($1, 'owner', 'accept', '')",
            &[&spec_rev1_id],
        )
        .await?;
        tx.commit().await?;
        spec_rev1_id
    };

    // Edit dashboard requirements materially -> scope s2, returns to backlog.
    let updated = post(
        "issues/dashboard/update",
        json!({
            "idempotencyKey": "c2-edit-dash",
            "expectedVersion": v_after_acc1,
            "scopeId": s1,
            "title": "Improve dashboard v2",
            "description": "New layout spec",
            "acceptanceCriteria": "Must match v2 scope"
        }),
    )
    .await;
    let s2 = updated["issue"]["scopeId"].as_str().unwrap().to_owned();
    let v_s2 = updated["issue"]["version"].as_i64().unwrap();
    assert_ne!(s2, s1);
    assert_eq!(updated["issue"]["status"], "backlog");

    // All 4 review verdicts against old-scope rev1 must reject with 409 stale_scope before dispatch.
    let reviews_before: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    let assignments_before: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let de_before: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);

    for (idx, (verdict, feedback)) in [
        ("feedback", "Old comment"),
        ("accept", ""),
        ("reject", "Old reject"),
        ("request_changes", "Old follow-up must not dispatch"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(
                "issues/dashboard/reviews",
                json!({
                    "idempotencyKey": format!("c2-stale-rev-{idx}"),
                    "expectedVersion": v_s2,
                    "revisionId": rev1_id,
                    "verdict": verdict,
                    "feedback": feedback
                }),
                409,
            )
            .await,
            json!({"error": "stale_scope"}),
            "stale scope verdict {verdict} while in backlog"
        );
    }
    assert_eq!(
        call(
            "issues/dashboard/complete",
            json!({"idempotencyKey": "c2-complete-backlog", "expectedVersion": v_s2}),
            409,
        )
        .await,
        json!({"error": "completion_blocked"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        reviews_before
    );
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
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before
    );

    // Start a fresh assignment on s2 and drain it: Dashboard updates to rev2 (s2),
    // while required artifact "Spec" STILL has its accepted head revision on s1.
    post(
        "issues/dashboard/assign",
        json!({
            "idempotencyKey": "c2-assign-s2",
            "expectedVersion": v_s2,
            "scopeId": s2,
            "profileId": "fake"
        }),
    )
    .await;
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;

    let dash_in_review = get("issues/dashboard").await;
    assert_eq!(dash_in_review["status"], "in_review");
    let v_in_review = dash_in_review["version"].as_i64().unwrap();
    let artifacts_after = get("issues/dashboard/artifacts").await;
    let dashboard_art = artifacts_after["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Dashboard")
        .unwrap();
    let rev2_id = dashboard_art["currentRevisionId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(rev2_id, rev1_id);

    // Accept Dashboard rev2 (on current scope s2).
    let acc2 = post(
        "issues/dashboard/reviews",
        json!({
            "idempotencyKey": "c2-acc-rev2",
            "expectedVersion": v_in_review,
            "revisionId": rev2_id,
            "verdict": "accept"
        }),
    )
    .await;
    let v_after_acc2 = acc2["issue"]["version"].as_i64().unwrap();

    // Even though dashboard is in_review and BOTH required artifacts have accepted heads,
    // "Spec" head (spec_rev1) belongs to old scope s1 -> complete MUST reject 409 stale_scope!
    let reviews_before_stale = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get::<_, i64>(0);
    let assignments_before_stale = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get::<_, i64>(0);
    let runs_before_stale = db
        .query_one("SELECT count(*) FROM run", &[])
        .await?
        .get::<_, i64>(0);
    let de_before_stale = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get::<_, i64>(0);
    let rc_before_stale = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get::<_, i64>(0);

    assert_eq!(
        call(
            "issues/dashboard/complete",
            json!({"idempotencyKey": "c2-complete-stale-head", "expectedVersion": v_after_acc2}),
            409,
        )
        .await,
        json!({"error": "stale_scope"})
    );

    // All 4 review verdicts against stale-head spec_rev1 while in_review MUST reject 409 stale_scope
    // BEFORE inserting any review or dispatching any follow-up assignment/run!
    for (idx, (verdict, feedback)) in [
        ("feedback", "Stale head comment"),
        ("accept", ""),
        ("reject", "Stale head reject"),
        ("request_changes", "Stale head follow-up must not dispatch"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(
                "issues/dashboard/reviews",
                json!({
                    "idempotencyKey": format!("c2-stale-head-rev-{idx}"),
                    "expectedVersion": v_after_acc2,
                    "revisionId": spec_rev1_id,
                    "verdict": verdict,
                    "feedback": feedback
                }),
                409,
            )
            .await,
            json!({"error": "stale_scope"}),
            "stale head verdict {verdict} while in_review"
        );
    }
    assert_eq!(get("issues/dashboard").await["status"], "in_review");
    assert_eq!(get("issues/dashboard").await["version"], v_after_acc2);
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        reviews_before_stale
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        assignments_before_stale
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before_stale
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_stale
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_stale
    );

    // Historical readable evidence remains completely intact.
    assert_eq!(get(&rev1_url).await, rev1_html);
    assert_eq!(
        get(&format!("revisions/{rev1_id}")).await["verdict"],
        "accept"
    );
    assert_eq!(
        get(&format!("revisions/{spec_rev1_id}")).await["verdict"],
        "accept"
    );

    // Clean single-artifact issue: accept on s1 -> edit to s2 -> run on s2 -> unreviewed rev2
    // cannot complete (old rev1 acceptance does not carry over) -> accept rev2 -> completes!
    let shop = get("issues/shopping").await;
    let shop_s1 = shop["scopeId"].as_str().unwrap().to_owned();
    let shop_rev1 = get("issues/shopping/artifacts").await["artifacts"][0]["currentRevisionId"]
        .as_str()
        .unwrap()
        .to_owned();
    let shop_acc1 = post(
        "issues/shopping/reviews",
        json!({
            "idempotencyKey": "c2-shop-acc1",
            "expectedVersion": shop["version"],
            "revisionId": shop_rev1,
            "verdict": "accept"
        }),
    )
    .await;
    let shop_upd = post(
        "issues/shopping/update",
        json!({
            "idempotencyKey": "c2-shop-upd",
            "expectedVersion": shop_acc1["issue"]["version"],
            "scopeId": shop_s1,
            "title": "Compare shopping options v2",
            "description": "Include tea",
            "acceptanceCriteria": "Compare totals"
        }),
    )
    .await;
    let shop_s2 = shop_upd["issue"]["scopeId"].as_str().unwrap().to_owned();
    post(
        "issues/shopping/assign",
        json!({
            "idempotencyKey": "c2-shop-assign2",
            "expectedVersion": shop_upd["issue"]["version"],
            "scopeId": shop_s2,
            "profileId": "fake"
        }),
    )
    .await;
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let shop_in_review = get("issues/shopping").await;
    assert_eq!(
        call(
            "issues/shopping/complete",
            json!({"idempotencyKey": "c2-shop-early", "expectedVersion": shop_in_review["version"]}),
            409,
        )
        .await,
        json!({"error": "completion_blocked"})
    );
    let shop_rev2 = get("issues/shopping/artifacts").await["artifacts"][0]["currentRevisionId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(shop_rev2, shop_rev1);
    let shop_acc2 = post(
        "issues/shopping/reviews",
        json!({
            "idempotencyKey": "c2-shop-acc2",
            "expectedVersion": shop_in_review["version"],
            "revisionId": shop_rev2,
            "verdict": "accept"
        }),
    )
    .await;
    let shop_done = post(
        "issues/shopping/complete",
        json!({
            "idempotencyKey": "c2-shop-done",
            "expectedVersion": shop_acc2["issue"]["version"]
        }),
    )
    .await;
    assert_eq!(shop_done["issue"]["status"], "done");

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_03_dependencies_crud_validation_and_cycles() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02c_03", &_db_lock).await?;
    fake::drain().await?;
    let db = connect().await?;

    // Create issues A, B, C, X, parent P, and children CH1, CH2 in WEB.
    let a = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-a", "expectedVersion": 1, "title": "Issue A"}),
    )
    .await["issue"]
        .clone();
    let b = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-b", "expectedVersion": 2, "title": "Issue B"}),
    )
    .await["issue"]
        .clone();
    let c = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-c", "expectedVersion": 3, "title": "Issue C"}),
    )
    .await["issue"]
        .clone();
    let x = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-x", "expectedVersion": 4, "title": "Issue X"}),
    )
    .await["issue"]
        .clone();
    let p = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-p", "expectedVersion": 5, "title": "Parent P"}),
    )
    .await["issue"]
        .clone();
    let p_id = p["id"].as_str().unwrap().to_owned();
    let ch1 = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-ch1", "expectedVersion": 6, "title": "Child 1", "parentId": p_id}),
    )
    .await["issue"]
        .clone();
    let ch2 = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c3-ch2", "expectedVersion": 7, "title": "Child 2", "parentId": p_id}),
    )
    .await["issue"]
        .clone();

    let a_id = a["id"].as_str().unwrap().to_owned();
    let b_id = b["id"].as_str().unwrap().to_owned();
    let c_id = c["id"].as_str().unwrap().to_owned();
    let x_id = x["id"].as_str().unwrap().to_owned();
    let ch1_id = ch1["id"].as_str().unwrap().to_owned();
    let ch2_id = ch2["id"].as_str().unwrap().to_owned();
    let a_scope = a["scopeId"].as_str().unwrap().to_owned();
    let b_scope = b["scopeId"].as_str().unwrap().to_owned();
    let c_scope = c["scopeId"].as_str().unwrap().to_owned();
    let x_scope = x["scopeId"].as_str().unwrap().to_owned();
    let ch1_scope = ch1["scopeId"].as_str().unwrap().to_owned();
    let ch2_scope = ch2["scopeId"].as_str().unwrap().to_owned();

    // Move A to todo -> blocked so we verify dependency edit resets backlog + clears blockedReason.
    post(
        &format!("issues/{a_id}/move"),
        json!({"idempotencyKey": "c3-a-auth", "expectedVersion": 1, "scopeId": a_scope, "status": "todo", "action": "authorize"}),
    )
    .await;
    post(
        &format!("issues/{a_id}/move"),
        json!({"idempotencyKey": "c3-a-blk", "expectedVersion": 2, "scopeId": a_scope, "status": "blocked", "action": "block", "reason": "Blocked"}),
    )
    .await;
    let a_digest_before: Vec<u8> = db
        .query_one(
            "SELECT digest FROM scope_version WHERE id = $1",
            &[&a_scope],
        )
        .await?
        .get(0);

    // Send targets in deliberately descending order; DTO must return lexicographically sorted dependencyIds.
    let mut sorted_bc = vec![b_id.clone(), c_id.clone()];
    sorted_bc.sort();
    let reverse_bc = vec![sorted_bc[1].clone(), sorted_bc[0].clone()];

    let a_deps_path = format!("issues/{a_id}/dependencies");
    let set_ab_c = post(
        &a_deps_path,
        json!({
            "idempotencyKey": "c3-a-deps-1",
            "expectedVersion": 3,
            "scopeId": a_scope,
            "requiresIssueIds": reverse_bc
        }),
    )
    .await;
    assert_eq!(set_ab_c["issue"]["dependencyIds"], json!(sorted_bc));
    assert_eq!(set_ab_c["issue"]["status"], "backlog");
    assert_eq!(set_ab_c["issue"]["blockedReason"], Value::Null);
    assert_eq!(set_ab_c["issue"]["version"], 4);
    assert_eq!(set_ab_c["issue"]["scopeId"], a_scope);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM scope_version WHERE issue_id = $1",
            &[&a_id],
        )
        .await?
        .get::<_, i64>(0),
        1
    );
    assert_eq!(
        db.query_one(
            "SELECT digest FROM scope_version WHERE id = $1",
            &[&a_scope]
        )
        .await?
        .get::<_, Vec<u8>>(0),
        a_digest_before
    );

    // Single GET and board GET both return sorted dependencyIds.
    assert_eq!(
        get(&format!("issues/{a_id}")).await["dependencyIds"],
        json!(sorted_bc)
    );
    let board = get("projects/WEB/board").await;
    let board_a = board["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == a_id)
        .unwrap();
    assert_eq!(board_a["dependencyIds"], json!(sorted_bc));

    // Atomic replacement: replace [B, C] with [B], then remove all with [].
    let replaced = post(
        &a_deps_path,
        json!({
            "idempotencyKey": "c3-a-deps-2",
            "expectedVersion": 4,
            "scopeId": a_scope,
            "requiresIssueIds": [b_id]
        }),
    )
    .await;
    assert_eq!(replaced["issue"]["dependencyIds"], json!([b_id]));
    assert_eq!(replaced["issue"]["version"], 5);

    // Rejected validation/pin replacements while A has a NONEMPTY [b_id] set must preserve [b_id] and all ledgers.
    let a_before_nonempty_err = get(&format!("issues/{a_id}")).await;
    let edges_before_nonempty_err: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    let de_before_nonempty_err: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_nonempty_err: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_nonempty_err: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    for (idx, body) in [
        json!({"idempotencyKey": "c3-ne-self", "expectedVersion": 5, "scopeId": a_scope, "requiresIssueIds": [a_id]}),
        json!({"idempotencyKey": "c3-ne-cross", "expectedVersion": 5, "scopeId": a_scope, "requiresIssueIds": ["shopping"]}),
        json!({"idempotencyKey": "c3-ne-unk", "expectedVersion": 5, "scopeId": a_scope, "requiresIssueIds": ["missing-target"]}),
        json!({"idempotencyKey": "c3-ne-dup", "expectedVersion": 5, "scopeId": a_scope, "requiresIssueIds": [c_id, c_id]}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&a_deps_path, body, 400).await,
            json!({"error": "invalid_input"}),
            "nonempty replacement invalid case {idx}"
        );
    }
    assert_eq!(get(&format!("issues/{a_id}")).await, a_before_nonempty_err);
    let a_edges_retained: Vec<String> = db
        .query(
            "SELECT requires_issue_id FROM issue_dependency WHERE issue_id = $1 ORDER BY requires_issue_id",
            &[&a_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(a_edges_retained, vec![b_id.clone()]);
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_before_nonempty_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_nonempty_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_nonempty_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_nonempty_err
    );

    let cleared = post(
        &a_deps_path,
        json!({
            "idempotencyKey": "c3-a-deps-3",
            "expectedVersion": 5,
            "scopeId": a_scope,
            "requiresIssueIds": []
        }),
    )
    .await;
    assert_eq!(cleared["issue"]["dependencyIds"], json!([]));
    assert_eq!(cleared["issue"]["version"], 6);
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue_dependency WHERE issue_id = $1",
            &[&a_id],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // DB same-project composite FKs (for BOTH source and target) and self-edge CHECK constraint.
    let web_pid: String = db
        .query_one("SELECT id::text FROM project WHERE key = 'WEB'", &[])
        .await?
        .get(0);
    assert!(
        db.execute(
            "INSERT INTO issue_dependency(project_id, issue_id, requires_issue_id) VALUES ($1::text::uuid, $2, 'shopping')",
            &[&web_pid, &a_id],
        )
        .await
        .is_err(),
        "DB FK must reject cross-project requires_issue_id"
    );
    assert!(
        db.execute(
            "INSERT INTO issue_dependency(project_id, issue_id, requires_issue_id) VALUES ($1::text::uuid, 'shopping', $2)",
            &[&web_pid, &a_id],
        )
        .await
        .is_err(),
        "DB FK must reject cross-project source issue_id"
    );
    assert!(
        db.execute(
            "INSERT INTO issue_dependency(project_id, issue_id, requires_issue_id) VALUES ($1::text::uuid, $2, $2)",
            &[&web_pid, &a_id],
        )
        .await
        .is_err(),
        "DB CHECK must reject self-edge"
    );

    // Validation errors: self, duplicate, 101 targets, cross-project, unknown, overlong IDs, unknown fields.
    let de_before_err: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_err: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let too_many: Vec<String> = (0..101).map(|i| format!("dep-{i}")).collect();
    let over_id = "d".repeat(201);
    for (idx, body) in [
        json!({"idempotencyKey": "c3-e1", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [a_id]}),
        json!({"idempotencyKey": "c3-e2", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [b_id, b_id]}),
        json!({"idempotencyKey": "c3-e3", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": too_many}),
        json!({"idempotencyKey": "c3-e4", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": ["shopping"]}),
        json!({"idempotencyKey": "c3-e5", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": ["no-such-issue"]}),
        json!({"idempotencyKey": "c3-e6", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [over_id]}),
        json!({"idempotencyKey": "c3-e7", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [""]}),
        json!({"idempotencyKey": "c3-e8", "expectedVersion": 6, "scopeId": over_id, "requiresIssueIds": []}),
        json!({"idempotencyKey": "c3-e9", "expectedVersion": 6, "scopeId": "   ", "requiresIssueIds": []}),
        json!({"idempotencyKey": "c3-e10", "expectedVersion": 6, "scopeId": a_scope}),
        json!({"idempotencyKey": "c3-e11", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": null}),
        json!({"idempotencyKey": "c3-e12", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [], "actor": "owner"}),
        json!({"idempotencyKey": "c3-e13", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [], "role": "admin"}),
        json!({"idempotencyKey": "c3-e14", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [], "extra": 1}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&a_deps_path, body, 400).await,
            json!({"error": "invalid_input"}),
            "dependencies invalid case {idx}"
        );
    }
    assert_eq!(
        call(
            &format!("issues/{}/dependencies", "i".repeat(201)),
            json!({"idempotencyKey": "c3-long-t", "expectedVersion": 1, "scopeId": a_scope, "requiresIssueIds": []}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "issues/missing-issue/dependencies",
            json!({"idempotencyKey": "c3-miss", "expectedVersion": 1, "scopeId": a_scope, "requiresIssueIds": []}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            &a_deps_path,
            json!({"idempotencyKey": "c3-stale-v", "expectedVersion": 5, "scopeId": a_scope, "requiresIssueIds": []}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 6})
    );
    assert_eq!(
        call(
            &a_deps_path,
            json!({"idempotencyKey": "c3-stale-s", "expectedVersion": 6, "scopeId": b_scope, "requiresIssueIds": []}),
            409,
        )
        .await,
        json!({"error": "stale_scope"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_err
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_err
    );

    // Cycle detection: direct (A->B, B->A), transitive (A->B->C, C->A),
    // implicit parent->child direct (CH1->P), implicit transitive both directions (X->P then CH1->X; CH2->C then C->P).
    post(
        &a_deps_path,
        json!({"idempotencyKey": "c3-ab", "expectedVersion": 6, "scopeId": a_scope, "requiresIssueIds": [b_id]}),
    )
    .await;
    let edges_before: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    let de_before_cyc: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_cyc: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);

    // Direct cycle: B -> A
    assert_eq!(
        call(
            &format!("issues/{b_id}/dependencies"),
            json!({"idempotencyKey": "c3-cyc-direct", "expectedVersion": 1, "scopeId": b_scope, "requiresIssueIds": [a_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{b_id}")).await["version"], 1);
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_cyc
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_cyc
    );

    // Transitive cycle: B -> C succeeds, then C -> A rejects.
    post(
        &format!("issues/{b_id}/dependencies"),
        json!({"idempotencyKey": "c3-bc", "expectedVersion": 1, "scopeId": b_scope, "requiresIssueIds": [c_id]}),
    )
    .await;
    assert_eq!(
        call(
            &format!("issues/{c_id}/dependencies"),
            json!({"idempotencyKey": "c3-cyc-trans", "expectedVersion": 1, "scopeId": c_scope, "requiresIssueIds": [a_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{c_id}")).await["version"], 1);

    // Implicit parent->child direct cycle: CH1 -> P rejects.
    assert_eq!(
        call(
            &format!("issues/{ch1_id}/dependencies"),
            json!({"idempotencyKey": "c3-cyc-parent-direct", "expectedVersion": 1, "scopeId": ch1_scope, "requiresIssueIds": [p_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{ch1_id}")).await["version"], 1);

    // Implicit parent->child transitive cycle (child closing loop): X -> P succeeds, then CH1 -> X rejects.
    post(
        &format!("issues/{x_id}/dependencies"),
        json!({"idempotencyKey": "c3-xp", "expectedVersion": 1, "scopeId": x_scope, "requiresIssueIds": [p_id]}),
    )
    .await;
    assert_eq!(
        call(
            &format!("issues/{ch1_id}/dependencies"),
            json!({"idempotencyKey": "c3-cyc-parent-trans1", "expectedVersion": 1, "scopeId": ch1_scope, "requiresIssueIds": [x_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{ch1_id}")).await["version"], 1);

    // Implicit parent->child transitive cycle (external issue closing loop): CH2 -> C succeeds, then C -> P rejects.
    post(
        &format!("issues/{ch2_id}/dependencies"),
        json!({"idempotencyKey": "c3-ch2-c", "expectedVersion": 1, "scopeId": ch2_scope, "requiresIssueIds": [c_id]}),
    )
    .await;
    assert_eq!(
        call(
            &format!("issues/{c_id}/dependencies"),
            json!({"idempotencyKey": "c3-cyc-parent-trans2", "expectedVersion": 1, "scopeId": c_scope, "requiresIssueIds": [p_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{c_id}")).await["version"], 1);

    // Sibling dependency CH1 -> CH2 is acyclic and allowed; cyclic replacement of CH2's NONEMPTY [C]
    // set with [CH1] must reject 409 dependency_cycle and preserve [C], version, scope, status, and all ledgers.
    post(
        &format!("issues/{ch1_id}/dependencies"),
        json!({"idempotencyKey": "c3-sib-ok", "expectedVersion": 1, "scopeId": ch1_scope, "requiresIssueIds": [ch2_id]}),
    )
    .await;
    let ch2_before_cyc = get(&format!("issues/{ch2_id}")).await;
    assert_eq!(ch2_before_cyc["dependencyIds"], json!([c_id]));
    assert_eq!(ch2_before_cyc["version"], 2);
    assert_eq!(ch2_before_cyc["scopeId"], ch2_scope);
    assert_eq!(ch2_before_cyc["status"], "backlog");
    let edges_before_ch2_cyc: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    let de_before_ch2_cyc: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_ch2_cyc: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_ch2_cyc: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            &format!("issues/{ch2_id}/dependencies"),
            json!({"idempotencyKey": "c3-sib-cyc", "expectedVersion": 2, "scopeId": ch2_scope, "requiresIssueIds": [ch1_id]}),
            409,
        )
        .await,
        json!({"error": "dependency_cycle"})
    );
    assert_eq!(get(&format!("issues/{ch2_id}")).await, ch2_before_cyc);
    let ch2_edges_after: Vec<String> = db
        .query(
            "SELECT requires_issue_id FROM issue_dependency WHERE issue_id = $1 ORDER BY requires_issue_id",
            &[&ch2_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(ch2_edges_after, vec![c_id.clone()]);
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_before_ch2_cyc
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_ch2_cyc
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_ch2_cyc
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_ch2_cyc
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM domain_event WHERE correlation_id = 'c3-sib-cyc'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'c3-sib-cyc'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // Active run on source issue rejects dependency edits with 409 active_run and zero partial writes.
    // (Whereas depending on an issue that has an active run IS allowed.)
    let c_running = post(
        &format!("issues/{c_id}/assign"),
        json!({"idempotencyKey": "c3-c-run", "expectedVersion": 1, "scopeId": c_scope, "profileId": "fake"}),
    )
    .await;
    assert_eq!(c_running["issue"]["activeRun"], true);
    let c_before_active_dep = get(&format!("issues/{c_id}")).await;
    let edges_before_active_dep: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    let de_before_active_dep: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_active_dep: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_active_dep: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let asg_before_active_dep: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before_active_dep: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    assert_eq!(
        call(
            &format!("issues/{c_id}/dependencies"),
            json!({"idempotencyKey": "c3-c-active-dep", "expectedVersion": 2, "scopeId": c_scope, "requiresIssueIds": []}),
            409,
        )
        .await,
        json!({"error": "active_run"})
    );
    assert_eq!(get(&format!("issues/{c_id}")).await, c_before_active_dep);
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_before_active_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_active_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_active_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_active_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_before_active_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        runs_before_active_dep
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'c3-c-active-dep'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    // X (idle) can still set a dependency on C (active run).
    let x_dep_c = post(
        &format!("issues/{x_id}/dependencies"),
        json!({"idempotencyKey": "c3-x-on-c", "expectedVersion": 2, "scopeId": x_scope, "requiresIssueIds": [c_id]}),
    )
    .await;
    assert_eq!(x_dep_c["issue"]["dependencyIds"], json!([c_id]));

    // Drain C's run, archive WEB, verify archived_project blocks dependency edits atomically (retaining A's [B]).
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let web_ver = get("projects/WEB").await["version"].as_i64().unwrap();
    post(
        "projects/WEB/archive",
        json!({"idempotencyKey": "c3-arch", "expectedVersion": web_ver}),
    )
    .await;
    let a_before_arch_dep = get(&format!("issues/{a_id}")).await;
    assert_eq!(a_before_arch_dep["dependencyIds"], json!([b_id]));
    let edges_before_arch_dep: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    let de_before_arch_dep: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_arch_dep: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_arch_dep: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            &a_deps_path,
            json!({"idempotencyKey": "c3-a-arch", "expectedVersion": 7, "scopeId": a_scope, "requiresIssueIds": []}),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(get(&format!("issues/{a_id}")).await, a_before_arch_dep);
    let a_edges_after_arch: Vec<String> = db
        .query(
            "SELECT requires_issue_id FROM issue_dependency WHERE issue_id = $1 ORDER BY requires_issue_id",
            &[&a_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(a_edges_after_arch, vec![b_id.clone()]);
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_before_arch_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_arch_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_arch_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_arch_dep
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'c3-a-arch'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    Ok(())
}

async fn finish_and_complete_issue(
    db: &tokio_postgres::Client,
    issue_id: &str,
    prefix: &str,
) -> Result<Value> {
    let cur = get(&format!("issues/{issue_id}")).await;
    let scope_id = cur["scopeId"].as_str().unwrap().to_owned();
    let v = cur["version"].as_i64().unwrap();
    post(
        &format!("issues/{issue_id}/assign"),
        json!({
            "idempotencyKey": format!("{prefix}-assign"),
            "expectedVersion": v,
            "scopeId": scope_id,
            "profileId": "fake"
        }),
    )
    .await;
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let in_rev = get(&format!("issues/{issue_id}")).await;
    let rev_id =
        get(&format!("issues/{issue_id}/artifacts")).await["artifacts"][0]["currentRevisionId"]
            .as_str()
            .unwrap()
            .to_owned();
    let acc = post(
        &format!("issues/{issue_id}/reviews"),
        json!({
            "idempotencyKey": format!("{prefix}-accept"),
            "expectedVersion": in_rev["version"],
            "revisionId": rev_id,
            "verdict": "accept"
        }),
    )
    .await;
    let done = post(
        &format!("issues/{issue_id}/complete"),
        json!({
            "idempotencyKey": format!("{prefix}-done"),
            "expectedVersion": acc["issue"]["version"]
        }),
    )
    .await;
    assert_eq!(done["issue"]["status"], "done");
    Ok(done["issue"].clone())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_04_dependency_guards_dispatch_completion_and_graph_change() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02c_04", &_db_lock).await?;
    fake::drain().await?;
    let db = connect().await?;

    let dep = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c4-dep", "expectedVersion": 1, "title": "Prerequisite"}),
    )
    .await["issue"]
        .clone();
    let src = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c4-src", "expectedVersion": 2, "title": "Dependent"}),
    )
    .await["issue"]
        .clone();
    let dep_id = dep["id"].as_str().unwrap().to_owned();
    let src_id = src["id"].as_str().unwrap().to_owned();
    let dep_scope = dep["scopeId"].as_str().unwrap().to_owned();
    let src_scope = src["scopeId"].as_str().unwrap().to_owned();

    // Link src -> dep while dep is backlog.
    post(
        &format!("issues/{src_id}/dependencies"),
        json!({
            "idempotencyKey": "c4-link",
            "expectedVersion": 1,
            "scopeId": src_scope,
            "requiresIssueIds": [dep_id]
        }),
    )
    .await;

    let assignments_before: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let runs_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let de_before: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);

    // 1. Backlog dependency blocks authorize and assign with 409 dependency_blocked.
    assert_eq!(
        call(
            &format!("issues/{src_id}/move"),
            json!({
                "idempotencyKey": "c4-auth-blocked",
                "expectedVersion": 2,
                "scopeId": src_scope,
                "status": "todo",
                "action": "authorize"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        call(
            &format!("issues/{src_id}/assign"),
            json!({
                "idempotencyKey": "c4-assign-blocked",
                "expectedVersion": 2,
                "scopeId": src_scope,
                "profileId": "fake"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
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
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before
    );

    // 2. Cancelled dependency is NOT done -> still blocks authorize and assign.
    let dep_cancelled = post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-cancel",
            "expectedVersion": 1,
            "scopeId": dep_scope,
            "status": "cancelled",
            "action": "cancel"
        }),
    )
    .await;
    assert_eq!(dep_cancelled["issue"]["status"], "cancelled");
    assert_eq!(
        call(
            &format!("issues/{src_id}/move"),
            json!({
                "idempotencyKey": "c4-auth-cancelled-dep",
                "expectedVersion": 2,
                "scopeId": src_scope,
                "status": "todo",
                "action": "authorize"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        call(
            &format!("issues/{src_id}/assign"),
            json!({
                "idempotencyKey": "c4-assign-cancelled-dep",
                "expectedVersion": 2,
                "scopeId": src_scope,
                "profileId": "fake"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );

    // 3. Reopen and complete dep -> src can authorize, block, and resolve ONLY while dep is done.
    post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-reopen1",
            "expectedVersion": 2,
            "scopeId": dep_scope,
            "status": "backlog",
            "action": "reopen"
        }),
    )
    .await;
    finish_and_complete_issue(&db, &dep_id, "c4-dep1").await?;

    post(
        &format!("issues/{src_id}/move"),
        json!({
            "idempotencyKey": "c4-src-auth-ok",
            "expectedVersion": 2,
            "scopeId": src_scope,
            "status": "todo",
            "action": "authorize"
        }),
    )
    .await;
    post(
        &format!("issues/{src_id}/move"),
        json!({
            "idempotencyKey": "c4-src-block",
            "expectedVersion": 3,
            "scopeId": src_scope,
            "status": "blocked",
            "action": "block",
            "reason": "Pause"
        }),
    )
    .await;

    // Reopen dep while src is blocked -> resolve (blocked -> todo) must reject dependency_blocked!
    let dep_v_done = get(&format!("issues/{dep_id}")).await["version"]
        .as_i64()
        .unwrap();
    post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-reopen2",
            "expectedVersion": dep_v_done,
            "scopeId": dep_scope,
            "status": "backlog",
            "action": "reopen"
        }),
    )
    .await;
    assert_eq!(
        call(
            &format!("issues/{src_id}/move"),
            json!({
                "idempotencyKey": "c4-src-resolve-blocked",
                "expectedVersion": 4,
                "scopeId": src_scope,
                "status": "todo",
                "action": "resolve"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );

    // Re-complete dep -> resolve and assign on src succeed with genuinely new keys!
    finish_and_complete_issue(&db, &dep_id, "c4-dep2").await?;
    post(
        &format!("issues/{src_id}/move"),
        json!({
            "idempotencyKey": "c4-src-resolve-ok",
            "expectedVersion": 4,
            "scopeId": src_scope,
            "status": "todo",
            "action": "resolve"
        }),
    )
    .await;
    let asg_before_src_assign: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let run_before_src_assign: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let rev_before_src_assign: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    let de_before_src_assign: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_src_assign: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_src_assign: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let src_assign_req = json!({
        "idempotencyKey": "c4-src-assign-ok",
        "expectedVersion": 5,
        "scopeId": src_scope,
        "profileId": "fake"
    });
    let src_assigned = post(&format!("issues/{src_id}/assign"), src_assign_req.clone()).await;
    assert_eq!(src_assigned["issue"]["status"], "in_progress");
    assert_eq!(src_assigned["issue"]["activeRun"], true);
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_before_src_assign + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        run_before_src_assign + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        rev_before_src_assign
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_src_assign
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_src_assign + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_src_assign + 1
    );
    let src_asg_rows: Vec<(String, String, Option<String>)> = db
        .query(
            "SELECT id, scope_id, base_revision_id FROM assignment WHERE issue_id = $1",
            &[&src_id],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(src_asg_rows.len(), 1);
    assert_eq!(src_asg_rows[0].1, src_scope);
    assert_eq!(src_asg_rows[0].2, None);
    let src_run_state: String = db
        .query_one(
            "SELECT state FROM run WHERE issue_id = $1 AND assignment_id = $2",
            &[&src_id, &src_asg_rows[0].0],
        )
        .await?
        .get(0);
    assert_eq!(src_run_state, "running");
    let assign_receipts: Vec<(String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, result FROM command_receipt
             WHERE idempotency_key = 'c4-src-assign-ok'",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        assign_receipts,
        vec![(
            "owner".to_owned(),
            "assign".to_owned(),
            src_assigned.clone(),
        )]
    );

    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let src_in_review = get(&format!("issues/{src_id}")).await;
    assert_eq!(src_in_review["status"], "in_review");
    let src_rev1 =
        get(&format!("issues/{src_id}/artifacts")).await["artifacts"][0]["currentRevisionId"]
            .as_str()
            .unwrap()
            .to_owned();
    let src_acc1 = post(
        &format!("issues/{src_id}/reviews"),
        json!({
            "idempotencyKey": "c4-src-acc1",
            "expectedVersion": src_in_review["version"],
            "revisionId": src_rev1,
            "verdict": "accept"
        }),
    )
    .await;
    let src_v_acc1 = src_acc1["issue"]["version"].as_i64().unwrap();

    // 4. Reopen dep while src is in_review -> request_changes AND complete both reject dependency_blocked!
    let dep_v_done2 = get(&format!("issues/{dep_id}")).await["version"]
        .as_i64()
        .unwrap();
    post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-reopen3",
            "expectedVersion": dep_v_done2,
            "scopeId": dep_scope,
            "status": "backlog",
            "action": "reopen"
        }),
    )
    .await;

    let rev_cnt_before: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    let asg_cnt_before: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let run_cnt_before: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let de_cnt_before: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_cnt_before: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);

    assert_eq!(
        call(
            &format!("issues/{src_id}/reviews"),
            json!({
                "idempotencyKey": "c4-src-reqchg-blocked",
                "expectedVersion": src_v_acc1,
                "revisionId": src_rev1,
                "verdict": "request_changes",
                "feedback": "Blocked by incomplete dep"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        call(
            &format!("issues/{src_id}/complete"),
            json!({
                "idempotencyKey": "c4-src-complete-blocked",
                "expectedVersion": src_v_acc1
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        rev_cnt_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_cnt_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        run_cnt_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_cnt_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_cnt_before
    );

    // Cancelled dep also blocks request_changes and complete!
    post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-cancel2",
            "expectedVersion": dep_v_done2 + 1,
            "scopeId": dep_scope,
            "status": "cancelled",
            "action": "cancel"
        }),
    )
    .await;
    assert_eq!(
        call(
            &format!("issues/{src_id}/reviews"),
            json!({
                "idempotencyKey": "c4-src-reqchg-cancel-dep",
                "expectedVersion": src_v_acc1,
                "revisionId": src_rev1,
                "verdict": "request_changes",
                "feedback": "Cancelled dep is not done"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        call(
            &format!("issues/{src_id}/complete"),
            json!({
                "idempotencyKey": "c4-src-complete-cancel-dep",
                "expectedVersion": src_v_acc1
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );

    // Reopen & complete dep -> request_changes succeeds with new key, drains, accepts, completes!
    post(
        &format!("issues/{dep_id}/move"),
        json!({
            "idempotencyKey": "c4-dep-reopen4",
            "expectedVersion": dep_v_done2 + 2,
            "scopeId": dep_scope,
            "status": "backlog",
            "action": "reopen"
        }),
    )
    .await;
    finish_and_complete_issue(&db, &dep_id, "c4-dep3").await?;

    let asg_before_reqchg: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let run_before_reqchg: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let rev_before_reqchg: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    let de_before_reqchg: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_reqchg: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_before_reqchg: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    let reqchg_req = json!({
        "idempotencyKey": "c4-src-reqchg-ok",
        "expectedVersion": src_v_acc1,
        "revisionId": src_rev1,
        "verdict": "request_changes",
        "feedback": "Now dep is done"
    });
    let reqchg_res = post(&format!("issues/{src_id}/reviews"), reqchg_req.clone()).await;
    assert_eq!(reqchg_res["issue"]["status"], "in_progress");
    assert_eq!(reqchg_res["issue"]["activeRun"], true);
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_before_reqchg + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        run_before_reqchg + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        rev_before_reqchg + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_before_reqchg
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_reqchg + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_reqchg + 1
    );
    let followup_asg_row = db
        .query_one(
            "SELECT id, scope_id, base_revision_id FROM assignment
             WHERE issue_id = $1 AND base_revision_id = $2",
            &[&src_id, &src_rev1],
        )
        .await?;
    let followup_asg_id: String = followup_asg_row.get(0);
    assert_eq!(followup_asg_row.get::<_, &str>(1), src_scope);
    let followup_run_state: String = db
        .query_one(
            "SELECT state FROM run WHERE issue_id = $1 AND assignment_id = $2",
            &[&src_id, &followup_asg_id],
        )
        .await?
        .get(0);
    assert_eq!(followup_run_state, "running");
    let reqchg_review_row = db
        .query_one(
            "SELECT verdict, feedback, followup_assignment_id FROM review
             WHERE revision_id = $1 AND verdict = 'request_changes'",
            &[&src_rev1],
        )
        .await?;
    assert_eq!(reqchg_review_row.get::<_, &str>(0), "request_changes");
    assert_eq!(reqchg_review_row.get::<_, &str>(1), "Now dep is done");
    assert_eq!(
        reqchg_review_row.get::<_, Option<String>>(2).as_deref(),
        Some(followup_asg_id.as_str())
    );
    let reqchg_receipts: Vec<(String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, result FROM command_receipt
             WHERE idempotency_key = 'c4-src-reqchg-ok'",
            &[],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        reqchg_receipts,
        vec![("owner".to_owned(), "reviews".to_owned(), reqchg_res.clone(),)]
    );

    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let src_v_rev2 = get(&format!("issues/{src_id}")).await["version"]
        .as_i64()
        .unwrap();
    let src_rev2 =
        get(&format!("issues/{src_id}/artifacts")).await["artifacts"][0]["currentRevisionId"]
            .as_str()
            .unwrap()
            .to_owned();
    assert_ne!(src_rev2, src_rev1);
    let src_acc2 = post(
        &format!("issues/{src_id}/reviews"),
        json!({
            "idempotencyKey": "c4-src-acc2",
            "expectedVersion": src_v_rev2,
            "revisionId": src_rev2,
            "verdict": "accept"
        }),
    )
    .await;
    let src_done = post(
        &format!("issues/{src_id}/complete"),
        json!({
            "idempotencyKey": "c4-src-done",
            "expectedVersion": src_acc2["issue"]["version"]
        }),
    )
    .await;
    assert_eq!(src_done["issue"]["status"], "done");

    // 5. Replaying prior assign / request_changes receipts returns original responses with ZERO new dispatches!
    let asg_final: i64 = db
        .query_one("SELECT count(*) FROM assignment", &[])
        .await?
        .get(0);
    let run_final: i64 = db.query_one("SELECT count(*) FROM run", &[]).await?.get(0);
    let rev_final: i64 = db
        .query_one("SELECT count(*) FROM review", &[])
        .await?
        .get(0);
    let de_final: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_final: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let scopes_final: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    assert_eq!(
        post(&format!("issues/{src_id}/assign"), src_assign_req).await,
        src_assigned
    );
    assert_eq!(
        post(&format!("issues/{src_id}/reviews"), reqchg_req).await,
        reqchg_res
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        asg_final
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        run_final
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        rev_final
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_final
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_final
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_final
    );

    // 6. Graph changed before dispatch: source revision ready (dashboard in_review) ->
    // adding incomplete dependency invalidates queue/review to backlog and blocks requeue/assign/review/complete!
    let blocker = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "c4-blocker", "expectedVersion": 3, "title": "Blocker"}),
    )
    .await["issue"]
        .clone();
    let blocker_id = blocker["id"].as_str().unwrap().to_owned();
    let dash = get("issues/dashboard").await;
    assert_eq!(dash["status"], "in_review");
    let dash_scope = dash["scopeId"].as_str().unwrap().to_owned();
    let dash_rev1 = get("issues/dashboard/artifacts").await["artifacts"][0]["currentRevisionId"]
        .as_str()
        .unwrap()
        .to_owned();

    let dash_with_dep = post(
        "issues/dashboard/dependencies",
        json!({
            "idempotencyKey": "c4-dash-dep",
            "expectedVersion": dash["version"],
            "scopeId": dash_scope,
            "requiresIssueIds": [blocker_id]
        }),
    )
    .await;
    assert_eq!(dash_with_dep["issue"]["status"], "backlog");
    assert_eq!(dash_with_dep["issue"]["dependencyIds"], json!([blocker_id]));
    assert_eq!(dash_with_dep["issue"]["scopeId"], dash_scope);
    let dash_v = dash_with_dep["issue"]["version"].as_i64().unwrap();

    // Review and complete blocked because dashboard returned to backlog; requeue & assign blocked by incomplete dep.
    assert_eq!(
        call(
            "issues/dashboard/reviews",
            json!({
                "idempotencyKey": "c4-dash-rev-backlog",
                "expectedVersion": dash_v,
                "revisionId": dash_rev1,
                "verdict": "request_changes",
                "feedback": "Cannot review after backlog invalidation"
            }),
            409,
        )
        .await,
        json!({"error": "invalid_transition"})
    );
    assert_eq!(
        call(
            "issues/dashboard/complete",
            json!({"idempotencyKey": "c4-dash-comp-backlog", "expectedVersion": dash_v}),
            409,
        )
        .await,
        json!({"error": "completion_blocked"})
    );
    assert_eq!(
        call(
            "issues/dashboard/move",
            json!({
                "idempotencyKey": "c4-dash-reauth-blocked",
                "expectedVersion": dash_v,
                "scopeId": dash_scope,
                "status": "todo",
                "action": "authorize"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );
    assert_eq!(
        call(
            "issues/dashboard/assign",
            json!({
                "idempotencyKey": "c4-dash-assign-blocked",
                "expectedVersion": dash_v,
                "scopeId": dash_scope,
                "profileId": "fake"
            }),
            409,
        )
        .await,
        json!({"error": "dependency_blocked"})
    );

    // Complete blocker -> dashboard can now requeue, run, accept, and complete cleanly!
    finish_and_complete_issue(&db, &blocker_id, "c4-blk").await?;
    post(
        "issues/dashboard/move",
        json!({
            "idempotencyKey": "c4-dash-reauth-ok",
            "expectedVersion": dash_v,
            "scopeId": dash_scope,
            "status": "todo",
            "action": "authorize"
        }),
    )
    .await;
    finish_and_complete_issue(&db, "dashboard", "c4-dash-final").await?;

    Ok(())
}

struct DepRaceBefore {
    a_id: String,
    b_id: String,
    a_version: i32,
    b_version: i32,
    a_scope: String,
    b_scope: String,
    edge_count: i64,
    domain_event_count: i64,
    receipt_count: i64,
    scope_count: i64,
}

async fn snapshot_dep_race(
    db: &tokio_postgres::Client,
    a_id: &str,
    b_id: &str,
) -> Result<DepRaceBefore> {
    let a_row = db
        .query_one(
            "SELECT version, current_scope_id FROM issue WHERE id = $1",
            &[&a_id],
        )
        .await?;
    let b_row = db
        .query_one(
            "SELECT version, current_scope_id FROM issue WHERE id = $1",
            &[&b_id],
        )
        .await?;
    Ok(DepRaceBefore {
        a_id: a_id.to_owned(),
        b_id: b_id.to_owned(),
        a_version: a_row.get(0),
        b_version: b_row.get(0),
        a_scope: a_row.get(1),
        b_scope: b_row.get(1),
        edge_count: db
            .query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get(0),
        domain_event_count: db
            .query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get(0),
        receipt_count: db
            .query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get(0),
        scope_count: db
            .query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get(0),
    })
}

async fn assert_dep_race_outcome(
    db: &tokio_postgres::Client,
    before: &DepRaceBefore,
    keys: (&str, &str),
    res_a: (u16, &Value),
    res_b: (u16, &Value),
) -> Result<()> {
    let (key_a, key_b) = keys;
    let (status_a, body_a) = res_a;
    let (status_b, body_b) = res_b;

    let (
        winner_id,
        loser_id,
        winner_key,
        loser_key,
        winner_prev_ver,
        loser_prev_ver,
        winner_scope,
        loser_scope,
        winner_body,
        loser_body,
    ) = match (status_a, status_b) {
        (200, 409) => (
            before.a_id.as_str(),
            before.b_id.as_str(),
            key_a,
            key_b,
            before.a_version,
            before.b_version,
            before.a_scope.as_str(),
            before.b_scope.as_str(),
            body_a,
            body_b,
        ),
        (409, 200) => (
            before.b_id.as_str(),
            before.a_id.as_str(),
            key_b,
            key_a,
            before.b_version,
            before.a_version,
            before.b_scope.as_str(),
            before.a_scope.as_str(),
            body_b,
            body_a,
        ),
        other => panic!("invalid opposite-edge race outcome: {other:?}, a={body_a}, b={body_b}"),
    };

    // Loser must reject with dependency_cycle and leave zero partial writes.
    assert_eq!(loser_body, &json!({"error": "dependency_cycle"}));
    let loser_dto = get(&format!("issues/{loser_id}")).await;
    assert_eq!(loser_dto["version"], loser_prev_ver);
    assert_eq!(loser_dto["scopeId"], loser_scope);
    assert_eq!(loser_dto["dependencyIds"], json!([]));
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue_dependency WHERE issue_id = $1",
            &[&loser_id],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM domain_event WHERE correlation_id = $1",
            &[&loser_key],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = $1",
            &[&loser_key],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // Winner must succeed cleanly with exact edge, version, event, and receipt.
    assert_eq!(winner_body["issue"]["id"], winner_id);
    assert_eq!(winner_body["issue"]["version"], winner_prev_ver + 1);
    assert_eq!(winner_body["issue"]["scopeId"], winner_scope);
    assert_eq!(winner_body["issue"]["status"], "backlog");
    assert_eq!(winner_body["issue"]["dependencyIds"], json!([loser_id]));
    assert_eq!(
        get(&format!("issues/{winner_id}")).await,
        winner_body["issue"]
    );

    let winner_edges: Vec<String> = db
        .query(
            "SELECT requires_issue_id FROM issue_dependency WHERE issue_id = $1 ORDER BY requires_issue_id",
            &[&winner_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(winner_edges, vec![loser_id.to_owned()]);

    let winner_events: Vec<(String, i32, String, String)> = db
        .query(
            "SELECT issue_id, version, actor_id, kind FROM domain_event
             WHERE correlation_id = $1 ORDER BY event_id",
            &[&winner_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    assert_eq!(
        winner_events,
        vec![(
            winner_id.to_owned(),
            winner_prev_ver + 1,
            "owner".to_owned(),
            "issue.dependencies_updated".to_owned(),
        )]
    );

    let winner_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result FROM command_receipt
             WHERE idempotency_key = $1",
            &[&winner_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    assert_eq!(
        winner_receipts,
        vec![(
            "owner".to_owned(),
            "issue.dependencies".to_owned(),
            winner_key.to_owned(),
            winner_body.clone(),
        )]
    );

    // Global deltas: +1 edge, +1 domain_event, +1 receipt, +0 scopes.
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        before.edge_count + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        before.domain_event_count + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        before.receipt_count + 1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        before.scope_count
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_05_concurrent_opposite_edge_race() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02c_05", &_db_lock).await?;
    fake::drain().await?;
    let db = connect().await?;

    // Helper to create a pair of fresh issues in WEB.
    async fn make_pair(prefix: &str, start_ver: i64) -> (Value, Value) {
        let a = post(
            "projects/WEB/issues",
            json!({"idempotencyKey": format!("{prefix}-a"), "expectedVersion": start_ver, "title": format!("{prefix} A")}),
        )
        .await["issue"]
            .clone();
        let b = post(
            "projects/WEB/issues",
            json!({"idempotencyKey": format!("{prefix}-b"), "expectedVersion": start_ver + 1, "title": format!("{prefix} B")}),
        )
        .await["issue"]
            .clone();
        (a, b)
    }

    // 1. Concurrent opposite-edge race: A1 -> B1 vs B1 -> A1 via tokio::join!.
    let (a1, b1) = make_pair("c5-conc", 1).await;
    let a1_id = a1["id"].as_str().unwrap().to_owned();
    let b1_id = b1["id"].as_str().unwrap().to_owned();
    let before_conc = snapshot_dep_race(&db, &a1_id, &b1_id).await?;
    let a1_path = format!("issues/{a1_id}/dependencies");
    let b1_path = format!("issues/{b1_id}/dependencies");
    let ((sa1, ba1), (sb1, bb1)) = tokio::join!(
        post_any(
            &a1_path,
            json!({
                "idempotencyKey": "c5-conc-ab",
                "expectedVersion": 1,
                "scopeId": a1["scopeId"],
                "requiresIssueIds": [b1_id]
            })
        ),
        post_any(
            &b1_path,
            json!({
                "idempotencyKey": "c5-conc-ba",
                "expectedVersion": 1,
                "scopeId": b1["scopeId"],
                "requiresIssueIds": [a1_id]
            })
        )
    );
    assert_dep_race_outcome(
        &db,
        &before_conc,
        ("c5-conc-ab", "c5-conc-ba"),
        (sa1, &ba1),
        (sb1, &bb1),
    )
    .await?;

    // 2. Deterministic sequential counterpart: A2 -> B2 first, then B2 -> A2 rejected (200, 409).
    let (a2, b2) = make_pair("c5-seq1", 3).await;
    let a2_id = a2["id"].as_str().unwrap().to_owned();
    let b2_id = b2["id"].as_str().unwrap().to_owned();
    let before_seq1 = snapshot_dep_race(&db, &a2_id, &b2_id).await?;
    let (sa2, ba2) = post_any(
        &format!("issues/{a2_id}/dependencies"),
        json!({
            "idempotencyKey": "c5-seq1-ab",
            "expectedVersion": 1,
            "scopeId": a2["scopeId"],
            "requiresIssueIds": [b2_id]
        }),
    )
    .await;
    let (sb2, bb2) = post_any(
        &format!("issues/{b2_id}/dependencies"),
        json!({
            "idempotencyKey": "c5-seq1-ba",
            "expectedVersion": 1,
            "scopeId": b2["scopeId"],
            "requiresIssueIds": [a2_id]
        }),
    )
    .await;
    assert_eq!((sa2, sb2), (200, 409));
    assert_dep_race_outcome(
        &db,
        &before_seq1,
        ("c5-seq1-ab", "c5-seq1-ba"),
        (sa2, &ba2),
        (sb2, &bb2),
    )
    .await?;

    // 3. Deterministic reversed counterpart: B3 -> A3 first, then A3 -> B3 rejected (409, 200).
    let (a3, b3) = make_pair("c5-seq2", 5).await;
    let a3_id = a3["id"].as_str().unwrap().to_owned();
    let b3_id = b3["id"].as_str().unwrap().to_owned();
    let before_seq2 = snapshot_dep_race(&db, &a3_id, &b3_id).await?;
    let (sb3, bb3) = post_any(
        &format!("issues/{b3_id}/dependencies"),
        json!({
            "idempotencyKey": "c5-seq2-ba",
            "expectedVersion": 1,
            "scopeId": b3["scopeId"],
            "requiresIssueIds": [a3_id]
        }),
    )
    .await;
    let (sa3, ba3) = post_any(
        &format!("issues/{a3_id}/dependencies"),
        json!({
            "idempotencyKey": "c5-seq2-ab",
            "expectedVersion": 1,
            "scopeId": a3["scopeId"],
            "requiresIssueIds": [b3_id]
        }),
    )
    .await;
    assert_eq!((sa3, sb3), (409, 200));
    assert_dep_race_outcome(
        &db,
        &before_seq2,
        ("c5-seq2-ab", "c5-seq2-ba"),
        (sa3, &ba3),
        (sb3, &bb3),
    )
    .await?;

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02c_06_idempotency_restart_and_disabled_owner() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_empty_workspace_db("test_pc02c_06", &_db_lock).await?;
    let db = connect().await?;

    // Real serve() listener readiness + project and issues setup.
    assert_eq!(
        live_request_status("ready", None, 200, "").await?,
        Value::String("ready".to_owned())
    );
    live_request(
        "projects",
        Some(&json!({
            "idempotencyKey": "c6-proj",
            "expectedVersion": 0,
            "key": "LIVE",
            "name": "Live Scopes"
        })),
    )
    .await?;

    let i1 = live_request(
        "projects/LIVE/issues",
        Some(&json!({
            "idempotencyKey": "c6-i1",
            "expectedVersion": 1,
            "title": "Primary Issue",
            "description": "D1",
            "acceptanceCriteria": "C1"
        })),
    )
    .await?["issue"]
        .clone();
    let i2 = live_request(
        "projects/LIVE/issues",
        Some(&json!({
            "idempotencyKey": "c6-i2",
            "expectedVersion": 2,
            "title": "Dep Alpha"
        })),
    )
    .await?["issue"]
        .clone();
    let i3 = live_request(
        "projects/LIVE/issues",
        Some(&json!({
            "idempotencyKey": "c6-i3",
            "expectedVersion": 3,
            "title": "Dep Beta"
        })),
    )
    .await?["issue"]
        .clone();

    let i1_id = i1["id"].as_str().unwrap().to_owned();
    let i2_id = i2["id"].as_str().unwrap().to_owned();
    let i3_id = i3["id"].as_str().unwrap().to_owned();
    let s1 = i1["scopeId"].as_str().unwrap().to_owned();
    let i1_upd_path = format!("issues/{i1_id}/update");
    let i1_dep_path = format!("issues/{i1_id}/dependencies");

    // 1. Scope update #1 and #2 over live serve().
    let upd1_req = json!({
        "idempotencyKey": "c6-upd-1",
        "expectedVersion": 1,
        "scopeId": s1,
        "title": "Primary Updated",
        "description": "D2",
        "acceptanceCriteria": "C2"
    });
    let upd1 = live_request(&i1_upd_path, Some(&upd1_req)).await?;
    let s2 = upd1["issue"]["scopeId"].as_str().unwrap().to_owned();
    assert_eq!(upd1["issue"]["version"], 2);
    assert_ne!(s2, s1);

    let upd2 = live_request(
        &i1_upd_path,
        Some(&json!({
            "idempotencyKey": "c6-upd-2",
            "expectedVersion": 2,
            "scopeId": s2,
            "title": "Primary Final",
            "description": "D3",
            "acceptanceCriteria": "C3"
        })),
    )
    .await?;
    let s3 = upd2["issue"]["scopeId"].as_str().unwrap().to_owned();
    assert_eq!(upd2["issue"]["version"], 3);

    // Correlated receipts persisted for upd1 and upd2 before replay/conflict checks.
    let rc_after_upd: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    assert_eq!(rc_after_upd, 6);
    let de_after_upd: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let scopes_after_upd: i64 = db
        .query_one("SELECT count(*) FROM scope_version", &[])
        .await?
        .get(0);
    for (key, expected_res) in [("c6-upd-1", &upd1), ("c6-upd-2", &upd2)] {
        let rows: Vec<(String, String, Value)> = db
            .query(
                "SELECT actor_id, operation, result FROM command_receipt WHERE idempotency_key = $1",
                &[&key],
            )
            .await?
            .into_iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect();
        assert_eq!(
            rows,
            vec![(
                "owner".to_owned(),
                "issue.update".to_owned(),
                expected_res.clone(),
            )]
        );
    }

    // Replay upd1 (identical + reordered JSON properties) returns ORIGINAL v2 receipt despite later v3 edit.
    assert_eq!(post(&i1_upd_path, upd1_req.clone()).await, upd1);
    let reordered_upd1 = format!(
        r#"{{"acceptanceCriteria":"C2","description":"D2","title":"Primary Updated","scopeId":"{s1}","expectedVersion":1,"idempotencyKey":"c6-upd-1"}}"#
    );
    assert_eq!(post_raw(&i1_upd_path, &reordered_upd1, 200).await, upd1);

    // Full payload / version / scope / target conflicts on upd1 key -> 409 idempotency_conflict.
    for (idx, (path, body)) in [
        (
            i1_upd_path.as_str(),
            json!({"idempotencyKey": "c6-upd-1", "expectedVersion": 2, "scopeId": s1, "title": "Primary Updated", "description": "D2", "acceptanceCriteria": "C2"}),
        ),
        (
            i1_upd_path.as_str(),
            json!({"idempotencyKey": "c6-upd-1", "expectedVersion": 1, "scopeId": s2, "title": "Primary Updated", "description": "D2", "acceptanceCriteria": "C2"}),
        ),
        (
            i1_upd_path.as_str(),
            json!({"idempotencyKey": "c6-upd-1", "expectedVersion": 1, "scopeId": s1, "title": "Changed", "description": "D2", "acceptanceCriteria": "C2"}),
        ),
        (
            i1_upd_path.as_str(),
            json!({"idempotencyKey": "c6-upd-1", "expectedVersion": 1, "scopeId": s1, "title": "Primary Updated", "description": "Other", "acceptanceCriteria": "C2"}),
        ),
        (
            i1_upd_path.as_str(),
            json!({"idempotencyKey": "c6-upd-1", "expectedVersion": 1, "scopeId": s1, "title": "Primary Updated", "description": "D2", "acceptanceCriteria": "Other"}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(path, body, 409).await,
            json!({"error": "idempotency_conflict"}),
            "update conflict case {idx}"
        );
    }
    assert_eq!(
        call(&format!("issues/{i2_id}/update"), upd1_req.clone(), 409).await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_after_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_after_upd
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_after_upd
    );

    // 2. Dependencies update #1 and #2 over live serve().
    let mut sorted_deps = vec![i2_id.clone(), i3_id.clone()];
    sorted_deps.sort();
    let rev_deps = vec![sorted_deps[1].clone(), sorted_deps[0].clone()];

    let dep1_req = json!({
        "idempotencyKey": "c6-dep-1",
        "expectedVersion": 3,
        "scopeId": s3,
        "requiresIssueIds": rev_deps
    });
    let dep1 = live_request(&i1_dep_path, Some(&dep1_req)).await?;
    assert_eq!(dep1["issue"]["version"], 4);
    assert_eq!(dep1["issue"]["dependencyIds"], json!(sorted_deps));

    let dep2 = live_request(
        &i1_dep_path,
        Some(&json!({
            "idempotencyKey": "c6-dep-2",
            "expectedVersion": 4,
            "scopeId": s3,
            "requiresIssueIds": [i2_id]
        })),
    )
    .await?;
    assert_eq!(dep2["issue"]["version"], 5);
    assert_eq!(dep2["issue"]["dependencyIds"], json!([i2_id]));

    // Correlated receipts persisted for dep1 and dep2 before replay/conflict checks.
    let rc_after_dep: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    assert_eq!(rc_after_dep, 8);
    let de_after_dep: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let edges_after_dep: i64 = db
        .query_one("SELECT count(*) FROM issue_dependency", &[])
        .await?
        .get(0);
    for (key, expected_res) in [("c6-dep-1", &dep1), ("c6-dep-2", &dep2)] {
        let rows: Vec<(String, String, Value)> = db
            .query(
                "SELECT actor_id, operation, result FROM command_receipt WHERE idempotency_key = $1",
                &[&key],
            )
            .await?
            .into_iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect();
        assert_eq!(
            rows,
            vec![(
                "owner".to_owned(),
                "issue.dependencies".to_owned(),
                expected_res.clone(),
            )]
        );
    }

    // Replay dep1 (identical + reordered JSON properties) returns ORIGINAL v4 receipt despite later v5 edit.
    assert_eq!(post(&i1_dep_path, dep1_req.clone()).await, dep1);
    let reordered_dep1 = format!(
        r#"{{"requiresIssueIds":["{}","{}"],"scopeId":"{s3}","expectedVersion":3,"idempotencyKey":"c6-dep-1"}}"#,
        rev_deps[0], rev_deps[1]
    );
    assert_eq!(post_raw(&i1_dep_path, &reordered_dep1, 200).await, dep1);

    // Full payload / array order / version / scope / target conflicts on dep1 key -> 409 idempotency_conflict.
    for (idx, body) in [
        json!({"idempotencyKey": "c6-dep-1", "expectedVersion": 3, "scopeId": s3, "requiresIssueIds": sorted_deps}),
        json!({"idempotencyKey": "c6-dep-1", "expectedVersion": 3, "scopeId": s3, "requiresIssueIds": [i2_id]}),
        json!({"idempotencyKey": "c6-dep-1", "expectedVersion": 4, "scopeId": s3, "requiresIssueIds": rev_deps}),
        json!({"idempotencyKey": "c6-dep-1", "expectedVersion": 3, "scopeId": s2, "requiresIssueIds": rev_deps}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&i1_dep_path, body, 409).await,
            json!({"error": "idempotency_conflict"}),
            "dep conflict case {idx}"
        );
    }
    assert_eq!(
        call(
            &format!("issues/{i2_id}/dependencies"),
            dep1_req.clone(),
            409
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_after_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_after_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        edges_after_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM scope_version", &[])
            .await?
            .get::<_, i64>(0),
        scopes_after_upd
    );

    // 3. Simulate server restart (rerun migrate + fresh serve() TcpListener per live_request;
    // note: in-process serve/listener recreation, not full OS process reboot).
    migrate().await?;

    let persisted_i1 = live_request(&format!("issues/{i1_id}"), None).await?;
    assert_eq!(persisted_i1, dep2["issue"]);
    assert_eq!(persisted_i1["title"], "Primary Final");
    assert_eq!(persisted_i1["description"], "D3");
    assert_eq!(persisted_i1["acceptanceCriteria"], "C3");
    assert_eq!(persisted_i1["scopeId"], s3);
    assert_eq!(persisted_i1["dependencyIds"], json!([i2_id]));
    assert_eq!(persisted_i1["version"], 5);

    let persisted_board = live_request("projects/LIVE/board", None).await?;
    let board_i1 = persisted_board["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == i1_id)
        .unwrap();
    assert_eq!(board_i1, &dep2["issue"]);

    // Replay original receipts over fresh restarted serve() listeners with zero ledger changes.
    assert_eq!(live_request(&i1_upd_path, Some(&upd1_req)).await?, upd1);
    assert_eq!(live_request(&i1_dep_path, Some(&dep1_req)).await?, dep1);
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_after_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_after_dep
    );

    // 4. Disabled owner checked BEFORE receipt replay and on reads, even with spoofed headers/body.
    db.execute(
        "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
        &[],
    )
    .await?;
    let spoof = "X-Actor: owner\r\nX-Role: owner\r\n";
    for read_path in [format!("issues/{i1_id}"), "projects/LIVE/board".to_owned()] {
        assert_eq!(
            live_request_status(&read_path, None, 403, spoof).await?,
            json!({"error": "forbidden"}),
            "disabled owner read {read_path}"
        );
    }
    let spoofed_upd_new = json!({
        "idempotencyKey": "c6-spoof-upd",
        "expectedVersion": 5,
        "scopeId": s3,
        "title": "Spoof",
        "description": "",
        "acceptanceCriteria": "",
        "actor": "owner"
    });
    let spoofed_dep_new = json!({
        "idempotencyKey": "c6-spoof-dep",
        "expectedVersion": 5,
        "scopeId": s3,
        "requiresIssueIds": [],
        "actor": "owner"
    });
    for (path, body) in [
        (i1_upd_path.as_str(), &upd1_req),
        (i1_upd_path.as_str(), &spoofed_upd_new),
        (i1_dep_path.as_str(), &dep1_req),
        (i1_dep_path.as_str(), &spoofed_dep_new),
    ] {
        assert_eq!(
            live_request_status(path, Some(body), 403, spoof).await?,
            json!({"error": "forbidden"}),
            "disabled owner replay {path}"
        );
    }
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_after_dep
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key IN ('c6-spoof-upd', 'c6-spoof-dep')",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    // Re-enable owner -> replays work again; exact DB counts verified across all ledgers.
    db.execute(
        "UPDATE actor SET disabled_at = NULL WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(live_request(&i1_upd_path, Some(&upd1_req)).await?, upd1);
    assert_eq!(live_request(&i1_dep_path, Some(&dep1_req)).await?, dep1);

    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_after_dep
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM scope_version WHERE issue_id = $1",
            &[&i1_id],
        )
        .await?
        .get::<_, i64>(0),
        3
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM domain_event WHERE issue_id = $1",
            &[&i1_id],
        )
        .await?
        .get::<_, i64>(0),
        5
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_after_dep
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue_dependency", &[])
            .await?
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM assignment", &[])
            .await?
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM review", &[])
            .await?
            .get::<_, i64>(0),
        0
    );

    Ok(())
}
