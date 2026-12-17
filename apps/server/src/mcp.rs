//! PC-05: Authenticated MCP JSON-RPC 2.0 bridge.
//!
//! All requests pass through `auth::guard` first so `actor` is always derived
//! from the verified bearer token or owner cookie session — never from JSON-RPC
//! parameters. Every tool dispatches through the shared domain functions.
use crate::{
    api::{Error, Result, database, invalid, missing},
    auth, authority, profiles,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize)]
struct RpcRequest {
    jsonrpc: String,
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn rpc_err(id: Value, code: i32, message: &str, data: Option<Value>) -> Value {
    let mut err = json!({
        "code": code,
        "message": message
    });
    if let Some(d) = data {
        err["data"] = d;
    }
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": err
    })
}

/// One MCP tool: name, description and JSON Schema of its arguments. Clients need the
/// schema (`inputSchema` is required by MCP) to call tools with the right argument names.
fn tool(name: &str, description: &str, props: &[(&str, &str, &str)], required: &[&str]) -> Value {
    let properties: Map<String, Value> = props
        .iter()
        .map(|(key, kind, about)| {
            let schema = match *kind {
                "string[]" => {
                    json!({"type": "array", "items": {"type": "string"}, "description": about})
                }
                "object" => json!({"type": "object", "description": about}),
                kind => json!({"type": kind, "description": about}),
            };
            ((*key).to_owned(), schema)
        })
        .collect();
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

const KEY: (&str, &str, &str) = (
    "idempotencyKey",
    "string",
    "Unique per intended change; repeating it replays the original result",
);

fn tool_definitions() -> Value {
    json!([
        tool(
            "events.read",
            "Read durable workspace events after a monotonic cursor.",
            &[
                ("cursor", "integer", "Return events after this sequence"),
                ("limit", "integer", "Maximum events to return"),
                ("projectKey", "string", "Only this project"),
                ("issueId", "string", "Only this issue"),
                ("kind", "string", "Only this event kind"),
                (
                    "consumerId",
                    "string",
                    "Start after this consumer's acknowledged cursor"
                ),
            ],
            &[]
        ),
        tool(
            "events.ack",
            "Persist a consumer replay cursor.",
            &[
                ("consumerId", "string", "Stable consumer name"),
                ("cursor", "integer", "Last processed event sequence"),
            ],
            &["consumerId", "cursor"]
        ),
        tool(
            "coordinator.snapshot",
            "Read deterministic coordinator recovery snapshot (excludes private Home chat).",
            &[],
            &[]
        ),
        tool(
            "project.list",
            "List active workspace projects and their current policy.",
            &[("includeArchived", "boolean", "Also list archived projects"),],
            &[]
        ),
        tool(
            "issue.list",
            "List issues on a project board.",
            &[("projectKey", "string", "Project key, e.g. WEB"),],
            &["projectKey"]
        ),
        tool(
            "issue.get",
            "Read a single issue document.",
            &[("issueId", "string", "Issue ID"),],
            &["issueId"]
        ),
        tool(
            "agent.create",
            "Create a specialist identity (active coordinator generation only).",
            &[
                KEY,
                (
                    "requestId",
                    "string",
                    "Owner's pending agent request to fulfil"
                ),
                ("definitionId", "string", "Profile definition to start from"),
                ("name", "string", "Display name"),
                ("avatar", "string", "Avatar"),
                ("role", "string", "Role summary"),
                ("instructions", "string", "Standing instructions"),
                ("runtime", "string", "Runtime"),
                ("model", "string", "Model"),
                ("environment", "string", "Environment"),
                ("skillRefs", "string[]", "Skills"),
                ("toolRequests", "string[]", "Requested tools"),
                ("costConstraints", "object", "Cost limits"),
                ("delegationLimits", "object", "Delegation limits"),
                (
                    "temporaryIssueId",
                    "string",
                    "Issue for a temporary specialist"
                ),
            ],
            &["idempotencyKey"]
        ),
        tool(
            "roster.set",
            "Set the lead specialist's authorized delegation roster (active coordinator generation only).",
            &[
                KEY,
                ("assignmentId", "string", "Lead assignment ID"),
                ("expectedRosterVersion", "integer", "Current roster version"),
                ("memberProfileIds", "string[]", "Specialist profile IDs"),
            ],
            &["assignmentId", "expectedRosterVersion", "memberProfileIds"]
        ),
        tool(
            "assignment.delegate",
            "Delegate a sub-task to a rostered specialist (lead specialist only; requires >= 2 roster members).",
            &[
                KEY,
                ("assignmentId", "string", "Lead assignment ID"),
                (
                    "targetProfileId",
                    "string",
                    "Rostered specialist profile ID"
                ),
                ("instructions", "string", "What the specialist should do"),
                ("dispatchNow", "boolean", "Dispatch immediately"),
            ],
            &["assignmentId", "targetProfileId"]
        ),
        tool(
            "assignment.dispatch",
            "Dispatch a pending delegated handoff after rechecking roster threshold and policy.",
            &[KEY, ("assignmentId", "string", "Delegated assignment ID"),],
            &["assignmentId"]
        ),
        tool(
            "action.request",
            "Evaluate authority for an action and create a persistent Inbox decision when policy requires ask.",
            &[
                KEY,
                ("projectKey", "string", "Project key"),
                ("issueId", "string", "Issue ID"),
                ("scopeId", "string", "Scope ID"),
                ("action", "string", "Action name"),
                ("targetDigest", "string", "Digest of the exact target"),
                ("targetSummary", "string", "Human-readable target"),
                ("consequence", "string", "What happens if approved"),
                ("threadId", "string", "Conversation thread"),
                ("iteration", "integer", "Iteration number"),
                ("expiresInSeconds", "integer", "Decision lifetime"),
            ],
            &["projectKey", "action", "targetDigest"]
        ),
        tool(
            "action.execute",
            "Execute an action after rechecking current project policy and exact decision grant.",
            &[
                KEY,
                ("projectKey", "string", "Project key"),
                ("issueId", "string", "Issue ID"),
                ("scopeId", "string", "Scope ID"),
                ("action", "string", "Action name"),
                ("targetDigest", "string", "Digest of the exact target"),
                ("decisionId", "string", "Approved decision"),
            ],
            &["projectKey", "action", "targetDigest"]
        ),
        tool(
            "decision.list",
            "List persistent Inbox decisions.",
            &[("status", "string", "Filter by status, e.g. pending"),],
            &[]
        ),
        tool(
            "decision.resolve",
            "Approve or decline a persistent Inbox decision (owner only).",
            &[
                KEY,
                ("decisionId", "string", "Decision ID"),
                ("expectedVersion", "integer", "Current decision version"),
                ("choice", "string", "approve or decline"),
                ("targetDigest", "string", "Digest of the exact target"),
                ("note", "string", "Note"),
            ],
            &["decisionId", "expectedVersion", "choice", "targetDigest"]
        ),
        tool(
            "decision.revoke",
            "Revoke an existing Inbox decision (owner only).",
            &[
                KEY,
                ("decisionId", "string", "Decision ID"),
                ("expectedVersion", "integer", "Current decision version"),
                ("reason", "string", "Reason"),
            ],
            &["decisionId", "expectedVersion"]
        ),
        tool(
            "message.send",
            "Send an ACL-checked, idempotent direct peer message on an issue.",
            &[
                KEY,
                ("issueId", "string", "Issue ID"),
                ("recipientActorId", "string", "Recipient actor ID"),
                ("body", "string", "Message text"),
                ("replyToId", "string", "Message replied to"),
                ("artifactRef", "string", "Referenced artifact"),
            ],
            &["idempotencyKey", "issueId", "recipientActorId", "body"]
        ),
        tool(
            "message.list",
            "List direct peer messages on an issue (requires active issue access).",
            &[("issueId", "string", "Issue ID"),],
            &["issueId"]
        ),
        tool(
            "issue.access.revoke",
            "Revoke an actor's direct access to an issue.",
            &[
                KEY,
                ("issueId", "string", "Issue ID"),
                ("actorId", "string", "Actor whose access is revoked"),
            ],
            &["issueId", "actorId"]
        ),
    ])
}

fn require_str(args: &Map<String, Value>, key: &str) -> Result<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(invalid)
}

