//! PC-04: Coordinator generation bindings, owner-authored profile definitions,
//! agent creation requests, and versioned specialist identities.
//!
//! Invariant (ADR-0011, E2, E5): Only the active authenticated coordinator generation
//! may create a specialist identity (including temporary specialists). The owner authors
//! profile definitions, requests agent creation, updates managed profiles, promotes
//! temporary specialists and manually assigns existing specialists even while offline.
use crate::{
    api::{Error, Result, database, forbidden, invalid, missing},
    auth,
    commands::{check_version, conflict},
    connect, coordinator, projects,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Transaction};

const MAX_SHORT: usize = 200;
const MAX_LIST: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandoverRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProfileDefinitionInput {
    name: String,
    #[serde(default)]
    origin: Option<String>,
    role: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    runtime: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    environment: String,
    #[serde(default)]
    skill_refs: Vec<String>,
    #[serde(default)]
    tool_requests: Vec<String>,
    #[serde(default)]
    cost_constraints: Option<Value>,
    #[serde(default)]
    delegation_limits: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestAgentInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    temporary_issue_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateAgentInput {
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    definition_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    skill_refs: Option<Vec<String>>,
    #[serde(default)]
    tool_requests: Option<Vec<String>>,
    #[serde(default)]
    cost_constraints: Option<Value>,
    #[serde(default)]
    delegation_limits: Option<Value>,
    #[serde(default)]
    temporary_issue_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateProfileInput {
    #[serde(default)]
    name: Option<String>,
    role: String,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    runtime: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    environment: String,
    #[serde(default)]
    skill_refs: Vec<String>,
    #[serde(default)]
    tool_requests: Vec<String>,
    #[serde(default)]
    cost_constraints: Option<Value>,
    #[serde(default)]
    delegation_limits: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromoteProfileInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_true")]
    save_definition: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyBody {}

fn default_true() -> bool {
    true
}

fn validate_short(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_SHORT {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_required_short(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > MAX_SHORT {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_string_list(items: Vec<String>) -> Result<Value> {
    if items.len() > MAX_LIST {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let s = validate_required_short(&item)?;
        out.push(Value::String(s));
    }
    Ok(Value::Array(out))
}

fn validate_object(val: Option<Value>) -> Result<Value> {
    match val {
        None => Ok(json!({})),
        Some(v) if v.is_object() => Ok(v),
        Some(_) => Err(invalid()),
    }
}

fn forbidden_reason(reason: &str) -> Error {
    Error(
        StatusCode::FORBIDDEN,
        json!({ "error": "forbidden", "reason": reason }),
    )
}

async fn require_owner(actor: &auth::Actor) -> Result<()> {
    if actor.id != "owner" || actor.kind != "human" {
        return Err(forbidden_reason("owner_required"));
    }
    Ok(())
}

/// Verify the caller is the currently active coordinator generation under a row lock.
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

fn default_avatar(name: &str) -> String {
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect();
    if initials.is_empty() {
        "AG".to_owned()
    } else {
        initials.to_uppercase()
    }
}

const DEFINITION_SQL: &str = "
    jsonb_build_object(
        'id', d.id,
        'name', d.name,
        'origin', d.origin,
        'role', d.role,
        'instructions', d.instructions,
        'runtime', d.runtime,
        'model', d.model,
        'environment', d.environment,
        'skillRefs', d.skill_refs,
        'toolRequests', d.tool_requests,
        'costConstraints', d.cost_constraints,
        'delegationLimits', d.delegation_limits,
        'version', d.version,
        'createdBy', d.created_by,
        'createdAt', d.created_at,
        'updatedAt', d.updated_at
    )";

const REQUEST_SQL: &str = "
    jsonb_build_object(
        'id', r.id,
        'definitionId', r.definition_id,
        'definitionVersion', r.definition_version,
        'definitionName', d.name,
        'requestedName', r.requested_name,
        'temporaryIssueId', r.temporary_issue_id,
        'requestedBy', r.requested_by,
        'state', r.state,
        'profileId', r.profile_id,
        'fulfilledBy', r.fulfilled_by,
        'fulfilledGeneration', r.fulfilled_generation,
        'error', r.error,
        'createdAt', r.created_at,
        'fulfilledAt', r.fulfilled_at
    )";

const AGENT_SQL: &str = "
    jsonb_build_object(
        'id', p.id,
        'actorId', a.id,
        'name', a.name,
        'avatar', CASE WHEN a.avatar <> '' THEN a.avatar ELSE upper(left(a.name, 2)) END,
        'origin', p.origin,
        'definitionId', p.definition_id,
        'temporaryIssueId', p.temporary_issue_id,
        'createdByActorId', p.created_by_actor_id,
        'createdByGeneration', p.created_by_generation,
        'version', p.version,
        'currentVersionId', p.current_version_id,
        'role', pv.role,
        'instructions', pv.instructions,
        'runtime', pv.runtime,
        'model', pv.model,
        'environment', pv.environment,
        'skillRefs', pv.skill_refs,
        'toolRequests', pv.tool_requests,
        'costConstraints', pv.cost_constraints,
        'delegationLimits', pv.delegation_limits,
        'digest', encode(pv.digest, 'hex'),
        'disabled', a.disabled_at IS NOT NULL,
        'createdAt', p.created_at,
        'versions', coalesce((
            SELECT jsonb_agg(jsonb_build_object(
                'id', v.id,
                'number', v.number,
                'role', v.role,
                'instructions', v.instructions,
                'runtime', v.runtime,
                'model', v.model,
                'environment', v.environment,
                'skillRefs', v.skill_refs,
                'toolRequests', v.tool_requests,
                'costConstraints', v.cost_constraints,
                'delegationLimits', v.delegation_limits,
                'authorId', v.author_id,
                'digest', encode(v.digest, 'hex'),
                'createdAt', v.created_at
            ) ORDER BY v.number DESC)
            FROM profile_version v WHERE v.profile_id = p.id
        ), '[]'::jsonb),
        'activity', coalesce((
            SELECT jsonb_agg(jsonb_build_object(
                'assignmentId', asg.id,
                'issueId', i.id,
                'issueKey', pr.key || '-' || i.number,
                'issueTitle', i.title,
                'issueStatus', i.status,
                'profileVersion', asg.profile_version,
                'profileVersionId', asg.profile_version_id,
                'requestedBy', asg.requested_by,
                'createdAt', asg.created_at
            ) ORDER BY asg.created_at DESC, asg.id DESC)
            FROM assignment asg
            JOIN issue i ON i.id = asg.issue_id
            JOIN project pr ON pr.id = i.project_id
            WHERE asg.profile_id = p.id
        ), '[]'::jsonb)
    )";

async fn coordinator_status(c: &impl GenericClient) -> Result<Value> {
    let row = c
        .query_opt(
            "SELECT jsonb_build_object(
                 'bound', true,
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
        .await?;
    let s = coordinator::settings();
    let configured = s.adapter.is_some();
    let online = configured && crate::conversations::is_online();
    let mut doc = match row {
        Some(r) => r.get::<_, Value>(0),
        None => json!({
            "bound": false,
            "actorId": null,
            "name": s.name,
            "generation": 0,
            "updatedAt": null,
        }),
    };
    doc["configured"] = Value::Bool(configured);
    doc["online"] = Value::Bool(online);
    Ok(doc)
}

async fn definition_doc(c: &impl GenericClient, id: &str) -> Result<Value> {
    Ok(c.query_opt(
        &format!(
            "SELECT {DEFINITION_SQL}
             FROM profile_definition d
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.id = $1"
        ),
        &[&id],
    )
    .await?
    .ok_or_else(missing)?
    .get(0))
}

async fn request_doc(c: &impl GenericClient, id: &str) -> Result<Value> {
    Ok(c.query_opt(
        &format!(
            "SELECT {REQUEST_SQL}
             FROM agent_creation_request r
             JOIN profile_definition d ON d.id = r.definition_id
             JOIN local_workspace w ON w.id = r.workspace_id
             WHERE r.id = $1"
        ),
        &[&id],
    )
    .await?
    .ok_or_else(missing)?
    .get(0))
}

pub async fn agent_doc(c: &impl GenericClient, profile_id: &str) -> Result<Value> {
    Ok(c.query_opt(
        &format!(
            "SELECT {AGENT_SQL}
             FROM profile p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN actor a ON a.workspace_id = p.workspace_id AND a.id = p.specialist_actor_id
             JOIN profile_version pv ON pv.profile_id = p.id AND pv.id = p.current_version_id
             WHERE p.id = $1"
        ),
        &[&profile_id],
    )
    .await?
    .ok_or_else(missing)?
    .get(0))
}

pub async fn list_agents() -> Result<Value> {
    let c = database().await?;
    let coord = coordinator_status(&c).await?;
    let definitions: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({DEFINITION_SQL} ORDER BY lower(d.name), d.id), '[]'::jsonb)
                 FROM profile_definition d
                 JOIN local_workspace w ON w.id = d.workspace_id"
            ),
            &[],
        )
        .await?
        .get(0);
    let requests: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({REQUEST_SQL} ORDER BY r.created_at DESC, r.id DESC), '[]'::jsonb)
                 FROM agent_creation_request r
                 JOIN profile_definition d ON d.id = r.definition_id
                 JOIN local_workspace w ON w.id = r.workspace_id"
            ),
            &[],
        )
        .await?
        .get(0);
    let agents: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({AGENT_SQL} ORDER BY a.name COLLATE \"C\", p.id COLLATE \"C\"), '[]'::jsonb)
                 FROM profile p
                 JOIN local_workspace w ON w.id = p.workspace_id
                 JOIN actor a ON a.workspace_id = p.workspace_id AND a.id = p.specialist_actor_id
                 JOIN profile_version pv ON pv.profile_id = p.id AND pv.id = p.current_version_id"
            ),
            &[],
        )
        .await?
        .get(0);
    Ok(json!({
        "coordinator": coord,
        "definitions": definitions,
        "requests": requests,
        "agents": agents,
    }))
}

pub async fn get_agent(id: &str) -> Result<Value> {
    let c = database().await?;
    Ok(json!({ "agent": agent_doc(&c, id).await? }))
}

pub async fn export_agent(id: &str) -> Result<Value> {
    let c = database().await?;
    let agent = agent_doc(&c, id).await?;
    Ok(json!({
        "format": "black-shores.profile/v1",
        "name": agent["name"],
        "origin": "declarative",
        "sourceProfileId": agent["id"],
        "sourceVersion": agent["version"],
        "digest": agent["digest"],
        "role": agent["role"],
        "instructions": agent["instructions"],
        "runtime": agent["runtime"],
        "model": agent["model"],
        "environment": agent["environment"],
        "skillRefs": agent["skillRefs"],
        "toolRequests": agent["toolRequests"],
        "costConstraints": agent["costConstraints"],
        "delegationLimits": agent["delegationLimits"],
    }))
}

pub async fn list_definitions() -> Result<Value> {
    let c = database().await?;
    let definitions: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({DEFINITION_SQL} ORDER BY lower(d.name), d.id), '[]'::jsonb)
                 FROM profile_definition d
                 JOIN local_workspace w ON w.id = d.workspace_id"
            ),
            &[],
        )
        .await?
        .get(0);
    let requests: Value = c
        .query_one(
            &format!(
                "SELECT coalesce(jsonb_agg({REQUEST_SQL} ORDER BY r.created_at DESC, r.id DESC), '[]'::jsonb)
                 FROM agent_creation_request r
                 JOIN profile_definition d ON d.id = r.definition_id
                 JOIN local_workspace w ON w.id = r.workspace_id"
            ),
            &[],
        )
        .await?
        .get(0);
    Ok(json!({ "definitions": definitions, "requests": requests }))
}

