//! PC-07: leased worker conformance through the fake adapter. The test plays the worker
//! over the authenticated HTTP path, exactly as an outbound worker process would.
use super::*;
use crate::authority_tests::{handover_coordinator, send_http};
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use serde_json::{Value, json};

struct WorkerTestGuard;

impl Drop for WorkerTestGuard {
    fn drop(&mut self) {
        coordinator::uninstall();
        auth::set_mode(auth::Mode::LocalTestStub);
        set_fixtures(true);
    }
}

async fn ok(method: &str, path: &str, body: Value, bearer: Option<&str>) -> Value {
    let (st, v) = send_http(method, path, body, bearer).await;
    assert_eq!(st, 200, "{method} {path}: {v}");
    v
}

async fn fails(method: &str, path: &str, body: Value, bearer: Option<&str>, status: u16) -> Value {
    let (st, v) = send_http(method, path, body, bearer).await;
    assert_eq!(st, status, "{method} {path}: {v}");
    v
}

/// The active coordinator creates a specialist; only the coordinator can create identities.
async fn agent(coord: &str, name: &str, extra: Value) -> String {
    let mut body = json!({
        "idempotencyKey": format!("agent-{name}"),
        "expectedVersion": 0,
        "name": name,
        "role": "Report writer",
        "runtime": "fake",
        "environment": "scratch"
    });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let res = ok("POST", "agents", body, Some(coord)).await;
    res["agent"]["id"].as_str().unwrap().to_owned()
}

/// Owner creates a SHOP issue (no repository) and manually assigns the profile.
async fn assigned_issue(title: &str, profile: &str) -> String {
    let project = ok("GET", "projects/SHOP", Value::Null, None).await;
    let created = ok(
        "POST",
        "projects/SHOP/issues",
        json!({"idempotencyKey": format!("issue-{title}"), "expectedVersion": project["version"],
               "title": title, "acceptanceCriteria": "A short report"}),
        None,
    )
    .await;
    let issue = created["issue"]["id"].as_str().unwrap().to_owned();
    ok(
        "POST",
        &format!("issues/{issue}/assign"),
        json!({"idempotencyKey": format!("assign-{title}"), "expectedVersion": created["issue"]["version"],
               "profileId": profile, "scopeId": created["issue"]["scopeId"]}),
        None,
    )
    .await;
    issue
}

async fn register_worker(name: &str, extra: Value) -> (String, String) {
    let mut body = json!({
        "idempotencyKey": format!("worker-{name}"),
        "name": name,
        "adapterOrigin": "fake",
        "runtimes": ["fake"],
        "environments": ["scratch"],
        "capacity": 1,
        "hostKind": "always_on",
        "inference": "local",
        "billing": "none"
    });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let res = ok("POST", "workers", body, None).await;
    (
        res["worker"]["id"].as_str().unwrap().to_owned(),
        res["token"].as_str().unwrap().to_owned(),
    )
}