fn without_keys(args: &Map<String, Value>, drop: &[&str]) -> Value {
    let mut out = Map::new();
    for (k, v) in args {
        if !drop.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

async fn dispatch_tool(actor: &auth::Actor, name: &str, args: Value) -> Result<Value> {
    let obj = args.as_object().cloned().unwrap_or_default();
    match name {
        "events.read" => {
            let query = authority::EventsQuery {
                cursor: obj.get("cursor").and_then(Value::as_i64),
                limit: obj.get("limit").and_then(Value::as_i64),
                project_key: obj
                    .get("projectKey")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                issue_id: obj
                    .get("issueId")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                kind: obj.get("kind").and_then(Value::as_str).map(str::to_owned),
                consumer_id: obj
                    .get("consumerId")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            authority::list_events(query).await
        }
        "events.ack" => authority::ack_cursor(actor, Value::Object(obj)).await,
        "coordinator.snapshot" => authority::coordinator_snapshot(actor).await,
        "project.list" => {
            let c = database().await?;
            let include_archived = obj
                .get("includeArchived")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let doc: Value = c
                .query_one(
                    "SELECT jsonb_build_object('projects', coalesce(jsonb_agg(doc ORDER BY key DESC), '[]'::jsonb))
                     FROM project_json
                     WHERE $1 OR archived_at IS NULL",
                    &[&include_archived],
                )
                .await?
                .get(0);
            Ok(doc)
        }
        "issue.list" => {
            let project_key = require_str(&obj, "projectKey")?;
            let c = database().await?;
            let doc: Value = c
                .query_opt(
                    "SELECT jsonb_build_object(
                         'projectKey', p.key,
                         'issues', coalesce((SELECT jsonb_agg(doc ORDER BY position, id)
                                             FROM issue_json WHERE project_key = $1), '[]'::jsonb)
                     )
                     FROM project_json p
                     WHERE p.key = $1",
                    &[&project_key],
                )
                .await?
                .ok_or_else(missing)?
                .get(0);
            Ok(doc)
        }
        "issue.get" => {
            let issue_id = require_str(&obj, "issueId")?;
            let c = database().await?;
            let doc: Value = c
                .query_opt("SELECT doc FROM issue_json WHERE id = $1", &[&issue_id])
                .await?
                .ok_or_else(missing)?
                .get(0);
            Ok(doc)
        }
        "agent.create" => {
            // Strip any untrusted actor/actorId hint if caller sent one.
            let cleaned = without_keys(&obj, &["actor", "actorId"]);
            profiles::submit(actor, "agent.create", "", cleaned).await
        }
        "roster.set" => {
            let assignment_id = require_str(&obj, "assignmentId")?;
            let cleaned = without_keys(&obj, &["assignmentId", "actor", "actorId"]);
            authority::set_lead_roster(actor, &assignment_id, cleaned).await
        }
        "assignment.delegate" => {
            let assignment_id = require_str(&obj, "assignmentId")?;
            let cleaned = without_keys(&obj, &["assignmentId", "actor", "actorId"]);
            authority::delegate_assignment(actor, &assignment_id, cleaned).await
        }
        "assignment.dispatch" => {
            let assignment_id = require_str(&obj, "assignmentId")?;
            let cleaned = without_keys(&obj, &["assignmentId", "actor", "actorId"]);
            authority::dispatch_assignment(actor, &assignment_id, cleaned).await
        }
        "action.request" => {
            let cleaned = without_keys(&obj, &["actor", "actorId"]);
            authority::request_action(actor, cleaned).await
        }
        "action.execute" => {
            let cleaned = without_keys(&obj, &["actor", "actorId"]);
            authority::execute_action(actor, cleaned).await
        }
        "decision.list" => {
            let status = obj.get("status").and_then(Value::as_str);
            authority::list_decisions(status).await
        }
        "decision.resolve" => {
            let decision_id = require_str(&obj, "decisionId")?;
            let mut body_obj = Map::new();
            for (k, v) in &obj {
                if !matches!(k.as_str(), "decisionId" | "actor" | "actorId") {
                    body_obj.insert(k.clone(), v.clone());
                }
            }
            body_obj
                .entry("surface".to_owned())
                .or_insert_with(|| Value::String("mcp".to_owned()));
            authority::resolve_decision(actor, &decision_id, Value::Object(body_obj)).await
        }
        "decision.revoke" => {
            let decision_id = require_str(&obj, "decisionId")?;
            let cleaned = without_keys(&obj, &["decisionId", "actor", "actorId"]);
            authority::revoke_decision(actor, &decision_id, cleaned).await
        }
        "message.send" => {
            let issue_id = require_str(&obj, "issueId")?;
            let cleaned = without_keys(&obj, &["issueId", "actor", "actorId"]);
            authority::send_issue_message(actor, &issue_id, cleaned).await
        }
        "message.list" => {
            let issue_id = require_str(&obj, "issueId")?;
            authority::list_issue_messages(actor, &issue_id).await
        }
        "issue.access.revoke" => {
            let issue_id = require_str(&obj, "issueId")?;
            let cleaned = without_keys(&obj, &["issueId"]);
            authority::revoke_issue_access(actor, &issue_id, cleaned).await
        }
        _ => Err(Error(
            StatusCode::NOT_FOUND,
            json!({ "error": "unknown_tool", "tool": name }),
        )),
    }
}

/// Handle one JSON-RPC message. `None` means a notification (no `id`), which MCP
/// Streamable HTTP acknowledges with `202 Accepted` and no body.
pub async fn handle(actor: &auth::Actor, raw: Value) -> Result<Option<Value>> {
    let notification = raw.is_object() && raw.get("id").is_none();
    let req = match serde_json::from_value::<RpcRequest>(raw) {
        Ok(r) if r.jsonrpc == "2.0" => r,
        _ => return Ok(Some(rpc_err(Value::Null, -32600, "Invalid Request", None))),
    };
    if notification {
        return Ok(None);
    }
    respond(actor, req).await.map(Some)
}

async fn respond(actor: &auth::Actor, req: RpcRequest) -> Result<Value> {
    match req.method.as_str() {
        "ping" => Ok(rpc_ok(req.id, json!({}))),
        "initialize" => Ok(rpc_ok(
            req.id,
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "black-shores",
                    "version": "0.1.0"
                },
                "authenticatedActor": {
                    "id": actor.id,
                    "kind": actor.kind,
                    "coordinatorGeneration": actor.coordinator_generation
                }
            }),
        )),
        "tools/list" => Ok(rpc_ok(req.id, json!({ "tools": tool_definitions() }))),
        "tools/call" => {
            let Some(params) = req.params.as_object() else {
                return Ok(rpc_err(req.id, -32602, "Invalid params", None));
            };
            let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
                return Ok(rpc_err(req.id, -32602, "Missing tool name", None));
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            match dispatch_tool(actor, tool_name, arguments).await {
                Ok(payload) => Ok(rpc_ok(
                    req.id,
                    json!({
                        "isError": false,
                        "structuredContent": payload,
                        "content": [{ "type": "text", "text": payload.to_string() }]
                    }),
                )),
                Err(Error(status, payload)) => {
                    let mut structured = payload.clone();
                    if let Some(map) = structured.as_object_mut() {
                        map.insert("status".to_owned(), json!(status.as_u16()));
                    }
                    Ok(rpc_ok(
                        req.id,
                        json!({
                            "isError": true,
                            "structuredContent": structured,
                            "content": [{ "type": "text", "text": structured.to_string() }]
                        }),
                    ))
                }
            }
        }
        _ => Ok(rpc_err(req.id, -32601, "Method not found", None)),
    }
}