/// Entrypoint for all PC-04 profile/agent/coordinator mutations with shared idempotency receipts.
pub async fn submit(actor: &auth::Actor, op: &str, target: &str, mut body: Value) -> Result<Value> {
    let mut client = database().await?;
    let tx = client.transaction().await?;
    // Verify acting actor is enabled and lock workspace owner for serialized receipts.
    tx.query_opt(
        "SELECT FROM actor a JOIN local_workspace w ON a.workspace_id = w.id
         WHERE a.id = 'owner' AND a.disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(forbidden)?;
    if actor.id != "owner" {
        tx.query_opt(
            "SELECT FROM actor a JOIN local_workspace w ON a.workspace_id = w.id
             WHERE a.id = $1 AND a.disabled_at IS NULL FOR SHARE OF a",
            &[&actor.id],
        )
        .await?
        .ok_or_else(forbidden)?;
    }

    // Authorize operation BEFORE receipt lookup so unauthorized callers never see prior receipts.
    let active_coord_gen = match op {
        "agent.create" => Some(verify_active_coordinator(&tx, actor).await?),
        "coordinator.handover"
        | "profile_definition.create"
        | "profile_definition.update"
        | "agent_request.create"
        | "profile.update"
        | "profile.promote"
        | "profile.disable"
        | "profile.enable" => {
            require_owner(actor).await?;
            None
        }
        _ => return Err(invalid()),
    };

    let request = json!([target, body]).to_string();
    let original = body.clone();
    let fields = body.as_object_mut().ok_or_else(invalid)?;
    let key = fields
        .remove("idempotencyKey")
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|k| !k.trim().is_empty() && k.len() <= MAX_SHORT)
        .ok_or_else(invalid)?;
    let expected = fields.remove("expectedVersion").and_then(|v| v.as_i64());

    if let Some(row) = tx
        .query_opt(
            "SELECT result, request_digest = sha256(convert_to($4, 'UTF8'))
             FROM command_receipt
             WHERE workspace_id = (SELECT id FROM local_workspace)
               AND actor_id = $1 AND operation = $2 AND idempotency_key = $3",
            &[&actor.id, &op, &key, &request],
        )
        .await?
    {
        return if row.get(1) {
            Ok(row.get(0))
        } else {
            Err(conflict("idempotency_conflict"))
        };
    }

    // Handover returns a one-time bearer token that must NEVER be stored in receipts or events.
    let mut ephemeral_token: Option<String> = None;

    let result = match op {
        "coordinator.handover" => {
            let cmd: HandoverRequest = serde_json::from_value(body).map_err(|_| invalid())?;
            let (doc, token) = handover(&tx, actor, &key, expected, cmd).await?;
            ephemeral_token = Some(token);
            doc
        }
        "profile_definition.create" => {
            if expected != Some(0) {
                return Err(invalid());
            }
            let cmd: ProfileDefinitionInput =
                serde_json::from_value(body).map_err(|_| invalid())?;
            create_definition(&tx, actor, &key, &original, cmd).await?
        }
        "profile_definition.update" => {
            let expected = expected.ok_or_else(invalid)?;
            let cmd: ProfileDefinitionInput =
                serde_json::from_value(body).map_err(|_| invalid())?;
            update_definition(&tx, target, actor, &key, expected, &original, cmd).await?
        }
        "agent_request.create" => {
            let expected = expected.ok_or_else(invalid)?;
            let cmd: RequestAgentInput = serde_json::from_value(body).map_err(|_| invalid())?;
            create_agent_request(&tx, target, actor, &key, expected, &original, cmd).await?
        }
        "agent.create" => {
            let cmd: CreateAgentInput = serde_json::from_value(body).map_err(|_| invalid())?;
            let coord_gen =
                active_coord_gen.ok_or_else(|| forbidden_reason("active_coordinator_required"))?;
            create_agent_inner(&tx, &actor.id, coord_gen, &key, &original, cmd).await?
        }
        "profile.update" => {
            let expected = expected.ok_or_else(invalid)?;
            let cmd: UpdateProfileInput = serde_json::from_value(body).map_err(|_| invalid())?;
            update_profile(&tx, target, actor, &key, expected, &original, cmd).await?
        }
        "profile.promote" => {
            let expected = expected.ok_or_else(invalid)?;
            let cmd: PromoteProfileInput = serde_json::from_value(body).map_err(|_| invalid())?;
            promote_profile(&tx, target, actor, &key, expected, &original, cmd).await?
        }
        "profile.disable" | "profile.enable" => {
            let expected = expected.ok_or_else(invalid)?;
            let EmptyBody {} = serde_json::from_value(body).map_err(|_| invalid())?;
            set_profile_disabled(&tx, target, actor, &key, expected, op == "profile.disable")
                .await?
        }
        _ => return Err(invalid()),
    };

    tx.execute(
        "INSERT INTO command_receipt(workspace_id, actor_id, operation, idempotency_key,
                                     request_digest, result)
         SELECT id, $1, $2, $3, sha256(convert_to($4, 'UTF8')), $5 FROM local_workspace",
        &[&actor.id, &op, &key, &request, &result],
    )
    .await?;
    tx.commit().await?;

    if let Some(token) = ephemeral_token {
        let mut out = result;
        out["token"] = Value::String(token);
        return Ok(out);
    }
    Ok(result)
}

