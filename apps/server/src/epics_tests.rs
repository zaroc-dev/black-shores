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
async fn pc02b_01_create_list_epics_migration_and_board() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_empty_workspace_db("test_pc02b_01", &_db_lock).await?;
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
    assert_eq!(versions, (1..=crate::LATEST_MIGRATION).collect::<Vec<_>>());

    // Create a project with zero issues.
    let proj = post(
        "projects",
        json!({
            "idempotencyKey": "p-epics-1",
            "expectedVersion": 0,
            "key": "PLAN",
            "name": "Planning"
        }),
    )
    .await;
    let pid = proj["project"]["id"].as_str().unwrap().to_owned();
    assert_eq!(proj["project"]["version"], 1);

    // GET /api/projects/{key}/epics works with zero issues and returns empty array.
    let empty_epics = get("projects/PLAN/epics").await;
    assert_eq!(empty_epics["project"], proj["project"]);
    assert_eq!(empty_epics["epics"], json!([]));

    // Board retains existing fields and adds empty epics array.
    let empty_board = get("projects/PLAN/board").await;
    assert_eq!(empty_board["project"], proj["project"]);
    assert_eq!(empty_board["epics"], json!([]));
    assert_eq!(empty_board["issues"], json!([]));
    assert!(empty_board["profiles"].is_array());
    assert_eq!(empty_board["profiles"], json!([]));

    // Missing project returns 404.
    assert_eq!(
        call("projects/NOPE/epics", Value::Null, 404).await,
        json!({"error": "not_found"})
    );

    // Concurrent duplicate epic create replays identical receipt and consumes project version once.
    let create_req = json!({
        "idempotencyKey": "e-create-1",
        "expectedVersion": 1,
        "title": "  Foundation Epic  "
    });
    let (a, b) = tokio::join!(
        post("projects/PLAN/epics", create_req.clone()),
        post("projects/PLAN/epics", create_req.clone())
    );
    assert_eq!(a, b);
    let e1 = &a["epic"];
    let e1_id = e1["id"].as_str().unwrap();
    assert!(!e1_id.is_empty());
    assert_eq!(e1["projectKey"], "PLAN");
    assert_eq!(e1["title"], "Foundation Epic");
    assert_eq!(e1["description"], "");
    assert_eq!(e1["position"].as_f64(), Some(1.0));
    assert_eq!(e1["version"], 1);
    assert_eq!(a["project"]["version"], 2);
    assert_eq!(get("projects/PLAN").await["version"], 2);

    // Second epic with explicit description allocates next position atomically.
    let second = post(
        "projects/PLAN/epics",
        json!({
            "idempotencyKey": "e-create-2",
            "expectedVersion": 2,
            "title": "Second Epic",
            "description": "Details here"
        }),
    )
    .await;
    let e2 = &second["epic"];
    assert_eq!(e2["description"], "Details here");
    assert_eq!(e2["position"].as_f64(), Some(2.0));
    assert_eq!(e2["version"], 1);
    assert_eq!(second["project"]["version"], 3);

    // List and board both expose epics sorted by position, id.
    let listed = get("projects/PLAN/epics").await;
    assert_eq!(listed["project"], second["project"]);
    assert_eq!(listed["epics"], json!([e1, e2]));

    let board = get("projects/PLAN/board").await;
    assert_eq!(board["epics"], json!([e1, e2]));

    // Verify planning_event rows (project + epic), receipt, and zero dummy issues/domain_events.
    let proj_events: Vec<(i32, String)> = db
        .query(
            "SELECT version, kind FROM planning_event
             WHERE aggregate_kind = 'project' AND aggregate_id = $1 ORDER BY version",
            &[&pid],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        proj_events,
        vec![
            (1, "project.created".to_owned()),
            (2, "project.epic_created".to_owned()),
            (3, "project.epic_created".to_owned()),
        ]
    );
    let epic_events: Vec<(i32, String, String)> = db
        .query(
            "SELECT version, kind, correlation_id FROM planning_event
             WHERE aggregate_kind = 'epic' AND aggregate_id = $1 ORDER BY version",
            &[&e1_id],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        epic_events,
        vec![(1, "epic.created".to_owned(), "e-create-1".to_owned())]
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM command_receipt WHERE idempotency_key = 'e-create-1'",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        1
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

    // Archived project remains readable via GET /api/projects/{key}/epics.
    let archived = post(
        "projects/PLAN/archive",
        json!({"idempotencyKey": "p-arch-1", "expectedVersion": 3}),
    )
    .await;
    let listed_archived = get("projects/PLAN/epics").await;
    assert_eq!(listed_archived["project"], archived["project"]);
    assert_eq!(listed_archived["epics"], json!([e1, e2]));

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_02_update_delete_epics_validation_replay_and_archive() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02b_02", &_db_lock).await?;
    let db = connect().await?;

    // Create two clean projects for cross-target conflict tests.
    let p1 = post(
        "projects",
        json!({"idempotencyKey": "p-e2-1", "expectedVersion": 0, "key": "EP1", "name": "Epics One"}),
    )
    .await;
    assert_eq!(p1["project"]["version"], 1);
    let _p2 = post(
        "projects",
        json!({"idempotencyKey": "p-e2-2", "expectedVersion": 0, "key": "EP2", "name": "Epics Two"}),
    )
    .await;

    // Validation bounds & unknown fields on epic.create.
    let over_title = "é".repeat(201);
    let over_desc = "é".repeat(20_001);
    let over_idem = "k".repeat(201);
    for (idx, body) in [
        json!({"idempotencyKey": "ec-b1", "expectedVersion": 1, "title": ""}),
        json!({"idempotencyKey": "ec-b2", "expectedVersion": 1, "title": "   \t\n"}),
        json!({"idempotencyKey": "ec-b3", "expectedVersion": 1, "title": over_title}),
        json!({"idempotencyKey": "ec-b4", "expectedVersion": 1, "title": "Ok", "description": over_desc}),
        json!({"idempotencyKey": "ec-b5", "expectedVersion": 1, "title": "Ok", "description": null}),
        json!({"idempotencyKey": "ec-b6", "expectedVersion": 1, "title": "Ok", "actor": "owner"}),
        json!({"idempotencyKey": "ec-b7", "expectedVersion": 1, "title": "Ok", "role": "admin"}),
        json!({"idempotencyKey": "ec-b8", "expectedVersion": 1, "title": "Ok", "position": 99}),
        json!({"idempotencyKey": "   ", "expectedVersion": 1, "title": "Ok"}),
        json!({"idempotencyKey": over_idem, "expectedVersion": 1, "title": "Ok"}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call("projects/EP1/epics", body, 400).await,
            json!({"error": "invalid_input"}),
            "create invalid case {idx}"
        );
    }
    let long_proj_epics = format!("projects/{}/epics", "A".repeat(201));
    assert_eq!(
        call(
            &long_proj_epics,
            json!({"idempotencyKey": "ec-long-target", "expectedVersion": 1, "title": "Ok"}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "projects/NOPE/epics",
            json!({"idempotencyKey": "ec-miss", "expectedVersion": 1, "title": "Ok"}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            "projects/EP1/epics",
            json!({"idempotencyKey": "ec-stale", "expectedVersion": 9, "title": "Ok"}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 1})
    );

    // Exact Unicode boundary lengths accepted on create.
    let exact_200_title = "é".repeat(200);
    let exact_20k_desc = "é".repeat(20_000);
    let create_req = json!({
        "idempotencyKey": "ec-ok-1",
        "expectedVersion": 1,
        "title": format!("  {exact_200_title}  ")
    });
    let created = post("projects/EP1/epics", create_req.clone()).await;
    let epic_id = created["epic"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["epic"]["title"].as_str().unwrap().chars().count(),
        200
    );
    assert_eq!(created["epic"]["version"], 1);
    assert_eq!(created["project"]["version"], 2);

    // Reordered JSON replays; omitted vs explicit empty description, target, or version conflicts.
    let reordered_create = format!(
        r#"{{"title":"  {exact_200_title}  ","expectedVersion":1,"idempotencyKey":"ec-ok-1"}}"#
    );
    assert_eq!(
        post_raw("projects/EP1/epics", &reordered_create, 200).await,
        created
    );
    assert_eq!(
        call(
            "projects/EP1/epics",
            json!({
                "idempotencyKey": "ec-ok-1",
                "expectedVersion": 1,
                "title": format!("  {exact_200_title}  "),
                "description": ""
            }),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        call("projects/EP2/epics", create_req.clone(), 409).await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        call(
            "projects/EP1/epics",
            json!({
                "idempotencyKey": "ec-ok-1",
                "expectedVersion": 2,
                "title": format!("  {exact_200_title}  ")
            }),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );

    // Second epic on EP1 to test cross-target update conflicts and archive guards.
    let created2 = post(
        "projects/EP1/epics",
        json!({
            "idempotencyKey": "ec-ok-2",
            "expectedVersion": 2,
            "title": "Keep Me",
            "description": exact_20k_desc
        }),
    )
    .await;
    let epic2_id = created2["epic"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        created2["epic"]["description"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        20_000
    );
    assert_eq!(created2["project"]["version"], 3);

    // POST /api/epics/{id}/update validation, missing, stale, and success.
    let upd_path = format!("epics/{epic_id}/update");
    for (idx, body) in [
        json!({"idempotencyKey": "eu-b1", "expectedVersion": 1, "title": "No Desc"}),
        json!({"idempotencyKey": "eu-b2", "expectedVersion": 1, "title": "Null Desc", "description": null}),
        json!({"idempotencyKey": "eu-b3", "expectedVersion": 1, "title": "   ", "description": ""}),
        json!({"idempotencyKey": "eu-b4", "expectedVersion": 1, "title": over_title, "description": ""}),
        json!({"idempotencyKey": "eu-b5", "expectedVersion": 1, "title": "Ok", "description": over_desc}),
        json!({"idempotencyKey": "eu-b6", "expectedVersion": 1, "title": "Ok", "description": "", "actor": "owner"}),
        json!({"idempotencyKey": "eu-b7", "expectedVersion": 1, "title": "Ok", "description": "", "role": "admin"}),
        json!({"idempotencyKey": "eu-b8", "expectedVersion": 1, "title": "Ok", "description": "", "extra": true}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&upd_path, body, 400).await,
            json!({"error": "invalid_input"}),
            "update invalid case {idx}"
        );
    }
    let long_epic_upd = format!("epics/{}/update", "e".repeat(201));
    assert_eq!(
        call(
            &long_epic_upd,
            json!({"idempotencyKey": "eu-long", "expectedVersion": 1, "title": "Ok", "description": ""}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "epics/missing-epic/update",
            json!({"idempotencyKey": "eu-miss", "expectedVersion": 1, "title": "Ok", "description": ""}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );

    let upd1_req = json!({
        "idempotencyKey": "eu-1",
        "expectedVersion": 1,
        "title": "  Renamed Epic  ",
        "description": "Updated body"
    });
    let updated1 = post(&upd_path, upd1_req.clone()).await;
    assert_eq!(updated1["epic"]["id"], epic_id);
    assert_eq!(updated1["epic"]["projectKey"], "EP1");
    assert_eq!(updated1["epic"]["title"], "Renamed Epic");
    assert_eq!(updated1["epic"]["description"], "Updated body");
    assert_eq!(updated1["epic"]["position"], created["epic"]["position"]);
    assert_eq!(updated1["epic"]["version"], 2);
    // Project version did NOT increment on epic update.
    assert_eq!(get("projects/EP1").await["version"], 3);

    // Stale version rejected with currentVersion and zero extra events.
    assert_eq!(
        call(
            &upd_path,
            json!({
                "idempotencyKey": "eu-stale",
                "expectedVersion": 1,
                "title": "Stale",
                "description": ""
            }),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 2})
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM planning_event WHERE aggregate_kind = 'epic' AND aggregate_id = $1",
            &[&epic_id],
        )
        .await?
        .get::<_, i64>(0),
        2
    );

    // Second update advances to version 3; replaying update #1 returns ORIGINAL version 2 receipt.
    let updated2 = post(
        &upd_path,
        json!({
            "idempotencyKey": "eu-2",
            "expectedVersion": 2,
            "title": "Third Title",
            "description": ""
        }),
    )
    .await;
    assert_eq!(updated2["epic"]["version"], 3);
    assert_eq!(post(&upd_path, upd1_req.clone()).await, updated1);
    let reordered_upd1 = r#"{"description":"Updated body","title":"  Renamed Epic  ","expectedVersion":1,"idempotencyKey":"eu-1"}"#;
    assert_eq!(post_raw(&upd_path, reordered_upd1, 200).await, updated1);
    // Same key on different epic target or modified body -> 409 idempotency_conflict.
    assert_eq!(
        call(&format!("epics/{epic2_id}/update"), upd1_req.clone(), 409).await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        call(
            &upd_path,
            json!({
                "idempotencyKey": "eu-1",
                "expectedVersion": 1,
                "title": "Other",
                "description": "Updated body"
            }),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );

    // POST /api/epics/{id}/delete validation, missing, stale, and tombstone deletion.
    let del_path = format!("epics/{epic_id}/delete");
    assert_eq!(
        call(
            &del_path,
            json!({"idempotencyKey": "ed-extra", "expectedVersion": 3, "actor": "owner"}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    let long_epic_del = format!("epics/{}/delete", "d".repeat(201));
    assert_eq!(
        call(
            &long_epic_del,
            json!({"idempotencyKey": "ed-long", "expectedVersion": 3}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "epics/missing-epic/delete",
            json!({"idempotencyKey": "ed-miss", "expectedVersion": 1}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            &del_path,
            json!({"idempotencyKey": "ed-stale", "expectedVersion": 2}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 3})
    );

    let del_req = json!({"idempotencyKey": "ed-1", "expectedVersion": 3});
    let deleted = post(&del_path, del_req.clone()).await;
    assert_eq!(deleted, json!({"deletedEpicId": epic_id, "version": 4}));
    assert_eq!(get("projects/EP1").await["version"], 3);
    assert_eq!(
        get("projects/EP1/epics").await["epics"],
        json!([created2["epic"]])
    );
    assert_eq!(
        get("projects/EP1/board").await["epics"],
        json!([created2["epic"]])
    );

    // Immutable tombstone planning_event retained after epic row deletion.
    let epic_events: Vec<(i32, String)> = db
        .query(
            "SELECT version, kind FROM planning_event
             WHERE aggregate_kind = 'epic' AND aggregate_id = $1 ORDER BY version",
            &[&epic_id],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        epic_events,
        vec![
            (1, "epic.created".to_owned()),
            (2, "epic.updated".to_owned()),
            (3, "epic.updated".to_owned()),
            (4, "epic.deleted".to_owned()),
        ]
    );
    assert!(
        db.execute(
            "DELETE FROM planning_event WHERE aggregate_kind = 'epic' AND aggregate_id = $1",
            &[&epic_id],
        )
        .await
        .is_err()
    );

    // Replays of create, update, and delete STILL return ORIGINAL receipts after deletion.
    assert_eq!(
        post("projects/EP1/epics", create_req.clone()).await,
        created
    );
    assert_eq!(post(&upd_path, upd1_req.clone()).await, updated1);
    assert_eq!(post(&del_path, del_req.clone()).await, deleted);
    let reordered_del = r#"{"expectedVersion":3,"idempotencyKey":"ed-1"}"#;
    assert_eq!(post_raw(&del_path, reordered_del, 200).await, deleted);
    // Delete key conflict on different target or version -> 409 idempotency_conflict.
    assert_eq!(
        call(&format!("epics/{epic2_id}/delete"), del_req.clone(), 409).await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(
        call(
            &del_path,
            json!({"idempotencyKey": "ed-1", "expectedVersion": 4}),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );
    // New mutations targeting deleted epic return 404 not_found.
    assert_eq!(
        call(
            &upd_path,
            json!({"idempotencyKey": "eu-after-del", "expectedVersion": 4, "title": "Gone", "description": ""}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            &del_path,
            json!({"idempotencyKey": "ed-after-del", "expectedVersion": 4}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );

    // Archive project -> epic create/update/delete reject 409 archived_project; replays still work.
    post(
        "projects/EP1/archive",
        json!({"idempotencyKey": "arch-ep1", "expectedVersion": 3}),
    )
    .await;
    let events_before_arch_muts: i64 = db
        .query_one("SELECT count(*) FROM planning_event", &[])
        .await?
        .get(0);
    let receipts_before_arch_muts: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            "projects/EP1/epics",
            json!({"idempotencyKey": "ec-arch", "expectedVersion": 4, "title": "Blocked"}),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(
        call(
            &format!("epics/{epic2_id}/update"),
            json!({"idempotencyKey": "eu-arch", "expectedVersion": 1, "title": "Blocked", "description": ""}),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(
        call(
            &format!("epics/{epic2_id}/delete"),
            json!({"idempotencyKey": "ed-arch", "expectedVersion": 1}),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get::<_, i64>(0),
        events_before_arch_muts
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        receipts_before_arch_muts
    );
    // Replay still succeeds after archive.
    assert_eq!(
        post("projects/EP1/epics", create_req.clone()).await,
        created
    );
    assert_eq!(post(&del_path, del_req.clone()).await, deleted);

    // Disabled owner is checked BEFORE receipt replay and on reads.
    db.execute(
        "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(
        call("projects/EP1/epics", Value::Null, 403).await,
        json!({"error": "forbidden"})
    );
    assert_eq!(
        call("projects/EP1/epics", create_req.clone(), 403).await,
        json!({"error": "forbidden"})
    );
    assert_eq!(
        call(&upd_path, upd1_req, 403).await,
        json!({"error": "forbidden"})
    );
    assert_eq!(
        call(&del_path, del_req.clone(), 403).await,
        json!({"error": "forbidden"})
    );
    db.execute(
        "UPDATE actor SET disabled_at = NULL WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(post(&del_path, del_req).await, deleted);

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_03_root_issue_epic_create_and_reassign() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02b_03", &_db_lock).await?;
    fake::drain().await?;
    let db = connect().await?;

    // Create two epics in WEB and one in SHOP.
    let e1 = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t3-e1", "expectedVersion": 1, "title": "Web Alpha"}),
    )
    .await["epic"]
        .clone();
    let e1_id = e1["id"].as_str().unwrap().to_owned();
    let e2 = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t3-e2", "expectedVersion": 2, "title": "Web Beta"}),
    )
    .await["epic"]
        .clone();
    let e2_id = e2["id"].as_str().unwrap().to_owned();
    let shop_e = post(
        "projects/SHOP/epics",
        json!({"idempotencyKey": "t3-se1", "expectedVersion": 1, "title": "Shop Epic"}),
    )
    .await["epic"]
        .clone();
    let shop_e_id = shop_e["id"].as_str().unwrap().to_owned();

    // Root default has no epic; explicit null is allowed and hashes distinctly from omitted.
    let root_omitted = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t3-i-omit", "expectedVersion": 3, "title": "Root Omitted"}),
    )
    .await;
    assert_eq!(root_omitted["issue"]["epicId"], Value::Null);
    assert_eq!(root_omitted["issue"]["epic"], Value::Null);
    assert_eq!(get("projects/WEB").await["version"], 4);

    let explicit_null_req = json!({
        "idempotencyKey": "t3-i-null",
        "expectedVersion": 4,
        "title": "Root Explicit Null",
        "epicId": null
    });
    let root_null = post("projects/WEB/issues", explicit_null_req).await;
    assert_eq!(root_null["issue"]["epicId"], Value::Null);
    assert_eq!(root_null["issue"]["epic"], Value::Null);
    assert_eq!(
        call(
            "projects/WEB/issues",
            json!({
                "idempotencyKey": "t3-i-null",
                "expectedVersion": 4,
                "title": "Root Explicit Null"
            }),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );
    assert_eq!(get("projects/WEB").await["version"], 5);

    // Reject unknown, cross-project, and >200-byte epicId atomically on create.
    let issues_before: i64 = db
        .query_one("SELECT count(*) FROM issue", &[])
        .await?
        .get(0);
    let pe_before: i64 = db
        .query_one("SELECT count(*) FROM planning_event", &[])
        .await?
        .get(0);
    for (idx, bad_epic) in [
        "nonexistent-epic".to_owned(),
        shop_e_id.clone(),
        "x".repeat(201),
        "".to_owned(),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(
                "projects/WEB/issues",
                json!({
                    "idempotencyKey": format!("t3-bad-e-{idx}"),
                    "expectedVersion": 5,
                    "title": "Should Fail",
                    "epicId": bad_epic
                }),
                400,
            )
            .await,
            json!({"error": "invalid_input"}),
            "bad root epic create case {idx}"
        );
    }
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get::<_, i64>(0),
        issues_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get::<_, i64>(0),
        pe_before
    );
    assert_eq!(get("projects/WEB").await["version"], 5);

    // Create root issue with valid same-project epicId.
    let with_epic = post(
        "projects/WEB/issues",
        json!({
            "idempotencyKey": "t3-i-e1",
            "expectedVersion": 5,
            "title": "Root In Alpha",
            "epicId": e1_id
        }),
    )
    .await;
    let issue_id = with_epic["issue"]["id"].as_str().unwrap().to_owned();
    let initial_scope_id = with_epic["issue"]["scopeId"].as_str().unwrap().to_owned();
    let initial_digest: Vec<u8> = db
        .query_one(
            "SELECT digest FROM scope_version WHERE id = $1",
            &[&initial_scope_id],
        )
        .await?
        .get(0);
    assert_eq!(with_epic["issue"]["epicId"], e1_id);
    assert_eq!(
        with_epic["issue"]["epic"],
        json!({"id": e1_id, "title": "Web Alpha"})
    );
    assert_eq!(get("projects/WEB").await["version"], 6);
    assert_eq!(get(&format!("issues/{issue_id}")).await, with_epic["issue"]);
    let board = get("projects/WEB/board").await;
    let board_issue = board["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == issue_id)
        .unwrap();
    assert_eq!(board_issue, &with_epic["issue"]);

    // DB same-project composite FK rejects cross-project epic_id directly.
    assert!(
        db.execute(
            "UPDATE issue SET epic_id = $1 WHERE id = $2",
            &[&shop_e_id, &issue_id],
        )
        .await
        .is_err()
    );

    // POST /api/issues/{id}/epic validation: omitted epicId, unknown fields, bounds, missing, unknown/cross-project epic, stale version.
    let epic_path = format!("issues/{issue_id}/epic");
    for (idx, body) in [
        json!({"idempotencyKey": "ie-b1", "expectedVersion": 1}),
        json!({"idempotencyKey": "ie-b2", "expectedVersion": 1, "epicId": e2_id, "actor": "owner"}),
        json!({"idempotencyKey": "ie-b3", "expectedVersion": 1, "epicId": e2_id, "role": "admin"}),
        json!({"idempotencyKey": "ie-b4", "expectedVersion": 1, "epicId": "x".repeat(201)}),
        json!({"idempotencyKey": "ie-b5", "expectedVersion": 1, "epicId": "unknown-epic"}),
        json!({"idempotencyKey": "ie-b6", "expectedVersion": 1, "epicId": shop_e_id}),
        json!({"idempotencyKey": "ie-b7", "expectedVersion": 1, "epicId": 123}),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(&epic_path, body, 400).await,
            json!({"error": "invalid_input"}),
            "issue epic invalid case {idx}"
        );
    }
    assert_eq!(
        call(
            &format!("issues/{}/epic", "i".repeat(201)),
            json!({"idempotencyKey": "ie-long", "expectedVersion": 1, "epicId": null}),
            400,
        )
        .await,
        json!({"error": "invalid_input"})
    );
    assert_eq!(
        call(
            "issues/missing-issue/epic",
            json!({"idempotencyKey": "ie-miss", "expectedVersion": 1, "epicId": null}),
            404,
        )
        .await,
        json!({"error": "not_found"})
    );
    assert_eq!(
        call(
            &epic_path,
            json!({"idempotencyKey": "ie-stale", "expectedVersion": 9, "epicId": e2_id}),
            409,
        )
        .await,
        json!({"error": "stale_version", "currentVersion": 1})
    );

    // Reassign root issue to e2 -> version 2, domain_event recorded, scope/digest unchanged.
    let reassign_req = json!({
        "idempotencyKey": "ie-to-e2",
        "expectedVersion": 1,
        "epicId": e2_id
    });
    let reassigned = post(&epic_path, reassign_req.clone()).await;
    assert_eq!(reassigned["issue"]["version"], 2);
    assert_eq!(reassigned["issue"]["epicId"], e2_id);
    assert_eq!(
        reassigned["issue"]["epic"],
        json!({"id": e2_id, "title": "Web Beta"})
    );
    assert_eq!(reassigned["issue"]["scopeId"], initial_scope_id);
    assert_eq!(reassigned["affectedIssues"], json!([]));

    // Same-value metadata command increments version deterministically without scope change.
    let same_val = post(
        &epic_path,
        json!({"idempotencyKey": "ie-same-e2", "expectedVersion": 2, "epicId": e2_id}),
    )
    .await;
    assert_eq!(same_val["issue"]["version"], 3);
    assert_eq!(same_val["issue"]["epicId"], e2_id);
    assert_eq!(same_val["issue"]["scopeId"], initial_scope_id);

    // Removal (epicId: null) clears membership and increments version.
    let removed = post(
        &epic_path,
        json!({"idempotencyKey": "ie-clear", "expectedVersion": 3, "epicId": null}),
    )
    .await;
    assert_eq!(removed["issue"]["version"], 4);
    assert_eq!(removed["issue"]["epicId"], Value::Null);
    assert_eq!(removed["issue"]["epic"], Value::Null);
    assert_eq!(removed["issue"]["scopeId"], initial_scope_id);
    assert_eq!(removed["affectedIssues"], json!([]));

    // Scope count and digest completely unchanged; domain_event rows recorded for each step.
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM scope_version WHERE issue_id = $1",
            &[&issue_id],
        )
        .await?
        .get::<_, i64>(0),
        1
    );
    let digest_after: Vec<u8> = db
        .query_one(
            "SELECT digest FROM scope_version WHERE id = $1",
            &[&initial_scope_id],
        )
        .await?
        .get(0);
    assert_eq!(digest_after, initial_digest);
    let events: Vec<(i32, String)> = db
        .query(
            "SELECT version, kind FROM domain_event WHERE issue_id = $1 ORDER BY version",
            &[&issue_id],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        events,
        vec![
            (1, "issue.created".to_owned()),
            (2, "issue.epic_changed".to_owned()),
            (3, "issue.epic_changed".to_owned()),
            (4, "issue.epic_changed".to_owned()),
        ]
    );

    // Replaying earlier reassign receipt (including reordered JSON) returns original v2 result; conflict on changed body/target.
    assert_eq!(post(&epic_path, reassign_req).await, reassigned);
    let reordered_ie =
        format!(r#"{{"epicId":"{e2_id}","expectedVersion":1,"idempotencyKey":"ie-to-e2"}}"#);
    assert_eq!(post_raw(&epic_path, &reordered_ie, 200).await, reassigned);
    assert_eq!(
        call(
            &epic_path,
            json!({"idempotencyKey": "ie-to-e2", "expectedVersion": 1, "epicId": null}),
            409,
        )
        .await,
        json!({"error": "idempotency_conflict"})
    );

    // Existing review/approval/scope on dashboard stays untouched when assigning an epic.
    let dash_artifacts = get("issues/dashboard/artifacts").await;
    let rev_id = dash_artifacts["artifacts"][0]["revisions"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let dash_before = post(
        "issues/dashboard/reviews",
        json!({"idempotencyKey": "t3-dash-acc", "expectedVersion": 2, "revisionId": rev_id, "verdict": "accept"}),
    )
    .await["issue"]
        .clone();
    let dash_epic = post(
        "issues/dashboard/epic",
        json!({"idempotencyKey": "t3-dash-epic", "expectedVersion": 3, "epicId": e1_id}),
    )
    .await;
    assert_eq!(dash_epic["issue"]["epicId"], e1_id);
    assert_eq!(dash_epic["issue"]["scopeId"], dash_before["scopeId"]);
    assert_eq!(dash_epic["issue"]["status"], "in_review");
    let rev_after = get(&format!("revisions/{rev_id}")).await;
    assert_eq!(rev_after["verdict"], "accept");

    // Archived project blocks new POST /api/issues/{id}/epic, while historical receipt still replays.
    post(
        "projects/WEB/archive",
        json!({"idempotencyKey": "t3-arch-web", "expectedVersion": 6}),
    )
    .await;
    assert_eq!(
        call(
            &epic_path,
            json!({"idempotencyKey": "ie-archived", "expectedVersion": 4, "epicId": e1_id}),
            409,
        )
        .await,
        json!({"error": "archived_project"})
    );
    assert_eq!(
        post(
            "issues/dashboard/epic",
            json!({"idempotencyKey": "t3-dash-epic", "expectedVersion": 3, "epicId": e1_id}),
        )
        .await,
        dash_epic
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_04_child_inheritance_guards_and_rename_identity() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02b_04", &_db_lock).await?;
    let db = connect().await?;

    let e1 = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t4-e1", "expectedVersion": 1, "title": "Alpha"}),
    )
    .await["epic"]
        .clone();
    let e1_id = e1["id"].as_str().unwrap().to_owned();
    let e2 = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t4-e2", "expectedVersion": 2, "title": "Beta"}),
    )
    .await["epic"]
        .clone();
    let e2_id = e2["id"].as_str().unwrap().to_owned();
    let shop_e_id = post(
        "projects/SHOP/epics",
        json!({"idempotencyKey": "t4-se", "expectedVersion": 1, "title": "Shop Only"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Two root issues: one in e1, one without an epic.
    let root_e1 = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t4-r1", "expectedVersion": 3, "title": "Root Alpha", "epicId": e1_id}),
    )
    .await["issue"]
        .clone();
    let root_e1_id = root_e1["id"].as_str().unwrap().to_owned();

    let root_none = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t4-r0", "expectedVersion": 4, "title": "Root None"}),
    )
    .await["issue"]
        .clone();
    let root_none_id = root_none["id"].as_str().unwrap().to_owned();

    // Child under root_e1: omitted epicId inherits e1; explicit matching epicId succeeds; explicit null or mismatched rejected.
    let child_omitted = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t4-c1", "expectedVersion": 5, "title": "Child Omitted", "parentId": root_e1_id}),
    )
    .await["issue"]
        .clone();
    let c1_id = child_omitted["id"].as_str().unwrap().to_owned();
    assert_eq!(child_omitted["epicId"], e1_id);
    assert_eq!(
        child_omitted["epic"],
        json!({"id": e1_id, "title": "Alpha"})
    );

    let child_matching = post(
        "projects/WEB/issues",
        json!({
            "idempotencyKey": "t4-c2",
            "expectedVersion": 6,
            "title": "Child Matching",
            "parentId": root_e1_id,
            "epicId": e1_id
        }),
    )
    .await["issue"]
        .clone();
    let c2_id = child_matching["id"].as_str().unwrap().to_owned();
    assert_eq!(child_matching["epicId"], e1_id);
    assert_eq!(
        child_matching["epic"],
        json!({"id": e1_id, "title": "Alpha"})
    );

    // Reject explicit null on child when root has epic, mismatched epic, cross-project epic, unknown epic, grandchild, cross-project parent.
    let issues_before: i64 = db
        .query_one("SELECT count(*) FROM issue", &[])
        .await?
        .get(0);
    for (idx, (path, body)) in [
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-1", "expectedVersion": 7, "title": "Explicit Null Child", "parentId": root_e1_id, "epicId": null}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-2", "expectedVersion": 7, "title": "Wrong Epic Child", "parentId": root_e1_id, "epicId": e2_id}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-3", "expectedVersion": 7, "title": "Cross Epic Child", "parentId": root_e1_id, "epicId": shop_e_id}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-4", "expectedVersion": 7, "title": "Unknown Epic Child", "parentId": root_e1_id, "epicId": "no-such-epic"}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-5", "expectedVersion": 7, "title": "Grandchild Omit", "parentId": c1_id}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-6", "expectedVersion": 7, "title": "Grandchild Match", "parentId": c1_id, "epicId": e1_id}),
        ),
        (
            "projects/SHOP/issues",
            json!({"idempotencyKey": "t4-bad-7", "expectedVersion": 2, "title": "Cross Project Parent", "parentId": root_e1_id}),
        ),
        (
            "projects/WEB/issues",
            json!({"idempotencyKey": "t4-bad-8", "expectedVersion": 7, "title": "Independent Child Epic", "parentId": root_none_id, "epicId": e1_id}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            call(path, body, 400).await,
            json!({"error": "invalid_input"}),
            "child reject case {idx}"
        );
    }
    assert_eq!(
        db.query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get::<_, i64>(0),
        issues_before
    );
    assert_eq!(get("projects/WEB").await["version"], 7);

    // Child under root_none: omitted and explicit null both succeed with null effective epic.
    let c_none_omit = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t4-cn1", "expectedVersion": 7, "title": "Child None Omit", "parentId": root_none_id}),
    )
    .await["issue"]
        .clone();
    assert_eq!(c_none_omit["epicId"], Value::Null);
    assert_eq!(c_none_omit["epic"], Value::Null);

    let c_none_null = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t4-cn2", "expectedVersion": 8, "title": "Child None Null", "parentId": root_none_id, "epicId": null}),
    )
    .await["issue"]
        .clone();
    assert_eq!(c_none_null["epicId"], Value::Null);
    assert_eq!(c_none_null["epic"], Value::Null);

    // Actual stored DB epic_id on ALL children is NULL, and DB CHECK constraint forbids non-null child epic_id.
    for cid in [&c1_id, &c2_id] {
        let stored: Option<String> = db
            .query_one("SELECT epic_id FROM issue WHERE id = $1", &[cid])
            .await?
            .get(0);
        assert_eq!(stored, None, "child {cid} must store NULL epic_id in DB");
    }
    assert!(
        db.execute(
            "UPDATE issue SET epic_id = $1 WHERE id = $2",
            &[&e1_id, &c1_id],
        )
        .await
        .is_err()
    );

    // POST /api/issues/{child}/epic rejects targeting a child (root-only).
    for (idx, epic_val) in [json!(e2_id), Value::Null].into_iter().enumerate() {
        assert_eq!(
            call(
                &format!("issues/{c1_id}/epic"),
                json!({"idempotencyKey": format!("t4-child-target-{idx}"), "expectedVersion": 1, "epicId": epic_val}),
                400,
            )
            .await,
            json!({"error": "invalid_input"}),
            "child target reject {idx}"
        );
    }
    assert_eq!(get(&format!("issues/{c1_id}")).await["version"], 1);

    // Record scopes and digests of root_e1, c1, c2 before reassignment and rename.
    let mut expected_child_ids = vec![c1_id.clone(), c2_id.clone()];
    expected_child_ids.sort();
    let scopes_before: Vec<(String, String, Vec<u8>)> = {
        let mut out = Vec::new();
        for id in [&root_e1_id, &c1_id, &c2_id] {
            let row = db
                .query_one(
                    "SELECT i.current_scope_id, s.digest
                     FROM issue i JOIN scope_version s ON s.id = i.current_scope_id
                     WHERE i.id = $1",
                    &[id],
                )
                .await?;
            out.push((id.clone(), row.get(0), row.get(1)));
        }
        out
    };

    // Reassign root_e1 -> e2: root and both children increment versions, emit domain_events, and appear deterministically.
    let moved = post(
        &format!("issues/{root_e1_id}/epic"),
        json!({"idempotencyKey": "t4-move-e2", "expectedVersion": 1, "epicId": e2_id}),
    )
    .await;
    assert_eq!(moved["issue"]["id"], root_e1_id);
    assert_eq!(moved["issue"]["version"], 2);
    assert_eq!(moved["issue"]["epicId"], e2_id);
    assert_eq!(
        moved["issue"]["epic"],
        json!({"id": e2_id, "title": "Beta"})
    );
    let affected = moved["affectedIssues"].as_array().unwrap();
    let affected_ids: Vec<String> = affected
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(affected_ids, expected_child_ids);
    for child in affected {
        assert_eq!(child["version"], 2);
        assert_eq!(child["epicId"], e2_id);
        assert_eq!(child["epic"], json!({"id": e2_id, "title": "Beta"}));
    }
    // DB child epic_id remains NULL after reassignment.
    for cid in [&c1_id, &c2_id] {
        let stored: Option<String> = db
            .query_one("SELECT epic_id FROM issue WHERE id = $1", &[cid])
            .await?
            .get(0);
        assert_eq!(stored, None);
    }

    // Rename e2 -> stable ID, effective epic.title updates on root + children, NO scope/version changes on issues.
    let renamed = post(
        &format!("epics/{e2_id}/update"),
        json!({"idempotencyKey": "t4-rename-e2", "expectedVersion": 1, "title": "Beta Renamed", "description": "Still same ID"}),
    )
    .await;
    assert_eq!(renamed["epic"]["id"], e2_id);
    assert_eq!(renamed["epic"]["version"], 2);
    for id in [&root_e1_id, &c1_id, &c2_id] {
        let dto = get(&format!("issues/{id}")).await;
        assert_eq!(dto["version"], 2);
        assert_eq!(dto["epicId"], e2_id);
        assert_eq!(dto["epic"], json!({"id": e2_id, "title": "Beta Renamed"}));
    }

    // Remove epic from root_e1 -> root and both children advance to version 3 with null effective epic.
    let cleared = post(
        &format!("issues/{root_e1_id}/epic"),
        json!({"idempotencyKey": "t4-clear", "expectedVersion": 2, "epicId": null}),
    )
    .await;
    assert_eq!(cleared["issue"]["version"], 3);
    assert_eq!(cleared["issue"]["epicId"], Value::Null);
    assert_eq!(cleared["issue"]["epic"], Value::Null);
    let cleared_affected = cleared["affectedIssues"].as_array().unwrap();
    let cleared_ids: Vec<String> = cleared_affected
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(cleared_ids, expected_child_ids);
    for child in cleared_affected {
        assert_eq!(child["version"], 3);
        assert_eq!(child["epicId"], Value::Null);
        assert_eq!(child["epic"], Value::Null);
    }

    // Verify domain_events for root and both children, and unchanged scopes/digests.
    for (id, scope_id, digest) in &scopes_before {
        let events: Vec<(i32, String)> = db
            .query(
                "SELECT version, kind FROM domain_event WHERE issue_id = $1 ORDER BY version",
                &[id],
            )
            .await?
            .into_iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        assert_eq!(
            events,
            vec![
                (1, "issue.created".to_owned()),
                (2, "issue.epic_changed".to_owned()),
                (3, "issue.epic_changed".to_owned()),
            ],
            "events for {id}"
        );
        let scope_count: i64 = db
            .query_one(
                "SELECT count(*) FROM scope_version WHERE issue_id = $1",
                &[id],
            )
            .await?
            .get(0);
        assert_eq!(scope_count, 1);
        let row = db
            .query_one(
                "SELECT i.current_scope_id, s.digest
                 FROM issue i JOIN scope_version s ON s.id = i.current_scope_id
                 WHERE i.id = $1",
                &[id],
            )
            .await?;
        assert_eq!(&row.get::<_, String>(0), scope_id);
        assert_eq!(&row.get::<_, Vec<u8>>(1), digest);
    }

    Ok(())
}

struct RaceABefore {
    project_id: String,
    project_key: String,
    project_version: i32,
    next_issue_number: i32,
    issue_count: i64,
    domain_event_count: i64,
    planning_event_count: i64,
    receipt_count: i64,
}

struct IssueSnapshot {
    id: String,
    stored_epic_id: Option<String>,
    effective_epic_id: Value,
    effective_epic: Value,
    version: i32,
    scope_id: String,
    scope_digest: Vec<u8>,
    scope_count: i64,
    domain_event_count: i64,
}

struct RaceBBefore {
    project_id: String,
    project_key: String,
    project_version: i32,
    next_issue_number: i32,
    root: IssueSnapshot,
    children: Vec<IssueSnapshot>,
    domain_event_count: i64,
    planning_event_count: i64,
    receipt_count: i64,
}

async fn snapshot_race_a(db: &tokio_postgres::Client, project_key: &str) -> Result<RaceABefore> {
    let proj = db
        .query_one(
            "SELECT id::text, version, next_issue_number FROM project WHERE key = $1",
            &[&project_key],
        )
        .await?;
    Ok(RaceABefore {
        project_id: proj.get(0),
        project_key: project_key.to_owned(),
        project_version: proj.get(1),
        next_issue_number: proj.get(2),
        issue_count: db
            .query_one("SELECT count(*) FROM issue", &[])
            .await?
            .get(0),
        domain_event_count: db
            .query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get(0),
        planning_event_count: db
            .query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get(0),
        receipt_count: db
            .query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get(0),
    })
}

async fn assert_race_a_outcome(
    db: &tokio_postgres::Client,
    before: &RaceABefore,
    epic: (&str, &str),
    keys: (&str, &str),
    del_res: (u16, &Value),
    create_res: (u16, &Value),
) -> Result<()> {
    let (epic_id, epic_title) = epic;
    let (del_key, create_key) = keys;
    let (del_status, del_body) = del_res;
    let (cr_status, cr_body) = create_res;

    let proj_after = db
        .query_one(
            "SELECT version, next_issue_number FROM project WHERE id = $1::text::uuid",
            &[&before.project_id],
        )
        .await?;
    let proj_ver_after: i32 = proj_after.get(0);
    let next_num_after: i32 = proj_after.get(1);
    let epic_rows: Vec<i32> = db
        .query("SELECT version FROM epic WHERE id = $1", &[&epic_id])
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    let issues_in_epic: i64 = db
        .query_one("SELECT count(*) FROM issue WHERE epic_id = $1", &[&epic_id])
        .await?
        .get(0);
    let issue_count_after: i64 = db
        .query_one("SELECT count(*) FROM issue", &[])
        .await?
        .get(0);
    let de_after: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let pe_after: i64 = db
        .query_one("SELECT count(*) FROM planning_event", &[])
        .await?
        .get(0);
    let rc_after: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let del_planning: Vec<(String, String, i32, String, String)> = db
        .query(
            "SELECT aggregate_kind, aggregate_id, version, actor_id, kind FROM planning_event
             WHERE correlation_id = $1 ORDER BY event_id",
            &[&del_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
        .collect();
    let create_planning: Vec<(String, String, i32, String, String)> = db
        .query(
            "SELECT aggregate_kind, aggregate_id, version, actor_id, kind FROM planning_event
             WHERE correlation_id = $1 ORDER BY event_id",
            &[&create_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
        .collect();
    let tomb_count: i64 = db
        .query_one(
            "SELECT count(*) FROM planning_event
             WHERE aggregate_kind = 'epic' AND aggregate_id = $1 AND kind = 'epic.deleted'",
            &[&epic_id],
        )
        .await?
        .get(0);
    let del_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result FROM command_receipt
             WHERE idempotency_key = $1",
            &[&del_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    let create_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result FROM command_receipt
             WHERE idempotency_key = $1",
            &[&create_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();

    match (del_status, cr_status) {
        (200, 400) => {
            assert_eq!(cr_body, &json!({"error": "invalid_input"}));
            assert_eq!(del_body, &json!({"deletedEpicId": epic_id, "version": 2}));
            assert!(epic_rows.is_empty());
            assert_eq!(issues_in_epic, 0);
            assert_eq!(issue_count_after, before.issue_count);
            assert_eq!(proj_ver_after, before.project_version);
            assert_eq!(next_num_after, before.next_issue_number);
            assert_eq!(
                get(&format!("projects/{}", before.project_key)).await["version"],
                before.project_version
            );
            assert_eq!(de_after, before.domain_event_count);
            assert_eq!(
                db.query_one(
                    "SELECT count(*) FROM domain_event WHERE correlation_id = $1",
                    &[&create_key],
                )
                .await?
                .get::<_, i64>(0),
                0
            );
            assert!(create_planning.is_empty());
            assert_eq!(tomb_count, 1);
            assert_eq!(pe_after, before.planning_event_count + 1);
            assert_eq!(
                del_planning,
                vec![(
                    "epic".to_owned(),
                    epic_id.to_owned(),
                    2,
                    "owner".to_owned(),
                    "epic.deleted".to_owned(),
                )]
            );
            assert_eq!(rc_after, before.receipt_count + 1);
            assert!(create_receipts.is_empty());
            assert_eq!(
                del_receipts,
                vec![(
                    "owner".to_owned(),
                    "epic.delete".to_owned(),
                    del_key.to_owned(),
                    del_body.clone(),
                )]
            );
        }
        (409, 200) => {
            assert_eq!(del_body, &json!({"error": "epic_not_empty"}));
            let created_id = cr_body["issue"]["id"].as_str().unwrap();
            assert_eq!(cr_body["issue"]["version"], 1);
            assert_eq!(cr_body["issue"]["epicId"], epic_id);
            assert_eq!(
                cr_body["issue"]["epic"],
                json!({"id": epic_id, "title": epic_title})
            );
            assert_eq!(cr_body["issue"]["number"], before.next_issue_number);
            assert_eq!(get(&format!("issues/{created_id}")).await, cr_body["issue"]);
            assert_eq!(epic_rows, vec![1]);
            assert_eq!(issues_in_epic, 1);
            assert_eq!(issue_count_after, before.issue_count + 1);
            let issue_row = db
                .query_one(
                    "SELECT version, number, parent_id, epic_id FROM issue WHERE id = $1",
                    &[&created_id],
                )
                .await?;
            assert_eq!(issue_row.get::<_, i32>(0), 1);
            assert_eq!(issue_row.get::<_, i32>(1), before.next_issue_number);
            assert_eq!(issue_row.get::<_, Option<String>>(2), None);
            assert_eq!(
                issue_row.get::<_, Option<String>>(3).as_deref(),
                Some(epic_id)
            );
            assert_eq!(proj_ver_after, before.project_version + 1);
            assert_eq!(next_num_after, before.next_issue_number + 1);
            assert_eq!(
                get(&format!("projects/{}", before.project_key)).await["version"],
                before.project_version + 1
            );
            assert_eq!(de_after, before.domain_event_count + 1);
            let created_events: Vec<(String, i32, String, String)> = db
                .query(
                    "SELECT issue_id, version, actor_id, kind FROM domain_event
                     WHERE correlation_id = $1 ORDER BY event_id",
                    &[&create_key],
                )
                .await?
                .into_iter()
                .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
                .collect();
            assert_eq!(
                created_events,
                vec![(
                    created_id.to_owned(),
                    1,
                    "owner".to_owned(),
                    "issue.created".to_owned(),
                )]
            );
            assert_eq!(
                db.query_one(
                    "SELECT count(*) FROM domain_event WHERE issue_id = $1",
                    &[&created_id],
                )
                .await?
                .get::<_, i64>(0),
                1
            );
            assert!(del_planning.is_empty());
            assert_eq!(tomb_count, 0);
            assert_eq!(pe_after, before.planning_event_count + 1);
            assert_eq!(
                create_planning,
                vec![(
                    "project".to_owned(),
                    before.project_id.clone(),
                    before.project_version + 1,
                    "owner".to_owned(),
                    "project.issue_created".to_owned(),
                )]
            );
            assert_eq!(rc_after, before.receipt_count + 1);
            assert!(del_receipts.is_empty());
            assert_eq!(
                create_receipts,
                vec![(
                    "owner".to_owned(),
                    "create".to_owned(),
                    create_key.to_owned(),
                    cr_body.clone(),
                )]
            );
        }
        other => panic!("invalid race A outcome: {other:?}, del={del_body}, create={cr_body}"),
    }
    Ok(())
}

async fn snapshot_issue_state(
    db: &tokio_postgres::Client,
    issue_id: &str,
) -> Result<IssueSnapshot> {
    let row = db
        .query_one(
            "SELECT i.epic_id, i.version, i.current_scope_id, s.digest
             FROM issue i
             JOIN scope_version s ON s.id = i.current_scope_id
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await?;
    let dto = get(&format!("issues/{issue_id}")).await;
    let version: i32 = row.get(1);
    assert_eq!(dto["version"], version);
    Ok(IssueSnapshot {
        id: issue_id.to_owned(),
        stored_epic_id: row.get(0),
        effective_epic_id: dto["epicId"].clone(),
        effective_epic: dto["epic"].clone(),
        version,
        scope_id: row.get(2),
        scope_digest: row.get(3),
        scope_count: db
            .query_one(
                "SELECT count(*) FROM scope_version WHERE issue_id = $1",
                &[&issue_id],
            )
            .await?
            .get(0),
        domain_event_count: db
            .query_one(
                "SELECT count(*) FROM domain_event WHERE issue_id = $1",
                &[&issue_id],
            )
            .await?
            .get(0),
    })
}

async fn snapshot_race_b(
    db: &tokio_postgres::Client,
    project_key: &str,
    root_id: &str,
) -> Result<RaceBBefore> {
    let proj = db
        .query_one(
            "SELECT id::text, version, next_issue_number FROM project WHERE key = $1",
            &[&project_key],
        )
        .await?;
    let root = snapshot_issue_state(db, root_id).await?;
    let child_ids: Vec<String> = db
        .query(
            "SELECT id FROM issue WHERE parent_id = $1 ORDER BY id",
            &[&root_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    let mut children = Vec::with_capacity(child_ids.len());
    for cid in &child_ids {
        children.push(snapshot_issue_state(db, cid).await?);
    }
    Ok(RaceBBefore {
        project_id: proj.get(0),
        project_key: project_key.to_owned(),
        project_version: proj.get(1),
        next_issue_number: proj.get(2),
        root,
        children,
        domain_event_count: db
            .query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get(0),
        planning_event_count: db
            .query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get(0),
        receipt_count: db
            .query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get(0),
    })
}

async fn assert_race_b_outcome(
    db: &tokio_postgres::Client,
    before: &RaceBBefore,
    epic: (&str, &str),
    keys: (&str, &str),
    del_res: (u16, &Value),
    assign_res: (u16, &Value),
) -> Result<()> {
    let (epic_id, epic_title) = epic;
    let (del_key, assign_key) = keys;
    let (del_status, del_body) = del_res;
    let (asg_status, asg_body) = assign_res;

    // Project version and issue numbering are not consumed by either Race B operation.
    let proj_after = db
        .query_one(
            "SELECT version, next_issue_number FROM project WHERE id = $1::text::uuid",
            &[&before.project_id],
        )
        .await?;
    assert_eq!(proj_after.get::<_, i32>(0), before.project_version);
    assert_eq!(proj_after.get::<_, i32>(1), before.next_issue_number);
    assert_eq!(
        get(&format!("projects/{}", before.project_key)).await["version"],
        before.project_version
    );

    let epic_rows: Vec<i32> = db
        .query("SELECT version FROM epic WHERE id = $1", &[&epic_id])
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    let issues_in_epic: i64 = db
        .query_one("SELECT count(*) FROM issue WHERE epic_id = $1", &[&epic_id])
        .await?
        .get(0);
    let de_after: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let pe_after: i64 = db
        .query_one("SELECT count(*) FROM planning_event", &[])
        .await?
        .get(0);
    let rc_after: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    let del_planning: Vec<(String, String, i32, String, String)> = db
        .query(
            "SELECT aggregate_kind, aggregate_id, version, actor_id, kind FROM planning_event
             WHERE correlation_id = $1 ORDER BY event_id",
            &[&del_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
        .collect();
    let tomb_count: i64 = db
        .query_one(
            "SELECT count(*) FROM planning_event
             WHERE aggregate_kind = 'epic' AND aggregate_id = $1 AND kind = 'epic.deleted'",
            &[&epic_id],
        )
        .await?
        .get(0);
    let del_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result FROM command_receipt
             WHERE idempotency_key = $1",
            &[&del_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    let assign_receipts: Vec<(String, String, String, Value)> = db
        .query(
            "SELECT actor_id, operation, idempotency_key, result FROM command_receipt
             WHERE idempotency_key = $1",
            &[&assign_key],
        )
        .await?
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();

    let root_after = snapshot_issue_state(db, &before.root.id).await?;
    let mut children_after = Vec::with_capacity(before.children.len());
    for c in &before.children {
        children_after.push(snapshot_issue_state(db, &c.id).await?);
    }

    // Scope IDs/digests/counts never change for either branch; child stored epic_id stays null.
    for (prev, curr) in std::iter::once((&before.root, &root_after))
        .chain(before.children.iter().zip(children_after.iter()))
    {
        assert_eq!(curr.scope_id, prev.scope_id, "scope_id for {}", prev.id);
        assert_eq!(
            curr.scope_digest, prev.scope_digest,
            "scope_digest for {}",
            prev.id
        );
        assert_eq!(
            curr.scope_count, prev.scope_count,
            "scope_count for {}",
            prev.id
        );
    }
    for curr_child in &children_after {
        assert_eq!(
            curr_child.stored_epic_id, None,
            "child stored epic_id must stay null for {}",
            curr_child.id
        );
    }

    match (del_status, asg_status) {
        (200, 400) => {
            assert_eq!(asg_body, &json!({"error": "invalid_input"}));
            assert_eq!(del_body, &json!({"deletedEpicId": epic_id, "version": 2}));
            assert!(epic_rows.is_empty());
            assert_eq!(issues_in_epic, 0);
            for (prev, curr) in std::iter::once((&before.root, &root_after))
                .chain(before.children.iter().zip(children_after.iter()))
            {
                assert_eq!(
                    curr.stored_epic_id, prev.stored_epic_id,
                    "stored epic_id unchanged for {}",
                    prev.id
                );
                assert_eq!(
                    curr.effective_epic_id, prev.effective_epic_id,
                    "effective epicId unchanged for {}",
                    prev.id
                );
                assert_eq!(
                    curr.effective_epic, prev.effective_epic,
                    "effective epic unchanged for {}",
                    prev.id
                );
                assert_eq!(
                    curr.version, prev.version,
                    "version unchanged for {}",
                    prev.id
                );
                assert_eq!(
                    curr.domain_event_count, prev.domain_event_count,
                    "event count unchanged for {}",
                    prev.id
                );
            }
            assert_eq!(de_after, before.domain_event_count);
            assert_eq!(
                db.query_one(
                    "SELECT count(*) FROM domain_event WHERE correlation_id = $1",
                    &[&assign_key],
                )
                .await?
                .get::<_, i64>(0),
                0
            );
            assert_eq!(tomb_count, 1);
            assert_eq!(pe_after, before.planning_event_count + 1);
            assert_eq!(
                del_planning,
                vec![(
                    "epic".to_owned(),
                    epic_id.to_owned(),
                    2,
                    "owner".to_owned(),
                    "epic.deleted".to_owned(),
                )]
            );
            assert_eq!(rc_after, before.receipt_count + 1);
            assert!(assign_receipts.is_empty());
            assert_eq!(
                del_receipts,
                vec![(
                    "owner".to_owned(),
                    "epic.delete".to_owned(),
                    del_key.to_owned(),
                    del_body.clone(),
                )]
            );
        }
        (409, 200) => {
            assert_eq!(del_body, &json!({"error": "epic_not_empty"}));
            let expected_epic_obj = json!({"id": epic_id, "title": epic_title});
            assert_eq!(epic_rows, vec![1]);
            assert_eq!(issues_in_epic, 1);

            assert_eq!(root_after.stored_epic_id.as_deref(), Some(epic_id));
            assert_eq!(root_after.effective_epic_id, epic_id);
            assert_eq!(root_after.effective_epic, expected_epic_obj);
            assert_eq!(root_after.version, before.root.version + 1);
            assert_eq!(asg_body["issue"]["id"], before.root.id);
            assert_eq!(asg_body["issue"]["version"], before.root.version + 1);
            assert_eq!(asg_body["issue"]["epicId"], epic_id);
            assert_eq!(asg_body["issue"]["epic"], expected_epic_obj);

            let affected = asg_body["affectedIssues"].as_array().unwrap();
            let affected_ids: Vec<&str> =
                affected.iter().map(|i| i["id"].as_str().unwrap()).collect();
            let expected_child_ids: Vec<&str> =
                before.children.iter().map(|c| c.id.as_str()).collect();
            assert_eq!(affected_ids, expected_child_ids);
            for ((prev, curr), dto) in before
                .children
                .iter()
                .zip(children_after.iter())
                .zip(affected.iter())
            {
                assert_eq!(curr.version, prev.version + 1);
                assert_eq!(curr.effective_epic_id, epic_id);
                assert_eq!(curr.effective_epic, expected_epic_obj);
                assert_eq!(dto["version"], prev.version + 1);
                assert_eq!(dto["epicId"], epic_id);
                assert_eq!(dto["epic"], expected_epic_obj);
            }

            let expected_event_delta = 1 + before.children.len() as i64;
            assert_eq!(de_after, before.domain_event_count + expected_event_delta);
            assert_eq!(
                db.query_one(
                    "SELECT count(*) FROM domain_event WHERE correlation_id = $1",
                    &[&assign_key],
                )
                .await?
                .get::<_, i64>(0),
                expected_event_delta
            );
            for (prev, curr) in std::iter::once((&before.root, &root_after))
                .chain(before.children.iter().zip(children_after.iter()))
            {
                assert_eq!(
                    curr.domain_event_count,
                    prev.domain_event_count + 1,
                    "domain_event delta for {}",
                    prev.id
                );
                let new_events: Vec<(i32, String, String)> = db
                    .query(
                        "SELECT version, actor_id, kind FROM domain_event
                         WHERE issue_id = $1 AND correlation_id = $2 ORDER BY version",
                        &[&prev.id, &assign_key],
                    )
                    .await?
                    .into_iter()
                    .map(|r| (r.get(0), r.get(1), r.get(2)))
                    .collect();
                assert_eq!(
                    new_events,
                    vec![(
                        prev.version + 1,
                        "owner".to_owned(),
                        "issue.epic_changed".to_owned(),
                    )],
                    "issue.epic_changed event for {}",
                    prev.id
                );
            }

            assert!(del_planning.is_empty());
            assert_eq!(tomb_count, 0);
            assert_eq!(pe_after, before.planning_event_count);
            assert_eq!(rc_after, before.receipt_count + 1);
            assert!(del_receipts.is_empty());
            assert_eq!(
                assign_receipts,
                vec![(
                    "owner".to_owned(),
                    "issue.epic".to_owned(),
                    assign_key.to_owned(),
                    asg_body.clone(),
                )]
            );
            assert_eq!(
                assign_receipts[0].3["affectedIssues"]
                    .as_array()
                    .unwrap()
                    .len(),
                before.children.len()
            );
        }
        other => panic!("invalid race B outcome: {other:?}, del={del_body}, assign={asg_body}"),
    }

    // Zero orphan epic references or child stored epic_id anywhere in DB.
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue i
             WHERE i.epic_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM epic e WHERE e.id = i.epic_id AND e.project_id = i.project_id)",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue WHERE parent_id IS NOT NULL AND epic_id IS NOT NULL",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_05_active_run_guards_and_concurrent_delete_races() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_migrated_db("test_pc02b_05", &_db_lock).await?;
    let db = connect().await?;

    let e1_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-e1", "expectedVersion": 1, "title": "Guard Epic"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 1. Active run on ROOT issue (seeded dashboard is running) rejects POST /api/issues/{id}/epic cleanly.
    let de_before_root: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_root: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            "issues/dashboard/epic",
            json!({"idempotencyKey": "t5-dash-active", "expectedVersion": 1, "epicId": e1_id}),
            409,
        )
        .await,
        json!({"error": "active_run"})
    );
    assert_eq!(get("issues/dashboard").await["version"], 1);
    assert_eq!(get("issues/dashboard").await["epicId"], Value::Null);
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_root
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_root
    );

    // Drain initial seeded runs, then create a root with one idle child and one active-run child.
    fake::drain().await?;
    let r_guard = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t5-rg", "expectedVersion": 2, "title": "Guarded Root"}),
    )
    .await["issue"]
        .clone();
    let r_guard_id = r_guard["id"].as_str().unwrap().to_owned();
    let c_idle_id = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t5-ci", "expectedVersion": 3, "title": "Idle Child", "parentId": r_guard_id}),
    )
    .await["issue"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let c_active = post(
        "projects/WEB/issues",
        json!({"idempotencyKey": "t5-ca", "expectedVersion": 4, "title": "Active Child", "parentId": r_guard_id}),
    )
    .await["issue"]
        .clone();
    let c_active_id = c_active["id"].as_str().unwrap().to_owned();
    let c_active_started = post(
        &format!("issues/{c_active_id}/assign"),
        json!({
            "idempotencyKey": "t5-ca-assign",
            "expectedVersion": 1,
            "scopeId": c_active["scopeId"],
            "profileId": "fake"
        }),
    )
    .await["issue"]
        .clone();
    assert_eq!(c_active_started["activeRun"], true);
    let c_active_ver_before = c_active_started["version"].as_i64().unwrap();

    // 2. Active run on ANY affected child rejects root epic mutation with zero partial changes.
    let de_before_child: i64 = db
        .query_one("SELECT count(*) FROM domain_event", &[])
        .await?
        .get(0);
    let rc_before_child: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    for (idx, epic_val) in [json!(e1_id), Value::Null].into_iter().enumerate() {
        assert_eq!(
            call(
                &format!("issues/{r_guard_id}/epic"),
                json!({"idempotencyKey": format!("t5-rg-blocked-{idx}"), "expectedVersion": 1, "epicId": epic_val}),
                409,
            )
            .await,
            json!({"error": "active_run"}),
            "active child guard case {idx}"
        );
    }
    assert_eq!(get(&format!("issues/{r_guard_id}")).await["version"], 1);
    assert_eq!(
        get(&format!("issues/{r_guard_id}")).await["epicId"],
        Value::Null
    );
    assert_eq!(get(&format!("issues/{c_idle_id}")).await["version"], 1);
    assert_eq!(
        get(&format!("issues/{c_active_id}")).await["version"],
        c_active_ver_before
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM domain_event", &[])
            .await?
            .get::<_, i64>(0),
        de_before_child
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_child
    );

    // Finish child's run -> root epic mutation now succeeds atomically for root and both children.
    db.execute(
        "UPDATE run SET started_at = now() - interval '3 seconds' WHERE state = 'running'",
        &[],
    )
    .await?;
    fake::drain().await?;
    let c_active_ver_after_drain = get(&format!("issues/{c_active_id}")).await["version"]
        .as_i64()
        .unwrap();
    let attached = post(
        &format!("issues/{r_guard_id}/epic"),
        json!({"idempotencyKey": "t5-rg-attach", "expectedVersion": 1, "epicId": e1_id}),
    )
    .await;
    assert_eq!(attached["issue"]["version"], 2);
    assert_eq!(attached["issue"]["epicId"], e1_id);
    assert_eq!(attached["affectedIssues"].as_array().unwrap().len(), 2);
    assert_eq!(get(&format!("issues/{c_idle_id}")).await["version"], 2);
    assert_eq!(
        get(&format!("issues/{c_active_id}")).await["version"],
        c_active_ver_after_drain + 1
    );

    // 3. Nonempty epic delete guard: 409 epic_not_empty, no tombstone, DB FK forbids delete/cascade.
    let pe_before_del: i64 = db
        .query_one("SELECT count(*) FROM planning_event", &[])
        .await?
        .get(0);
    let rc_before_del: i64 = db
        .query_one("SELECT count(*) FROM command_receipt", &[])
        .await?
        .get(0);
    assert_eq!(
        call(
            &format!("epics/{e1_id}/delete"),
            json!({"idempotencyKey": "t5-del-nonempty", "expectedVersion": 1}),
            409,
        )
        .await,
        json!({"error": "epic_not_empty"})
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM planning_event", &[])
            .await?
            .get::<_, i64>(0),
        pe_before_del
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM command_receipt", &[])
            .await?
            .get::<_, i64>(0),
        rc_before_del
    );
    assert!(
        db.execute("DELETE FROM epic WHERE id = $1", &[&e1_id])
            .await
            .is_err()
    );
    // Detach root -> epic is now empty -> delete succeeds.
    post(
        &format!("issues/{r_guard_id}/epic"),
        json!({"idempotencyKey": "t5-rg-detach", "expectedVersion": 2, "epicId": null}),
    )
    .await;
    let deleted_e1 = post(
        &format!("epics/{e1_id}/delete"),
        json!({"idempotencyKey": "t5-del-now-empty", "expectedVersion": 1}),
    )
    .await;
    assert_eq!(deleted_e1, json!({"deletedEpicId": e1_id, "version": 2}));

    // 4. Concurrent race A: epic delete vs root issue create in that epic.
    let web_ver: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_race1_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-race1-e", "expectedVersion": web_ver, "title": "Race Create"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let race_a_before = snapshot_race_a(&db, "WEB").await?;
    let del1_path = format!("epics/{e_race1_id}/delete");
    let ((del1_status, del1_body), (cr1_status, cr1_body)) = tokio::join!(
        post_any(
            &del1_path,
            json!({"idempotencyKey": "t5-race1-del", "expectedVersion": 1})
        ),
        post_any(
            "projects/WEB/issues",
            json!({
                "idempotencyKey": "t5-race1-create",
                "expectedVersion": race_a_before.project_version,
                "title": "Racing Issue",
                "epicId": e_race1_id
            })
        )
    );
    assert_race_a_outcome(
        &db,
        &race_a_before,
        (&e_race1_id, "Race Create"),
        ("t5-race1-del", "t5-race1-create"),
        (del1_status, &del1_body),
        (cr1_status, &cr1_body),
    )
    .await?;

    // Deterministic sequential counterparts for Race A so both outcome assertion branches
    // execute against PostgreSQL regardless of which branch wins the concurrent join above.
    let seq_a1_ver: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_seq_a1_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-seq-a1-e", "expectedVersion": seq_a1_ver, "title": "Seq A Delete Wins"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq_a1_before = snapshot_race_a(&db, "WEB").await?;
    let (seq_a1_del_s, seq_a1_del_b) = post_any(
        &format!("epics/{e_seq_a1_id}/delete"),
        json!({"idempotencyKey": "t5-seq-a1-del", "expectedVersion": 1}),
    )
    .await;
    let (seq_a1_cr_s, seq_a1_cr_b) = post_any(
        "projects/WEB/issues",
        json!({
            "idempotencyKey": "t5-seq-a1-create",
            "expectedVersion": seq_a1_before.project_version,
            "title": "Seq A Blocked Create",
            "epicId": e_seq_a1_id
        }),
    )
    .await;
    assert_eq!((seq_a1_del_s, seq_a1_cr_s), (200, 400));
    assert_race_a_outcome(
        &db,
        &seq_a1_before,
        (&e_seq_a1_id, "Seq A Delete Wins"),
        ("t5-seq-a1-del", "t5-seq-a1-create"),
        (seq_a1_del_s, &seq_a1_del_b),
        (seq_a1_cr_s, &seq_a1_cr_b),
    )
    .await?;

    let seq_a2_ver: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_seq_a2_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-seq-a2-e", "expectedVersion": seq_a2_ver, "title": "Seq A Create Wins"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq_a2_before = snapshot_race_a(&db, "WEB").await?;
    let (seq_a2_cr_s, seq_a2_cr_b) = post_any(
        "projects/WEB/issues",
        json!({
            "idempotencyKey": "t5-seq-a2-create",
            "expectedVersion": seq_a2_before.project_version,
            "title": "Seq A Winning Create",
            "epicId": e_seq_a2_id
        }),
    )
    .await;
    let (seq_a2_del_s, seq_a2_del_b) = post_any(
        &format!("epics/{e_seq_a2_id}/delete"),
        json!({"idempotencyKey": "t5-seq-a2-del", "expectedVersion": 1}),
    )
    .await;
    assert_eq!((seq_a2_del_s, seq_a2_cr_s), (409, 200));
    assert_race_a_outcome(
        &db,
        &seq_a2_before,
        (&e_seq_a2_id, "Seq A Create Wins"),
        ("t5-seq-a2-del", "t5-seq-a2-create"),
        (seq_a2_del_s, &seq_a2_del_b),
        (seq_a2_cr_s, &seq_a2_cr_b),
    )
    .await?;

    // 5. Concurrent race B: epic delete vs root issue reassign to that epic.
    let mut expected_guard_children = vec![c_idle_id.clone(), c_active_id.clone()];
    expected_guard_children.sort();
    let web_ver2: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_race2_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-race2-e", "expectedVersion": web_ver2, "title": "Race Reassign"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let race_b_before = snapshot_race_b(&db, "WEB", &r_guard_id).await?;
    let race_b_child_ids: Vec<String> = race_b_before
        .children
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(race_b_child_ids, expected_guard_children);
    let del2_path = format!("epics/{e_race2_id}/delete");
    let assign2_path = format!("issues/{r_guard_id}/epic");
    let ((del2_status, del2_body), (asg2_status, asg2_body)) = tokio::join!(
        post_any(
            &del2_path,
            json!({"idempotencyKey": "t5-race2-del", "expectedVersion": 1})
        ),
        post_any(
            &assign2_path,
            json!({
                "idempotencyKey": "t5-race2-assign",
                "expectedVersion": race_b_before.root.version,
                "epicId": e_race2_id
            })
        )
    );
    assert_race_b_outcome(
        &db,
        &race_b_before,
        (&e_race2_id, "Race Reassign"),
        ("t5-race2-del", "t5-race2-assign"),
        (del2_status, &del2_body),
        (asg2_status, &asg2_body),
    )
    .await?;

    // Deterministic sequential counterparts for Race B so both outcome assertion branches
    // execute against PostgreSQL regardless of which branch wins the concurrent join above.
    let seq_b1_ver: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_seq_b1_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-seq-b1-e", "expectedVersion": seq_b1_ver, "title": "Seq B Delete Wins"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq_b1_before = snapshot_race_b(&db, "WEB", &r_guard_id).await?;
    let (seq_b1_del_s, seq_b1_del_b) = post_any(
        &format!("epics/{e_seq_b1_id}/delete"),
        json!({"idempotencyKey": "t5-seq-b1-del", "expectedVersion": 1}),
    )
    .await;
    let (seq_b1_asg_s, seq_b1_asg_b) = post_any(
        &assign2_path,
        json!({
            "idempotencyKey": "t5-seq-b1-assign",
            "expectedVersion": seq_b1_before.root.version,
            "epicId": e_seq_b1_id
        }),
    )
    .await;
    assert_eq!((seq_b1_del_s, seq_b1_asg_s), (200, 400));
    assert_race_b_outcome(
        &db,
        &seq_b1_before,
        (&e_seq_b1_id, "Seq B Delete Wins"),
        ("t5-seq-b1-del", "t5-seq-b1-assign"),
        (seq_b1_del_s, &seq_b1_del_b),
        (seq_b1_asg_s, &seq_b1_asg_b),
    )
    .await?;

    let seq_b2_ver: i64 = get("projects/WEB").await["version"].as_i64().unwrap();
    let e_seq_b2_id = post(
        "projects/WEB/epics",
        json!({"idempotencyKey": "t5-seq-b2-e", "expectedVersion": seq_b2_ver, "title": "Seq B Reassign Wins"}),
    )
    .await["epic"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let seq_b2_before = snapshot_race_b(&db, "WEB", &r_guard_id).await?;
    let (seq_b2_asg_s, seq_b2_asg_b) = post_any(
        &assign2_path,
        json!({
            "idempotencyKey": "t5-seq-b2-assign",
            "expectedVersion": seq_b2_before.root.version,
            "epicId": e_seq_b2_id
        }),
    )
    .await;
    let (seq_b2_del_s, seq_b2_del_b) = post_any(
        &format!("epics/{e_seq_b2_id}/delete"),
        json!({"idempotencyKey": "t5-seq-b2-del", "expectedVersion": 1}),
    )
    .await;
    assert_eq!((seq_b2_del_s, seq_b2_asg_s), (409, 200));
    assert_race_b_outcome(
        &db,
        &seq_b2_before,
        (&e_seq_b2_id, "Seq B Reassign Wins"),
        ("t5-seq-b2-del", "t5-seq-b2-assign"),
        (seq_b2_del_s, &seq_b2_del_b),
        (seq_b2_asg_s, &seq_b2_asg_b),
    )
    .await?;

    // Zero orphan epic references or child stored epic_id anywhere in DB.
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue i
             WHERE i.epic_id IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM epic e WHERE e.id = i.epic_id AND e.project_id = i.project_id)",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );
    assert_eq!(
        db.query_one(
            "SELECT count(*) FROM issue WHERE parent_id IS NOT NULL AND epic_id IS NOT NULL",
            &[],
        )
        .await?
        .get::<_, i64>(0),
        0
    );

    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_06_persisted_serve_restart_and_revoked_owner() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    let _guard = fresh_empty_workspace_db("test_pc02b_06", &_db_lock).await?;
    let db = connect().await?;

    // Real serve path readiness and project setup.
    assert_eq!(
        live_request_status("ready", None, 200, "").await?,
        Value::String("ready".to_owned())
    );
    live_request(
        "projects",
        Some(&json!({
            "idempotencyKey": "live-e-proj",
            "expectedVersion": 0,
            "key": "LIVE",
            "name": "Live Epics"
        })),
    )
    .await?;

    // Create two epics, rename e1, delete empty e2, create root + child in e1, toggle root membership.
    let e1_create_req = json!({
        "idempotencyKey": "live-e1-create",
        "expectedVersion": 1,
        "title": "Epic One",
        "description": "Initial"
    });
    let e1_created = live_request("projects/LIVE/epics", Some(&e1_create_req)).await?;
    let e1_id = e1_created["epic"]["id"].as_str().unwrap().to_owned();

    let e2_create_req = json!({
        "idempotencyKey": "live-e2-create",
        "expectedVersion": 2,
        "title": "Epic Two"
    });
    let e2_created = live_request("projects/LIVE/epics", Some(&e2_create_req)).await?;
    let e2_id = e2_created["epic"]["id"].as_str().unwrap().to_owned();

    let e1_upd_path = format!("epics/{e1_id}/update");
    let e1_upd_req = json!({
        "idempotencyKey": "live-e1-upd",
        "expectedVersion": 1,
        "title": "Epic One Persisted",
        "description": "Updated"
    });
    let e1_updated = live_request(&e1_upd_path, Some(&e1_upd_req)).await?;

    let e2_del_path = format!("epics/{e2_id}/delete");
    let e2_del_req = json!({"idempotencyKey": "live-e2-del", "expectedVersion": 1});
    let e2_deleted = live_request(&e2_del_path, Some(&e2_del_req)).await?;
    assert_eq!(e2_deleted, json!({"deletedEpicId": e2_id, "version": 2}));

    let root = live_request(
        "projects/LIVE/issues",
        Some(&json!({
            "idempotencyKey": "live-root",
            "expectedVersion": 3,
            "title": "Live Root",
            "epicId": e1_id
        })),
    )
    .await?["issue"]
        .clone();
    let root_id = root["id"].as_str().unwrap().to_owned();

    let child = live_request(
        "projects/LIVE/issues",
        Some(&json!({
            "idempotencyKey": "live-child",
            "expectedVersion": 4,
            "title": "Live Child",
            "parentId": root_id
        })),
    )
    .await?["issue"]
        .clone();
    let child_id = child["id"].as_str().unwrap().to_owned();

    let root_epic_path = format!("issues/{root_id}/epic");
    let clear_req = json!({"idempotencyKey": "live-clear", "expectedVersion": 1, "epicId": null});
    let cleared = live_request(&root_epic_path, Some(&clear_req)).await?;
    let attach_req =
        json!({"idempotencyKey": "live-attach", "expectedVersion": 2, "epicId": e1_id});
    let reattached = live_request(&root_epic_path, Some(&attach_req)).await?;

    // Simulate restart: rerun migrate and query/replay over fresh serve() listeners.
    migrate().await?;

    let listed = live_request("projects/LIVE/epics", None).await?;
    assert_eq!(listed["epics"], json!([e1_updated["epic"]]));
    let board = live_request("projects/LIVE/board", None).await?;
    assert_eq!(board["epics"], json!([e1_updated["epic"]]));
    let root_after = live_request(&format!("issues/{root_id}"), None).await?;
    let child_after = live_request(&format!("issues/{child_id}"), None).await?;
    assert_eq!(root_after["version"], 3);
    assert_eq!(root_after["epicId"], e1_id);
    assert_eq!(
        root_after["epic"],
        json!({"id": e1_id, "title": "Epic One Persisted"})
    );
    assert_eq!(child_after["version"], 3);
    assert_eq!(child_after["epicId"], e1_id);
    assert_eq!(
        child_after["epic"],
        json!({"id": e1_id, "title": "Epic One Persisted"})
    );

    // Historical receipts replay identically after restart, including deleted tombstone.
    assert_eq!(
        live_request("projects/LIVE/epics", Some(&e1_create_req)).await?,
        e1_created
    );
    assert_eq!(
        live_request("projects/LIVE/epics", Some(&e2_create_req)).await?,
        e2_created
    );
    assert_eq!(
        live_request(&e1_upd_path, Some(&e1_upd_req)).await?,
        e1_updated
    );
    assert_eq!(
        live_request(&e2_del_path, Some(&e2_del_req)).await?,
        e2_deleted
    );
    assert_eq!(
        live_request(&root_epic_path, Some(&clear_req)).await?,
        cleared
    );
    assert_eq!(
        live_request(&root_epic_path, Some(&attach_req)).await?,
        reattached
    );

    // Revoke owner -> reads and receipt replays deny 403 even with spoofed actor headers/fields.
    db.execute(
        "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
        &[],
    )
    .await?;
    let spoof = "X-Actor: owner\r\nX-Role: owner\r\n";
    let root_path = format!("issues/{root_id}");
    let child_path = format!("issues/{child_id}");
    for read_path in [
        "projects/LIVE/epics",
        "projects/LIVE/board",
        root_path.as_str(),
        child_path.as_str(),
    ] {
        assert_eq!(
            live_request_status(read_path, None, 403, spoof).await?,
            json!({"error": "forbidden"}),
            "revoked read {read_path}"
        );
    }
    let spoofed_create_body = json!({
        "idempotencyKey": "live-spoof-body",
        "expectedVersion": 5,
        "title": "Spoofed",
        "actor": "owner"
    });
    for (replay_path, body) in [
        ("projects/LIVE/epics", &e1_create_req),
        ("projects/LIVE/epics", &spoofed_create_body),
        (e1_upd_path.as_str(), &e1_upd_req),
        (e2_del_path.as_str(), &e2_del_req),
        (root_epic_path.as_str(), &clear_req),
        (root_epic_path.as_str(), &attach_req),
    ] {
        assert_eq!(
            live_request_status(replay_path, Some(body), 403, spoof).await?,
            json!({"error": "forbidden"}),
            "revoked replay {replay_path}"
        );
    }

    // Re-enable owner -> replays succeed again; planning created no runs or extra identities.
    db.execute(
        "UPDATE actor SET disabled_at = NULL WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(
        live_request(&e2_del_path, Some(&e2_del_req)).await?,
        e2_deleted
    );
    assert_eq!(
        live_request(&root_epic_path, Some(&attach_req)).await?,
        reattached
    );
    assert_eq!(
        db.query_one("SELECT count(*) FROM run", &[])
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

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc02b_07_board_profiles_array_eligibility_and_order() -> Result<()> {
    let _db_lock = DB_TEST_LOCK.lock().await;
    {
        let _guard = fresh_empty_workspace_db("test_pc02b_07_empty", &_db_lock).await?;
        let db = connect().await?;

        post(
            "projects",
            json!({
                "idempotencyKey": "p-prof-1",
                "expectedVersion": 0,
                "key": "PROF",
                "name": "Profiles"
            }),
        )
        .await;

        // Empty workspace with zero profiles returns an explicit empty array, never null.
        let empty_board = get("projects/PROF/board").await;
        assert!(empty_board["profiles"].is_array());
        assert_eq!(empty_board["profiles"], json!([]));
        let live_empty = live_request("projects/PROF/board", None).await?;
        assert!(live_empty["profiles"].is_array());
        assert_eq!(live_empty["profiles"], json!([]));

        // Insert eligible specialists out of order, a disabled specialist, and a non-specialist.
        db.batch_execute(
            "INSERT INTO actor(id, workspace_id, kind, name, disabled_at)
             SELECT a.id, w.id, a.kind, a.name, a.disabled_at
             FROM local_workspace w
             CROSS JOIN (VALUES
                 ('spec-z', 'specialist', 'Zeta specialist', NULL::timestamptz),
                 ('spec-a2', 'specialist', 'Alpha specialist', NULL::timestamptz),
                 ('spec-a1', 'specialist', 'Alpha specialist', NULL::timestamptz),
                 ('spec-off', 'specialist', 'Disabled specialist', now()),
                 ('human-2', 'human', 'Secondary human', NULL::timestamptz)
             ) AS a(id, kind, name, disabled_at);
             INSERT INTO profile(id, workspace_id, specialist_actor_id)
             SELECT p.id, w.id, p.actor_id
             FROM local_workspace w
             CROSS JOIN (VALUES
                 ('prof-z', 'spec-z'),
                 ('prof-b', 'spec-a2'),
                 ('prof-a', 'spec-a1'),
                 ('prof-off', 'spec-off'),
                 ('prof-human', 'human-2')
             ) AS p(id, actor_id);",
        )
        .await?;

        // Eligible specialists are returned in deterministic order; disabled/non-specialist omitted.
        let ordered_board = get("projects/PROF/board").await;
        assert!(ordered_board["profiles"].is_array());
        assert_eq!(
            ordered_board["profiles"],
            json!([
                {"id": "prof-a", "name": "Alpha specialist"},
                {"id": "prof-b", "name": "Alpha specialist"},
                {"id": "prof-z", "name": "Zeta specialist"}
            ])
        );

        // Disabling all eligible specialists yields an empty array, never null.
        db.execute(
            "UPDATE actor SET disabled_at = now() WHERE kind = 'specialist'",
            &[],
        )
        .await?;
        let disabled_board = get("projects/PROF/board").await;
        assert!(disabled_board["profiles"].is_array());
        assert_eq!(disabled_board["profiles"], json!([]));

        // Removing all profiles yields an empty array, never null.
        db.execute("DELETE FROM profile", &[]).await?;
        let removed_board = get("projects/PROF/board").await;
        assert!(removed_board["profiles"].is_array());
        assert_eq!(removed_board["profiles"], json!([]));
    }

    // Seeded workspace: disabled specialist is omitted from board and rejected on assign;
    // re-enabling restores board advertisement and normal manual assignment.
    {
        let _guard = fresh_migrated_db("test_pc02b_07_seeded", &_db_lock).await?;
        let db = connect().await?;

        let initial_board = get("projects/WEB/board").await;
        assert!(initial_board["profiles"].is_array());
        assert_eq!(
            initial_board["profiles"],
            json!([{"id": "fake", "name": "Demo specialist"}])
        );
        assert!(initial_board["project"].is_object());
        assert!(initial_board["epics"].is_array());
        assert!(initial_board["issues"].is_array());

        let mobile = get("issues/mobile").await;
        let mobile_scope = mobile["scopeId"].as_str().unwrap().to_owned();
        let mobile_ver = mobile["version"].as_i64().unwrap();

        db.execute(
            "UPDATE actor SET disabled_at = now() WHERE id = 'specialist'",
            &[],
        )
        .await?;
        let disabled_board = get("projects/WEB/board").await;
        assert!(disabled_board["profiles"].is_array());
        assert_eq!(disabled_board["profiles"], json!([]));
        assert_eq!(
            call(
                "issues/mobile/assign",
                json!({
                    "idempotencyKey": "assign-disabled-spec",
                    "expectedVersion": mobile_ver,
                    "profileId": "fake",
                    "scopeId": mobile_scope
                }),
                403
            )
            .await,
            json!({"error": "forbidden"})
        );

        // Owner authorization still runs before board reads.
        db.execute(
            "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
            &[],
        )
        .await?;
        assert_eq!(
            call("projects/WEB/board", Value::Null, 403).await,
            json!({"error": "forbidden"})
        );
        db.execute(
            "UPDATE actor SET disabled_at = NULL WHERE id IN ('owner', 'specialist')",
            &[],
        )
        .await?;

        let restored_board = get("projects/WEB/board").await;
        assert_eq!(
            restored_board["profiles"],
            json!([{"id": "fake", "name": "Demo specialist"}])
        );
        let assigned = post(
            "issues/mobile/assign",
            json!({
                "idempotencyKey": "assign-restored-spec",
                "expectedVersion": mobile_ver,
                "profileId": "fake",
                "scopeId": mobile_scope
            }),
        )
        .await;
        assert_eq!(
            assigned["issue"]["assignee"],
            json!({"id": "fake", "name": "Demo specialist"})
        );
        assert_eq!(assigned["issue"]["activeRun"], true);
    }

    Ok(())
}