async fn run_of(issue: &str) -> Value {
    ok("GET", &format!("issues/{issue}/run"), Value::Null, None).await["run"].clone()
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_01_fake_worker_lease_finishes_manual_work_without_coordinator() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_01", &lock).await?;
    let _guard = WorkerTestGuard;

    let (_, coord, generation) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let issue = assigned_issue("Weekly basket", &profile).await;

    // Queued, not running: no eligible worker exists yet, and the reason is explicit.
    let queued = run_of(&issue).await;
    assert_eq!(queued["state"], "queued");
    assert_eq!(queued["waitingReason"], "missing_capability");
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "todo");
    assert_eq!(i["activeRun"], false);

    let (_worker, tok) = register_worker("fixture-host", json!({})).await;
    // Workers authenticate as themselves and cannot use owner commands.
    fails(
        "POST",
        &format!("issues/{issue}/complete"),
        json!({"idempotencyKey": "w-complete", "expectedVersion": i["version"]}),
        Some(&tok),
        403,
    )
    .await;

    let claim = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c1"}),
        Some(&tok),
    )
    .await;
    let lease = &claim["lease"];
    let run = lease["runId"].as_str().unwrap().to_owned();
    assert_eq!(lease["epoch"], 1);
    assert_eq!(lease["adapterOrigin"], "fake");
    assert_eq!(lease["manifest"]["profile"]["profileId"], profile);
    assert_eq!(lease["manifest"]["scope"]["id"], i["scopeId"]);
    assert!(lease["manifest"]["policy"]["versionId"].is_string());
    assert!(lease["manifestDigest"].as_str().unwrap().len() == 64);
    // A duplicate claim delivery returns the same lease, not a second run.
    let again = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c1"}),
        Some(&tok),
    )
    .await;
    assert_eq!(again, claim);
    let none = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c2"}),
        Some(&tok),
    )
    .await;
    assert!(none["lease"].is_null());

    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "in_progress");
    assert_eq!(i["activeRun"], true);

    // The coordinator is replaced (and the old one fenced); authorized work continues.
    handover_coordinator("Coord Two", "ho-2", generation).await;

    let beat = |epoch: i64| json!({"epoch": epoch, "message": "Comparing prices"});
    let hb = ok(
        "POST",
        &format!("worker/runs/{run}/heartbeat"),
        beat(1),
        Some(&tok),
    )
    .await;
    assert_eq!(hb["stopRequested"], false);
    let stale = fails(
        "POST",
        &format!("worker/runs/{run}/heartbeat"),
        beat(0),
        Some(&tok),
        409,
    )
    .await;
    assert_eq!(stale["error"], "stale_epoch");

    let event = json!({"epoch": 1, "seq": 1, "kind": "progress", "message": "Read fixture"});
    let first = ok(
        "POST",
        &format!("worker/runs/{run}/events"),
        event.clone(),
        Some(&tok),
    )
    .await;
    assert_eq!(first["deduplicated"], false);
    let dup = ok(
        "POST",
        &format!("worker/runs/{run}/events"),
        event,
        Some(&tok),
    )
    .await;
    assert_eq!(dup["deduplicated"], true);

    let output = json!({"epoch": 1, "name": "report.md", "mediaType": "text/markdown",
                        "content": "# Basket\n\n- Market B — €14\n"});
    ok(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        output.clone(),
        Some(&tok),
    )
    .await;
    let dup = ok(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        output,
        Some(&tok),
    )
    .await;
    assert_eq!(dup["deduplicated"], true);

    let done = json!({"epoch": 1, "exitCode": 0, "summary": "Cheapest basket first"});
    let finished = ok(
        "POST",
        &format!("worker/runs/{run}/complete"),
        done.clone(),
        Some(&tok),
    )
    .await;
    let replay = ok(
        "POST",
        &format!("worker/runs/{run}/complete"),
        done,
        Some(&tok),
    )
    .await;
    assert_eq!(finished, replay);

    // A successful exit submits a revision for review; it never accepts it.
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "in_review");
    assert_eq!(i["activeRun"], false);
    let arts = ok(
        "GET",
        &format!("issues/{issue}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    let arts = arts["artifacts"].as_array().unwrap();
    assert_eq!(arts.len(), 1);
    let revs = arts[0]["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0]["producer"], "Reporter");
    assert!(revs[0]["verdict"].is_null());
    let finished_run = run_of(&issue).await;
    assert_eq!(finished_run["state"], "succeeded");
    assert_eq!(finished_run["adapterOrigin"], "fake");
    assert_eq!(finished_run["events"].as_array().unwrap().len(), 1);
    Ok(())
}

/// Simulate time passing without a heartbeat (a killed worker), then run the reaper.
async fn kill_lease(run: &str) -> Result<()> {
    connect()
        .await?
        .execute(
            "UPDATE run SET lease_expires_at = clock_timestamp() - interval '1 second' WHERE id = $1",
            &[&run],
        )
        .await?;
    assert_eq!(worker::expire_leases().await.unwrap(), 1);
    Ok(())
}

async fn claim_one(tok: &str, key: &str) -> (String, i64) {
    let claim = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": key}),
        Some(tok),
    )
    .await;
    let lease = &claim["lease"];
    assert!(lease.is_object(), "no lease: {claim}");
    (
        lease["runId"].as_str().unwrap().to_owned(),
        lease["epoch"].as_i64().unwrap(),
    )
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_02_killed_worker_reconciles_once_and_retries_are_bounded() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_02", &lock).await?;
    let _guard = WorkerTestGuard;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(
        &coord,
        "Reporter",
        json!({"delegationLimits": {"maxAttempts": 2}}),
    )
    .await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;

    // Kill the worker after its upload, before it reports completion.
    let issue = assigned_issue("Basket A", &profile).await;
    let (run, epoch) = claim_one(&tok, "c1").await;
    let upload = json!({"epoch": epoch, "name": "report.md", "mediaType": "text/markdown",
                        "content": "# Basket A\n"});
    ok(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        upload,
        Some(&tok),
    )
    .await;
    kill_lease(&run).await?;

    let lost = run_of(&issue).await;
    assert_eq!(lost["state"], "lost");
    assert_eq!(lost["epoch"], epoch + 1);
    assert_eq!(lost["outputs"].as_array().unwrap().len(), 1);
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "blocked");
    assert_eq!(i["activeRun"], false);

    // The old epoch is fenced for every write, including a late completion.
    for (path, body) in [
        ("heartbeat", json!({"epoch": epoch})),
        (
            "outputs",
            json!({"epoch": epoch, "name": "index.html", "mediaType": "text/html",
                           "content": "<p>late</p>"}),
        ),
        ("complete", json!({"epoch": epoch, "exitCode": 0})),
    ] {
        let stale = fails(
            "POST",
            &format!("worker/runs/{run}/{path}"),
            body,
            Some(&tok),
            409,
        )
        .await;
        assert_eq!(stale["error"], "stale_epoch", "{path}");
    }

    // Reconcile before retrying: retained work is never silently redone.
    let retry = fails(
        "POST",
        &format!("runs/{run}/retry"),
        json!({"idempotencyKey": "r0"}),
        None,
        409,
    )
    .await;
    assert_eq!(retry["error"], "reconcile_required");
    let rec = ok(
        "POST",
        &format!("runs/{run}/reconcile"),
        json!({"idempotencyKey": "rec"}),
        None,
    )
    .await;
    assert_eq!(rec["revisionIds"].as_array().unwrap().len(), 1);
    let replay = ok(
        "POST",
        &format!("runs/{run}/reconcile"),
        json!({"idempotencyKey": "rec"}),
        None,
    )
    .await;
    assert_eq!(replay, rec);
    let again = fails(
        "POST",
        &format!("runs/{run}/reconcile"),
        json!({"idempotencyKey": "rec2"}),
        None,
        409,
    )
    .await;
    assert_eq!(again["error"], "nothing_to_reconcile");
    let arts = ok(
        "GET",
        &format!("issues/{issue}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(
        arts["artifacts"][0]["revisions"].as_array().unwrap().len(),
        1
    );
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "in_review");

    // A failing exit blocks the issue; retries keep history and stop at the limit.
    let issue = assigned_issue("Basket B", &profile).await;
    let (first, epoch) = claim_one(&tok, "c2").await;
    let fail = json!({"epoch": epoch, "exitCode": 3});
    let failed = ok(
        "POST",
        &format!("worker/runs/{first}/complete"),
        fail,
        Some(&tok),
    )
    .await;
    assert_eq!(failed["run"]["state"], "failed");
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "blocked");
    assert_eq!(i["blockedReason"], "Run failed with exit code 3");

    let retried = ok(
        "POST",
        &format!("runs/{first}/retry"),
        json!({"idempotencyKey": "r1"}),
        None,
    )
    .await;
    assert_eq!(retried["run"]["attempt"], 2);
    assert_eq!(retried["run"]["previousRunId"], first);
    let replay = ok(
        "POST",
        &format!("runs/{first}/retry"),
        json!({"idempotencyKey": "r1"}),
        None,
    )
    .await;
    assert_eq!(replay, retried);
    let second_view = run_of(&issue).await;
    assert_eq!(second_view["state"], "queued");
    assert_eq!(second_view["manifestDigest"], lost_digest_of(&first).await?);
    let (second, epoch) = claim_one(&tok, "c3").await;
    ok(
        "POST",
        &format!("worker/runs/{second}/complete"),
        json!({"epoch": epoch, "exitCode": 1}),
        Some(&tok),
    )
    .await;
    let limit = fails(
        "POST",
        &format!("runs/{second}/retry"),
        json!({"idempotencyKey": "r2"}),
        None,
        409,
    )
    .await;
    assert_eq!(limit["error"], "retry_limit_exhausted");
    let exhausted: i64 = connect()
        .await?
        .query_one(
            "SELECT count(*) FROM workspace_event WHERE kind = 'run.retry_exhausted' AND issue_id = $1",
            &[&issue],
        )
        .await?
        .get(0);
    assert_eq!(exhausted, 1);
    Ok(())
}