async fn handover(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
    key: &str,
    expected: Option<i64>,
    cmd: HandoverRequest,
) -> Result<(Value, String)> {
    let name = match cmd.name {
        Some(n) => validate_required_short(&n)?,
        None => coordinator::settings().name.clone(),
    };
    let label = match cmd.label {
        Some(l) => validate_short(&l)?,
        None => format!("coordinator:{name}"),
    };
    let existing = tx
        .query_opt(
            "SELECT cb.actor_id, cb.generation
             FROM coordinator_binding cb
             JOIN local_workspace w ON w.id = cb.workspace_id
             FOR UPDATE OF cb",
            &[],
        )
        .await?;
    let current_gen = existing.as_ref().map_or(0, |r| r.get::<_, i32>(1));
    if let Some(exp) = expected {
        check_version(current_gen, exp)?;
    }
    let next_gen = current_gen + 1;
    let new_actor_id: String = tx
        .query_one(
            "INSERT INTO actor(id, workspace_id, kind, name, avatar)
             SELECT 'coord-' || gen_random_uuid()::text, id, 'coordinator', $1, $2
             FROM local_workspace
             RETURNING id",
            &[&name, &default_avatar(&name)],
        )
        .await?
        .get(0);

    // Fence every previous coordinator token before switching the binding.
    tx.execute(
        "UPDATE service_token SET revoked_at = clock_timestamp()
         WHERE workspace_id = (SELECT id FROM local_workspace)
           AND coordinator_generation IS NOT NULL
           AND revoked_at IS NULL",
        &[],
    )
    .await?;

    if existing.is_some() {
        tx.execute(
            "UPDATE coordinator_binding
             SET actor_id = $1, generation = $2, updated_at = clock_timestamp()
             WHERE workspace_id = (SELECT id FROM local_workspace)",
            &[&new_actor_id, &next_gen],
        )
        .await?;
    } else {
        tx.execute(
            "INSERT INTO coordinator_binding(workspace_id, actor_id, generation)
             SELECT id, $1, $2 FROM local_workspace",
            &[&new_actor_id, &next_gen],
        )
        .await?;
    }

    let token = auth::issue_service_token(tx, &new_actor_id, Some(next_gen), &label).await?;
    let event_payload = json!({
        "actorId": new_actor_id,
        "name": name,
        "generation": next_gen,
        "previousActorId": existing.as_ref().map(|r| r.get::<_, String>(0)),
    });
    projects::record_planning_event(
        tx,
        "coordinator",
        "binding",
        next_gen,
        &actor.id,
        "coordinator.handover",
        &event_payload,
        key,
    )
    .await?;

    let status = coordinator_status(tx).await?;
    // Stored receipt intentionally omits the raw token; caller gets it once on initial response.
    Ok((
        json!({
            "coordinator": status,
            "tokenIssued": true,
        }),
        token,
    ))
}

