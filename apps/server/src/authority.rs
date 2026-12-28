//! PC-05: Per-project authority matrix & policy versions, unified durable event
//! history with replay cursors, coordinator recovery snapshot (excluding private
//! Home chat), persistent exact-target Inbox decisions, lead delegation rosters
//! with 2-member threshold & dispatch recheck, and ACL-checked direct peer
//! messaging with explicit revocation.
use crate::{
    api::{Error, Result, database, invalid, missing},
    auth,
    commands::{check_version, conflict},
    projects,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_postgres::{GenericClient, Transaction};

pub const KNOWN_POLICY_ACTIONS: &[&str] = &[
    "propose_issue",
    "start_self_proposed",
    "run_authorized",
    "create_agent",
    "change_lead_roster",
    "message_specialist",
    "new_provider",
    "wake_host",
    "api_spend",
    "push",
    "create_pr",
    "merge",
    "publish",
    "deploy",
    "vault_write",
];

const MAX_SHORT: usize = 200;
const MAX_SUMMARY: usize = 2000;
const MAX_BODY: usize = 20_000;

fn forbidden_reason(reason: &str) -> Error {
    Error(
        StatusCode::FORBIDDEN,
        json!({ "error": "forbidden", "reason": reason }),
    )
}

fn error_with(status: StatusCode, body: Value) -> Error {
    Error(status, body)
}

fn require_owner(actor: &auth::Actor) -> Result<()> {
    if actor.id != "owner" || actor.kind != "human" {
        return Err(forbidden_reason("owner_required"));
    }
    Ok(())
}

async fn verify_active_coordinator(tx: &Transaction<'_>, actor: &auth::Actor) -> Result<i32> {
    if actor.kind != "coordinator" {
        return Err(forbidden_reason("active_coordinator_required"));
    }
    let Some(token_gen) = actor.coordinator_generation else {
        return Err(forbidden_reason("active_coordinator_required"));
    };
    let row = tx
        .query_opt(
            "SELECT cb.actor_id, cb.generation, a.disabled_at IS NOT NULL
             FROM coordinator_binding cb
             JOIN local_workspace w ON w.id = cb.workspace_id
             JOIN actor a ON a.workspace_id = cb.workspace_id AND a.id = cb.actor_id
             FOR SHARE OF cb",
            &[],
        )
        .await?
        .ok_or_else(|| forbidden_reason("no_active_coordinator"))?;
    let bound_actor: String = row.get(0);
    let bound_gen: i32 = row.get(1);
    let disabled: bool = row.get(2);
    if disabled {
        return Err(forbidden_reason("coordinator_disabled"));
    }
    if bound_actor != actor.id || bound_gen != token_gen {
        return Err(forbidden_reason("coordinator_replaced"));
    }
    Ok(bound_gen)
}

pub(crate) async fn require_owner_or_active_coordinator(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
) -> Result<()> {
    if actor.id == "owner" && actor.kind == "human" {
        return Ok(());
    }
    if actor.kind == "coordinator" {
        verify_active_coordinator(tx, actor).await?;
        return Ok(());
    }
    Err(forbidden_reason("coordinator_or_owner_required"))
}

async fn verify_actor_enabled(tx: &Transaction<'_>, actor: &auth::Actor) -> Result<()> {
    let row = tx
        .query_opt(
            "SELECT a.kind, a.disabled_at IS NOT NULL
             FROM actor a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.id = $1",
            &[&actor.id],
        )
        .await?
        .ok_or_else(|| forbidden_reason("unknown_actor"))?;
    let disabled: bool = row.get(1);
    if disabled {
        return Err(forbidden_reason("actor_disabled"));
    }
    if actor.kind == "coordinator" {
        verify_active_coordinator(tx, actor).await?;
    }
    Ok(())
}

/// Emit a durable workspace event in committed transaction order.
/// Never used for private Home chat transcripts.
#[allow(clippy::too_many_arguments)]
pub async fn record_workspace_event(
    tx: &Transaction<'_>,
    project_id: Option<&str>,
    issue_id: Option<&str>,
    aggregate_kind: &str,
    aggregate_id: &str,
    aggregate_version: i32,
    actor_id: &str,
    kind: &str,
    payload: &Value,
    correlation_id: &str,
) -> Result<i64> {
    let seq: i64 = tx
        .query_one(
            "INSERT INTO workspace_event(
                 workspace_id, project_id, issue_id, aggregate_kind, aggregate_id,
                 aggregate_version, actor_id, kind, payload, correlation_id
             )
             SELECT id, $1::text::uuid, $2, $3, $4, $5, $6, $7, $8, $9
             FROM local_workspace
             RETURNING seq",
            &[
                &project_id,
                &issue_id,
                &aggregate_kind,
                &aggregate_id,
                &aggregate_version,
                &actor_id,
                &kind,
                &payload,
                &correlation_id,
            ],
        )
        .await?
        .get(0);
    Ok(seq)
}