async fn lost_digest_of(run: &str) -> Result<String> {
    Ok(connect()
        .await?
        .query_one("SELECT manifest_digest FROM run WHERE id = $1", &[&run])
        .await?
        .get(0))
}

async fn set_policy(key: &str, rules: Value) {
    let project = ok("GET", "projects/SHOP", Value::Null, None).await;
    ok(
        "POST",
        "projects/SHOP/policy",
        json!({"idempotencyKey": key, "expectedVersion": project["version"], "rules": rules}),
        None,
    )
    .await;
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_03_stop_fences_and_permission_changes_fail_closed() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_03", &lock).await?;
    let _guard = WorkerTestGuard;

    let (_, coord, generation) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (worker_id, tok) = register_worker("fixture-host", json!({})).await;

    // Policy revoked before dispatch: the queued run is held with a reason.
    let issue = assigned_issue("Basket A", &profile).await;
    set_policy("deny", json!({"run_authorized": "deny"})).await;
    let held = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c1"}),
        Some(&tok),
    )
    .await;
    assert!(held["lease"].is_null());
    assert_eq!(held["reason"], "policy_denied");
    assert_eq!(run_of(&issue).await["waitingReason"], "policy_denied");
    set_policy("allow", json!({"run_authorized": "allow"})).await;

    // Stop fences the lease: the card unlocks and every later write is rejected.
    let (run, epoch) = claim_one(&tok, "c2").await;
    let (_, spec_tok) = {
        let mut c = connect().await?;
        let tx = c.transaction().await?;
        let actor: String = tx
            .query_one(
                "SELECT specialist_actor_id FROM profile WHERE id = $1",
                &[&profile],
            )
            .await?
            .get(0);
        let t = auth::issue_service_token(&tx, &actor, None, "spec")
            .await
            .unwrap();
        tx.commit().await?;
        (actor, t)
    };
    let denied = fails(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s0"}),
        Some(&spec_tok),
        403,
    )
    .await;
    assert_eq!(denied["reason"], "coordinator_or_owner_required");
    // The worker cannot stop or retry runs either; it only reports on its own lease.
    fails(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s0"}),
        Some(&tok),
        403,
    )
    .await;
    let stopped = ok(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s1"}),
        Some(&coord),
    )
    .await;
    assert_eq!(stopped["run"]["state"], "stopped");
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "todo");
    assert_eq!(i["activeRun"], false);
    let hb = fails(
        "POST",
        &format!("worker/runs/{run}/heartbeat"),
        json!({"epoch": epoch}),
        Some(&tok),
        409,
    )
    .await;
    assert_eq!(hb["state"], "stopped");
    let late =
        json!({"epoch": epoch, "name": "report.md", "mediaType": "text/markdown", "content": "x"});
    fails(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        late,
        Some(&tok),
        409,
    )
    .await;
    // The card can move again: withdraw it to Backlog.
    ok(
        "POST",
        &format!("issues/{issue}/move"),
        json!({"idempotencyKey": "m1", "expectedVersion": i["version"], "status": "backlog",
               "action": "withdraw", "scopeId": i["scopeId"]}),
        None,
    )
    .await;

    // A replaced coordinator loses supervision immediately.
    let issue = assigned_issue("Basket B", &profile).await;
    let (run, epoch) = claim_one(&tok, "c3").await;
    handover_coordinator("Coord Two", "ho-2", generation).await;
    fails(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s2"}),
        Some(&coord),
        403,
    )
    .await;

    // Disabling the worker mid-run fences it at once and rejects its token.
    ok(
        "POST",
        &format!("workers/{worker_id}/disable"),
        json!({"idempotencyKey": "d1"}),
        None,
    )
    .await;
    let lost = run_of(&issue).await;
    assert_eq!(lost["state"], "lost");
    assert_eq!(lost["endReason"], "worker_disabled");
    fails(
        "POST",
        &format!("worker/runs/{run}/heartbeat"),
        json!({"epoch": epoch}),
        Some(&tok),
        403,
    )
    .await;
    assert_eq!(run_of(&issue).await["state"], "lost");

    // A scope edit after queueing makes the pinned run unusable; it is never leased.
    let (_, tok2) = register_worker("fixture-host-2", json!({})).await;
    let issue = assigned_issue("Basket C", &profile).await;
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    let edited = ok(
        "POST",
        &format!("issues/{issue}/update"),
        json!({"idempotencyKey": "u1", "expectedVersion": i["version"], "scopeId": i["scopeId"],
               "title": "Basket C", "description": "", "acceptanceCriteria": "Cheaper"}),
        None,
    )
    .await;
    let i = &edited["issue"];
    ok(
        "POST",
        &format!("issues/{issue}/move"),
        json!({"idempotencyKey": "m2", "expectedVersion": i["version"], "status": "todo",
               "action": "authorize", "scopeId": i["scopeId"]}),
        None,
    )
    .await;
    assert_eq!(run_of(&issue).await["waitingReason"], "stale_scope");
    let none = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c4"}),
        Some(&tok2),
    )
    .await;
    assert!(none["lease"].is_null());
    assert_eq!(run_of(&issue).await["state"], "cancelled");
    Ok(())
}