async fn create_definition(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
    key: &str,
    original: &Value,
    cmd: ProfileDefinitionInput,
) -> Result<Value> {
    let name = validate_required_short(&cmd.name)?;
    let role = validate_required_short(&cmd.role)?;
    projects::validate_description(&cmd.instructions)?;
    let runtime = validate_short(&cmd.runtime)?;
    let model = validate_short(&cmd.model)?;
    let environment = validate_short(&cmd.environment)?;
    let skill_refs = validate_string_list(cmd.skill_refs)?;
    let tool_requests = validate_string_list(cmd.tool_requests)?;
    let cost_constraints = validate_object(cmd.cost_constraints)?;
    let delegation_limits = validate_object(cmd.delegation_limits)?;
    let origin = match cmd.origin.as_deref() {
        None | Some("managed") => "managed",
        Some("declarative") => "declarative",
        Some(_) => return Err(invalid()),
    };

    if tx
        .query_opt(
            "SELECT 1 FROM profile_definition d
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE lower(btrim(d.name)) = lower($1)",
            &[&name],
        )
        .await?
        .is_some()
    {
        return Err(conflict("duplicate_definition_name"));
    }

    let id: String = tx
        .query_one(
            "INSERT INTO profile_definition(
                 workspace_id, name, origin, role, instructions, runtime, model, environment,
                 skill_refs, tool_requests, cost_constraints, delegation_limits, created_by
             )
             SELECT id, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12 FROM local_workspace
             RETURNING id",
            &[
                &name,
                &origin,
                &role,
                &cmd.instructions,
                &runtime,
                &model,
                &environment,
                &skill_refs,
                &tool_requests,
                &cost_constraints,
                &delegation_limits,
                &actor.id,
            ],
        )
        .await?
        .get(0);

    projects::record_planning_event(
        tx,
        "profile_definition",
        &id,
        1,
        &actor.id,
        "profile_definition.created",
        original,
        key,
    )
    .await?;

    Ok(json!({ "definition": definition_doc(tx, &id).await? }))
}

async fn update_definition(
    tx: &Transaction<'_>,
    id: &str,
    actor: &auth::Actor,
    key: &str,
    expected: i64,
    original: &Value,
    cmd: ProfileDefinitionInput,
) -> Result<Value> {
    if id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let row = tx
        .query_opt(
            "SELECT d.version, d.origin
             FROM profile_definition d
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.id = $1 FOR UPDATE OF d",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let origin: String = row.get(1);
    check_version(version, expected)?;
    if origin == "declarative" {
        return Err(conflict("declarative_read_only"));
    }

    let name = validate_required_short(&cmd.name)?;
    let role = validate_required_short(&cmd.role)?;
    projects::validate_description(&cmd.instructions)?;
    let runtime = validate_short(&cmd.runtime)?;
    let model = validate_short(&cmd.model)?;
    let environment = validate_short(&cmd.environment)?;
    let skill_refs = validate_string_list(cmd.skill_refs)?;
    let tool_requests = validate_string_list(cmd.tool_requests)?;
    let cost_constraints = validate_object(cmd.cost_constraints)?;
    let delegation_limits = validate_object(cmd.delegation_limits)?;

    if tx
        .query_opt(
            "SELECT 1 FROM profile_definition d
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE lower(btrim(d.name)) = lower($1) AND d.id <> $2",
            &[&name, &id],
        )
        .await?
        .is_some()
    {
        return Err(conflict("duplicate_definition_name"));
    }

    tx.execute(
        "UPDATE profile_definition
         SET name = $2, role = $3, instructions = $4, runtime = $5, model = $6,
             environment = $7, skill_refs = $8, tool_requests = $9,
             cost_constraints = $10, delegation_limits = $11,
             version = version + 1, updated_at = clock_timestamp()
         WHERE id = $1",
        &[
            &id,
            &name,
            &role,
            &cmd.instructions,
            &runtime,
            &model,
            &environment,
            &skill_refs,
            &tool_requests,
            &cost_constraints,
            &delegation_limits,
        ],
    )
    .await?;

    projects::record_planning_event(
        tx,
        "profile_definition",
        id,
        version + 1,
        &actor.id,
        "profile_definition.updated",
        original,
        key,
    )
    .await?;

    Ok(json!({ "definition": definition_doc(tx, id).await? }))
}

async fn create_agent_request(
    tx: &Transaction<'_>,
    definition_id: &str,
    actor: &auth::Actor,
    key: &str,
    expected: i64,
    original: &Value,
    cmd: RequestAgentInput,
) -> Result<Value> {
    if definition_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let def_row = tx
        .query_opt(
            "SELECT d.name, d.version
             FROM profile_definition d
             JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.id = $1 FOR SHARE OF d",
            &[&definition_id],
        )
        .await?
        .ok_or_else(missing)?;
    let def_name: String = def_row.get(0);
    let def_version: i32 = def_row.get(1);
    check_version(def_version, expected)?;

    let requested_name = match cmd.name {
        Some(n) => validate_required_short(&n)?,
        None => def_name,
    };

    if let Some(issue_id) = &cmd.temporary_issue_id {
        if issue_id.len() > MAX_SHORT {
            return Err(invalid());
        }
        tx.query_opt(
            "SELECT 1 FROM issue i
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE i.id = $1 AND i.status NOT IN ('done', 'cancelled')",
            &[issue_id],
        )
        .await?
        .ok_or_else(invalid)?;
    }

    if tx
        .query_opt(
            "SELECT 1 FROM actor a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.kind = 'specialist' AND lower(btrim(a.name)) = lower($1)",
            &[&requested_name],
        )
        .await?
        .is_some()
    {
        return Err(conflict("duplicate_agent_name"));
    }

    let req_id: String = tx
        .query_one(
            "INSERT INTO agent_creation_request(
                 workspace_id, definition_id, definition_version, requested_name,
                 temporary_issue_id, requested_by, state
             )
             SELECT id, $1, $2, $3, $4, $5, 'pending' FROM local_workspace
             RETURNING id",
            &[
                &definition_id,
                &def_version,
                &requested_name,
                &cmd.temporary_issue_id,
                &actor.id,
            ],
        )
        .await?
        .get(0);

    projects::record_planning_event(
        tx,
        "agent_request",
        &req_id,
        1,
        &actor.id,
        "agent_request.created",
        original,
        key,
    )
    .await?;

    Ok(json!({ "request": request_doc(tx, &req_id).await? }))
}