fn validate_short(raw: &str, required: bool) -> Result<String> {
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if (required && len == 0) || len > MAX_SHORT {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_text(raw: &str, max: usize, required: bool) -> Result<String> {
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if (required && len == 0) || len > max {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn parse_idempotency_key(raw: Option<String>, fallback_prefix: &str) -> Result<String> {
    match raw {
        Some(k) => validate_short(&k, true),
        None => {
            let mut bytes = [0u8; 12];
            rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
            let mut hex = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            Ok(format!("{fallback_prefix}-{hex}"))
        }
    }
}

pub(crate) async fn check_receipt(
    tx: &Transaction<'_>,
    actor_id: &str,
    operation: &str,
    key: &str,
    request_str: &str,
) -> Result<Option<Value>> {
    if let Some(row) = tx
        .query_opt(
            "SELECT result, request_digest = sha256(convert_to($4, 'UTF8'))
             FROM command_receipt r
             JOIN local_workspace w ON w.id = r.workspace_id
             WHERE r.actor_id = $1 AND r.operation = $2 AND r.idempotency_key = $3",
            &[&actor_id, &operation, &key, &request_str],
        )
        .await?
    {
        if !row.get::<_, bool>(1) {
            return Err(conflict("idempotency_conflict"));
        }
        return Ok(Some(row.get(0)));
    }
    Ok(None)
}

pub(crate) async fn store_receipt(
    tx: &Transaction<'_>,
    actor_id: &str,
    operation: &str,
    key: &str,
    request_str: &str,
    result: &Value,
) -> Result<()> {
    tx.execute(
        "INSERT INTO command_receipt(workspace_id, actor_id, operation, idempotency_key, request_digest, result)
         SELECT id, $1, $2, $3, sha256(convert_to($4, 'UTF8')), $5 FROM local_workspace",
        &[&actor_id, &operation, &key, &request_str, result],
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. Per-project policy updates
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdatePolicyBody {
    idempotency_key: String,
    expected_version: i64,
    rules: Value,
}

pub async fn update_project_policy(
    actor: &auth::Actor,
    project_key: &str,
    body: Value,
) -> Result<Value> {
    require_owner(actor)?;
    if project_key.trim().is_empty() || project_key.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["project.policy", project_key, &body]).to_string();
    let original = body.clone();
    let cmd: UpdatePolicyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let patch_obj = cmd.rules.as_object().ok_or_else(invalid)?;
    if patch_obj.is_empty() {
        return Err(invalid());
    }
    for (action, val) in patch_obj {
        if !KNOWN_POLICY_ACTIONS.contains(&action.as_str()) {
            return Err(invalid());
        }
        if !matches!(val.as_str(), Some("allow" | "ask" | "deny")) {
            return Err(invalid());
        }
    }

    let mut client = database().await?;
    let tx = client.transaction().await?;
    tx.query_opt(
        "SELECT FROM actor a
         JOIN local_workspace w ON a.workspace_id = w.id
         WHERE a.id = 'owner' AND a.disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(|| forbidden_reason("owner_required"))?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "project.policy", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT p.id::text, p.version, p.archived_at IS NOT NULL,
                    pv.number, pv.rules
             FROM project p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             WHERE p.key = $1
             FOR UPDATE OF p",
            &[&project_key],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = row.get(0);
    let version: i32 = row.get(1);
    let archived: bool = row.get(2);
    let prev_policy_num: i32 = row.get(3);
    let prev_rules: Value = row.get(4);
    check_version(version, cmd.expected_version)?;
    if archived {
        return Err(conflict("archived_project"));
    }

    let mut merged = Map::new();
    for action in KNOWN_POLICY_ACTIONS {
        let value = patch_obj
            .get(*action)
            .and_then(Value::as_str)
            .unwrap_or_else(|| projects::policy_rule(&prev_rules, action));
        merged.insert((*action).to_owned(), Value::String(value.to_owned()));
    }
    let next_rules = Value::Object(merged);
    let next_policy_num = prev_policy_num + 1;

    let policy_id: String = tx
        .query_one(
            "INSERT INTO project_policy_version(project_id, number, rules, author_id, digest)
             VALUES ($1::text::uuid, $2, $3::jsonb, $4, sha256(convert_to(($3::jsonb)::text, 'UTF8')))
             RETURNING id",
            &[&project_id, &next_policy_num, &next_rules, &actor.id],
        )
        .await?
        .get(0);

    tx.execute(
        "UPDATE project
         SET current_policy_id = $2, version = version + 1
         WHERE id = $1::text::uuid",
        &[&project_id, &policy_id],
    )
    .await?;

    projects::record_planning_event(
        &tx,
        "project",
        &project_id,
        version + 1,
        &actor.id,
        "project.policy_updated",
        &json!({
            "projectKey": project_key,
            "policyId": policy_id,
            "policyVersion": next_policy_num,
            "rules": next_rules,
            "request": original
        }),
        &key,
    )
    .await?;

    let result: Value = tx
        .query_one(
            "SELECT jsonb_build_object('project', doc) FROM project_json WHERE id = $1::text::uuid",
            &[&project_id],
        )
        .await?
        .get(0);

    store_receipt(
        &tx,
        &actor.id,
        "project.policy",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 2. Authority Evaluation, Persistent Inbox Decisions & Execution
// ---------------------------------------------------------------------------

const DECISION_SELECT_SQL: &str = "
    jsonb_build_object(
        'id', d.id,
        'key', coalesce(p.key || '-' || i.number::text, p.key),
        'issueId', d.issue_id,
        'scopeId', d.scope_id,
        'projectKey', p.key,
        'context', p.name,
        'action', d.action,
        'title', CASE
            WHEN d.target_summary <> '' THEN d.target_summary
            ELSE initcap(replace(d.action, '_', ' ')) || ' on ' || coalesce(p.key || '-' || i.number::text, p.key)
        END,
        'message', CASE
            WHEN d.target_summary <> '' THEN d.target_summary
            ELSE 'Action ' || d.action || ' requested by ' || d.requested_by
        END,
        'outcome', CASE
            WHEN d.consequence <> '' THEN d.consequence
            ELSE 'Authorizes ' || d.action || ' for target digest ' || d.target_digest || '.'
        END,
        'consequence', d.consequence,
        'targetDigest', d.target_digest,
        'targetSummary', d.target_summary,
        'requestedBy', d.requested_by,
        'threadId', d.thread_id,
        'iteration', d.iteration,
        'policyVersionId', d.policy_version_id,
        'policyVersion', d.policy_version,
        'status', d.status,
        'resolved', CASE d.status
            WHEN 'approved' THEN 'Approved'
            WHEN 'declined' THEN 'Declined'
            WHEN 'revoked' THEN 'Revoked'
            WHEN 'expired' THEN 'Expired'
            ELSE NULL
        END,
        'resolvedBy', d.resolved_by,
        'resolvedSurface', d.resolved_surface,
        'resolutionNote', d.resolution_note,
        'version', d.version,
        'expiresAt', d.expires_at,
        'createdAt', d.created_at,
        'resolvedAt', d.resolved_at,
        'revokedAt', d.revoked_at,
        'readOnly', false
    )
";

async fn fetch_decision(client: &impl GenericClient, id: &str) -> Result<Value> {
    let sql = format!(
        "SELECT {DECISION_SELECT_SQL}
         FROM decision_request d
         JOIN project p ON p.id = d.project_id
         LEFT JOIN issue i ON i.id = d.issue_id
         JOIN local_workspace w ON w.id = d.workspace_id
         WHERE d.id = $1"
    );
    let doc: Value = client
        .query_opt(&sql, &[&id])
        .await?
        .ok_or_else(missing)?
        .get(0);
    Ok(doc)
}

pub async fn list_decisions(status_filter: Option<&str>) -> Result<Value> {
    let c = database().await?;
    let filter = match status_filter {
        None | Some("") | Some("all") => None,
        Some(s @ ("pending" | "approved" | "declined" | "revoked" | "expired")) => Some(s),
        Some(_) => return Err(invalid()),
    };
    let sql = format!(
        "SELECT coalesce(
             jsonb_agg({DECISION_SELECT_SQL} ORDER BY (d.status <> 'pending'), d.created_at DESC, d.id),
             '[]'::jsonb
         )
         FROM decision_request d
         JOIN project p ON p.id = d.project_id
         LEFT JOIN issue i ON i.id = d.issue_id
         JOIN local_workspace w ON w.id = d.workspace_id
         WHERE $1::text IS NULL OR d.status = $1"
    );
    let mut rows: Vec<Value> =
        serde_json::from_value(c.query_one(&sql, &[&filter]).await?.get(0)).unwrap_or_default();

    if crate::fixtures_enabled()
        && rows.is_empty()
        && matches!(filter, None | Some("pending"))
        && let Some(arr) = crate::fake::decisions()
            .get("decisions")
            .and_then(Value::as_array)
    {
        rows.extend(arr.iter().cloned());
    }

    Ok(json!({ "decisions": rows }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestActionBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    project_key: String,
    #[serde(default)]
    issue_id: Option<String>,
    #[serde(default)]
    scope_id: Option<String>,
    action: String,
    target_digest: String,
    #[serde(default)]
    target_summary: String,
    #[serde(default)]
    consequence: String,
    #[serde(default)]
    thread_id: String,
    #[serde(default = "default_iteration")]
    iteration: i32,
    #[serde(default)]
    expires_in_seconds: Option<i64>,
}

fn default_iteration() -> i32 {
    1
}

fn is_specialist_escalation(actor: &auth::Actor, action: &str) -> bool {
    actor.kind == "specialist" && matches!(action, "create_agent" | "change_lead_roster")
}

#[allow(clippy::too_many_arguments)]
async fn log_authority_eval(
    tx: &Transaction<'_>,
    project_id: &str,
    issue_id: Option<&str>,
    actor_id: &str,
    action: &str,
    outcome: &str,
    reason: &str,
    policy_version_id: &str,
    policy_version: i32,
    target_digest: &str,
    decision_id: Option<&str>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO authority_evaluation_log(
             workspace_id, project_id, issue_id, actor_id, action, outcome, reason,
             policy_version_id, policy_version, target_digest, decision_id
         )
         SELECT id, $1::text::uuid, $2, $3, $4, $5, $6, $7, $8, $9, $10
         FROM local_workspace",
        &[
            &project_id,
            &issue_id,
            &actor_id,
            &action,
            &outcome,
            &reason,
            &policy_version_id,
            &policy_version,
            &target_digest,
            &decision_id,
        ],
    )
    .await?;
    Ok(())
}

pub async fn request_action(actor: &auth::Actor, body: Value) -> Result<Value> {
    let request_str = json!(["action.request", &body]).to_string();
    let cmd: RequestActionBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "actreq")?;
    let project_key = validate_short(&cmd.project_key, true)?;
    let action = validate_short(&cmd.action, true)?;
    let target_digest = validate_short(&cmd.target_digest, true)?;
    let target_summary = validate_text(&cmd.target_summary, MAX_SUMMARY, false)?;
    let consequence = validate_text(&cmd.consequence, MAX_SUMMARY, false)?;
    let thread_id = validate_short(&cmd.thread_id, false)?;
    if cmd.iteration <= 0 {
        return Err(invalid());
    }
    if let Some(secs) = cmd.expires_in_seconds
        && !(1..=86_400 * 365).contains(&secs)
    {
        return Err(invalid());
    }

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "action.request", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let proj = tx
        .query_opt(
            "SELECT p.id::text, p.archived_at IS NOT NULL, pv.id, pv.number, pv.rules
             FROM project p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             WHERE p.key = $1",
            &[&project_key],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = proj.get(0);
    let archived: bool = proj.get(1);
    let policy_version_id: String = proj.get(2);
    let policy_version: i32 = proj.get(3);
    let rules: Value = proj.get(4);
    if archived {
        return Err(conflict("archived_project"));
    }

    let pinned_scope_id: Option<String> = if let Some(ref issue_id) = cmd.issue_id {
        let issue_row = tx
            .query_opt(
                "SELECT i.current_scope_id
                 FROM issue i
                 WHERE i.id = $1 AND i.project_id = $2::text::uuid",
                &[issue_id, &project_id],
            )
            .await?
            .ok_or_else(missing)?;
        let current_scope: String = issue_row.get(0);
        if let Some(ref requested_scope) = cmd.scope_id
            && requested_scope != &current_scope
        {
            return Err(conflict("stale_scope"));
        }
        Some(current_scope)
    } else {
        if cmd.scope_id.is_some() {
            return Err(invalid());
        }
        None
    };

    // Hard non-escalation invariant: specialists can never escalate to coordinator-only powers
    // even if a project policy sets create_agent or change_lead_roster to "allow".
    let (outcome, reason) = if is_specialist_escalation(actor, &action) {
        ("denied", "specialist_cannot_escalate")
    } else {
        match projects::policy_rule(&rules, &action) {
            "allow" => ("allowed", "policy_allowed"),
            "ask" => ("pending", "policy_ask"),
            _ => ("denied", "policy_denied"),
        }
    };

    let result = if outcome == "pending" {
        let expires_secs = cmd.expires_in_seconds.map(|s| s as f64);
        let decision_id: String = tx
            .query_one(
                "INSERT INTO decision_request(
                     workspace_id, project_id, issue_id, scope_id, action, requested_by,
                     target_digest, target_summary, consequence, thread_id, iteration,
                     policy_version_id, policy_version, expires_at
                 )
                 SELECT id, $1::text::uuid, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                        CASE WHEN $13::double precision IS NULL THEN NULL
                             ELSE clock_timestamp() + make_interval(secs => $13) END
                 FROM local_workspace
                 RETURNING id",
                &[
                    &project_id,
                    &cmd.issue_id,
                    &pinned_scope_id,
                    &action,
                    &actor.id,
                    &target_digest,
                    &target_summary,
                    &consequence,
                    &thread_id,
                    &cmd.iteration,
                    &policy_version_id,
                    &policy_version,
                    &expires_secs,
                ],
            )
            .await?
            .get(0);

        log_authority_eval(
            &tx,
            &project_id,
            cmd.issue_id.as_deref(),
            &actor.id,
            &action,
            "pending",
            reason,
            &policy_version_id,
            policy_version,
            &target_digest,
            Some(&decision_id),
        )
        .await?;

        record_workspace_event(
            &tx,
            Some(&project_id),
            cmd.issue_id.as_deref(),
            "decision",
            &decision_id,
            1,
            &actor.id,
            "decision.created",
            &json!({
                "decisionId": decision_id,
                "projectKey": project_key,
                "issueId": cmd.issue_id,
                "scopeId": pinned_scope_id,
                "action": action,
                "targetDigest": target_digest,
                "policyVersion": policy_version
            }),
            &key,
        )
        .await?;

        let decision = fetch_decision(&tx, &decision_id).await?;
        json!({
            "outcome": "pending",
            "reason": reason,
            "action": action,
            "policyVersion": policy_version,
            "policyVersionId": policy_version_id,
            "decision": decision
        })
    } else {
        log_authority_eval(
            &tx,
            &project_id,
            cmd.issue_id.as_deref(),
            &actor.id,
            &action,
            outcome,
            reason,
            &policy_version_id,
            policy_version,
            &target_digest,
            None,
        )
        .await?;

        if outcome == "denied" {
            record_workspace_event(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                "project",
                &project_id,
                policy_version,
                &actor.id,
                "authority.denied",
                &json!({
                    "projectKey": project_key,
                    "issueId": cmd.issue_id,
                    "action": action,
                    "reason": reason,
                    "targetDigest": target_digest,
                    "policyVersion": policy_version
                }),
                &key,
            )
            .await?;
        }

        json!({
            "outcome": outcome,
            "reason": reason,
            "action": action,
            "policyVersion": policy_version,
            "policyVersionId": policy_version_id
        })
    };

    store_receipt(
        &tx,
        &actor.id,
        "action.request",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResolveDecisionBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    expected_version: i64,
    choice: String,
    target_digest: String,
    #[serde(default = "default_surface")]
    surface: String,
    #[serde(default)]
    note: String,
}

fn default_surface() -> String {
    "api".to_owned()
}

pub async fn resolve_decision(
    actor: &auth::Actor,
    decision_id: &str,
    body: Value,
) -> Result<Value> {
    require_owner(actor)?;
    if decision_id.trim().is_empty() || decision_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["decision.resolve", decision_id, &body]).to_string();
    let cmd: ResolveDecisionBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "decres")?;
    let next_status = match cmd.choice.as_str() {
        "approve" => "approved",
        "decline" => "declined",
        _ => return Err(invalid()),
    };
    if !matches!(cmd.surface.as_str(), "web" | "discord" | "mcp" | "api") {
        return Err(invalid());
    }
    let target_digest = validate_short(&cmd.target_digest, true)?;
    let note = validate_text(&cmd.note, MAX_SUMMARY, false)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    if let Some(cached) =
        check_receipt(&tx, &actor.id, "decision.resolve", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT d.project_id::text, p.key, d.issue_id, d.scope_id, d.action,
                    d.target_digest, d.status, d.resolved_surface, d.version,
                    d.expires_at IS NOT NULL AND d.expires_at <= clock_timestamp()
             FROM decision_request d
             JOIN project p ON p.id = d.project_id
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.id = $1
             FOR UPDATE OF d",
            &[&decision_id],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = row.get(0);
    let project_key: String = row.get(1);
    let issue_id: Option<String> = row.get(2);
    let scope_id: Option<String> = row.get(3);
    let action: String = row.get(4);
    let pinned_digest: String = row.get(5);
    let status: String = row.get(6);
    let resolved_surface: Option<String> = row.get(7);
    let version: i32 = row.get(8);
    let expired: bool = row.get(9);

    if status != "pending" {
        return Err(error_with(
            StatusCode::CONFLICT,
            json!({
                "error": "already_resolved",
                "status": status,
                "resolvedSurface": resolved_surface,
                "currentVersion": version
            }),
        ));
    }
    check_version(version, cmd.expected_version)?;

    if expired {
        tx.execute(
            "UPDATE decision_request
             SET status = 'expired', version = version + 1
             WHERE id = $1",
            &[&decision_id],
        )
        .await?;
        record_workspace_event(
            &tx,
            Some(&project_id),
            issue_id.as_deref(),
            "decision",
            decision_id,
            version + 1,
            &actor.id,
            "decision.expired",
            &json!({ "decisionId": decision_id, "projectKey": project_key, "action": action }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(conflict("decision_expired"));
    }

    if pinned_digest != target_digest {
        return Err(error_with(
            StatusCode::CONFLICT,
            json!({
                "error": "stale_target_digest",
                "expectedTargetDigest": pinned_digest
            }),
        ));
    }

    if let (Some(iid), Some(sid)) = (&issue_id, &scope_id) {
        let current_scope: String = tx
            .query_one("SELECT current_scope_id FROM issue WHERE id = $1", &[iid])
            .await?
            .get(0);
        if &current_scope != sid {
            return Err(conflict("stale_scope"));
        }
    }

    tx.execute(
        "UPDATE decision_request
         SET status = $2,
             resolved_by = $3,
             resolved_surface = $4,
             resolution_note = $5,
             resolved_at = clock_timestamp(),
             version = version + 1
         WHERE id = $1",
        &[&decision_id, &next_status, &actor.id, &cmd.surface, &note],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        issue_id.as_deref(),
        "decision",
        decision_id,
        version + 1,
        &actor.id,
        "decision.resolved",
        &json!({
            "decisionId": decision_id,
            "projectKey": project_key,
            "issueId": issue_id,
            "action": action,
            "choice": cmd.choice,
            "status": next_status,
            "surface": cmd.surface,
            "targetDigest": target_digest
        }),
        &key,
    )
    .await?;

    let decision = fetch_decision(&tx, decision_id).await?;
    let result = json!({ "decision": decision });
    store_receipt(
        &tx,
        &actor.id,
        "decision.resolve",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevokeDecisionBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    expected_version: i64,
    #[serde(default)]
    reason: String,
}

pub async fn revoke_decision(actor: &auth::Actor, decision_id: &str, body: Value) -> Result<Value> {
    require_owner(actor)?;
    if decision_id.trim().is_empty() || decision_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["decision.revoke", decision_id, &body]).to_string();
    let cmd: RevokeDecisionBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "decrev")?;
    let reason = validate_text(&cmd.reason, MAX_SUMMARY, false)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    if let Some(cached) =
        check_receipt(&tx, &actor.id, "decision.revoke", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT d.project_id::text, p.key, d.issue_id, d.action, d.status, d.version
             FROM decision_request d
             JOIN project p ON p.id = d.project_id
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.id = $1
             FOR UPDATE OF d",
            &[&decision_id],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = row.get(0);
    let project_key: String = row.get(1);
    let issue_id: Option<String> = row.get(2);
    let action: String = row.get(3);
    let status: String = row.get(4);
    let version: i32 = row.get(5);
    check_version(version, cmd.expected_version)?;

    if !matches!(status.as_str(), "pending" | "approved") {
        return Err(conflict("invalid_transition"));
    }

    tx.execute(
        "UPDATE decision_request
         SET status = 'revoked',
             revoked_at = clock_timestamp(),
             resolution_note = CASE WHEN $2 <> '' THEN $2 ELSE resolution_note END,
             version = version + 1
         WHERE id = $1",
        &[&decision_id, &reason],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        issue_id.as_deref(),
        "decision",
        decision_id,
        version + 1,
        &actor.id,
        "decision.revoked",
        &json!({
            "decisionId": decision_id,
            "projectKey": project_key,
            "issueId": issue_id,
            "action": action,
            "reason": reason
        }),
        &key,
    )
    .await?;

    let decision = fetch_decision(&tx, decision_id).await?;
    let result = json!({ "decision": decision });
    store_receipt(
        &tx,
        &actor.id,
        "decision.revoke",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecuteActionBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    project_key: String,
    #[serde(default)]
    issue_id: Option<String>,
    #[serde(default)]
    scope_id: Option<String>,
    action: String,
    target_digest: String,
    #[serde(default)]
    decision_id: Option<String>,
}

pub async fn execute_action(actor: &auth::Actor, body: Value) -> Result<Value> {
    let request_str = json!(["action.execute", &body]).to_string();
    let cmd: ExecuteActionBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "actexec")?;
    let project_key = validate_short(&cmd.project_key, true)?;
    let action = validate_short(&cmd.action, true)?;
    let target_digest = validate_short(&cmd.target_digest, true)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "action.execute", &key, &request_str).await?
    {
        return Ok(cached);
    }

    // Always re-read CURRENT project policy at point of use.
    let proj = tx
        .query_opt(
            "SELECT p.id::text, p.archived_at IS NOT NULL, pv.id, pv.number, pv.rules
             FROM project p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             WHERE p.key = $1",
            &[&project_key],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = proj.get(0);
    let archived: bool = proj.get(1);
    let policy_version_id: String = proj.get(2);
    let policy_version: i32 = proj.get(3);
    let rules: Value = proj.get(4);
    if archived {
        return Err(conflict("archived_project"));
    }

    let current_scope_id: Option<String> = if let Some(ref issue_id) = cmd.issue_id {
        let row = tx
            .query_opt(
                "SELECT current_scope_id FROM issue WHERE id = $1 AND project_id = $2::text::uuid",
                &[issue_id, &project_id],
            )
            .await?
            .ok_or_else(missing)?;
        let sid: String = row.get(0);
        if let Some(ref supplied) = cmd.scope_id
            && supplied != &sid
        {
            return Err(conflict("stale_scope"));
        }
        Some(sid)
    } else {
        None
    };

    if is_specialist_escalation(actor, &action) {
        log_authority_eval(
            &tx,
            &project_id,
            cmd.issue_id.as_deref(),
            &actor.id,
            &action,
            "denied",
            "specialist_cannot_escalate",
            &policy_version_id,
            policy_version,
            &target_digest,
            cmd.decision_id.as_deref(),
        )
        .await?;
        tx.commit().await?;
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "specialist_cannot_escalate" }),
        ));
    }

    let rule = projects::policy_rule(&rules, &action);
    if rule == "deny" {
        let code = if cmd.decision_id.is_some() {
            "policy_revoked"
        } else {
            "policy_denied"
        };
        log_authority_eval(
            &tx,
            &project_id,
            cmd.issue_id.as_deref(),
            &actor.id,
            &action,
            "denied",
            code,
            &policy_version_id,
            policy_version,
            &target_digest,
            cmd.decision_id.as_deref(),
        )
        .await?;
        record_workspace_event(
            &tx,
            Some(&project_id),
            cmd.issue_id.as_deref(),
            "project",
            &project_id,
            policy_version,
            &actor.id,
            "authority.denied",
            &json!({
                "projectKey": project_key,
                "action": action,
                "reason": code,
                "policyVersion": policy_version
            }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": code, "policyVersion": policy_version }),
        ));
    }

    if rule == "ask" {
        let Some(ref decision_id) = cmd.decision_id else {
            log_authority_eval(
                &tx,
                &project_id,
                cmd.issue_id.as_deref(),
                &actor.id,
                &action,
                "denied",
                "decision_required",
                &policy_version_id,
                policy_version,
                &target_digest,
                None,
            )
            .await?;
            tx.commit().await?;
            return Err(error_with(
                StatusCode::FORBIDDEN,
                json!({ "error": "decision_required", "policyVersion": policy_version }),
            ));
        };

        let drow = tx
            .query_opt(
                "SELECT d.project_id::text, d.issue_id, d.scope_id, d.action, d.requested_by,
                        d.target_digest, d.status,
                        d.expires_at IS NOT NULL AND d.expires_at <= clock_timestamp()
                 FROM decision_request d
                 JOIN local_workspace w ON w.id = d.workspace_id
                 WHERE d.id = $1
                 FOR SHARE OF d",
                &[decision_id],
            )
            .await?
            .ok_or_else(missing)?;
        let d_proj: String = drow.get(0);
        let d_issue: Option<String> = drow.get(1);
        let d_scope: Option<String> = drow.get(2);
        let d_action: String = drow.get(3);
        let d_requested_by: String = drow.get(4);
        let d_digest: String = drow.get(5);
        let d_status: String = drow.get(6);
        let d_expired: bool = drow.get(7);

        let deny_check: Option<(StatusCode, Value, &str)> = if d_proj != project_id {
            Some((
                StatusCode::FORBIDDEN,
                json!({"error": "decision_project_mismatch"}),
                "decision_project_mismatch",
            ))
        } else if d_requested_by != actor.id {
            Some((
                StatusCode::FORBIDDEN,
                json!({"error": "decision_actor_mismatch"}),
                "decision_actor_mismatch",
            ))
        } else if d_action != action {
            Some((
                StatusCode::FORBIDDEN,
                json!({"error": "decision_action_mismatch"}),
                "decision_action_mismatch",
            ))
        } else if d_issue != cmd.issue_id || d_scope != current_scope_id {
            Some((
                StatusCode::CONFLICT,
                json!({"error": "stale_scope"}),
                "stale_scope",
            ))
        } else if d_digest != target_digest {
            Some((
                StatusCode::CONFLICT,
                json!({
                    "error": "stale_target_digest",
                    "expectedTargetDigest": d_digest
                }),
                "stale_target_digest",
            ))
        } else if d_status == "revoked" {
            Some((
                StatusCode::FORBIDDEN,
                json!({"error": "decision_revoked"}),
                "decision_revoked",
            ))
        } else if d_expired || d_status == "expired" {
            Some((
                StatusCode::CONFLICT,
                json!({"error": "decision_expired"}),
                "decision_expired",
            ))
        } else if d_status != "approved" {
            Some((
                StatusCode::CONFLICT,
                json!({"error": "decision_not_approved", "status": d_status}),
                "decision_not_approved",
            ))
        } else {
            None
        };

        if let Some((status, err_body, reason)) = deny_check {
            log_authority_eval(
                &tx,
                &project_id,
                cmd.issue_id.as_deref(),
                &actor.id,
                &action,
                "denied",
                reason,
                &policy_version_id,
                policy_version,
                &target_digest,
                Some(decision_id),
            )
            .await?;
            tx.commit().await?;
            return Err(error_with(status, err_body));
        }
    } else if let Some(ref decision_id) = cmd.decision_id {
        // Even if policy is "allow", an explicitly revoked decision cannot be used.
        if let Some(drow) = tx
            .query_opt(
                "SELECT status FROM decision_request WHERE id = $1",
                &[decision_id],
            )
            .await?
        {
            let status: String = drow.get(0);
            if status == "revoked" {
                log_authority_eval(
                    &tx,
                    &project_id,
                    cmd.issue_id.as_deref(),
                    &actor.id,
                    &action,
                    "denied",
                    "decision_revoked",
                    &policy_version_id,
                    policy_version,
                    &target_digest,
                    Some(decision_id),
                )
                .await?;
                tx.commit().await?;
                return Err(error_with(
                    StatusCode::FORBIDDEN,
                    json!({ "error": "decision_revoked" }),
                ));
            }
        }
    }

    let exec_row = tx
        .query_one(
            "INSERT INTO action_execution(
                 workspace_id, project_id, issue_id, scope_id, actor_id, action,
                 target_digest, policy_version_id, policy_version, decision_id
             )
             SELECT id, $1::text::uuid, $2, $3, $4, $5, $6, $7, $8, $9
             FROM local_workspace
             RETURNING id, created_at",
            &[
                &project_id,
                &cmd.issue_id,
                &current_scope_id,
                &actor.id,
                &action,
                &target_digest,
                &policy_version_id,
                &policy_version,
                &cmd.decision_id,
            ],
        )
        .await?;
    let exec_id: String = exec_row.get(0);

    log_authority_eval(
        &tx,
        &project_id,
        cmd.issue_id.as_deref(),
        &actor.id,
        &action,
        "allowed",
        "executed",
        &policy_version_id,
        policy_version,
        &target_digest,
        cmd.decision_id.as_deref(),
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        cmd.issue_id.as_deref(),
        "action",
        &exec_id,
        1,
        &actor.id,
        "action.executed",
        &json!({
            "executionId": exec_id,
            "projectKey": project_key,
            "issueId": cmd.issue_id,
            "scopeId": current_scope_id,
            "action": action,
            "targetDigest": target_digest,
            "policyVersion": policy_version,
            "decisionId": cmd.decision_id
        }),
        &key,
    )
    .await?;

    let result = json!({
        "execution": {
            "id": exec_id,
            "projectKey": project_key,
            "issueId": cmd.issue_id,
            "scopeId": current_scope_id,
            "actorId": actor.id,
            "action": action,
            "targetDigest": target_digest,
            "policyVersion": policy_version,
            "policyVersionId": policy_version_id,
            "decisionId": cmd.decision_id
        }
    });
    store_receipt(
        &tx,
        &actor.id,
        "action.execute",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 3. Durable Event History, Replay Cursors & Coordinator Recovery Snapshot
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct EventsQuery {
    pub cursor: Option<i64>,
    pub limit: Option<i64>,
    pub project_key: Option<String>,
    pub issue_id: Option<String>,
    pub kind: Option<String>,
    pub consumer_id: Option<String>,
}

pub async fn list_events(q: EventsQuery) -> Result<Value> {
    let c = database().await?;
    let limit = q.limit.unwrap_or(100);
    if !(1..=500).contains(&limit) {
        return Err(invalid());
    }
    let cursor = match q.cursor {
        Some(v) if v < 0 => return Err(invalid()),
        Some(v) => v,
        None => {
            if let Some(ref consumer_id) = q.consumer_id {
                let cid = validate_short(consumer_id, true)?;
                c.query_opt(
                    "SELECT ec.last_seq
                     FROM event_cursor ec
                     JOIN local_workspace w ON w.id = ec.workspace_id
                     WHERE ec.consumer_id = $1",
                    &[&cid],
                )
                .await?
                .map_or(0, |r| r.get(0))
            } else {
                0
            }
        }
    };

    let fetch_limit = limit + 1;
    let rows = c
        .query(
            "SELECT e.seq,
                    jsonb_build_object(
                        'seq', e.seq,
                        'id', e.id,
                        'projectKey', p.key,
                        'issueId', e.issue_id,
                        'aggregateKind', e.aggregate_kind,
                        'aggregateId', e.aggregate_id,
                        'aggregateVersion', e.aggregate_version,
                        'actorId', e.actor_id,
                        'kind', e.kind,
                        'payload', e.payload,
                        'correlationId', e.correlation_id,
                        'createdAt', e.created_at
                    )
             FROM workspace_event e
             JOIN local_workspace w ON w.id = e.workspace_id
             LEFT JOIN project p ON p.id = e.project_id
             WHERE e.seq > $1
               AND ($2::text IS NULL OR p.key = $2)
               AND ($3::text IS NULL OR e.issue_id = $3)
               AND ($4::text IS NULL OR e.kind = $4)
             ORDER BY e.seq ASC
             LIMIT $5",
            &[&cursor, &q.project_key, &q.issue_id, &q.kind, &fetch_limit],
        )
        .await?;

    let has_more = (rows.len() as i64) > limit;
    let mut events = Vec::with_capacity(limit as usize);
    let mut next_cursor = cursor;
    for row in rows.into_iter().take(limit as usize) {
        let seq: i64 = row.get(0);
        let doc: Value = row.get(1);
        next_cursor = seq;
        events.push(doc);
    }

    Ok(json!({
        "events": events,
        "nextCursor": next_cursor,
        "hasMore": has_more,
        "expiredCursor": false
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AckCursorBody {
    consumer_id: String,
    cursor: i64,
}

pub async fn ack_cursor(actor: &auth::Actor, body: Value) -> Result<Value> {
    let cmd: AckCursorBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let consumer_id = validate_short(&cmd.consumer_id, true)?;
    if cmd.cursor < 0 {
        return Err(invalid());
    }
    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;
    let last_seq: i64 = tx
        .query_one(
            "INSERT INTO event_cursor(workspace_id, consumer_id, last_seq, updated_at)
             SELECT id, $1, $2, clock_timestamp() FROM local_workspace
             ON CONFLICT (workspace_id, consumer_id)
             DO UPDATE SET last_seq = GREATEST(event_cursor.last_seq, EXCLUDED.last_seq),
                           updated_at = clock_timestamp()
             RETURNING last_seq",
            &[&consumer_id, &cmd.cursor],
        )
        .await?
        .get(0);
    tx.commit().await?;
    Ok(json!({
        "consumerId": consumer_id,
        "lastSeq": last_seq
    }))
}

/// Deterministic coordinator recovery snapshot reconstructed solely from committed
/// operational tables — explicitly excluding private Home conversation transcripts.
pub async fn coordinator_snapshot(actor: &auth::Actor) -> Result<Value> {
    let mut client = database().await?;
    let tx = client.transaction().await?;
    require_owner_or_active_coordinator(&tx, actor).await?;

    let cursor: i64 = tx
        .query_one(
            "SELECT coalesce(max(e.seq), 0)
             FROM workspace_event e
             JOIN local_workspace w ON w.id = e.workspace_id",
            &[],
        )
        .await?
        .get(0);

    let coordinator: Value = tx
        .query_opt(
            "SELECT jsonb_build_object(
                 'actorId', cb.actor_id,
                 'name', a.name,
                 'generation', cb.generation,
                 'updatedAt', cb.updated_at
             )
             FROM coordinator_binding cb
             JOIN local_workspace w ON w.id = cb.workspace_id
             JOIN actor a ON a.workspace_id = cb.workspace_id AND a.id = cb.actor_id",
            &[],
        )
        .await?
        .map_or(Value::Null, |r| r.get(0));

    let projects: Value = tx
        .query_one(
            "SELECT coalesce(jsonb_agg(doc ORDER BY key), '[]'::jsonb)
             FROM project_json
             WHERE archived_at IS NULL",
            &[],
        )
        .await?
        .get(0);

    let open_issues: Value = tx
        .query_one(
            "SELECT coalesce(jsonb_agg(i.doc ORDER BY i.project_key, i.position, i.id), '[]'::jsonb)
             FROM issue_json i
             JOIN issue raw ON raw.id = i.id
             WHERE raw.status NOT IN ('done', 'cancelled')",
            &[],
        )
        .await?
        .get(0);

    let active_runs: Value = tx
        .query_one(
            "SELECT coalesce(jsonb_agg(jsonb_build_object(
                 'id', r.id,
                 'issueId', r.issue_id,
                 'assignmentId', r.assignment_id,
                 'state', r.state,
                 'startedAt', r.started_at
             ) ORDER BY r.started_at DESC, r.id), '[]'::jsonb)
             FROM run r
             JOIN issue i ON i.id = r.issue_id
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE r.state = 'running'",
            &[],
        )
        .await?
        .get(0);

    let pending_sql = format!(
        "SELECT coalesce(jsonb_agg({DECISION_SELECT_SQL} ORDER BY d.created_at DESC, d.id), '[]'::jsonb)
         FROM decision_request d
         JOIN project p ON p.id = d.project_id
         LEFT JOIN issue i ON i.id = d.issue_id
         JOIN local_workspace w ON w.id = d.workspace_id
         WHERE d.status = 'pending'"
    );
    let pending_decisions: Value = tx.query_one(&pending_sql, &[]).await?.get(0);

    let agents: Value = tx
        .query_one(
            "SELECT coalesce(jsonb_agg(jsonb_build_object(
                 'id', p.id,
                 'actorId', a.id,
                 'name', a.name,
                 'origin', p.origin,
                 'version', p.version,
                 'disabled', a.disabled_at IS NOT NULL
             ) ORDER BY a.name COLLATE \"C\", p.id), '[]'::jsonb)
             FROM profile p
             JOIN actor a ON a.id = p.specialist_actor_id AND a.workspace_id = p.workspace_id
             JOIN local_workspace w ON w.id = p.workspace_id",
            &[],
        )
        .await?
        .get(0);

    let recent_artifacts: Value = tx
        .query_one(
            "SELECT coalesce(jsonb_agg(doc), '[]'::jsonb)
             FROM (
                 SELECT doc FROM artifact_json ORDER BY created_at DESC, id LIMIT 25
             ) sub",
            &[],
        )
        .await?
        .get(0);

    tx.commit().await?;
    Ok(json!({
        "cursor": cursor,
        "coordinator": coordinator,
        "projects": projects,
        "openIssues": open_issues,
        "activeRuns": active_runs,
        "pendingDecisions": pending_decisions,
        "agents": agents,
        "recentArtifacts": recent_artifacts
    }))
}

// ---------------------------------------------------------------------------
// 4. Lead Delegation Rosters & Dispatch Recheck (E5)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetRosterBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    expected_roster_version: i64,
    member_profile_ids: Vec<String>,
}

pub async fn set_lead_roster(
    actor: &auth::Actor,
    assignment_id: &str,
    body: Value,
) -> Result<Value> {
    if assignment_id.trim().is_empty() || assignment_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["roster.set", assignment_id, &body]).to_string();
    let cmd: SetRosterBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "roster")?;
    if cmd.member_profile_ids.len() > 50 {
        return Err(invalid());
    }
    let mut member_ids = Vec::with_capacity(cmd.member_profile_ids.len());
    for raw in cmd.member_profile_ids {
        let id = validate_short(&raw, true)?;
        if member_ids.contains(&id) {
            return Err(invalid());
        }
        member_ids.push(id);
    }

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_active_coordinator(&tx, actor).await?;

    if let Some(cached) = check_receipt(&tx, &actor.id, "roster.set", &key, &request_str).await? {
        return Ok(cached);
    }

    let arow = tx
        .query_opt(
            "SELECT a.issue_id, i.project_id::text, p.archived_at IS NOT NULL,
                    a.profile_id, a.parent_assignment_id, a.roster_version
             FROM assignment a
             JOIN issue i ON i.id = a.issue_id
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE a.id = $1
             FOR UPDATE OF a",
            &[&assignment_id],
        )
        .await?
        .ok_or_else(missing)?;
    let issue_id: String = arow.get(0);
    let project_id: String = arow.get(1);
    let archived: bool = arow.get(2);
    let lead_profile_id: String = arow.get(3);
    let parent_assignment_id: Option<String> = arow.get(4);
    let roster_version: i32 = arow.get(5);

    if archived {
        return Err(conflict("archived_project"));
    }
    if parent_assignment_id.is_some() {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "delegation_depth_exceeded" }),
        ));
    }
    check_version(roster_version, cmd.expected_roster_version)?;

    for pid in &member_ids {
        if pid == &lead_profile_id {
            return Err(invalid());
        }
        let prow = tx
            .query_opt(
                "SELECT act.kind, act.disabled_at IS NOT NULL
                 FROM profile pr
                 JOIN actor act ON act.id = pr.specialist_actor_id AND act.workspace_id = pr.workspace_id
                 JOIN local_workspace w ON w.id = pr.workspace_id
                 WHERE pr.id = $1",
                &[pid],
            )
            .await?
            .ok_or_else(missing)?;
        let kind: String = prow.get(0);
        let disabled: bool = prow.get(1);
        if kind != "specialist" || disabled {
            return Err(conflict("specialist_unavailable"));
        }
    }

    // Soft-remove any previously active roster members not in the new list.
    tx.execute(
        "UPDATE lead_roster_member
         SET removed_at = clock_timestamp()
         WHERE assignment_id = $1 AND removed_at IS NULL AND NOT (profile_id = ANY($2))",
        &[&assignment_id, &member_ids],
    )
    .await?;

    for pid in &member_ids {
        tx.execute(
            "INSERT INTO lead_roster_member(assignment_id, profile_id, added_by, removed_at)
             VALUES ($1, $2, $3, NULL)
             ON CONFLICT (assignment_id, profile_id)
             DO UPDATE SET removed_at = NULL, added_by = EXCLUDED.added_by",
            &[&assignment_id, pid, &actor.id],
        )
        .await?;
    }

    let next_version = roster_version + 1;
    tx.execute(
        "UPDATE assignment SET roster_version = $2 WHERE id = $1",
        &[&assignment_id, &next_version],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        Some(&issue_id),
        "assignment",
        assignment_id,
        next_version,
        &actor.id,
        "roster.updated",
        &json!({
            "assignmentId": assignment_id,
            "issueId": issue_id,
            "rosterVersion": next_version,
            "memberProfileIds": member_ids
        }),
        &key,
    )
    .await?;

    let result = json!({
        "assignmentId": assignment_id,
        "issueId": issue_id,
        "rosterVersion": next_version,
        "memberProfileIds": member_ids
    });
    store_receipt(&tx, &actor.id, "roster.set", &key, &request_str, &result).await?;
    tx.commit().await?;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DelegateBody {
    #[serde(default)]
    idempotency_key: Option<String>,
    target_profile_id: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    dispatch_now: bool,
}

