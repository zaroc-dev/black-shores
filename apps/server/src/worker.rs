//! PC-07: leased execution through registered outbound workers (E3, E4, B2).
//!
//! An assignment of a non-fixture profile queues a run with a pinned manifest. A worker
//! authenticates with its own token, claims an eligible run and holds a lease fenced by
//! an epoch. Heartbeats extend the lease; a missed lease marks the run lost and fences
//! every later write. Uploaded outputs survive loss and are published at most once.
//!
//! Only the deterministic fake adapter over trusted synthetic fixtures may execute. Real
//! adapters register but cannot claim until the PC-06 isolation trial selects a sandbox
//! ([`real_execution_gate`]). Runtime, model and host names stay opaque strings here.
use crate::{
    api::{Error, Result, database, forbidden, invalid, missing},
    auth, authority,
    commands::conflict,
    projects,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use black_shores_protocol as proto;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_postgres::{GenericClient, Transaction};

/// Seconds a lease survives without a heartbeat.
const LEASE_SECONDS: f64 = proto::LEASE_SECONDS as f64;
/// Seconds after the last contact a worker still counts as online.
const ONLINE_SECONDS: f64 = 60.0;
/// Attempts per assignment unless the profile's delegation limits set `maxAttempts`.
const DEFAULT_MAX_ATTEMPTS: i64 = 3;
const MAX_OUTPUT_BYTES: usize = proto::MAX_OUTPUT_BYTES;

/// Whether a real provider adapter may execute task code. It stays closed until the
/// PC-06 trial ([environments](../../../docs/specs/environments.md)) proves a sandbox
/// backend on the worker host. No configuration opens it.
pub fn real_execution_gate() -> std::result::Result<(), &'static str> {
    Err("isolation_unverified")
}