struct ResolvedSpec {
    name: String,
    origin: String,
    definition_id: Option<String>,
    temporary_issue_id: Option<String>,
    role: String,
    instructions: String,
    runtime: String,
    model: String,
    environment: String,
    skill_refs: Value,
    tool_requests: Value,
    cost_constraints: Value,
    delegation_limits: Value,
}

async fn create_agent_inner(
    tx: &Transaction<'_>,
    coordinator_actor_id: &str,
    coordinator_generation: i32,
    key: &str,
    original: &Value,
    cmd: CreateAgentInput,
) -> Result<Value> {
    let mut linked_request_id: Option<String> = None;
    let mut def_id = cmd.definition_id.clone();
    let mut default_name: Option<String> = None;
    let mut temp_issue_id = cmd.temporary_issue_id.clone();

    if let Some(req_id) = &cmd.request_id {
        if req_id.len() > MAX_SHORT {
            return Err(invalid());
        }
        let req_row = tx
            .query_opt(
                "SELECT r.state, r.profile_id, r.definition_id, r.requested_name, r.temporary_issue_id
                 FROM agent_creation_request r
                 JOIN local_workspace w ON w.id = r.workspace_id
                 WHERE r.id = $1 FOR UPDATE OF r",
                &[req_id],
            )
            .await?
            .ok_or_else(missing)?;
        let state: String = req_row.get(0);
        let existing_profile: Option<String> = req_row.get(1);
        if state == "fulfilled" {
            let pid = existing_profile.ok_or_else(missing)?;
            return Ok(json!({
                "agent": agent_doc(tx, &pid).await?,
                "request": request_doc(tx, req_id).await?,
                "deduplicated": true,
            }));
        }
        if state != "pending" {
            return Err(conflict("invalid_transition"));
        }
        linked_request_id = Some(req_id.clone());
        def_id = Some(req_row.get(2));
        default_name = Some(req_row.get(3));
        if temp_issue_id.is_none() {
            temp_issue_id = req_row.get(4);
        }
    }

    let spec = if let Some(did) = &def_id {
        if did.len() > MAX_SHORT {
            return Err(invalid());
        }
        let row = tx
            .query_opt(
                "SELECT d.name, d.origin, d.role, d.instructions, d.runtime, d.model, d.environment,
                        d.skill_refs, d.tool_requests, d.cost_constraints, d.delegation_limits
                 FROM profile_definition d
                 JOIN local_workspace w ON w.id = d.workspace_id
                 WHERE d.id = $1",
                &[did],
            )
            .await?
            .ok_or_else(missing)?;
        let base_name: String = row.get(0);
        let base_origin: String = row.get(1);
        let name = match cmd.name.or(default_name) {
            Some(n) => validate_required_short(&n)?,
            None => base_name,
        };
        let role = match cmd.role {
            Some(r) => validate_required_short(&r)?,
            None => row.get(2),
        };
        let instructions = match cmd.instructions {
            Some(s) => {
                projects::validate_description(&s)?;
                s
            }
            None => row.get(3),
        };
        let runtime = match cmd.runtime {
            Some(r) => validate_short(&r)?,
            None => row.get(4),
        };
        let model = match cmd.model {
            Some(m) => validate_short(&m)?,
            None => row.get(5),
        };
        let environment = match cmd.environment {
            Some(e) => validate_short(&e)?,
            None => row.get(6),
        };
        let skill_refs = match cmd.skill_refs {
            Some(v) => validate_string_list(v)?,
            None => row.get(7),
        };
        let tool_requests = match cmd.tool_requests {
            Some(v) => validate_string_list(v)?,
            None => row.get(8),
        };
        let cost_constraints = match cmd.cost_constraints {
            Some(v) => validate_object(Some(v))?,
            None => row.get(9),
        };
        let delegation_limits = match cmd.delegation_limits {
            Some(v) => validate_object(Some(v))?,
            None => row.get(10),
        };
        let origin = if temp_issue_id.is_some() {
            "temporary".to_owned()
        } else {
            base_origin
        };
        ResolvedSpec {
            name,
            origin,
            definition_id: Some(did.clone()),
            temporary_issue_id: temp_issue_id,
            role,
            instructions,
            runtime,
            model,
            environment,
            skill_refs,
            tool_requests,
            cost_constraints,
            delegation_limits,
        }
    } else {
        let name = validate_required_short(cmd.name.as_deref().ok_or_else(invalid)?)?;
        let role = validate_required_short(cmd.role.as_deref().ok_or_else(invalid)?)?;
        let instructions = cmd.instructions.unwrap_or_default();
        projects::validate_description(&instructions)?;
        let runtime = validate_short(cmd.runtime.as_deref().unwrap_or(""))?;
        let model = validate_short(cmd.model.as_deref().unwrap_or(""))?;
        let environment = validate_short(cmd.environment.as_deref().unwrap_or(""))?;
        let skill_refs = validate_string_list(cmd.skill_refs.unwrap_or_default())?;
        let tool_requests = validate_string_list(cmd.tool_requests.unwrap_or_default())?;
        let cost_constraints = validate_object(cmd.cost_constraints)?;
        let delegation_limits = validate_object(cmd.delegation_limits)?;
        let origin = if temp_issue_id.is_some() {
            "temporary".to_owned()
        } else {
            "managed".to_owned()
        };
        ResolvedSpec {
            name,
            origin,
            definition_id: None,
            temporary_issue_id: temp_issue_id,
            role,
            instructions,
            runtime,
            model,
            environment,
            skill_refs,
            tool_requests,
            cost_constraints,
            delegation_limits,
        }
    };

    if let Some(issue_id) = &spec.temporary_issue_id {
        if issue_id.len() > MAX_SHORT {
            return Err(invalid());
        }
        tx.query_opt(
            "SELECT 1 FROM issue i
             JOIN project p ON p.id = i.project_id
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE i.id = $1 AND i.status NOT IN ('done', 'cancelled')",
            &[issue_id],
        )
        .await?
        .ok_or_else(invalid)?;
    }

    if tx
        .query_opt(
            "SELECT 1 FROM actor a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.kind = 'specialist' AND lower(btrim(a.name)) = lower($1)",
            &[&spec.name],
        )
        .await?
        .is_some()
    {
        return Err(conflict("duplicate_agent_name"));
    }

    let avatar = match cmd.avatar {
        Some(a) if !a.trim().is_empty() => validate_short(&a)?,
        _ => default_avatar(&spec.name),
    };

    let actor_id: String = tx
        .query_one(
            "INSERT INTO actor(id, workspace_id, kind, name, avatar)
             SELECT 'spec-' || gen_random_uuid()::text, id, 'specialist', $1, $2
             FROM local_workspace
             RETURNING id",
            &[&spec.name, &avatar],
        )
        .await?
        .get(0);

    let profile_row = tx
        .query_one(
            "INSERT INTO profile(
                 id, workspace_id, specialist_actor_id, origin, definition_id,
                 temporary_issue_id, created_by_actor_id, created_by_generation, version,
                 current_version_id
             )
             SELECT 'prof-' || gen_random_uuid()::text, id, $1, $2, $3, $4, $5, $6, 1,
                    gen_random_uuid()::text
             FROM local_workspace
             RETURNING id, current_version_id",
            &[
                &actor_id,
                &spec.origin,
                &spec.definition_id,
                &spec.temporary_issue_id,
                &coordinator_actor_id,
                &coordinator_generation,
            ],
        )
        .await?;
    let profile_id: String = profile_row.get(0);
    let version_id: String = profile_row.get(1);

    let digest_doc = json!({
        "role": spec.role,
        "instructions": spec.instructions,
        "runtime": spec.runtime,
        "model": spec.model,
        "environment": spec.environment,
        "skillRefs": spec.skill_refs,
        "toolRequests": spec.tool_requests,
        "costConstraints": spec.cost_constraints,
        "delegationLimits": spec.delegation_limits,
    });
    tx.execute(
        "INSERT INTO profile_version(
             id, profile_id, number, role, instructions, runtime, model, environment,
             skill_refs, tool_requests, cost_constraints, delegation_limits, author_id, digest
         )
         VALUES ($1, $2, 1, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                 sha256(convert_to(($13::jsonb)::text, 'UTF8')))",
        &[
            &version_id,
            &profile_id,
            &spec.role,
            &spec.instructions,
            &spec.runtime,
            &spec.model,
            &spec.environment,
            &spec.skill_refs,
            &spec.tool_requests,
            &spec.cost_constraints,
            &spec.delegation_limits,
            &coordinator_actor_id,
            &digest_doc,
        ],
    )
    .await?;

    let req_json = if let Some(req_id) = &linked_request_id {
        tx.execute(
            "UPDATE agent_creation_request
             SET state = 'fulfilled', profile_id = $2, fulfilled_by = $3,
                 fulfilled_generation = $4, fulfilled_at = clock_timestamp()
             WHERE id = $1",
            &[
                req_id,
                &profile_id,
                &coordinator_actor_id,
                &coordinator_generation,
            ],
        )
        .await?;
        projects::record_planning_event(
            tx,
            "agent_request",
            req_id,
            2,
            coordinator_actor_id,
            "agent_request.fulfilled",
            &json!({
                "requestId": req_id,
                "profileId": profile_id,
                "actorId": actor_id,
                "generation": coordinator_generation,
            }),
            key,
        )
        .await?;
        request_doc(tx, req_id).await?
    } else {
        Value::Null
    };

    projects::record_planning_event(
        tx,
        "profile",
        &profile_id,
        1,
        coordinator_actor_id,
        "profile.created",
        original,
        key,
    )
    .await?;

    Ok(json!({
        "agent": agent_doc(tx, &profile_id).await?,
        "request": req_json,
        "deduplicated": false,
    }))
}