async fn active_roster_count(tx: &Transaction<'_>, assignment_id: &str) -> Result<i64> {
    let count: i64 = tx
        .query_one(
            "SELECT count(*)
             FROM lead_roster_member m
             JOIN profile pr ON pr.id = m.profile_id
             JOIN actor act ON act.id = pr.specialist_actor_id AND act.workspace_id = pr.workspace_id
             WHERE m.assignment_id = $1 AND m.removed_at IS NULL AND act.disabled_at IS NULL",
            &[&assignment_id],
        )
        .await?
        .get(0);
    Ok(count)
}

async fn is_active_roster_member(
    tx: &Transaction<'_>,
    assignment_id: &str,
    profile_id: &str,
) -> Result<bool> {
    let present = tx
        .query_opt(
            "SELECT 1
             FROM lead_roster_member m
             JOIN profile pr ON pr.id = m.profile_id
             JOIN actor act ON act.id = pr.specialist_actor_id AND act.workspace_id = pr.workspace_id
             WHERE m.assignment_id = $1
               AND m.profile_id = $2
               AND m.removed_at IS NULL
               AND act.disabled_at IS NULL",
            &[&assignment_id, &profile_id],
        )
        .await?
        .is_some();
    Ok(present)
}

pub async fn delegate_assignment(
    actor: &auth::Actor,
    parent_assignment_id: &str,
    body: Value,
) -> Result<Value> {
    if parent_assignment_id.trim().is_empty() || parent_assignment_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["assignment.delegate", parent_assignment_id, &body]).to_string();
    let cmd: DelegateBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "deleg")?;
    let target_profile_id = validate_short(&cmd.target_profile_id, true)?;
    let instructions = validate_text(&cmd.instructions, MAX_BODY, false)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;
    if actor.kind != "specialist" {
        return Err(forbidden_reason("lead_specialist_required"));
    }

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "assignment.delegate", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let prow = tx
        .query_opt(
            "SELECT a.issue_id, i.project_id::text, i.current_scope_id, p.archived_at IS NOT NULL,
                    a.parent_assignment_id, lead_p.specialist_actor_id, pv.rules
             FROM assignment a
             JOIN issue i ON i.id = a.issue_id
             JOIN project p ON p.id = i.project_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             JOIN profile lead_p ON lead_p.id = a.profile_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE a.id = $1
             FOR UPDATE OF a",
            &[&parent_assignment_id],
        )
        .await?
        .ok_or_else(missing)?;
    let issue_id: String = prow.get(0);
    let project_id: String = prow.get(1);
    let current_scope_id: String = prow.get(2);
    let archived: bool = prow.get(3);
    let grandparent: Option<String> = prow.get(4);
    let lead_actor_id: String = prow.get(5);
    let rules: Value = prow.get(6);

    if lead_actor_id != actor.id {
        return Err(forbidden_reason("lead_specialist_required"));
    }
    if grandparent.is_some() {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "delegation_depth_exceeded" }),
        ));
    }
    if archived {
        return Err(conflict("archived_project"));
    }
    if projects::policy_rule(&rules, "run_authorized") == "deny" {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "policy_denied" }),
        ));
    }

    let roster_count = active_roster_count(&tx, parent_assignment_id).await?;
    if roster_count < 2 {
        return Err(error_with(
            StatusCode::CONFLICT,
            json!({
                "error": "roster_threshold_unmet",
                "activeRosterCount": roster_count,
                "required": 2
            }),
        ));
    }

    if !is_active_roster_member(&tx, parent_assignment_id, &target_profile_id).await? {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "target_not_in_roster" }),
        ));
    }

    let target_row = tx
        .query_one(
            "SELECT pr.version, pr.current_version_id,
                    jsonb_build_object(
                        'profileId', pv.profile_id,
                        'profileVersion', pv.number,
                        'profileVersionId', pv.id,
                        'role', pv.role,
                        'runtime', pv.runtime,
                        'model', pv.model,
                        'environment', pv.environment,
                        'skillRefs', pv.skill_refs,
                        'toolRequests', pv.tool_requests,
                        'costConstraints', pv.cost_constraints,
                        'delegationLimits', pv.delegation_limits,
                        'digest', encode(pv.digest, 'hex')
                    )
             FROM profile pr
             JOIN profile_version pv ON pv.id = pr.current_version_id
             WHERE pr.id = $1",
            &[&target_profile_id],
        )
        .await?;
    let target_version: i32 = target_row.get(0);
    let target_version_id: String = target_row.get(1);
    let config_snapshot: Value = target_row.get(2);
    let state = if cmd.dispatch_now {
        "dispatched"
    } else {
        "pending_handoff"
    };

    let child_id: String = tx
        .query_one(
            "INSERT INTO assignment(
                 issue_id, scope_id, profile_id, profile_version, profile_version_id,
                 config_snapshot, requested_by, instructions, parent_assignment_id, delegation_state
             )
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             RETURNING id",
            &[
                &issue_id,
                &current_scope_id,
                &target_profile_id,
                &target_version,
                &target_version_id,
                &config_snapshot,
                &actor.id,
                &instructions,
                &parent_assignment_id,
                &state,
            ],
        )
        .await?
        .get(0);

    record_workspace_event(
        &tx,
        Some(&project_id),
        Some(&issue_id),
        "assignment",
        &child_id,
        1,
        &actor.id,
        "assignment.delegated",
        &json!({
            "assignmentId": child_id,
            "parentAssignmentId": parent_assignment_id,
            "issueId": issue_id,
            "targetProfileId": target_profile_id,
            "delegationState": state
        }),
        &key,
    )
    .await?;

    let result = json!({
        "childAssignment": {
            "id": child_id,
            "parentAssignmentId": parent_assignment_id,
            "issueId": issue_id,
            "scopeId": current_scope_id,
            "profileId": target_profile_id,
            "profileVersion": target_version,
            "delegationState": state,
            "requestedBy": actor.id,
            "instructions": instructions
        }
    });
    store_receipt(
        &tx,
        &actor.id,
        "assignment.delegate",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DispatchBody {
    #[serde(default)]
    idempotency_key: Option<String>,
}

pub async fn dispatch_assignment(
    actor: &auth::Actor,
    child_assignment_id: &str,
    body: Value,
) -> Result<Value> {
    if child_assignment_id.trim().is_empty() || child_assignment_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let request_str = json!(["assignment.dispatch", child_assignment_id, &body]).to_string();
    let cmd: DispatchBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = parse_idempotency_key(cmd.idempotency_key, "disp")?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "assignment.dispatch", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let crow = tx
        .query_opt(
            "SELECT c.issue_id, i.project_id::text, p.archived_at IS NOT NULL,
                    c.parent_assignment_id, c.profile_id, c.delegation_state,
                    lead_p.specialist_actor_id, pv.rules
             FROM assignment c
             JOIN issue i ON i.id = c.issue_id
             JOIN project p ON p.id = i.project_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             LEFT JOIN assignment parent_a ON parent_a.id = c.parent_assignment_id
             LEFT JOIN profile lead_p ON lead_p.id = parent_a.profile_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE c.id = $1
             FOR UPDATE OF c",
            &[&child_assignment_id],
        )
        .await?
        .ok_or_else(missing)?;
    let issue_id: String = crow.get(0);
    let project_id: String = crow.get(1);
    let archived: bool = crow.get(2);
    let Some(parent_id): Option<String> = crow.get(3) else {
        return Err(conflict("invalid_transition"));
    };
    let target_profile_id: String = crow.get(4);
    let state: String = crow.get(5);
    let lead_actor_id: Option<String> = crow.get(6);
    let rules: Value = crow.get(7);

    // Caller must be the parent's lead specialist or the active coordinator.
    if actor.kind == "coordinator" {
        verify_active_coordinator(&tx, actor).await?;
    } else if actor.kind == "specialist" {
        if lead_actor_id.as_deref() != Some(actor.id.as_str()) {
            return Err(forbidden_reason("lead_specialist_required"));
        }
    } else {
        return Err(forbidden_reason("lead_or_coordinator_required"));
    }

    if archived {
        return Err(conflict("archived_project"));
    }
    if state != "pending_handoff" {
        return Err(conflict("invalid_transition"));
    }

    // Lock parent assignment to serialize against roster changes.
    tx.query_one(
        "SELECT id FROM assignment WHERE id = $1 FOR UPDATE",
        &[&parent_id],
    )
    .await?;

    let roster_count = active_roster_count(&tx, &parent_id).await?;
    if roster_count < 2 {
        record_workspace_event(
            &tx,
            Some(&project_id),
            Some(&issue_id),
            "assignment",
            child_assignment_id,
            1,
            &actor.id,
            "delegation.held",
            &json!({
                "assignmentId": child_assignment_id,
                "parentAssignmentId": parent_id,
                "reason": "roster_threshold_unmet",
                "activeRosterCount": roster_count
            }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(error_with(
            StatusCode::CONFLICT,
            json!({
                "error": "roster_threshold_unmet",
                "activeRosterCount": roster_count,
                "required": 2
            }),
        ));
    }

    if !is_active_roster_member(&tx, &parent_id, &target_profile_id).await? {
        record_workspace_event(
            &tx,
            Some(&project_id),
            Some(&issue_id),
            "assignment",
            child_assignment_id,
            1,
            &actor.id,
            "delegation.held",
            &json!({
                "assignmentId": child_assignment_id,
                "parentAssignmentId": parent_id,
                "reason": "target_not_in_roster"
            }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "target_not_in_roster" }),
        ));
    }

    if projects::policy_rule(&rules, "run_authorized") == "deny" {
        record_workspace_event(
            &tx,
            Some(&project_id),
            Some(&issue_id),
            "assignment",
            child_assignment_id,
            1,
            &actor.id,
            "delegation.held",
            &json!({
                "assignmentId": child_assignment_id,
                "parentAssignmentId": parent_id,
                "reason": "policy_revoked"
            }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "policy_revoked" }),
        ));
    }

    tx.execute(
        "UPDATE assignment SET delegation_state = 'dispatched' WHERE id = $1",
        &[&child_assignment_id],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        Some(&issue_id),
        "assignment",
        child_assignment_id,
        2,
        &actor.id,
        "assignment.dispatched",
        &json!({
            "assignmentId": child_assignment_id,
            "parentAssignmentId": parent_id,
            "issueId": issue_id,
            "targetProfileId": target_profile_id
        }),
        &key,
    )
    .await?;

    let result = json!({
        "childAssignment": {
            "id": child_assignment_id,
            "parentAssignmentId": parent_id,
            "issueId": issue_id,
            "profileId": target_profile_id,
            "delegationState": "dispatched"
        }
    });
    store_receipt(
        &tx,
        &actor.id,
        "assignment.dispatch",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 5. Direct Peer Messaging & Issue Access Revocation (E6)
// ---------------------------------------------------------------------------

pub(crate) async fn has_active_issue_access(
    tx: &Transaction<'_>,
    issue_id: &str,
    actor_id: &str,
) -> Result<bool> {
    let row = tx
        .query_opt(
            "SELECT a.kind, a.disabled_at IS NOT NULL,
                    EXISTS(SELECT 1 FROM issue_access_revocation r
                           WHERE r.issue_id = $1 AND r.actor_id = a.id) AS revoked,
                    EXISTS(SELECT 1 FROM coordinator_binding cb
                           WHERE cb.workspace_id = a.workspace_id AND cb.actor_id = a.id) AS is_active_coord
             FROM actor a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.id = $2",
            &[&issue_id, &actor_id],
        )
        .await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let kind: String = row.get(0);
    let disabled: bool = row.get(1);
    let revoked: bool = row.get(2);
    let is_active_coord: bool = row.get(3);
    if disabled || revoked {
        return Ok(false);
    }
    if kind == "human" || (kind == "coordinator" && is_active_coord) {
        return Ok(true);
    }
    if kind != "specialist" {
        return Ok(false);
    }
    let assigned_or_rostered = tx
        .query_opt(
            "SELECT 1
             FROM profile pr
             JOIN local_workspace w ON w.id = pr.workspace_id
             WHERE pr.specialist_actor_id = $2
               AND (
                   EXISTS(SELECT 1 FROM issue i WHERE i.id = $1 AND i.assignee_profile_id = pr.id)
                   OR EXISTS(SELECT 1 FROM assignment a
                             WHERE a.issue_id = $1 AND a.profile_id = pr.id
                               AND a.delegation_state <> 'cancelled')
                   OR EXISTS(SELECT 1 FROM lead_roster_member m
                             JOIN assignment a ON a.id = m.assignment_id
                             WHERE a.issue_id = $1 AND m.profile_id = pr.id AND m.removed_at IS NULL)
               )",
            &[&issue_id, &actor_id],
        )
        .await?
        .is_some();
    Ok(assigned_or_rostered)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SendMessageBody {
    idempotency_key: String,
    recipient_actor_id: String,
    body: String,
    #[serde(default)]
    reply_to_id: Option<String>,
    #[serde(default)]
    artifact_ref: Option<String>,
}

const MESSAGE_SELECT_SQL: &str = "
    jsonb_build_object(
        'id', m.id,
        'issueId', m.issue_id,
        'senderActorId', m.sender_actor_id,
        'senderName', sa.name,
        'recipientActorId', m.recipient_actor_id,
        'recipientName', ra.name,
        'replyToId', m.reply_to_id,
        'body', m.body,
        'artifactRef', m.artifact_ref,
        'idempotencyKey', m.idempotency_key,
        'createdAt', m.created_at
    )
";

pub async fn send_issue_message(actor: &auth::Actor, issue_id: &str, body: Value) -> Result<Value> {
    if issue_id.trim().is_empty() || issue_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let cmd: SendMessageBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let recipient = validate_short(&cmd.recipient_actor_id, true)?;
    let text = validate_text(&cmd.body, MAX_BODY, true)?;
    let artifact_ref = match cmd.artifact_ref {
        Some(a) => Some(validate_short(&a, true)?),
        None => None,
    };

    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;

    let irow = tx
        .query_opt(
            "SELECT i.project_id::text, p.archived_at IS NOT NULL, pv.rules
             FROM issue i
             JOIN project p ON p.id = i.project_id
             JOIN project_policy_version pv ON pv.project_id = p.id AND pv.id = p.current_policy_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = irow.get(0);
    let archived: bool = irow.get(1);
    let rules: Value = irow.get(2);
    if archived {
        return Err(conflict("archived_project"));
    }

    if actor.kind == "specialist" && projects::policy_rule(&rules, "message_specialist") != "allow"
    {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "policy_denied" }),
        ));
    }

    if !has_active_issue_access(&tx, issue_id, &actor.id).await?
        || !has_active_issue_access(&tx, issue_id, &recipient).await?
    {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "issue_access_denied" }),
        ));
    }

    if let Some(ref reply_to) = cmd.reply_to_id
        && tx
            .query_opt(
                "SELECT 1 FROM agent_message WHERE id = $1 AND issue_id = $2",
                &[reply_to, &issue_id],
            )
            .await?
            .is_none()
    {
        return Err(missing());
    }

    // Retry deduplication by (workspace_id, sender_actor_id, idempotency_key).
    if let Some(existing) = tx
        .query_opt(
            &format!(
                "SELECT m.issue_id, m.recipient_actor_id, m.body, {MESSAGE_SELECT_SQL}
                 FROM agent_message m
                 JOIN actor sa ON sa.id = m.sender_actor_id AND sa.workspace_id = m.workspace_id
                 JOIN actor ra ON ra.id = m.recipient_actor_id AND ra.workspace_id = m.workspace_id
                 JOIN local_workspace w ON w.id = m.workspace_id
                 WHERE m.sender_actor_id = $1 AND m.idempotency_key = $2"
            ),
            &[&actor.id, &key],
        )
        .await?
    {
        let ex_issue: String = existing.get(0);
        let ex_recipient: String = existing.get(1);
        let ex_body: String = existing.get(2);
        let ex_doc: Value = existing.get(3);
        if ex_issue != issue_id || ex_recipient != recipient || ex_body != text {
            return Err(conflict("idempotency_conflict"));
        }
        return Ok(json!({ "message": ex_doc, "deduplicated": true }));
    }

    // Insert message ONLY: creates zero assignments, runs, decisions or forge comments.
    let msg_id: String = tx
        .query_one(
            "INSERT INTO agent_message(
                 workspace_id, issue_id, sender_actor_id, recipient_actor_id,
                 reply_to_id, body, artifact_ref, idempotency_key
             )
             SELECT id, $1, $2, $3, $4, $5, $6, $7 FROM local_workspace
             RETURNING id",
            &[
                &issue_id,
                &actor.id,
                &recipient,
                &cmd.reply_to_id,
                &text,
                &artifact_ref,
                &key,
            ],
        )
        .await?
        .get(0);

    record_workspace_event(
        &tx,
        Some(&project_id),
        Some(issue_id),
        "message",
        &msg_id,
        1,
        &actor.id,
        "message.sent",
        &json!({
            "messageId": msg_id,
            "issueId": issue_id,
            "senderActorId": actor.id,
            "recipientActorId": recipient
        }),
        &key,
    )
    .await?;

    let doc: Value = tx
        .query_one(
            &format!(
                "SELECT {MESSAGE_SELECT_SQL}
                 FROM agent_message m
                 JOIN actor sa ON sa.id = m.sender_actor_id AND sa.workspace_id = m.workspace_id
                 JOIN actor ra ON ra.id = m.recipient_actor_id AND ra.workspace_id = m.workspace_id
                 WHERE m.id = $1"
            ),
            &[&msg_id],
        )
        .await?
        .get(0);

    tx.commit().await?;
    Ok(json!({ "message": doc, "deduplicated": false }))
}