fn error(status: StatusCode, body: Value) -> Error {
    Error(status, body)
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn body_of(body: std::result::Result<Json<Value>, JsonRejection>) -> Result<Value> {
    body.map(|Json(v)| v).map_err(|_| invalid())
}

fn short(raw: &str, max: usize) -> Result<String> {
    let t = raw.trim();
    if t.is_empty() || t.chars().count() > max {
        return Err(invalid());
    }
    Ok(t.to_owned())
}

// ---------------------------------------------------------------------------
// Placement: pure and deterministic, so every fail-closed reason is unit-tested.
// ---------------------------------------------------------------------------

/// What a queued run requires, read from its pinned manifest.
#[derive(Clone, Debug, Default)]
pub struct Need {
    pub runtime: String,
    pub environment: String,
    pub local_only: bool,
    pub budget_cents: i64,
}

impl Need {
    fn from_manifest(m: &Value) -> Self {
        let r = &m["requirements"];
        Self {
            runtime: r["runtime"].as_str().unwrap_or_default().to_owned(),
            environment: r["environment"].as_str().unwrap_or_default().to_owned(),
            local_only: r["localOnly"].as_bool().unwrap_or(false),
            budget_cents: r["budgetCents"].as_i64().unwrap_or(0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub origin: String,
    pub runtimes: Vec<String>,
    pub environments: Vec<String>,
    pub capacity: i32,
    pub busy: i64,
    pub host_kind: String,
    pub inference: String,
    pub billing: String,
    pub online: bool,
}

fn keep<'a>(
    set: Vec<&'a Candidate>,
    reason: &'static str,
    f: impl Fn(&Candidate) -> bool,
) -> std::result::Result<Vec<&'a Candidate>, &'static str> {
    let next: Vec<_> = set.into_iter().filter(|w| f(w)).collect();
    if next.is_empty() {
        Err(reason)
    } else {
        Ok(next)
    }
}

/// Choose a worker for a run or explain, in order, why none qualifies. Nothing here
/// escalates: no cloud fallback for local-only work, no paid API without budget
/// authority, no wake, and no real adapter before the isolation gate opens.
pub fn place<'a>(
    need: &Need,
    rules: &Value,
    workers: &'a [Candidate],
) -> std::result::Result<&'a Candidate, &'static str> {
    let set = keep(workers.iter().collect(), "missing_capability", |w| {
        w.runtimes.contains(&need.runtime) && w.environments.contains(&need.environment)
    })?;
    let set = keep(set, "local_only", |w| {
        !need.local_only || w.inference == "local"
    })?;
    let set = keep(set, "cloud_not_authorized", |w| {
        w.inference == "local" || projects::policy_rule(rules, "new_provider") == "allow"
    })?;
    let set = keep(set, "budget_required", |w| {
        w.billing != "api"
            || (projects::policy_rule(rules, "api_spend") == "allow" && need.budget_cents > 0)
    })?;
    let set = keep(set, "isolation_unverified", |w| {
        w.origin == "fake" || real_execution_gate().is_ok()
    })?;
    let any_desktop = set.iter().any(|w| w.host_kind == "desktop");
    let offline = if any_desktop {
        "wake_required"
    } else {
        "worker_offline"
    };
    let set = keep(set, offline, |w| w.online)?;
    let set = keep(set, "at_capacity", |w| w.busy < i64::from(w.capacity))?;
    // E3.2: an eligible, available always-on worker is preferred over a desktop.
    Ok(set
        .iter()
        .find(|w| w.host_kind == "always_on")
        .copied()
        .unwrap_or(set[0]))
}

async fn candidates(c: &impl GenericClient, only: Option<&str>) -> Result<Vec<Candidate>> {
    let rows = c
        .query(
            "SELECT w.id, w.adapter_origin, w.runtimes, w.environments, w.capacity,
                    (SELECT count(*) FROM run r WHERE r.worker_id = w.id AND r.state = 'running'),
                    w.host_kind, w.inference, w.billing,
                    coalesce(w.last_seen_at > clock_timestamp() - make_interval(secs => $1), false)
             FROM worker w
             JOIN actor a ON a.id = w.actor_id AND a.workspace_id = w.workspace_id
             JOIN local_workspace ws ON ws.id = w.workspace_id
             WHERE a.disabled_at IS NULL AND ($2::text IS NULL OR w.id = $2)
             ORDER BY w.created_at, w.id",
            &[&ONLINE_SECONDS, &only],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| Candidate {
            id: r.get(0),
            origin: r.get(1),
            runtimes: r.get(2),
            environments: r.get(3),
            capacity: r.get(4),
            busy: r.get(5),
            host_kind: r.get(6),
            inference: r.get(7),
            billing: r.get(8),
            online: r.get(9),
        })
        .collect())
}

/// A queued run with the current state its dispatch must be rechecked against.
struct Queued {
    id: String,
    issue_id: String,
    manifest: Value,
    rules: Value,
    gate: Option<&'static str>,
}

/// Queued runs in order, each with the first run-level reason it cannot start now.
async fn queued(c: &impl GenericClient, only: Option<&str>) -> Result<Vec<Queued>> {
    let rows = c
        .query(
            "SELECT r.id, r.issue_id, r.manifest, pv.rules, p.archived_at IS NOT NULL,
                    i.status, i.current_scope_id,
                    EXISTS(SELECT FROM issue_dependency d
                           JOIN issue req ON req.id = d.requires_issue_id
                           WHERE d.issue_id = i.id AND req.status <> 'done')
             FROM run r
             JOIN issue i ON i.id = r.issue_id
             JOIN project p ON p.id = i.project_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE r.state = 'queued' AND r.manifest IS NOT NULL
               AND ($1::text IS NULL OR r.id = $1)
             ORDER BY r.queued_at, r.id",
            &[&only],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let manifest: Value = r.get(2);
            let rules: Value = r.get(3);
            let archived: bool = r.get(4);
            let status: String = r.get(5);
            let scope: String = r.get(6);
            let deps_open: bool = r.get(7);
            let gate = if archived {
                Some("archived_project")
            } else if projects::policy_rule(&rules, "run_authorized") == "deny" {
                Some("policy_denied")
            } else if projects::policy_rule(&rules, "run_authorized") == "ask" {
                Some("approval_required")
            } else if status != "todo" {
                Some("issue_not_ready")
            } else if manifest["scope"]["id"].as_str() != Some(scope.as_str()) {
                Some("stale_scope")
            } else if deps_open {
                Some("dependencies_open")
            } else if manifest["unresolvedSkills"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                Some("missing_skill")
            } else {
                None
            };
            Queued {
                id: r.get(0),
                issue_id: r.get(1),
                manifest,
                rules,
                gate,
            }
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Shared transaction helpers
// ---------------------------------------------------------------------------

/// Serialize with issue commands, which lock the owner row for the same reason.
async fn lock_installation(tx: &Transaction<'_>) -> Result<()> {
    tx.query_opt(
        "SELECT FROM actor a JOIN local_workspace w ON a.workspace_id = w.id
         WHERE a.id = 'owner' AND a.disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(forbidden)?;
    Ok(())
}

/// Advance the issue version and record the change in the issue's domain history.
async fn bump(
    tx: &Transaction<'_>,
    issue: &str,
    actor: &str,
    kind: &str,
    payload: &Value,
    key: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE issue SET version = version + 1 WHERE id = $1",
        &[&issue],
    )
    .await?;
    tx.execute(
        "INSERT INTO domain_event(workspace_id, issue_id, version, actor_id, kind, payload, correlation_id)
         SELECT w.id, i.id, i.version, $2, $3, $4, $5 FROM local_workspace w, issue i WHERE i.id = $1",
        &[&issue, &actor, &kind, payload, &key],
    )
    .await?;
    Ok(())
}

/// The authenticated worker behind the request; refreshes its last contact.
async fn worker_of(tx: &Transaction<'_>, actor: &auth::Actor) -> Result<(String, String)> {
    if actor.kind != "worker" {
        return Err(error(
            StatusCode::FORBIDDEN,
            json!({"error": "forbidden", "reason": "worker_required"}),
        ));
    }
    let row = tx
        .query_opt(
            "UPDATE worker w SET last_seen_at = clock_timestamp()
             FROM actor a, local_workspace ws
             WHERE w.actor_id = $1 AND a.id = w.actor_id AND a.disabled_at IS NULL
               AND ws.id = w.workspace_id
             RETURNING w.id, w.adapter_origin",
            &[&actor.id],
        )
        .await?
        .ok_or_else(forbidden)?;
    Ok((row.get(0), row.get(1)))
}

/// Pin everything a run executes: profile snapshot, resolved skills by exact version,
/// environment, scope, policy and source. Secrets are never part of the snapshot.
pub async fn enqueue(tx: &Transaction<'_>, issue: &str, assignment: &str) -> Result<String> {
    tx.execute(
        "UPDATE run SET state = 'cancelled', finished_at = clock_timestamp(), end_reason = 'superseded'
         WHERE issue_id = $1 AND state = 'queued'",
        &[&issue],
    )
    .await?;
    let row = tx
        .query_one(
            "SELECT a.config_snapshot, a.base_revision_id, a.instructions,
                    s.id, encode(s.digest, 'hex'), pv.id, pv.number, encode(pv.digest, 'hex'),
                    p.key, i.project_id::text
             FROM assignment a
             JOIN issue i ON i.id = a.issue_id
             JOIN scope_version s ON s.id = a.scope_id
             JOIN project p ON p.id = i.project_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             WHERE a.id = $1 AND a.issue_id = $2",
            &[&assignment, &issue],
        )
        .await?;
    let profile: Value = row.get(0);
    let base: Option<String> = row.get(1);
    let project_id: String = row.get(9);
    let mut skills = Vec::new();
    let mut unresolved = Vec::new();
    for key in profile["skillRefs"].as_array().into_iter().flatten() {
        let Some(key) = key.as_str() else { continue };
        let found = tx
            .query_opt(
                "SELECT v.id, v.revision, v.digest, b.project_id IS NULL
                 FROM skill_binding b
                 JOIN skill_version v ON v.id = b.skill_version_id
                 JOIN local_workspace w ON w.id = b.workspace_id
                 WHERE b.key = $1 AND (b.project_id IS NULL OR b.project_id = $2::text::uuid)",
                &[&key, &project_id],
            )
            .await?;
        match found {
            Some(s) => skills.push(json!({
                "key": key,
                "skillVersionId": s.get::<_, String>(0),
                "revision": s.get::<_, i32>(1),
                "digest": s.get::<_, String>(2),
                "origin": if s.get(3) { "global" } else { "project" },
            })),
            None => unresolved.push(key.to_owned()),
        }
    }
    let costs = &profile["costConstraints"];
    let manifest = json!({
        "schema": 1,
        "issueId": issue,
        "assignmentId": assignment,
        "projectKey": row.get::<_, String>(8),
        "instructions": row.get::<_, String>(2),
        "scope": {"id": row.get::<_, String>(3), "digest": row.get::<_, String>(4)},
        "policy": {
            "versionId": row.get::<_, String>(5),
            "number": row.get::<_, i32>(6),
            "digest": row.get::<_, String>(7),
        },
        "profile": profile,
        "requirements": {
            "runtime": profile["runtime"],
            "environment": profile["environment"],
            "localOnly": costs["localOnly"].as_bool().unwrap_or(false),
            "budgetCents": costs["budgetCents"].as_i64().unwrap_or(0),
        },
        "skills": skills,
        "unresolvedSkills": unresolved,
        // A writer gets its own workspace; with no base revision it starts from scratch.
        "workspace": {"mode": "writer", "baseRevisionId": base},
    });
    // serde_json orders object keys, so the serialization is canonical.
    let digest = sha256_hex(manifest.to_string().as_bytes());
    Ok(tx
        .query_one(
            "INSERT INTO run(issue_id, assignment_id, state, manifest, manifest_digest, adapter_origin)
             VALUES ($1, $2, 'queued', $3, $4, NULL) RETURNING id",
            &[&issue, &assignment, &manifest, &digest],
        )
        .await?
        .get(0))
}

/// Withdrawing or cancelling an issue also withdraws its queued (not yet leased) run.
pub async fn cancel_queued(tx: &Transaction<'_>, issue: &str, reason: &str) -> Result<()> {
    tx.execute(
        "UPDATE run SET state = 'cancelled', finished_at = clock_timestamp(), end_reason = $2
         WHERE issue_id = $1 AND state = 'queued'",
        &[&issue, &reason],
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Owner: register, list and disable workers
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RegisterBody {
    idempotency_key: String,
    name: String,
    adapter_origin: String,
    runtimes: Vec<String>,
    environments: Vec<String>,
    capacity: i32,
    host_kind: String,
    inference: String,
    billing: String,
}

fn short_list(items: &[String]) -> Result<Vec<String>> {
    if items.is_empty() || items.len() > 20 {
        return Err(invalid());
    }
    items.iter().map(|s| short(s, 200)).collect()
}

const WORKER_JSON: &str = "jsonb_build_object('id', w.id, 'name', w.name,
    'adapterOrigin', w.adapter_origin, 'runtimes', to_jsonb(w.runtimes),
    'environments', to_jsonb(w.environments), 'capacity', w.capacity,
    'hostKind', w.host_kind, 'inference', w.inference, 'billing', w.billing,
    'disabled', a.disabled_at IS NOT NULL, 'lastSeenAt', w.last_seen_at,
    'busy', (SELECT count(*) FROM run r WHERE r.worker_id = w.id AND r.state = 'running'))";

async fn register(actor: &auth::Actor, body: Value) -> Result<Value> {
    authority_owner(actor)?;
    let request = json!(["worker.register", &body]).to_string();
    let b: RegisterBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let name = short(&b.name, 200)?;
    let runtimes = short_list(&b.runtimes)?;
    let environments = short_list(&b.environments)?;
    let fake = b.adapter_origin == "fake";
    if !matches!(b.adapter_origin.as_str(), "fake" | "real")
        || fake != runtimes.iter().all(|r| r == "fake")
        || (!fake && runtimes.iter().any(|r| r == "fake"))
        || !(1..=64).contains(&b.capacity)
        || !matches!(b.host_kind.as_str(), "always_on" | "desktop")
        || !matches!(b.inference.as_str(), "local" | "cloud")
        || !matches!(b.billing.as_str(), "none" | "subscription" | "api")
    {
        return Err(invalid());
    }
    let mut c = database().await?;
    let tx = c.transaction().await?;
    lock_installation(&tx).await?;
    if let Some(done) =
        authority::check_receipt(&tx, &actor.id, "worker.register", &key, &request).await?
    {
        // The token is shown once; a replay confirms the worker without revealing it.
        return Ok(done);
    }
    if tx
        .query_opt(
            "SELECT FROM worker w JOIN local_workspace ws ON ws.id = w.workspace_id
             WHERE lower(btrim(w.name)) = lower($1)",
            &[&name],
        )
        .await?
        .is_some()
    {
        return Err(conflict("worker_name_taken"));
    }
    let actor_id: String = tx
        .query_one(
            "INSERT INTO actor(id, workspace_id, kind, name)
             SELECT 'worker-' || gen_random_uuid()::text, id, 'worker', $1 FROM local_workspace
             RETURNING id",
            &[&name],
        )
        .await?
        .get(0);
    let doc: Value = tx
        .query_one(
            &format!(
                "WITH w AS (
                    INSERT INTO worker(workspace_id, actor_id, name, adapter_origin, runtimes,
                        environments, capacity, host_kind, inference, billing, registered_by)
                    SELECT id, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10 FROM local_workspace
                    RETURNING *
                 )
                 SELECT {WORKER_JSON} FROM w JOIN actor a ON a.id = w.actor_id"
            ),
            &[
                &actor_id,
                &name,
                &b.adapter_origin,
                &runtimes,
                &environments,
                &b.capacity,
                &b.host_kind,
                &b.inference,
                &b.billing,
                &actor.id,
            ],
        )
        .await?
        .get(0);
    let token = auth::issue_service_token(&tx, &actor_id, None, "worker").await?;
    let receipt = json!({"worker": doc, "token": null});
    authority::store_receipt(&tx, &actor.id, "worker.register", &key, &request, &receipt).await?;
    tx.commit().await?;
    Ok(json!({"worker": doc, "token": token}))
}

fn authority_owner(actor: &auth::Actor) -> Result<()> {
    if actor.id != "owner" || actor.kind != "human" {
        return Err(error(
            StatusCode::FORBIDDEN,
            json!({"error": "forbidden", "reason": "owner_required"}),
        ));
    }
    Ok(())
}

async fn list() -> Result<Value> {
    let c = database().await?;
    let rows: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({WORKER_JSON} ORDER BY w.created_at, w.id), '[]')
                 FROM worker w JOIN actor a ON a.id = w.actor_id
                 JOIN local_workspace ws ON ws.id = w.workspace_id"
            ),
            &[],
        )
        .await?
        .get(0);
    Ok(json!({ "workers": rows }))
}