async fn update_profile(
    tx: &Transaction<'_>,
    profile_id: &str,
    actor: &auth::Actor,
    key: &str,
    expected: i64,
    original: &Value,
    cmd: UpdateProfileInput,
) -> Result<Value> {
    if profile_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let row = tx
        .query_opt(
            "SELECT p.version, p.origin, p.specialist_actor_id
             FROM profile p
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE p.id = $1 FOR UPDATE OF p",
            &[&profile_id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let origin: String = row.get(1);
    let spec_actor_id: String = row.get(2);
    check_version(version, expected)?;
    if origin == "declarative" {
        return Err(conflict("declarative_read_only"));
    }

    let role = validate_required_short(&cmd.role)?;
    projects::validate_description(&cmd.instructions)?;
    let runtime = validate_short(&cmd.runtime)?;
    let model = validate_short(&cmd.model)?;
    let environment = validate_short(&cmd.environment)?;
    let skill_refs = validate_string_list(cmd.skill_refs)?;
    let tool_requests = validate_string_list(cmd.tool_requests)?;
    let cost_constraints = validate_object(cmd.cost_constraints)?;
    let delegation_limits = validate_object(cmd.delegation_limits)?;

    if let Some(new_name) = cmd.name {
        let trimmed = validate_required_short(&new_name)?;
        if tx
            .query_opt(
                "SELECT 1 FROM actor a
                 JOIN local_workspace w ON w.id = a.workspace_id
                 WHERE a.kind = 'specialist' AND lower(btrim(a.name)) = lower($1) AND a.id <> $2",
                &[&trimmed, &spec_actor_id],
            )
            .await?
            .is_some()
        {
            return Err(conflict("duplicate_agent_name"));
        }
        tx.execute(
            "UPDATE actor SET name = $2 WHERE id = $1",
            &[&spec_actor_id, &trimmed],
        )
        .await?;
    }

    let next_version = version + 1;
    let digest_doc = json!({
        "role": role,
        "instructions": cmd.instructions,
        "runtime": runtime,
        "model": model,
        "environment": environment,
        "skillRefs": skill_refs,
        "toolRequests": tool_requests,
        "costConstraints": cost_constraints,
        "delegationLimits": delegation_limits,
    });
    let new_ver_id: String = tx
        .query_one(
            "INSERT INTO profile_version(
                 profile_id, number, role, instructions, runtime, model, environment,
                 skill_refs, tool_requests, cost_constraints, delegation_limits, author_id, digest
             )
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                     sha256(convert_to(($13::jsonb)::text, 'UTF8')))
             RETURNING id",
            &[
                &profile_id,
                &next_version,
                &role,
                &cmd.instructions,
                &runtime,
                &model,
                &environment,
                &skill_refs,
                &tool_requests,
                &cost_constraints,
                &delegation_limits,
                &actor.id,
                &digest_doc,
            ],
        )
        .await?
        .get(0);

    tx.execute(
        "UPDATE profile SET version = $2, current_version_id = $3 WHERE id = $1",
        &[&profile_id, &next_version, &new_ver_id],
    )
    .await?;

    projects::record_planning_event(
        tx,
        "profile",
        profile_id,
        next_version,
        &actor.id,
        "profile.updated",
        original,
        key,
    )
    .await?;

    Ok(json!({ "agent": agent_doc(tx, profile_id).await? }))
}