pub async fn list_issue_messages(actor: &auth::Actor, issue_id: &str) -> Result<Value> {
    if issue_id.trim().is_empty() || issue_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let mut client = database().await?;
    let tx = client.transaction().await?;
    verify_actor_enabled(&tx, actor).await?;

    if tx
        .query_opt(
            "SELECT 1
             FROM issue i
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await?
        .is_none()
    {
        return Err(missing());
    }

    if !has_active_issue_access(&tx, issue_id, &actor.id).await? {
        return Err(error_with(
            StatusCode::FORBIDDEN,
            json!({ "error": "issue_access_denied" }),
        ));
    }

    let messages: Value = tx
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({MESSAGE_SELECT_SQL} ORDER BY m.created_at ASC, m.id ASC), '[]'::jsonb)
                 FROM agent_message m
                 JOIN actor sa ON sa.id = m.sender_actor_id AND sa.workspace_id = m.workspace_id
                 JOIN actor ra ON ra.id = m.recipient_actor_id AND ra.workspace_id = m.workspace_id
                 JOIN local_workspace w ON w.id = m.workspace_id
                 WHERE m.issue_id = $1"
            ),
            &[&issue_id],
        )
        .await?
        .get(0);

    tx.commit().await?;
    Ok(json!({ "messages": messages }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevokeAccessBody {
    actor_id: String,
    #[serde(default)]
    idempotency_key: Option<String>,
}

pub async fn revoke_issue_access(
    actor: &auth::Actor,
    issue_id: &str,
    body: Value,
) -> Result<Value> {
    if issue_id.trim().is_empty() || issue_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let cmd: RevokeAccessBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let target_actor_id = validate_short(&cmd.actor_id, true)?;
    let key = parse_idempotency_key(cmd.idempotency_key, "revacc")?;
    if target_actor_id == "owner" {
        return Err(invalid());
    }

    let mut client = database().await?;
    let tx = client.transaction().await?;
    require_owner_or_active_coordinator(&tx, actor).await?;

    let project_id: String = tx
        .query_opt(
            "SELECT i.project_id::text
             FROM issue i
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await?
        .ok_or_else(missing)?
        .get(0);

    if tx
        .query_opt(
            "SELECT 1 FROM actor a JOIN local_workspace w ON w.id = a.workspace_id WHERE a.id = $1",
            &[&target_actor_id],
        )
        .await?
        .is_none()
    {
        return Err(missing());
    }

    tx.execute(
        "INSERT INTO issue_access_revocation(issue_id, actor_id, revoked_by, revoked_at)
         VALUES ($1, $2, $3, clock_timestamp())
         ON CONFLICT (issue_id, actor_id)
         DO UPDATE SET revoked_by = EXCLUDED.revoked_by, revoked_at = clock_timestamp()",
        &[&issue_id, &target_actor_id, &actor.id],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        Some(issue_id),
        "issue",
        issue_id,
        1,
        &actor.id,
        "issue.access_revoked",
        &json!({
            "issueId": issue_id,
            "actorId": target_actor_id
        }),
        &key,
    )
    .await?;

    tx.commit().await?;
    Ok(json!({
        "issueId": issue_id,
        "actorId": target_actor_id,
        "revoked": true
    }))
}