/// Disable a worker: its token stops working and its live leases are lost and fenced.
async fn disable(actor: &auth::Actor, worker: &str, body: Value) -> Result<Value> {
    authority_owner(actor)?;
    let request = json!(["worker.disable", worker, &body]).to_string();
    let b: KeyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    lock_installation(&tx).await?;
    if let Some(done) =
        authority::check_receipt(&tx, &actor.id, "worker.disable", &key, &request).await?
    {
        return Ok(done);
    }
    let found = tx
        .execute(
            "UPDATE actor a SET disabled_at = coalesce(a.disabled_at, clock_timestamp())
             FROM worker w JOIN local_workspace ws ON ws.id = w.workspace_id
             WHERE w.id = $1 AND a.id = w.actor_id",
            &[&worker],
        )
        .await?;
    if found == 0 {
        return Err(missing());
    }
    let live = tx
        .query(
            "SELECT id FROM run WHERE worker_id = $1 AND state = 'running' ORDER BY id FOR UPDATE",
            &[&worker],
        )
        .await?;
    for r in &live {
        lose(&tx, r.get(0), "worker_disabled").await?;
    }
    let doc: Value = tx
        .query_one(
            &format!(
                "SELECT {WORKER_JSON} FROM worker w JOIN actor a ON a.id = w.actor_id WHERE w.id = $1"
            ),
            &[&worker],
        )
        .await?
        .get(0);
    let result = json!({"worker": doc, "lostRuns": live.len()});
    authority::store_receipt(&tx, &actor.id, "worker.disable", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// Worker protocol: claim, heartbeat, events, outputs, complete
// ---------------------------------------------------------------------------

async fn claim(actor: &auth::Actor, body: Value) -> Result<Value> {
    let request = json!(["worker.claim", &body]).to_string();
    let b: proto::ClaimRequest = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    lock_installation(&tx).await?;
    let (wid, origin) = worker_of(&tx, actor).await?;
    if let Some(done) =
        authority::check_receipt(&tx, &actor.id, "worker.claim", &key, &request).await?
    {
        tx.commit().await?;
        return Ok(done);
    }
    let mut result = json!({"lease": null, "reason": "no_queued_work"});
    if origin == "real"
        && let Err(reason) = real_execution_gate()
    {
        result["reason"] = json!(reason);
    } else {
        let me = candidates(&tx, Some(&wid)).await?;
        let all = candidates(&tx, None).await?;
        for run in queued(&tx, None).await? {
            if let Some(gate) = run.gate {
                if gate == "stale_scope" {
                    // The pinned scope no longer matches; this run can never start.
                    cancel_queued(&tx, &run.issue_id, "stale_scope").await?;
                }
                result["reason"] = json!(gate);
                continue;
            }
            let need = Need::from_manifest(&run.manifest);
            match place(&need, &run.rules, &me) {
                // A desktop leaves work to an eligible, available always-on worker.
                Ok(chosen)
                    if chosen.host_kind == "desktop"
                        && place(&need, &run.rules, &all)
                            .is_ok_and(|best| best.host_kind == "always_on") =>
                {
                    result["reason"] = json!("always_on_preferred");
                }
                Ok(chosen) => {
                    result = lease(&tx, &run, &chosen.id, &origin, &actor.id, &key).await?;
                    break;
                }
                Err(reason) => result["reason"] = json!(reason),
            }
        }
    }
    authority::store_receipt(&tx, &actor.id, "worker.claim", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

async fn lease(
    tx: &Transaction<'_>,
    run: &Queued,
    worker: &str,
    origin: &str,
    actor: &str,
    key: &str,
) -> Result<Value> {
    let row = tx
        .query_one(
            "UPDATE run SET state = 'running', worker_id = $2, lease_epoch = lease_epoch + 1,
                 lease_expires_at = clock_timestamp() + make_interval(secs => $3),
                 heartbeat_at = clock_timestamp(), started_at = clock_timestamp(),
                 adapter_origin = $4
             WHERE id = $1 AND state = 'queued'
             RETURNING lease_epoch, manifest_digest, to_jsonb(lease_expires_at)",
            &[&run.id, &worker, &LEASE_SECONDS, &origin],
        )
        .await?;
    let epoch: i32 = row.get(0);
    tx.execute(
        "UPDATE issue SET status = 'in_progress', position = (SELECT max(position) + 1 FROM issue)
         WHERE id = $1",
        &[&run.issue_id],
    )
    .await?;
    bump(
        tx,
        &run.issue_id,
        actor,
        "run.leased",
        &json!({"runId": run.id, "workerId": worker, "epoch": epoch}),
        key,
    )
    .await?;
    Ok(json!({"lease": {
        "runId": run.id,
        "issueId": run.issue_id,
        "epoch": epoch,
        "expiresAt": row.get::<_, Value>(2),
        "adapterOrigin": origin,
        "manifest": run.manifest,
        "manifestDigest": row.get::<_, String>(1),
    }}))
}

struct Owned {
    state: String,
    epoch: i32,
    issue_id: String,
}

/// The run, locked, if this worker ever held its lease. Other workers see nothing.
async fn owned(tx: &Transaction<'_>, actor: &auth::Actor, run: &str) -> Result<Owned> {
    lock_installation(tx).await?;
    let (wid, _) = worker_of(tx, actor).await?;
    let row = tx
        .query_opt(
            "SELECT state, lease_epoch, issue_id FROM run WHERE id = $1 AND worker_id = $2
             FOR UPDATE",
            &[&run, &wid],
        )
        .await?
        .ok_or_else(missing)?;
    Ok(Owned {
        state: row.get(0),
        epoch: row.get(1),
        issue_id: row.get(2),
    })
}

/// Fence: only the current epoch of a live lease may write. A stop or loss advances
/// the epoch, so the worker learns to terminate its whole task process group.
fn live(run: &Owned, epoch: i64) -> Result<()> {
    if i64::from(run.epoch) != epoch || run.state != "running" {
        return Err(error(
            StatusCode::CONFLICT,
            json!({"error": proto::STALE_EPOCH, "currentEpoch": run.epoch, "state": run.state}),
        ));
    }
    Ok(())
}

async fn heartbeat(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let b: proto::HeartbeatRequest = serde_json::from_value(body).map_err(|_| invalid())?;
    let message = b.message.as_deref().map(|m| short(m, 500)).transpose()?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    let r = owned(&tx, actor, run).await?;
    live(&r, b.epoch)?;
    let expires: Value = tx
        .query_one(
            "UPDATE run SET heartbeat_at = clock_timestamp(),
                 lease_expires_at = clock_timestamp() + make_interval(secs => $2),
                 progress_message = coalesce($3, progress_message)
             WHERE id = $1 RETURNING to_jsonb(lease_expires_at)",
            &[&run, &LEASE_SECONDS, &message],
        )
        .await?
        .get(0);
    tx.commit().await?;
    Ok(json!({"expiresAt": expires, "stopRequested": false}))
}

async fn event(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let b: proto::EventRequest = serde_json::from_value(body).map_err(|_| invalid())?;
    if b.seq < 1
        || !matches!(b.kind.as_str(), "progress" | "tool" | "log" | "usage")
        || b.message.chars().count() > 2000
    {
        return Err(invalid());
    }
    let mut c = database().await?;
    let tx = c.transaction().await?;
    let r = owned(&tx, actor, run).await?;
    // Fence first: a stopped or lost lease learns so even from a resend.
    live(&r, b.epoch)?;
    if let Some(prior) = tx
        .query_opt(
            "SELECT epoch, kind, message FROM run_event WHERE run_id = $1 AND seq = $2",
            &[&run, &b.seq],
        )
        .await?
    {
        let same = prior.get::<_, i32>(0) == r.epoch
            && prior.get::<_, String>(1) == b.kind
            && prior.get::<_, String>(2) == b.message;
        if !same {
            return Err(conflict("event_conflict"));
        }
        return Ok(json!({"deduplicated": true}));
    }
    tx.execute(
        "INSERT INTO run_event(run_id, seq, epoch, kind, message) VALUES ($1, $2, $3, $4, $5)",
        &[&run, &b.seq, &r.epoch, &b.kind, &b.message],
    )
    .await?;
    tx.commit().await?;
    Ok(json!({"deduplicated": false}))
}

async fn output(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let b: proto::OutputRequest = serde_json::from_value(body).map_err(|_| invalid())?;
    // The retained-file guard serves only these two trusted types until PC-08.
    if proto::media_type(&b.name) != Some(b.media_type.as_str())
        || b.content.is_empty()
        || b.content.len() > MAX_OUTPUT_BYTES
    {
        return Err(invalid());
    }
    let bytes = b.content.into_bytes();
    let digest = sha256_hex(&bytes);
    let mut c = database().await?;
    let tx = c.transaction().await?;
    let r = owned(&tx, actor, run).await?;
    live(&r, b.epoch)?;
    if let Some(existing) = tx
        .query_opt(
            "SELECT encode(b.digest, 'hex') FROM run_output o JOIN blob b ON b.id = o.blob_id
             WHERE o.run_id = $1 AND o.name = $2",
            &[&run, &b.name],
        )
        .await?
    {
        if existing.get::<_, String>(0) != digest {
            return Err(conflict("output_conflict"));
        }
        return Ok(json!({"output": {"name": b.name, "digest": digest}, "deduplicated": true}));
    }
    tx.execute(
        "INSERT INTO blob(workspace_id, bytes, media_type) SELECT id, $1, $2 FROM local_workspace
         ON CONFLICT DO NOTHING",
        &[&bytes, &b.media_type],
    )
    .await?;
    tx.execute(
        "INSERT INTO run_output(run_id, name, blob_id, epoch)
         SELECT $1, $2, b.id, $3 FROM blob b JOIN local_workspace w ON w.id = b.workspace_id
         WHERE b.digest = sha256($4)",
        &[&run, &b.name, &r.epoch, &bytes],
    )
    .await?;
    tx.commit().await?;
    Ok(json!({"output": {"name": b.name, "digest": digest}, "deduplicated": false}))
}

/// Terminal report. A zero exit with registered outputs submits revisions for review;
/// it never accepts them. Any other exit fails the run and blocks the issue visibly.
async fn complete(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let request = json!(["worker.complete", run, &body]).to_string();
    let b: proto::CompleteRequest = serde_json::from_value(body).map_err(|_| invalid())?;
    let summary = match b.summary.as_deref() {
        Some(s) => short(s, 200)?,
        None => "Worker result".to_owned(),
    };
    let key = format!("{run}:{}", b.epoch);
    let mut c = database().await?;
    let tx = c.transaction().await?;
    let r = owned(&tx, actor, run).await?;
    if let Some(done) =
        authority::check_receipt(&tx, &actor.id, "worker.complete", &key, &request).await?
    {
        tx.commit().await?;
        return Ok(done);
    }
    live(&r, b.epoch)?;
    let outputs: i64 = tx
        .query_one("SELECT count(*) FROM run_output WHERE run_id = $1", &[&run])
        .await?
        .get(0);
    let result = if b.exit_code != 0 || outputs == 0 {
        let (reason, note) = if b.exit_code != 0 {
            (
                format!("exit_code_{}", b.exit_code),
                format!("Run failed with exit code {}", b.exit_code),
            )
        } else {
            (
                "no_output".to_owned(),
                "Run finished without a registered output".to_owned(),
            )
        };
        tx.execute(
            "UPDATE run SET state = 'failed', finished_at = clock_timestamp(), end_reason = $2
             WHERE id = $1",
            &[&run, &reason],
        )
        .await?;
        block(&tx, &r.issue_id, &note).await?;
        bump(
            &tx,
            &r.issue_id,
            &actor.id,
            "run.failed",
            &json!({"runId": run, "reason": reason}),
            &key,
        )
        .await?;
        json!({"run": {"id": run, "state": "failed", "endReason": reason}, "revisionIds": []})
    } else {
        let revisions = publish(&tx, run, &r.issue_id, &summary).await?;
        tx.execute(
            "UPDATE run SET state = 'succeeded', finished_at = clock_timestamp() WHERE id = $1",
            &[&run],
        )
        .await?;
        review(&tx, &r.issue_id).await?;
        bump(
            &tx,
            &r.issue_id,
            &actor.id,
            "revision.submitted",
            &json!({"runId": run, "revisionIds": revisions}),
            &key,
        )
        .await?;
        json!({"run": {"id": run, "state": "succeeded"}, "revisionIds": revisions})
    };
    authority::store_receipt(&tx, &actor.id, "worker.complete", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

async fn block(tx: &Transaction<'_>, issue: &str, note: &str) -> Result<()> {
    tx.execute(
        "UPDATE issue SET status = 'blocked', blocked_reason = $2
         WHERE id = $1 AND status = 'in_progress'",
        &[&issue, &note],
    )
    .await?;
    Ok(())
}

async fn review(tx: &Transaction<'_>, issue: &str) -> Result<()> {
    tx.execute(
        "UPDATE issue SET status = 'in_review', blocked_reason = NULL,
             position = (SELECT max(position) + 1 FROM issue)
         WHERE id = $1",
        &[&issue],
    )
    .await?;
    Ok(())
}

/// Turn a run's retained outputs into revisions. The unique (run, artifact) index makes
/// a second publication of the same run impossible.
async fn publish(
    tx: &Transaction<'_>,
    run: &str,
    issue: &str,
    summary: &str,
) -> Result<Vec<String>> {
    let head = tx
        .query_one(
            "SELECT i.title, pr.specialist_actor_id
             FROM run r
             JOIN issue i ON i.id = r.issue_id
             JOIN assignment a ON a.id = r.assignment_id AND a.issue_id = r.issue_id
             JOIN profile pr ON pr.id = a.profile_id
             WHERE r.id = $1 AND r.issue_id = $2",
            &[&run, &issue],
        )
        .await?;
    let title: String = head.get(0);
    let producer: String = head.get(1);
    let files = tx
        .query(
            "SELECT o.name, o.blob_id, b.bytes FROM run_output o JOIN blob b ON b.id = o.blob_id
             WHERE o.run_id = $1 ORDER BY o.name",
            &[&run],
        )
        .await?;
    let both = files.len() > 1;
    let mut revisions = Vec::new();
    for f in files {
        let name: String = f.get(0);
        let blob: String = f.get(1);
        let bytes: Vec<u8> = f.get(2);
        let (artifact_name, kind) = if name == "index.html" {
            (title.clone(), "html")
        } else if both {
            (format!("{title} report"), "markdown")
        } else {
            (title.clone(), "markdown")
        };
        let revision: String = tx
            .query_one("SELECT gen_random_uuid()::text", &[])
            .await?
            .get(0);
        let art = tx
            .query_one(
                "INSERT INTO artifact(issue_id, name, kind, current_revision_id) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (issue_id, name) DO UPDATE SET
                     version = artifact.version + 1, current_revision_id = excluded.current_revision_id
                 RETURNING id, version",
                &[&issue, &artifact_name, &kind, &revision],
            )
            .await?;
        let artifact: String = art.get(0);
        let number: i32 = art.get(1);
        tx.execute(
            "INSERT INTO revision(id, issue_id, artifact_id, number, run_id, producer_id,
                                  previous_id, manifest_digest, summary)
             VALUES ($1, $2, $3, $4, $5, $6,
                     (SELECT id FROM revision WHERE artifact_id = $3 AND number = $4 - 1),
                     sha256($7), $8)",
            &[
                &revision, &issue, &artifact, &number, &run, &producer, &bytes, &summary,
            ],
        )
        .await?;
        tx.execute(
            "INSERT INTO revision_file(revision_id, name, blob_id) VALUES ($1, $2, $3)",
            &[&revision, &name, &blob],
        )
        .await?;
        revisions.push(revision);
    }
    Ok(revisions)
}

// ---------------------------------------------------------------------------
// Supervision: run view, stop, retry, reconcile and lease expiry
// ---------------------------------------------------------------------------

const RUN_JSON: &str = "jsonb_build_object(
    'id', r.id, 'state', r.state, 'attempt', r.attempt, 'adapterOrigin', r.adapter_origin,
    'progress', CASE WHEN r.state = 'succeeded' THEN 100
        WHEN r.adapter_origin = 'fixture' AND r.state = 'running'
        THEN least(95, greatest(0, floor(extract(epoch FROM now() - r.started_at) * 50))) END,
    'message', CASE WHEN r.adapter_origin = 'fixture'
        THEN CASE WHEN r.state = 'succeeded' THEN 'Ready for review' ELSE 'Building fixture' END
        ELSE coalesce(r.progress_message, CASE r.state WHEN 'queued' THEN 'Waiting for a worker'
            WHEN 'running' THEN 'Running' WHEN 'succeeded' THEN 'Ready for review'
            ELSE initcap(r.state) END) END,
    'epoch', r.lease_epoch, 'workerName', wk.name,
    'queuedAt', r.queued_at, 'startedAt', CASE WHEN r.state <> 'queued' THEN r.started_at END,
    'finishedAt', r.finished_at, 'heartbeatAt', r.heartbeat_at, 'leaseExpiresAt', r.lease_expires_at,
    'endReason', r.end_reason, 'manifest', r.manifest, 'manifestDigest', r.manifest_digest,
    'previousRunId', r.previous_run_id,
    'reconciled', r.reconciled_at IS NOT NULL,
    'quiet', r.state = 'running' AND r.adapter_origin <> 'fixture' AND coalesce(
        (SELECT max(e.created_at) FROM run_event e WHERE e.run_id = r.id), r.started_at)
        < clock_timestamp() - interval '5 minutes',
    'outputs', coalesce((SELECT jsonb_agg(jsonb_build_object('name', o.name,
        'digest', encode(b.digest, 'hex')) ORDER BY o.name)
        FROM run_output o JOIN blob b ON b.id = o.blob_id WHERE o.run_id = r.id), '[]'),
    'events', coalesce((SELECT jsonb_agg(jsonb_build_object('seq', e.seq, 'kind', e.kind,
        'message', e.message, 'createdAt', e.created_at) ORDER BY e.seq)
        FROM run_event e WHERE e.run_id = r.id), '[]'))";

/// The latest run of an issue, with an explicit reason when a queued run cannot start.
pub async fn issue_run(issue: &str) -> Result<Value> {
    let c = database().await?;
    let row = c
        .query_opt(
            &format!(
                "SELECT (SELECT {RUN_JSON} FROM run r LEFT JOIN worker wk ON wk.id = r.worker_id
                         WHERE r.issue_id = i.id ORDER BY r.queued_at DESC, r.attempt DESC LIMIT 1)
                 FROM issue_json i WHERE i.id = $1"
            ),
            &[&issue],
        )
        .await?
        .ok_or_else(missing)?;
    let mut run: Value = row.get::<_, Option<Value>>(0).unwrap_or(Value::Null);
    if run["state"] == "queued" {
        let id = run["id"].as_str().unwrap_or_default().to_owned();
        let all = candidates(&c, None).await?;
        let reason = match queued(&c, Some(&id)).await?.first() {
            Some(q) => match q.gate {
                Some(g) => Some(g),
                None => place(&Need::from_manifest(&q.manifest), &q.rules, &all).err(),
            },
            None => None,
        };
        run["waitingReason"] = json!(reason);
    }
    Ok(json!({ "run": run }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeyBody {
    idempotency_key: String,
}

async fn stop(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let request = json!(["run.stop", run, &body]).to_string();
    let b: KeyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    if let Some(done) = begin(&tx, actor, "run.stop", &key, &request).await? {
        return Ok(done);
    }
    let row = tx
        .query_opt(
            "SELECT r.state, r.issue_id FROM run r JOIN issue i ON i.id = r.issue_id
             JOIN project p ON p.id = i.project_id JOIN local_workspace w ON w.id = p.workspace_id
             WHERE r.id = $1 FOR UPDATE OF r",
            &[&run],
        )
        .await?
        .ok_or_else(missing)?;
    let state: String = row.get(0);
    let issue: String = row.get(1);
    if !matches!(state.as_str(), "queued" | "running") {
        return Err(conflict("invalid_transition"));
    }
    // Advancing the epoch fences the worker's further writes at once.
    tx.execute(
        "UPDATE run SET state = 'stopped', lease_epoch = lease_epoch + 1,
             finished_at = clock_timestamp(), end_reason = 'stopped'
         WHERE id = $1",
        &[&run],
    )
    .await?;
    tx.execute(
        "UPDATE issue SET status = 'todo' WHERE id = $1 AND status = 'in_progress'",
        &[&issue],
    )
    .await?;
    bump(
        &tx,
        &issue,
        &actor.id,
        "run.stopped",
        &json!({"runId": run}),
        &key,
    )
    .await?;
    let result = json!({"run": {"id": run, "state": "stopped"}});
    authority::store_receipt(&tx, &actor.id, "run.stop", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

/// Start a supervisory command: owner or active coordinator, installation lock, receipt.
async fn begin<'a>(
    tx: &Transaction<'a>,
    actor: &auth::Actor,
    op: &str,
    key: &str,
    request: &str,
) -> Result<Option<Value>> {
    lock_installation(tx).await?;
    authority::require_owner_or_active_coordinator(tx, actor).await?;
    authority::check_receipt(tx, &actor.id, op, key, request).await
}

/// A new attempt of a failed, stopped or lost run, with the same pinned manifest.
async fn retry(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let request = json!(["run.retry", run, &body]).to_string();
    let b: KeyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    if let Some(done) = begin(&tx, actor, "run.retry", &key, &request).await? {
        return Ok(done);
    }
    let row = tx
        .query_opt(
            "SELECT r.state, r.issue_id, r.assignment_id, r.attempt, r.manifest,
                    r.state = 'lost' AND r.reconciled_at IS NULL
                        AND EXISTS(SELECT FROM run_output o WHERE o.run_id = r.id),
                    (SELECT max(x.attempt) FROM run x WHERE x.assignment_id = r.assignment_id),
                    i.status, i.current_scope_id, i.project_id::text, p.archived_at IS NOT NULL
             FROM run r JOIN issue i ON i.id = r.issue_id
             JOIN project p ON p.id = i.project_id JOIN local_workspace w ON w.id = p.workspace_id
             WHERE r.id = $1 AND r.manifest IS NOT NULL FOR UPDATE OF r, i",
            &[&run],
        )
        .await?
        .ok_or_else(missing)?;
    let state: String = row.get(0);
    let issue: String = row.get(1);
    let assignment: String = row.get(2);
    let attempt: i32 = row.get(3);
    let manifest: Value = row.get(4);
    let unreconciled: bool = row.get(5);
    let latest: i32 = row.get(6);
    let status: String = row.get(7);
    let scope: String = row.get(8);
    let project: String = row.get(9);
    let archived: bool = row.get(10);
    if !matches!(state.as_str(), "failed" | "stopped" | "lost") || attempt != latest {
        return Err(conflict("invalid_transition"));
    }
    if archived {
        return Err(conflict("archived_project"));
    }
    if manifest["scope"]["id"].as_str() != Some(scope.as_str()) {
        return Err(conflict("stale_scope"));
    }
    if !matches!(status.as_str(), "todo" | "blocked") {
        return Err(conflict("invalid_transition"));
    }
    // Only a lost lease can hold outputs nobody has judged; a failed or stopped run's
    // partial outputs are never published, so they never block a retry.
    if unreconciled {
        return Err(conflict("reconcile_required"));
    }
    let max = manifest["profile"]["delegationLimits"]["maxAttempts"]
        .as_i64()
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_ATTEMPTS);
    if i64::from(attempt) >= max {
        // Surface the exhausted limit durably, then refuse.
        authority::record_workspace_event(
            &tx,
            Some(&project),
            Some(&issue),
            "run",
            run,
            attempt,
            &actor.id,
            "run.retry_exhausted",
            &json!({"runId": run, "attempts": attempt, "maxAttempts": max}),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(error(
            StatusCode::CONFLICT,
            json!({"error": "retry_limit_exhausted", "attempts": attempt, "maxAttempts": max}),
        ));
    }
    let doc: Value = tx
        .query_one(
            "INSERT INTO run(issue_id, assignment_id, attempt, state, manifest, manifest_digest,
                             adapter_origin, previous_run_id)
             SELECT issue_id, assignment_id, attempt + 1, 'queued', manifest, manifest_digest, NULL, id
             FROM run WHERE id = $1
             RETURNING jsonb_build_object('id', id, 'state', state, 'attempt', attempt,
                 'previousRunId', previous_run_id, 'manifestDigest', manifest_digest)",
            &[&run],
        )
        .await?
        .get(0);
    tx.execute(
        "UPDATE issue SET status = 'todo', blocked_reason = NULL WHERE id = $1",
        &[&issue],
    )
    .await?;
    bump(
        &tx,
        &issue,
        &actor.id,
        "run.retried",
        &json!({"runId": doc["id"], "previousRunId": run, "assignmentId": assignment}),
        &key,
    )
    .await?;
    let result = json!({ "run": doc });
    authority::store_receipt(&tx, &actor.id, "run.retry", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

/// Publish the retained outputs of a lost run exactly once, instead of redoing the work.
async fn reconcile(actor: &auth::Actor, run: &str, body: Value) -> Result<Value> {
    let request = json!(["run.reconcile", run, &body]).to_string();
    let b: KeyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = short(&b.idempotency_key, 200)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    if let Some(done) = begin(&tx, actor, "run.reconcile", &key, &request).await? {
        return Ok(done);
    }
    let row = tx
        .query_opt(
            "SELECT r.issue_id, r.state = 'lost' AND r.reconciled_at IS NULL
                    AND EXISTS(SELECT FROM run_output o WHERE o.run_id = r.id),
                    i.status, p.archived_at IS NOT NULL,
                    r.manifest->'scope'->>'id' IS DISTINCT FROM i.current_scope_id
             FROM run r JOIN issue i ON i.id = r.issue_id
             JOIN project p ON p.id = i.project_id JOIN local_workspace w ON w.id = p.workspace_id
             WHERE r.id = $1 FOR UPDATE OF r, i",
            &[&run],
        )
        .await?
        .ok_or_else(missing)?;
    let issue: String = row.get(0);
    let pending: bool = row.get(1);
    let status: String = row.get(2);
    if !pending {
        return Err(conflict("nothing_to_reconcile"));
    }
    if row.get::<_, bool>(3) {
        return Err(conflict("archived_project"));
    }
    // Outputs made for an older scope must not land as a review of the current one.
    if row.get::<_, bool>(4) {
        return Err(conflict("stale_scope"));
    }
    if status != "blocked" {
        return Err(conflict("nothing_to_reconcile"));
    }
    let revisions = publish(&tx, run, &issue, "Recovered after lease loss").await?;
    tx.execute(
        "UPDATE run SET reconciled_at = clock_timestamp() WHERE id = $1",
        &[&run],
    )
    .await?;
    review(&tx, &issue).await?;
    bump(
        &tx,
        &issue,
        &actor.id,
        "run.reconciled",
        &json!({"runId": run, "revisionIds": revisions}),
        &key,
    )
    .await?;
    let result =
        json!({"run": {"id": run, "state": "lost", "reconciled": true}, "revisionIds": revisions});
    authority::store_receipt(&tx, &actor.id, "run.reconcile", &key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

/// Mark a leased run lost: fence its epoch, keep its outputs and block the issue.
async fn lose(tx: &Transaction<'_>, run: &str, reason: &str) -> Result<()> {
    let row = tx
        .query_one(
            "UPDATE run r SET state = 'lost', lease_epoch = lease_epoch + 1,
                 finished_at = clock_timestamp(), end_reason = $2
             FROM worker w WHERE r.id = $1 AND w.id = r.worker_id
             RETURNING r.issue_id, w.actor_id,
                 EXISTS(SELECT FROM run_output o WHERE o.run_id = r.id)",
            &[&run, &reason],
        )
        .await?;
    let issue: String = row.get(0);
    let worker_actor: String = row.get(1);
    let outputs: bool = row.get(2);
    let note = if outputs {
        "Worker lease lost; retained outputs await reconciliation"
    } else {
        "Worker lease lost; retry when a worker is available"
    };
    block(tx, &issue, note).await?;
    bump(
        tx,
        &issue,
        &worker_actor,
        "run.lost",
        &json!({"runId": run, "reason": reason, "retainedOutputs": outputs}),
        &format!("{run}:lost"),
    )
    .await
}

/// Mark every expired lease lost. A heartbeat keeps a long build alive; silence does not.
pub async fn expire_leases() -> Result<usize> {
    // Cheap unlocked probe first: this runs on every server tick, even on an empty install.
    let mut c = crate::connect().await.map_err(crate::api::internal)?;
    if c.query_opt(
        "SELECT FROM run WHERE state = 'running' AND worker_id IS NOT NULL
             AND lease_expires_at < clock_timestamp() LIMIT 1",
        &[],
    )
    .await?
    .is_none()
    {
        return Ok(0);
    }
    let tx = c.transaction().await?;
    lock_installation(&tx).await?;
    let rows = tx
        .query(
            "SELECT id FROM run WHERE state = 'running' AND worker_id IS NOT NULL
                 AND lease_expires_at < clock_timestamp()
             ORDER BY lease_expires_at, id FOR UPDATE",
            &[],
        )
        .await?;
    for r in &rows {
        lose(&tx, r.get(0), "lease_expired").await?;
    }
    tx.commit().await?;
    Ok(rows.len())
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn who(a: Option<Extension<auth::Actor>>) -> auth::Actor {
    a.map_or_else(auth::Actor::owner, |Extension(a)| a)
}

type Body = std::result::Result<Json<Value>, JsonRejection>;

pub fn routes() -> Router {
    Router::new()
        .route(
            "/api/workers",
            get(|| async { list().await.map(Json) }).post(
                |a: Option<Extension<auth::Actor>>, b: Body| async move {
                    register(&who(a), body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/workers/{id}/disable",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    disable(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/worker/claim",
            post(|a: Option<Extension<auth::Actor>>, b: Body| async move {
                claim(&who(a), body_of(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/worker/runs/{id}/heartbeat",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    heartbeat(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/worker/runs/{id}/events",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    event(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/worker/runs/{id}/outputs",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    output(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/worker/runs/{id}/complete",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    complete(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/runs/{id}/stop",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    stop(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/runs/{id}/retry",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    retry(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/runs/{id}/reconcile",
            post(
                |a: Option<Extension<auth::Actor>>, Path(id): Path<String>, b: Body| async move {
                    reconcile(&who(a), &id, body_of(b)?).await.map(Json)
                },
            ),
        )
}