async fn promote_profile(
    tx: &Transaction<'_>,
    profile_id: &str,
    actor: &auth::Actor,
    key: &str,
    expected: i64,
    original: &Value,
    cmd: PromoteProfileInput,
) -> Result<Value> {
    if profile_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let row = tx
        .query_opt(
            "SELECT p.version, p.origin, p.specialist_actor_id, a.name,
                    pv.role, pv.instructions, pv.runtime, pv.model, pv.environment,
                    pv.skill_refs, pv.tool_requests, pv.cost_constraints, pv.delegation_limits
             FROM profile p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN actor a ON a.workspace_id = p.workspace_id AND a.id = p.specialist_actor_id
             JOIN profile_version pv ON pv.profile_id = p.id AND pv.id = p.current_version_id
             WHERE p.id = $1 FOR UPDATE OF p",
            &[&profile_id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let origin: String = row.get(1);
    let spec_actor_id: String = row.get(2);
    let current_name: String = row.get(3);
    check_version(version, expected)?;
    if origin != "temporary" {
        return Err(conflict("invalid_transition"));
    }

    let final_name = match cmd.name {
        Some(n) => {
            let trimmed = validate_required_short(&n)?;
            if tx
                .query_opt(
                    "SELECT 1 FROM actor a
                     JOIN local_workspace w ON w.id = a.workspace_id
                     WHERE a.kind = 'specialist' AND lower(btrim(a.name)) = lower($1) AND a.id <> $2",
                    &[&trimmed, &spec_actor_id],
                )
                .await?
                .is_some()
            {
                return Err(conflict("duplicate_agent_name"));
            }
            tx.execute(
                "UPDATE actor SET name = $2 WHERE id = $1",
                &[&spec_actor_id, &trimmed],
            )
            .await?;
            trimmed
        }
        None => current_name,
    };

    let mut saved_def_id: Option<String> = None;
    if cmd.save_definition {
        let role: String = row.get(4);
        let instructions: String = row.get(5);
        let runtime: String = row.get(6);
        let model: String = row.get(7);
        let environment: String = row.get(8);
        let skill_refs: Value = row.get(9);
        let tool_requests: Value = row.get(10);
        let cost_constraints: Value = row.get(11);
        let delegation_limits: Value = row.get(12);

        if tx
            .query_opt(
                "SELECT 1 FROM profile_definition d
                 JOIN local_workspace w ON w.id = d.workspace_id
                 WHERE lower(btrim(d.name)) = lower($1)",
                &[&final_name],
            )
            .await?
            .is_none()
        {
            let def_id: String = tx
                .query_one(
                    "INSERT INTO profile_definition(
                         workspace_id, name, origin, role, instructions, runtime, model, environment,
                         skill_refs, tool_requests, cost_constraints, delegation_limits, created_by
                     )
                     SELECT id, $1, 'managed', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11
                     FROM local_workspace
                     RETURNING id",
                    &[
                        &final_name,
                        &role,
                        &instructions,
                        &runtime,
                        &model,
                        &environment,
                        &skill_refs,
                        &tool_requests,
                        &cost_constraints,
                        &delegation_limits,
                        &actor.id,
                    ],
                )
                .await?
                .get(0);
            projects::record_planning_event(
                tx,
                "profile_definition",
                &def_id,
                1,
                &actor.id,
                "profile_definition.created",
                &json!({ "promotedFromProfileId": profile_id, "name": final_name }),
                key,
            )
            .await?;
            saved_def_id = Some(def_id);
        }
    }

    let next_version = version + 1;
    // Append an immutable profile_version copy so profile(id, version) stays 1:1 with profile_version.
    let new_ver_id: String = tx
        .query_one(
            "INSERT INTO profile_version(
                 profile_id, number, role, instructions, runtime, model, environment,
                 skill_refs, tool_requests, cost_constraints, delegation_limits, author_id, digest
             )
             SELECT profile_id, $2, role, instructions, runtime, model, environment,
                    skill_refs, tool_requests, cost_constraints, delegation_limits, $3, digest
             FROM profile_version
             WHERE id = (SELECT current_version_id FROM profile WHERE id = $1)
             RETURNING id",
            &[&profile_id, &next_version, &actor.id],
        )
        .await?
        .get(0);

    tx.execute(
        "UPDATE profile
         SET origin = 'managed', temporary_issue_id = NULL,
             definition_id = coalesce($2, definition_id),
             version = $3, current_version_id = $4
         WHERE id = $1",
        &[&profile_id, &saved_def_id, &next_version, &new_ver_id],
    )
    .await?;

    projects::record_planning_event(
        tx,
        "profile",
        profile_id,
        next_version,
        &actor.id,
        "profile.promoted",
        original,
        key,
    )
    .await?;

    let definition = match saved_def_id {
        Some(did) => definition_doc(tx, &did).await?,
        None => Value::Null,
    };
    Ok(json!({
        "agent": agent_doc(tx, profile_id).await?,
        "definition": definition,
    }))
}