/// Publish a synthetic skill revision and bind it globally or to SHOP.
async fn bind_skill(key: &str, revision: i32, project: bool) -> Result<String> {
    let c = connect().await?;
    let id: String = c
        .query_one(
            "INSERT INTO skill_version(workspace_id, key, revision, trigger, instructions, digest, source_ref)
             SELECT id, $1, $2::int, 'report', 'Synthetic guidance r' || $2::int, 'digest-' || $1 || '-' || $2::int, 'fixture'
             FROM local_workspace RETURNING id",
            &[&key, &revision],
        )
        .await?
        .get(0);
    c.execute(
        "INSERT INTO skill_binding(workspace_id, key, project_id, skill_version_id, updated_by)
         SELECT w.id, $1, CASE WHEN $3 THEN (SELECT id FROM project WHERE key = 'SHOP') END, $2, 'owner'
         FROM local_workspace w
         ON CONFLICT (workspace_id, key) DO UPDATE SET skill_version_id = excluded.skill_version_id",
        &[&key, &id, &project],
    )
    .await?;
    Ok(id)
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_04_manifest_pins_skills_scope_policy_and_environment() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_04", &lock).await?;
    let _guard = WorkerTestGuard;

    let global_r1 = bind_skill("report-style", 1, false).await?;
    let project_r1 = bind_skill("shop-tone", 1, true).await?;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(
        &coord,
        "Reporter",
        json!({"skillRefs": ["report-style", "shop-tone"]}),
    )
    .await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;

    let issue = assigned_issue("Basket A", &profile).await;
    // The owner can inspect exactly what will run before and after dispatch.
    let manifest = run_of(&issue).await["manifest"].clone();
    assert_eq!(manifest["requirements"]["runtime"], "fake");
    assert_eq!(manifest["requirements"]["environment"], "scratch");
    assert_eq!(manifest["policy"]["number"], 1);
    let skills = manifest["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0]["skillVersionId"], global_r1);
    assert_eq!(skills[0]["origin"], "global");
    assert_eq!(skills[1]["skillVersionId"], project_r1);
    assert_eq!(skills[1]["origin"], "project");

    let (run, epoch) = claim_one(&tok, "c1").await;
    // A global skill changes and the policy is edited during execution.
    let global_r2 = bind_skill("report-style", 2, false).await?;
    set_policy("p2", json!({"merge": "deny"})).await;
    let during = run_of(&issue).await;
    assert_eq!(during["manifest"]["skills"][0]["skillVersionId"], global_r1);
    assert_eq!(during["manifest"]["policy"]["number"], 1);
    // The pin is enforced by the database, not only by this code path.
    let tamper = connect()
        .await?
        .execute(
            "UPDATE run SET manifest = '{}'::jsonb WHERE id = $1",
            &[&run],
        )
        .await;
    assert!(tamper.is_err());

    // A retry reproduces the configuration exactly.
    ok(
        "POST",
        &format!("worker/runs/{run}/complete"),
        json!({"epoch": epoch, "exitCode": 2}),
        Some(&tok),
    )
    .await;
    let retried = ok(
        "POST",
        &format!("runs/{run}/retry"),
        json!({"idempotencyKey": "r1"}),
        None,
    )
    .await;
    assert_eq!(retried["run"]["manifestDigest"], during["manifestDigest"]);

    // A new assignment picks up the update.
    let next = assigned_issue("Basket B", &profile).await;
    let fresh = run_of(&next).await["manifest"].clone();
    assert_eq!(fresh["skills"][0]["skillVersionId"], global_r2);
    assert_eq!(fresh["policy"]["number"], 2);

    // An unresolved skill reference fails closed before dispatch.
    let broken = agent(&coord, "Broken", json!({"skillRefs": ["no-such-skill"]})).await;
    let held = assigned_issue("Basket C", &broken).await;
    let view = run_of(&held).await;
    assert_eq!(view["waitingReason"], "missing_skill");
    assert_eq!(
        view["manifest"]["unresolvedSkills"],
        json!(["no-such-skill"])
    );
    Ok(())
}

fn candidate(id: &str) -> worker::Candidate {
    worker::Candidate {
        id: id.to_owned(),
        origin: "real".to_owned(),
        runtimes: vec!["model-runtime".to_owned()],
        environments: vec!["scratch".to_owned()],
        capacity: 1,
        busy: 0,
        host_kind: "always_on".to_owned(),
        inference: "local".to_owned(),
        billing: "none".to_owned(),
        online: true,
    }
}

#[test]
fn pc07_05_placement_fails_closed_with_a_reason() {
    let need = worker::Need {
        runtime: "model-runtime".to_owned(),
        environment: "scratch".to_owned(),
        local_only: false,
        budget_cents: 0,
    };
    let starting = projects::starting_policy_rules();
    let reason = |need: &worker::Need, rules: &Value, w: Vec<worker::Candidate>| {
        worker::place(need, rules, &w).map(|c| c.id.clone())
    };
    let mut fake = candidate("fake");
    fake.origin = "fake".to_owned();
    fake.runtimes = vec!["fake".to_owned()];
    assert_eq!(
        reason(&need, &starting, vec![fake.clone()]),
        Err("missing_capability")
    );
    assert_eq!(reason(&need, &starting, vec![]), Err("missing_capability"));

    // A private local task never escalates to cloud inference.
    let mut cloud = candidate("cloud");
    cloud.inference = "cloud".to_owned();
    let private = worker::Need {
        local_only: true,
        ..need.clone()
    };
    assert_eq!(
        reason(&private, &starting, vec![cloud.clone()]),
        Err("local_only")
    );
    // Cloud inference otherwise needs explicit project authority (new_provider = allow).
    assert_eq!(
        reason(&need, &starting, vec![cloud.clone()]),
        Err("cloud_not_authorized")
    );

    // Direct API billing needs api_spend authority and a positive profile budget.
    let mut paid = candidate("paid");
    paid.billing = "api".to_owned();
    assert_eq!(
        reason(&need, &starting, vec![paid.clone()]),
        Err("budget_required")
    );
    let spend = json!({"api_spend": "allow"});
    assert_eq!(
        reason(&need, &spend, vec![paid.clone()]),
        Err("budget_required")
    );
    let funded = worker::Need {
        budget_cents: 500,
        ..need.clone()
    };
    // Even with authority, a real adapter stays closed until PC-06 selects a sandbox.
    assert_eq!(
        reason(&funded, &spend, vec![paid]),
        Err("isolation_unverified")
    );
    assert_eq!(
        reason(&need, &starting, vec![candidate("real")]),
        Err("isolation_unverified")
    );
    assert!(worker::real_execution_gate().is_err());

    // With the fake adapter: an offline desktop is never woken; capacity is respected.
    let fake_need = worker::Need {
        runtime: "fake".to_owned(),
        ..need.clone()
    };
    let mut desktop = fake.clone();
    desktop.host_kind = "desktop".to_owned();
    desktop.online = false;
    assert_eq!(
        reason(&fake_need, &starting, vec![desktop.clone()]),
        Err("wake_required")
    );
    let mut offline = fake.clone();
    offline.online = false;
    assert_eq!(
        reason(&fake_need, &starting, vec![offline]),
        Err("worker_offline")
    );
    let mut full = fake.clone();
    full.busy = 1;
    assert_eq!(
        reason(&fake_need, &starting, vec![full.clone()]),
        Err("at_capacity")
    );
    // An online always-on worker is preferred over waking anything.
    assert_eq!(
        reason(&fake_need, &starting, vec![desktop, full, fake]),
        Ok("fake".to_owned())
    );
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_06_real_adapters_register_but_cannot_claim_before_isolation() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_06", &lock).await?;
    let _guard = WorkerTestGuard;

    // Origin is explicit and cannot be disguised in either direction.
    for bad in [
        json!({"name": "a", "adapterOrigin": "fake", "runtimes": ["model-runtime"]}),
        json!({"name": "b", "adapterOrigin": "real", "runtimes": ["fake"]}),
        json!({"name": "c", "adapterOrigin": "real", "runtimes": ["fake", "model-runtime"]}),
        json!({"name": "d", "adapterOrigin": "mock"}),
    ] {
        let mut body = json!({"idempotencyKey": format!("bad-{}", bad["name"]),
            "runtimes": ["fake"], "environments": ["scratch"], "capacity": 1,
            "hostKind": "always_on", "inference": "local", "billing": "none"});
        body.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        fails("POST", "workers", body, None, 400).await;
    }
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    // Workers are registered only by the owner.
    let by_coord = json!({"idempotencyKey": "wc", "name": "x", "adapterOrigin": "fake",
        "runtimes": ["fake"], "environments": ["scratch"], "capacity": 1,
        "hostKind": "always_on", "inference": "local", "billing": "none"});
    fails("POST", "workers", by_coord, Some(&coord), 403).await;

    let (_, real_tok) = register_worker(
        "provider-host",
        json!({"adapterOrigin": "real", "runtimes": ["model-runtime"]}),
    )
    .await;
    let profile = agent(&coord, "Provider", json!({"runtime": "model-runtime"})).await;
    let issue = assigned_issue("Provider task", &profile).await;
    let claim = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "c1"}),
        Some(&real_tok),
    )
    .await;
    assert!(claim["lease"].is_null());
    assert_eq!(claim["reason"], "isolation_unverified");
    let view = run_of(&issue).await;
    assert_eq!(view["state"], "queued");
    assert_eq!(view["waitingReason"], "isolation_unverified");
    assert!(view["adapterOrigin"].is_null());
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "todo");

    // Registered but never in contact: a desktop needs an approved wake; nothing wakes it.
    let fake_profile = agent(&coord, "Reporter", json!({})).await;
    register_worker("desktop", json!({"hostKind": "desktop"})).await;
    let waiting = assigned_issue("Desktop task", &fake_profile).await;
    assert_eq!(run_of(&waiting).await["waitingReason"], "wake_required");

    // Listing shows each worker's origin to the owner.
    let workers = ok("GET", "workers", Value::Null, None).await;
    let origins: Vec<&str> = workers["workers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["adapterOrigin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["real", "fake"]);
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_07_requested_changes_queue_a_followup_on_the_reviewed_base() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_07", &lock).await?;
    let _guard = WorkerTestGuard;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let issue = assigned_issue("Basket A", &profile).await;
    let (run, epoch) = claim_one(&tok, "c1").await;
    let v1 = json!({"epoch": epoch, "name": "report.md", "mediaType": "text/markdown", "content": "# v1\n"});
    ok(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        v1,
        Some(&tok),
    )
    .await;
    let done = ok(
        "POST",
        &format!("worker/runs/{run}/complete"),
        json!({"epoch": epoch, "exitCode": 0}),
        Some(&tok),
    )
    .await;
    let rev1 = done["revisionIds"][0].as_str().unwrap().to_owned();

    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    ok(
        "POST",
        &format!("issues/{issue}/reviews"),
        json!({"idempotencyKey": "rc", "expectedVersion": i["version"], "revisionId": rev1,
               "verdict": "request_changes", "feedback": "List the cheapest market first"}),
        None,
    )
    .await;
    let follow = run_of(&issue).await;
    assert_eq!(follow["state"], "queued");
    assert_eq!(follow["manifest"]["profile"]["profileId"], profile);
    assert_eq!(follow["manifest"]["workspace"]["baseRevisionId"], rev1);
    assert_eq!(
        follow["manifest"]["instructions"],
        "List the cheapest market first"
    );

    // The follow-up runs under a fresh lease and produces v2 after v1.
    let (run2, epoch2) = claim_one(&tok, "c2").await;
    assert_ne!(run2, run);
    let v2 = json!({"epoch": epoch2, "name": "report.md", "mediaType": "text/markdown", "content": "# v2\n"});
    ok(
        "POST",
        &format!("worker/runs/{run2}/outputs"),
        v2,
        Some(&tok),
    )
    .await;
    ok(
        "POST",
        &format!("worker/runs/{run2}/complete"),
        json!({"epoch": epoch2, "exitCode": 0}),
        Some(&tok),
    )
    .await;
    let arts = ok(
        "GET",
        &format!("issues/{issue}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    let revs = arts["artifacts"][0]["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 2);
    assert_eq!(revs[1]["previousId"], rev1);
    assert_eq!(revs[0]["verdict"], "request_changes");
    Ok(())
}