async fn set_profile_disabled(
    tx: &Transaction<'_>,
    profile_id: &str,
    actor: &auth::Actor,
    key: &str,
    expected: i64,
    disabled: bool,
) -> Result<Value> {
    if profile_id.len() > MAX_SHORT {
        return Err(invalid());
    }
    let row = tx
        .query_opt(
            "SELECT p.version, p.specialist_actor_id, a.disabled_at IS NOT NULL
             FROM profile p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN actor a ON a.workspace_id = p.workspace_id AND a.id = p.specialist_actor_id
             WHERE p.id = $1 FOR UPDATE OF p",
            &[&profile_id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let spec_actor_id: String = row.get(1);
    let currently_disabled: bool = row.get(2);
    check_version(version, expected)?;
    if currently_disabled == disabled {
        return Err(conflict("invalid_transition"));
    }

    if disabled {
        tx.execute(
            "UPDATE actor SET disabled_at = clock_timestamp() WHERE id = $1",
            &[&spec_actor_id],
        )
        .await?;
    } else {
        tx.execute(
            "UPDATE actor SET disabled_at = NULL WHERE id = $1",
            &[&spec_actor_id],
        )
        .await?;
    }

    let next_version = version + 1;
    let new_ver_id: String = tx
        .query_one(
            "INSERT INTO profile_version(
                 profile_id, number, role, instructions, runtime, model, environment,
                 skill_refs, tool_requests, cost_constraints, delegation_limits, author_id, digest
             )
             SELECT profile_id, $2, role, instructions, runtime, model, environment,
                    skill_refs, tool_requests, cost_constraints, delegation_limits, $3, digest
             FROM profile_version
             WHERE id = (SELECT current_version_id FROM profile WHERE id = $1)
             RETURNING id",
            &[&profile_id, &next_version, &actor.id],
        )
        .await?
        .get(0);
    tx.execute(
        "UPDATE profile SET version = $2, current_version_id = $3 WHERE id = $1",
        &[&profile_id, &next_version, &new_ver_id],
    )
    .await?;

    projects::record_planning_event(
        tx,
        "profile",
        profile_id,
        next_version,
        &actor.id,
        if disabled {
            "profile.disabled"
        } else {
            "profile.enabled"
        },
        &json!({ "profileId": profile_id, "disabled": disabled }),
        key,
    )
    .await?;

    Ok(json!({ "agent": agent_doc(tx, profile_id).await? }))
}

/// Process one pending agent creation request when the deterministic test coordinator
/// adapter is configured and online. Real coordinators fulfill requests via `POST /api/agents`
/// using their active coordinator generation bearer token; offline requests remain pending.
pub async fn dispatch() -> crate::Result<bool> {
    let Some(adapter) = &coordinator::settings().adapter else {
        return Ok(false);
    };
    let coordinator::Adapter::Fake = adapter else {
        return Ok(false);
    };
    if coordinator::fake().lock().unwrap().offline {
        return Ok(false);
    }

    let mut client = connect().await?;
    let tx = client.transaction().await?;
    let Some(req_row) = tx
        .query_opt(
            "SELECT r.id
             FROM agent_creation_request r
             JOIN local_workspace w ON w.id = r.workspace_id
             WHERE r.state = 'pending' AND r.next_attempt_at <= clock_timestamp()
             ORDER BY r.created_at, r.id
             LIMIT 1
             FOR UPDATE OF r SKIP LOCKED",
            &[],
        )
        .await?
    else {
        return Ok(false);
    };
    let req_id: String = req_row.get(0);

    // Ensure the fake coordinator has an active generation binding.
    let (coord_actor_id, coord_gen) = match tx
        .query_opt(
            "SELECT cb.actor_id, cb.generation
             FROM coordinator_binding cb
             JOIN local_workspace w ON w.id = cb.workspace_id
             JOIN actor a ON a.workspace_id = cb.workspace_id AND a.id = cb.actor_id
             WHERE a.disabled_at IS NULL
             FOR SHARE OF cb",
            &[],
        )
        .await?
    {
        Some(row) => (row.get::<_, String>(0), row.get::<_, i32>(1)),
        None => {
            let name = coordinator::settings().name.clone();
            let actor_id: String = tx
                .query_one(
                    "INSERT INTO actor(id, workspace_id, kind, name, avatar)
                     SELECT 'coord-' || gen_random_uuid()::text, id, 'coordinator', $1, $2
                     FROM local_workspace
                     RETURNING id",
                    &[&name, &default_avatar(&name)],
                )
                .await?
                .get(0);
            tx.execute(
                "INSERT INTO coordinator_binding(workspace_id, actor_id, generation)
                 SELECT id, $1, 1 FROM local_workspace",
                &[&actor_id],
            )
            .await?;
            (actor_id, 1)
        }
    };

    let key = format!("fake-coord-fulfill:{req_id}");
    let original = json!({ "requestId": req_id });
    let cmd = CreateAgentInput {
        request_id: Some(req_id.clone()),
        definition_id: None,
        name: None,
        avatar: None,
        role: None,
        instructions: None,
        runtime: None,
        model: None,
        environment: None,
        skill_refs: None,
        tool_requests: None,
        cost_constraints: None,
        delegation_limits: None,
        temporary_issue_id: None,
    };

    match create_agent_inner(&tx, &coord_actor_id, coord_gen, &key, &original, cmd).await {
        Ok(_) => {
            tx.commit().await?;
            Ok(true)
        }
        Err(Error(status, payload)) if status.is_client_error() => {
            let msg = payload["error"]
                .as_str()
                .unwrap_or("coordinator_rejected")
                .to_owned();
            tx.execute(
                "UPDATE agent_creation_request
                 SET state = 'failed', error = $2
                 WHERE id = $1 AND state = 'pending'",
                &[&req_id, &msg],
            )
            .await?;
            tx.commit().await?;
            Ok(true)
        }
        Err(e) => Err(format!("agent creation dispatch failed: {e:?}").into()),
    }
}