// ---------------------------------------------------------------------------
// The separate worker library against a real listening server
// ---------------------------------------------------------------------------

use axum::response::IntoResponse as _;
use black_shores_worker as bw;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Serve the authenticated API on an ephemeral loopback port, like a deployed server.
async fn serve_api() -> (String, tokio::task::JoinHandle<()>) {
    let (base, handle, _) = serve_api_with_outage().await;
    (base, handle)
}

/// As `serve_api`, plus a switch that makes every request fail with 503 as an
/// unreachable or restarting server would, without touching the database.
async fn serve_api_with_outage() -> (String, tokio::task::JoinHandle<()>, Arc<AtomicBool>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let down = Arc::new(AtomicBool::new(false));
    let flag = down.clone();
    let app = api::service(axum::routing::get(ready)).layer(axum::middleware::from_fn(
        move |req: axum::extract::Request, next: axum::middleware::Next| {
            let flag = flag.clone();
            async move {
                if flag.load(Ordering::SeqCst) {
                    return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                next.run(req).await
            }
        },
    ));
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), handle, down)
}

/// Wait for the hanging fixture to record its shell and background child.
async fn fixture_pids(dir: &std::path::Path) -> (i32, i32) {
    for _ in 0..200 {
        if let Some(Ok(entry)) = std::fs::read_dir(dir).unwrap().next() {
            let read = |n: &str| {
                std::fs::read_to_string(entry.path().join(n))
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok())
            };
            if let (Some(task), Some(child)) = (read("task.pid"), read("child.pid")) {
                return (task, child);
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("hanging fixture never started");
}

/// A process is gone once it no longer exists or is only an unreaped zombie.
fn gone(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
    }
}

fn state_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bs-worker-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_worker(
    base: &str,
    token: &str,
    scenario: bw::Scenario,
    dir: &std::path::Path,
) -> bw::Worker {
    bw::Worker {
        client: bw::Client::new(base, token),
        runtime: Arc::new(bw::FakeRuntime { scenario }),
        launcher: Arc::new(bw::TrustedFixtureLauncher),
        config: bw::Config {
            state_dir: dir.to_owned(),
            heartbeat_every: Duration::from_millis(100),
            lease_timeout: Duration::from_secs(2),
            kill_grace: Duration::from_millis(300),
        },
    }
}

fn empty_dir(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).unwrap().next().is_none()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_08_worker_process_reports_a_fixture_run_for_review() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_08", &lock).await?;
    let _guard = WorkerTestGuard;
    let (base, server) = serve_api().await;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let dir = state_dir("08");
    let worker = fake_worker(&base, &tok, bw::Scenario::Report, &dir);

    // Nothing queued: the worker polls and idles.
    assert_eq!(worker.poll_once().await.unwrap(), None);

    let issue = assigned_issue("Basket A", &profile).await;
    let outcome = worker.poll_once().await.unwrap().expect("a lease");
    let bw::Outcome::Reported { run_id, state } = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(state, "succeeded");

    // The fixture's bytes became a revision awaiting review; nothing was accepted.
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    assert_eq!(i["status"], "in_review");
    let arts = ok(
        "GET",
        &format!("issues/{issue}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    let rev = &arts["artifacts"][0]["revisions"][0];
    assert!(rev["verdict"].is_null());
    let url = rev["files"][0]["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/")
        .to_owned();
    let stored: Vec<u8> = crate::connect()
        .await
        .unwrap()
        .query_one(
            "SELECT b.bytes FROM revision_file f JOIN blob b ON b.id=f.blob_id
              WHERE f.revision_id=$1",
            &[&rev["id"].as_str().unwrap()],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        String::from_utf8(stored)
            .unwrap()
            .contains("Market B is cheapest")
    );
    // Worker bytes are untrusted: the control-plane origin never serves them
    // (previews need the separate-origin gateway).
    let (st, _) = send_http("GET", &url, Value::Null, None).await;
    assert_eq!(st, 404);
    let run = run_of(&issue).await;
    assert_eq!(run["id"], run_id);
    assert_eq!(run["adapterOrigin"], "fake");
    assert!(!run["events"].as_array().unwrap().is_empty());
    // Scratch space is discarded after reporting.
    assert!(empty_dir(&dir));

    // Failing and silent fixtures fail the run with a visible reason.
    for (title, scenario, reason) in [
        (
            "Basket B",
            bw::Scenario::Fail(4),
            "Run failed with exit code 4",
        ),
        (
            "Basket C",
            bw::Scenario::Silent,
            "Run finished without a registered output",
        ),
    ] {
        let issue = assigned_issue(title, &profile).await;
        let w = fake_worker(&base, &tok, scenario, &dir);
        let out = w.poll_once().await.unwrap().unwrap();
        assert!(
            matches!(&out, bw::Outcome::Reported { state, .. } if state == "failed"),
            "{out:?}"
        );
        let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
        assert_eq!(i["blockedReason"], reason);
    }
    server.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_09_owner_stop_kills_the_whole_task_group() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_09", &lock).await?;
    let _guard = WorkerTestGuard;
    let (base, server) = serve_api().await;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Sleeper", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let dir = state_dir("09");
    let issue = assigned_issue("Basket A", &profile).await;
    let worker = fake_worker(&base, &tok, bw::Scenario::Hang, &dir);
    let running = tokio::spawn(async move { worker.poll_once().await });
    let (task, child) = fixture_pids(&dir).await;
    assert!(!gone(task) && !gone(child));

    let run = run_of(&issue).await["id"].as_str().unwrap().to_owned();
    ok(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s1"}),
        Some(&coord),
    )
    .await;
    let out = tokio::time::timeout(Duration::from_secs(5), running)
        .await??
        .unwrap();
    assert_eq!(
        out,
        Some(bw::Outcome::Fenced {
            run_id: run.clone(),
            state: "stopped".into()
        })
    );
    // The shell and its background child both stopped; nothing was reported.
    assert!(gone(task) && gone(child), "task group survived a stop");
    let r = run_of(&issue).await;
    assert_eq!(r["state"], "stopped");
    assert_eq!(r["outputs"].as_array().map_or(0, Vec::len), 0);
    let arts = ok(
        "GET",
        &format!("issues/{issue}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    assert!(arts["artifacts"].as_array().unwrap().is_empty());
    assert!(empty_dir(&dir));
    server.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_10_lease_loss_stops_the_task_and_fences_late_writes() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_10", &lock).await?;
    let _guard = WorkerTestGuard;
    let (base, server, down) = serve_api_with_outage().await;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Sleeper", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let dir = state_dir("10");

    // 1. The server reaps an expired lease: the next heartbeat is fenced as lost.
    let issue = assigned_issue("Basket A", &profile).await;
    let worker = fake_worker(&base, &tok, bw::Scenario::Hang, &dir);
    let running = tokio::spawn(async move { worker.poll_once().await });
    let (task, child) = fixture_pids(&dir).await;
    let run = run_of(&issue).await["id"].as_str().unwrap().to_owned();
    kill_lease(&run).await?;
    let out = tokio::time::timeout(Duration::from_secs(5), running)
        .await??
        .unwrap();
    assert_eq!(
        out,
        Some(bw::Outcome::Fenced {
            run_id: run.clone(),
            state: "lost".into()
        })
    );
    assert!(
        gone(task) && gone(child),
        "task group survived a lost lease"
    );
    assert_eq!(run_of(&issue).await["state"], "lost");

    // 2. The server becomes unreachable: the worker stops locally before the server
    // could reassign the run, and reports nothing.
    let issue = assigned_issue("Basket B", &profile).await;
    let worker = fake_worker(&base, &tok, bw::Scenario::Hang, &dir);
    let running = tokio::spawn(async move { worker.poll_once().await });
    let (task, child) = fixture_pids(&dir).await;
    let run = run_of(&issue).await["id"].as_str().unwrap().to_owned();
    down.store(true, Ordering::SeqCst);
    let out = tokio::time::timeout(Duration::from_secs(8), running)
        .await??
        .unwrap();
    assert_eq!(
        out,
        Some(bw::Outcome::LeaseLost {
            run_id: run.clone()
        })
    );
    assert!(
        gone(task) && gone(child),
        "task group survived an unreachable server"
    );
    down.store(false, Ordering::SeqCst);
    // The server still holds the lease until it expires, then reaps it.
    assert_eq!(run_of(&issue).await["state"], "running");
    kill_lease(&run).await?;
    assert_eq!(run_of(&issue).await["state"], "lost");
    assert!(empty_dir(&dir));
    server.abort();
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_11_real_adapter_worker_never_claims_until_isolation_is_verified() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_11", &lock).await?;
    let _guard = WorkerTestGuard;
    let (base, server) = serve_api().await;

    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let issue = assigned_issue("Basket A", &profile).await;
    let dir = state_dir("11");
    // A provider CLI is a real adapter: the worker refuses before asking for a lease.
    let worker = bw::Worker {
        runtime: Arc::new(bw::ProviderCli {
            program: "/bin/true".into(),
            args: vec![],
        }),
        ..fake_worker(&base, &tok, bw::Scenario::Report, &dir)
    };
    assert_eq!(
        worker.poll_once().await,
        Err(bw::WorkerError::Refused(bw::Refusal::IsolationUnverified))
    );
    assert_eq!(run_of(&issue).await["state"], "queued");
    assert!(empty_dir(&dir));
    server.abort();
    Ok(())
}

// ---------------------------------------------------------------------------
// Review fixes (Neon REQUEST_CHANGES on PC-07)
// ---------------------------------------------------------------------------

/// Upload a retained output for a held lease, as a worker would.
async fn upload(tok: &str, run: &str, epoch: i64, content: &str) -> Value {
    ok(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        json!({"epoch": epoch, "name": "report.md", "mediaType": "text/markdown",
               "content": content}),
        Some(tok),
    )
    .await
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_12_worker_tokens_reach_only_the_worker_protocol() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_12", &lock).await?;
    let _guard = WorkerTestGuard;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let issue = assigned_issue("Basket A", &profile).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let (run, _) = claim_one(&tok, "c1").await;

    for (method, path, body) in [
        ("GET", "projects".to_owned(), Value::Null),
        ("GET", "projects/SHOP/board".to_owned(), Value::Null),
        ("GET", format!("issues/{issue}"), Value::Null),
        ("GET", format!("issues/{issue}/run"), Value::Null),
        ("GET", "workers".to_owned(), Value::Null),
        ("GET", "events".to_owned(), Value::Null),
        ("POST", "events/ack".to_owned(), json!({})),
        ("POST", "actions/request".to_owned(), json!({})),
        ("POST", "actions/execute".to_owned(), json!({})),
        (
            "POST",
            "mcp".to_owned(),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        ),
        (
            "POST",
            format!("runs/{run}/stop"),
            json!({"idempotencyKey": "s1"}),
        ),
        (
            "POST",
            format!("issues/{issue}/assign"),
            json!({"idempotencyKey": "a1"}),
        ),
        (
            "POST",
            "workers".to_owned(),
            json!({"idempotencyKey": "w9"}),
        ),
    ] {
        let denied = fails(method, &path, body, Some(&tok), 403).await;
        assert_eq!(
            denied["reason"], "worker_scope",
            "{method} {path}: {denied}"
        );
    }
    // The lease protocol itself still works, and nothing above changed the run.
    ok(
        "POST",
        &format!("worker/runs/{run}/heartbeat"),
        json!({"epoch": 1}),
        Some(&tok),
    )
    .await;
    assert_eq!(run_of(&issue).await["state"], "running");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_13_failed_or_stopped_runs_with_outputs_retry_without_reconcile() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_13", &lock).await?;
    let _guard = WorkerTestGuard;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;

    // Failed with a partial output: retry is allowed and the output is never published.
    let failed = assigned_issue("Basket A", &profile).await;
    let (run, epoch) = claim_one(&tok, "c1").await;
    upload(&tok, &run, epoch, "# partial").await;
    ok(
        "POST",
        &format!("worker/runs/{run}/complete"),
        json!({"epoch": epoch, "exitCode": 1}),
        Some(&tok),
    )
    .await;
    assert_eq!(run_of(&failed).await["state"], "failed");
    let retried = ok(
        "POST",
        &format!("runs/{run}/retry"),
        json!({"idempotencyKey": "r1"}),
        Some(&coord),
    )
    .await;
    assert_eq!(retried["run"]["state"], "queued");
    fails(
        "POST",
        &format!("runs/{run}/reconcile"),
        json!({"idempotencyKey": "rc1"}),
        Some(&coord),
        409,
    )
    .await;
    let arts = ok(
        "GET",
        &format!("issues/{failed}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    assert!(arts["artifacts"].as_array().unwrap().is_empty(), "{arts}");

    // Stopped after an upload: retry is allowed too.
    let (run2, _) = claim_one(&tok, "c2").await; // the retried attempt of Basket A
    ok(
        "POST",
        &format!("runs/{run2}/stop"),
        json!({"idempotencyKey": "s0"}),
        Some(&coord),
    )
    .await;
    let stopped = assigned_issue("Basket B", &profile).await;
    let (run, epoch) = claim_one(&tok, "c3").await;
    upload(&tok, &run, epoch, "# partial").await;
    ok(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s1"}),
        Some(&coord),
    )
    .await;
    assert_eq!(run_of(&stopped).await["state"], "stopped");
    let retried = ok(
        "POST",
        &format!("runs/{run}/retry"),
        json!({"idempotencyKey": "r2"}),
        Some(&coord),
    )
    .await;
    assert_eq!(retried["run"]["state"], "queued");

    // A lost lease with outputs still requires reconciliation first.
    let (run, epoch) = claim_one(&tok, "c4").await;
    upload(&tok, &run, epoch, "# finished").await;
    kill_lease(&run).await?;
    let refused = fails(
        "POST",
        &format!("runs/{run}/retry"),
        json!({"idempotencyKey": "r3"}),
        Some(&coord),
        409,
    )
    .await;
    assert_eq!(refused["error"], "reconcile_required");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_14_writes_are_fenced_before_dedup_and_conflicts_rejected() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_14", &lock).await?;
    let _guard = WorkerTestGuard;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let issue = assigned_issue("Basket A", &profile).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;
    let (run, epoch) = claim_one(&tok, "c1").await;
    let events = format!("worker/runs/{run}/events");
    let ev =
        |message: &str| json!({"epoch": epoch, "seq": 1, "kind": "progress", "message": message});

    let first = ok("POST", &events, ev("Read fixture"), Some(&tok)).await;
    assert_eq!(first["deduplicated"], false);
    let again = ok("POST", &events, ev("Read fixture"), Some(&tok)).await;
    assert_eq!(again["deduplicated"], true);
    let clash = fails("POST", &events, ev("Something else"), Some(&tok), 409).await;
    assert_eq!(clash["error"], "event_conflict");
    let clash = fails(
        "POST",
        &events,
        json!({"epoch": epoch, "seq": 1, "kind": "log", "message": "Read fixture"}),
        Some(&tok),
        409,
    )
    .await;
    assert_eq!(clash["error"], "event_conflict");
    upload(&tok, &run, epoch, "# report").await;
    assert_eq!(
        upload(&tok, &run, epoch, "# report").await["deduplicated"],
        true
    );

    // After a stop, even an exact resend is fenced so the worker learns to stop.
    ok(
        "POST",
        &format!("runs/{run}/stop"),
        json!({"idempotencyKey": "s1"}),
        Some(&coord),
    )
    .await;
    let fenced = fails("POST", &events, ev("Read fixture"), Some(&tok), 409).await;
    assert_eq!(fenced["error"], "stale_epoch");
    assert_eq!(fenced["state"], "stopped");
    let fenced = fails(
        "POST",
        &format!("worker/runs/{run}/outputs"),
        json!({"epoch": epoch, "name": "report.md", "mediaType": "text/markdown",
               "content": "# report"}),
        Some(&tok),
        409,
    )
    .await;
    assert_eq!(fenced["error"], "stale_epoch");
    let r = run_of(&issue).await;
    assert_eq!(r["events"].as_array().unwrap().len(), 1, "{r}");
    Ok(())
}

#[test]
fn pc07_15_placement_prefers_an_available_always_on_worker() {
    let need = worker::Need {
        runtime: "fake".to_owned(),
        environment: "scratch".to_owned(),
        local_only: false,
        budget_cents: 0,
    };
    let fake = |id: &str, host: &str| worker::Candidate {
        origin: "fake".to_owned(),
        runtimes: vec!["fake".to_owned()],
        host_kind: host.to_owned(),
        ..candidate(id)
    };
    let desktop = fake("desk", "desktop");
    let server = fake("srv", "always_on");
    let both = [desktop.clone(), server.clone()];
    assert_eq!(worker::place(&need, &json!({}), &both).unwrap().id, "srv");
    // Busy or offline always-on workers do not hold work back from a desktop.
    let busy = worker::Candidate {
        busy: 1,
        ..server.clone()
    };
    assert_eq!(
        worker::place(&need, &json!({}), &[desktop.clone(), busy])
            .unwrap()
            .id,
        "desk"
    );
    let away = worker::Candidate {
        online: false,
        ..server
    };
    assert_eq!(
        worker::place(&need, &json!({}), &[desktop, away])
            .unwrap()
            .id,
        "desk"
    );
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_15_claim_leaves_work_to_an_available_always_on_worker() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_15", &lock).await?;
    let _guard = WorkerTestGuard;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, desk) = register_worker("desk", json!({"hostKind": "desktop"})).await;
    let (_, srv) = register_worker("srv", json!({})).await;
    // The always-on worker checks in (no work yet), so it counts as available.
    let idle = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "srv0"}),
        Some(&srv),
    )
    .await;
    assert!(idle["lease"].is_null());

    let issue = assigned_issue("Basket A", &profile).await;
    let deferred = ok(
        "POST",
        "worker/claim",
        json!({"idempotencyKey": "d1"}),
        Some(&desk),
    )
    .await;
    assert!(deferred["lease"].is_null(), "{deferred}");
    assert_eq!(deferred["reason"], "always_on_preferred");
    assert_eq!(run_of(&issue).await["state"], "queued");
    let (run, _) = claim_one(&srv, "srv1").await;
    assert_eq!(run_of(&issue).await["id"], run);

    // With the always-on worker at capacity, the desktop takes the next run.
    let next = assigned_issue("Basket B", &profile).await;
    claim_one(&desk, "d2").await;
    assert_eq!(run_of(&next).await["state"], "running");
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc07_16_archived_projects_and_stale_scopes_refuse_retry_and_reconcile() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc07_16", &lock).await?;
    let _guard = WorkerTestGuard;
    let (_, coord, _) = handover_coordinator("Coord", "ho-1", 0).await;
    let profile = agent(&coord, "Reporter", json!({})).await;
    let (_, tok) = register_worker("fixture-host", json!({})).await;

    // Stale scope: a lost run's outputs were made for the old scope.
    let issue = assigned_issue("Basket A", &profile).await;
    let (run, epoch) = claim_one(&tok, "c1").await;
    upload(&tok, &run, epoch, "# old scope").await;
    kill_lease(&run).await?;
    let i = ok("GET", &format!("issues/{issue}"), Value::Null, None).await;
    ok(
        "POST",
        &format!("issues/{issue}/update"),
        json!({"idempotencyKey": "u1", "expectedVersion": i["version"], "scopeId": i["scopeId"],
              "title": "Basket A", "description": "", "acceptanceCriteria": "Cheaper"}),
        None,
    )
    .await;
    for (op, key) in [("reconcile", "rc1"), ("retry", "r1")] {
        let refused = fails(
            "POST",
            &format!("runs/{run}/{op}"),
            json!({"idempotencyKey": key}),
            Some(&coord),
            409,
        )
        .await;
        assert_eq!(refused["error"], "stale_scope", "{op}: {refused}");
    }

    // Archived project: neither a failed run's retry nor a lost run's reconcile runs.
    let failed = assigned_issue("Basket B", &profile).await;
    let (frun, fepoch) = claim_one(&tok, "c2").await;
    ok(
        "POST",
        &format!("worker/runs/{frun}/complete"),
        json!({"epoch": fepoch, "exitCode": 2}),
        Some(&tok),
    )
    .await;
    let lost = assigned_issue("Basket C", &profile).await;
    let (lrun, lepoch) = claim_one(&tok, "c3").await;
    upload(&tok, &lrun, lepoch, "# done").await;
    kill_lease(&lrun).await?;
    // Archive SHOP directly: the demo fixtures keep their own runs active, which the
    // archive command (not under test here) rightly refuses.
    connect()
        .await?
        .execute(
            "UPDATE project SET archived_at = clock_timestamp() WHERE key = 'SHOP'",
            &[],
        )
        .await?;
    for (run, op, key) in [
        (&frun, "retry", "r2"),
        (&lrun, "reconcile", "rc2"),
        (&lrun, "retry", "r3"),
    ] {
        let refused = fails(
            "POST",
            &format!("runs/{run}/{op}"),
            json!({"idempotencyKey": key}),
            Some(&coord),
            409,
        )
        .await;
        assert_eq!(refused["error"], "archived_project", "{op}: {refused}");
    }
    assert_eq!(run_of(&failed).await["state"], "failed");
    let arts = ok(
        "GET",
        &format!("issues/{lost}/artifacts"),
        Value::Null,
        None,
    )
    .await;
    assert!(arts["artifacts"].as_array().unwrap().is_empty(), "{arts}");
    Ok(())
}
