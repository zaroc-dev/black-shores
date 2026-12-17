//! PC-10 experience and personal learnings (L1, L2, L4).
//!
//! Experience notes are short solution records shared with every actor that can access the
//! source project. Learnings are corrections grounded in identifiable owner feedback; they are
//! active as soon as the specialist records them (no approval, no inbox item) and stay private
//! to that specialist and the owner. Nothing here writes to the workspace event stream, which
//! every authenticated actor can read. Context assembly pins the exact learning versions used.

use crate::api::{self, Error, Result, forbidden, invalid, missing};
use crate::{auth, authority, knowledge};
use axum::{
    Extension, Json, Router,
    extract::{Path as UrlPath, RawQuery, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

const DEFAULT_BUDGET: i32 = 2000;

fn fail(status: StatusCode, code: &str) -> Error {
    Error(status, json!({ "error": code }))
}

fn text(raw: &str, max: usize, required: bool) -> Result<String> {
    let t = raw.trim();
    if (required && t.is_empty()) || t.chars().count() > max {
        return Err(invalid());
    }
    Ok(t.to_owned())
}

/// The specialist's own identity, or an error. Owners and coordinators never author learnings.
fn require_specialist(actor: &auth::Actor) -> Result<()> {
    if actor.kind == "specialist" {
        Ok(())
    } else {
        Err(forbidden())
    }
}

/// Owner or the specialist itself; everyone else gets a not-found, never a hint of existence.
async fn may_read(tx: &Transaction<'_>, actor: &auth::Actor, specialist: &str) -> Result<bool> {
    Ok(knowledge::actor_kind(tx, actor).await?.0 || actor.id == specialist)
}

// ---------------------------------------------------------------------------
// Learnings
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveBody {
    feedback_ref: String,
    trigger: String,
    #[serde(default)]
    avoid: String,
    preferred_action: String,
    /// `source` (default) limits the correction to the feedback's project; `all` applies it
    /// wherever this specialist works. Neither shares it with anyone.
    #[serde(default)]
    scope: Option<String>,
}

/// Resolve a canonical owner feedback reference to its issue. The feedback must come from the
/// owner and reach this specialist through an issue it can still access.
pub(crate) async fn resolve_feedback(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
    reference: &str,
) -> Result<(String, String)> {
    let not_found = || fail(StatusCode::NOT_FOUND, "feedback_not_found");
    let row = if let Some(id) = reference.strip_prefix("message:") {
        tx.query_opt(
            "SELECT m.issue_id, i.project_id::text FROM agent_message m
             JOIN issue i ON i.id = m.issue_id
             JOIN workspace w ON w.id = m.workspace_id JOIN local_workspace lw ON lw.id = w.id
             WHERE m.id = $1 AND m.sender_actor_id = w.owner_actor_id
               AND m.recipient_actor_id = $2",
            &[&id, &actor.id],
        )
        .await?
    } else if let Some(id) = reference.strip_prefix("review:") {
        let id: i64 = id.parse().map_err(|_| not_found())?;
        tx.query_opt(
            "SELECT i.id, i.project_id::text FROM review v
             JOIN revision r ON r.id = v.revision_id JOIN artifact a ON a.id = r.artifact_id
             JOIN issue i ON i.id = a.issue_id JOIN project p ON p.id = i.project_id
             JOIN workspace w ON w.id = p.workspace_id JOIN local_workspace lw ON lw.id = w.id
             WHERE v.id = $1 AND v.actor_id = w.owner_actor_id AND btrim(v.feedback) <> ''",
            &[&id],
        )
        .await?
    } else {
        None
    };
    let row = row.ok_or_else(not_found)?;
    let issue: String = row.get(0);
    if !authority::has_active_issue_access(tx, &issue, &actor.id).await? {
        return Err(not_found());
    }
    Ok((issue, row.get(1)))
}

const LEARNING_JSON: &str = "jsonb_build_object(
    'id', l.id, 'specialistActorId', l.specialist_actor_id, 'state', l.state,
    'version', l.version, 'feedbackRef', l.canonical_feedback_ref,
    'sourceIssueId', l.source_issue_id, 'sourceIssueKey', sp.key || '-' || si.number,
    'projectKey', p.key, 'createdAt', l.created_at, 'updatedAt', l.updated_at,
    'current', (SELECT jsonb_build_object('id', v.id, 'number', v.number, 'trigger', v.trigger,
        'avoid', v.avoid, 'preferredAction', v.preferred_action, 'digest', v.digest,
        'authorId', v.author_id)
        FROM learning_version v WHERE v.learning_id = l.id ORDER BY v.number DESC LIMIT 1),
    'usedBy', (SELECT count(*) FROM context_manifest m, learning_version v
        WHERE v.learning_id = l.id AND v.id = ANY(m.learning_version_ids)))";

const LEARNING_FROM: &str = "FROM learning l
    JOIN issue si ON si.id = l.source_issue_id JOIN project sp ON sp.id = si.project_id
    LEFT JOIN project p ON p.id = l.project_id
    JOIN local_workspace w ON w.id = l.workspace_id";

async fn learning_doc(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    Ok(tx
        .query_opt(
            &format!("SELECT {LEARNING_JSON} {LEARNING_FROM} WHERE l.id = $1"),
            &[&id],
        )
        .await?
        .ok_or_else(missing)?
        .get(0))
}

fn version_digest(trigger: &str, avoid: &str, preferred: &str) -> String {
    knowledge::digest(json!([trigger, avoid, preferred]).to_string().as_bytes())
}

async fn add_version(
    tx: &Transaction<'_>,
    learning: &str,
    author: &str,
    trigger: &str,
    avoid: &str,
    preferred: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO learning_version(learning_id, number, trigger, avoid, preferred_action,
             author_id, digest)
         SELECT $1, coalesce(max(number), 0) + 1, $2, $3, $4, $5, $6
         FROM learning_version WHERE learning_id = $1",
        &[
            &learning,
            &trigger,
            &avoid,
            &preferred,
            &author,
            &version_digest(trigger, avoid, preferred),
        ],
    )
    .await?;
    Ok(())
}

/// Capture a correction for the authenticated specialist. Active immediately; replaying the
/// same feedback returns the existing entry unchanged, whatever its state.
pub async fn save(actor: &auth::Actor, body: Value) -> Result<Value> {
    require_specialist(actor)?;
    let b: SaveBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let reference = text(&b.feedback_ref, 200, true)?;
    let trigger = text(&b.trigger, 200, true)?;
    let avoid = text(&b.avoid, 1000, false)?;
    let preferred = text(&b.preferred_action, 1000, true)?;
    let all_projects = match b.scope.as_deref() {
        None | Some("source") => false,
        Some("all") => true,
        Some(_) => return Err(invalid()),
    };
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    knowledge::actor_kind(&tx, actor).await?;
    let (issue, project) = resolve_feedback(&tx, actor, &reference).await?;
    let project = (!all_projects).then_some(project);
    let inserted = tx
        .query_opt(
            "INSERT INTO learning(workspace_id, specialist_actor_id, project_id,
                 canonical_feedback_ref, source_issue_id)
             SELECT id, $1, $2::text::uuid, $3, $4 FROM local_workspace
             ON CONFLICT (specialist_actor_id, canonical_feedback_ref) DO NOTHING
             RETURNING id",
            &[&actor.id, &project, &reference, &issue],
        )
        .await?;
    let created = inserted.is_some();
    let id: String = match inserted {
        Some(r) => {
            let id: String = r.get(0);
            add_version(&tx, &id, &actor.id, &trigger, &avoid, &preferred).await?;
            id
        }
        None => tx
            .query_one(
                "SELECT id FROM learning WHERE specialist_actor_id = $1
                 AND canonical_feedback_ref = $2",
                &[&actor.id, &reference],
            )
            .await?
            .get(0),
    };
    let doc = learning_doc(&tx, &id).await?;
    tx.commit().await?;
    Ok(json!({ "learning": doc, "created": created }))
}

pub async fn list(actor: &auth::Actor, raw: Option<&str>) -> Result<Value> {
    let specialist = match raw.and_then(|q| q.strip_prefix("specialist=")) {
        Some(s) if !s.is_empty() && !s.contains('&') => s.to_owned(),
        _ => return Err(invalid()),
    };
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    if !may_read(&tx, actor, &specialist).await? {
        return Err(missing());
    }
    let rows = tx
        .query(
            &format!(
                "SELECT {LEARNING_JSON} {LEARNING_FROM}
                 WHERE l.specialist_actor_id = $1 ORDER BY l.created_at DESC"
            ),
            &[&specialist],
        )
        .await?;
    tx.commit().await?;
    Ok(json!({"learnings": rows.iter().map(|r| r.get::<_, Value>(0)).collect::<Vec<_>>()}))
}

pub async fn get_one(actor: &auth::Actor, id: &str) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    let doc = learning_doc(&tx, id).await?;
    let owner = doc["specialistActorId"].as_str().unwrap_or_default();
    if !may_read(&tx, actor, owner).await? {
        return Err(missing());
    }
    tx.commit().await?;
    Ok(json!({ "learning": doc }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateBody {
    expected_version: i32,
    #[serde(default)]
    trigger: Option<String>,
    #[serde(default)]
    avoid: Option<String>,
    #[serde(default)]
    preferred_action: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

/// Owner edit, disable, re-enable or retire. Edits append an immutable version.
pub async fn update(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    let b: UpdateBody = serde_json::from_value(body).map_err(|_| invalid())?;
    if let Some(s) = &b.state
        && !["active", "disabled", "retired"].contains(&s.as_str())
    {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    if !knowledge::actor_kind(&tx, actor).await?.0 {
        // Specialists cannot edit their own entries either; this is the owner's control.
        let doc = learning_doc(&tx, id).await.map_err(|_| missing())?;
        return Err(if doc["specialistActorId"] == actor.id.as_str() {
            forbidden()
        } else {
            missing()
        });
    }
    let row = tx
        .query_opt(
            "SELECT l.version, l.state FROM learning l
             JOIN local_workspace w ON w.id = l.workspace_id WHERE l.id = $1 FOR UPDATE",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let (version, state): (i32, String) = (row.get(0), row.get(1));
    if version != b.expected_version {
        let doc = learning_doc(&tx, id).await?;
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "stale_version", "learning": doc}),
        ));
    }
    if state == "retired" && b.state.as_deref() != Some("retired") {
        return Err(fail(StatusCode::CONFLICT, "retired"));
    }
    let current = learning_doc(&tx, id).await?["current"].clone();
    let field = |new: &Option<String>, key: &str, max: usize, req: bool| -> Result<String> {
        match new {
            Some(v) => text(v, max, req),
            None => Ok(current[key].as_str().unwrap_or_default().to_owned()),
        }
    };
    let trigger = field(&b.trigger, "trigger", 200, true)?;
    let avoid = field(&b.avoid, "avoid", 1000, false)?;
    let preferred = field(&b.preferred_action, "preferredAction", 1000, true)?;
    let changed = version_digest(&trigger, &avoid, &preferred) != current["digest"];
    if changed {
        add_version(&tx, id, &actor.id, &trigger, &avoid, &preferred).await?;
    }
    tx.execute(
        "UPDATE learning SET state = coalesce($2, state), version = version + 1,
             updated_at = clock_timestamp() WHERE id = $1",
        &[&id, &b.state],
    )
    .await?;
    let doc = learning_doc(&tx, id).await?;
    tx.commit().await?;
    Ok(json!({ "learning": doc }))
}

// ---------------------------------------------------------------------------
// Experience
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExperienceBody {
    idempotency_key: String,
    issue_id: String,
    outcome: String,
    summary: String,
    #[serde(default)]
    evidence_ref: String,
}

const EXPERIENCE_JSON: &str = "jsonb_build_object('id', e.id, 'outcome', e.outcome,
    'summary', e.summary, 'evidenceRef', e.evidence_ref, 'authorActorId', e.author_actor_id,
    'authorName', a.name, 'sourceIssueId', e.issue_id, 'sourceIssueKey', p.key || '-' || i.number,
    'projectKey', p.key, 'createdAt', e.created_at)";

/// Record a solution note for an issue the author can access. Replays return the same note.
pub async fn record_experience(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: ExperienceBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = text(&b.idempotency_key, 200, true)?;
    let summary = text(&b.summary, 2000, true)?;
    let evidence = text(&b.evidence_ref, 400, false)?;
    if !["attempted", "verified"].contains(&b.outcome.as_str()) {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    let (owner, _) = knowledge::actor_kind(&tx, actor).await?;
    if !owner && !authority::has_active_issue_access(&tx, &b.issue_id, &actor.id).await? {
        return Err(fail(StatusCode::FORBIDDEN, "issue_access_denied"));
    }
    let id: String = tx
        .query_one(
            "WITH ins AS (
                 INSERT INTO experience_note(workspace_id, project_id, issue_id, author_actor_id,
                     outcome, summary, evidence_ref, idempotency_key)
                 SELECT w.id, i.project_id, i.id, $2, $3, $4, $5, $6
                 FROM issue i JOIN project p ON p.id = i.project_id
                 JOIN local_workspace w ON w.id = p.workspace_id WHERE i.id = $1
                 ON CONFLICT (author_actor_id, idempotency_key) DO NOTHING RETURNING id)
             SELECT id FROM ins UNION ALL
             SELECT id FROM experience_note WHERE author_actor_id = $2 AND idempotency_key = $6
             LIMIT 1",
            &[
                &b.issue_id,
                &actor.id,
                &b.outcome,
                &summary,
                &evidence,
                &key,
            ],
        )
        .await?
        .get(0);
    let doc: Value = tx
        .query_one(
            &format!(
                "SELECT {EXPERIENCE_JSON} FROM experience_note e JOIN actor a ON a.id = e.author_actor_id
                 JOIN issue i ON i.id = e.issue_id JOIN project p ON p.id = e.project_id
                 WHERE e.id = $1"
            ),
            &[&id],
        )
        .await?
        .get(0);
    tx.commit().await?;
    Ok(json!({ "experience": doc }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExperienceSearch {
    issue_id: String,
    #[serde(default)]
    terms: Vec<String>,
    #[serde(default)]
    author_actor_id: Option<String>,
}

/// Solution notes from every author in the current issue's project. Learnings never appear.
pub async fn search_experience(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: ExperienceSearch = serde_json::from_value(body).map_err(|_| invalid())?;
    if b.terms.len() > 8 {
        return Err(invalid());
    }
    let terms: Vec<String> = b
        .terms
        .iter()
        .map(|t| text(t, 200, true).map(|t| t.to_lowercase()))
        .collect::<Result<_>>()?;
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    let (owner, _) = knowledge::actor_kind(&tx, actor).await?;
    if !owner && !authority::has_active_issue_access(&tx, &b.issue_id, &actor.id).await? {
        return Err(fail(StatusCode::FORBIDDEN, "issue_access_denied"));
    }
    let rows = tx
        .query(
            &format!(
                "SELECT {EXPERIENCE_JSON}, lower(e.summary) FROM experience_note e
                 JOIN actor a ON a.id = e.author_actor_id
                 JOIN issue i ON i.id = e.issue_id JOIN project p ON p.id = e.project_id
                 JOIN issue cur ON cur.id = $1 AND cur.project_id = e.project_id
                 WHERE $2::text IS NULL OR e.author_actor_id = $2
                 ORDER BY e.outcome = 'verified' DESC, e.created_at DESC LIMIT 50"
            ),
            &[&b.issue_id, &b.author_actor_id],
        )
        .await?;
    tx.commit().await?;
    let notes: Vec<Value> = rows
        .iter()
        .filter(|r| {
            let s: String = r.get(1);
            terms.is_empty() || terms.iter().any(|t| s.contains(t.as_str()))
        })
        .map(|r| r.get::<_, Value>(0))
        .collect();
    Ok(json!({ "experience": notes }))
}

// ---------------------------------------------------------------------------
// Bounded context (L4)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextBody {
    issue_id: String,
    task_trigger: String,
    #[serde(default)]
    budget_chars: Option<i32>,
}

/// Select this specialist's active, applicable corrections for one task within a budget and
/// pin the exact versions in a manifest. Experience is never preloaded.
pub async fn assemble(actor: &auth::Actor, body: Value) -> Result<Value> {
    require_specialist(actor)?;
    let b: ContextBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let task = text(&b.task_trigger, 500, true)?.to_lowercase();
    let budget = b.budget_chars.unwrap_or(DEFAULT_BUDGET);
    if !(1..=20_000).contains(&budget) {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    knowledge::actor_kind(&tx, actor).await?;
    if !authority::has_active_issue_access(&tx, &b.issue_id, &actor.id).await? {
        return Err(fail(StatusCode::FORBIDDEN, "issue_access_denied"));
    }
    let rows = tx
        .query(
            "SELECT v.id, l.id, v.trigger, v.avoid, v.preferred_action, v.digest
             FROM learning l
             JOIN LATERAL (SELECT * FROM learning_version x WHERE x.learning_id = l.id
                           ORDER BY x.number DESC LIMIT 1) v ON true
             JOIN issue i ON i.id = $2
             WHERE l.specialist_actor_id = $1 AND l.state = 'active'
               AND (l.project_id IS NULL OR l.project_id = i.project_id)
             ORDER BY l.updated_at DESC, l.id",
            &[&actor.id, &b.issue_id],
        )
        .await?;
    let mut used = 0i32;
    let mut seen = std::collections::HashSet::new();
    let mut selected = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for r in rows {
        let trigger: String = r.get(2);
        let t = trigger.to_lowercase();
        if !(task.contains(&t) || t.contains(&task)) {
            continue;
        }
        let (avoid, preferred): (String, String) = (r.get(3), r.get(4));
        let line = if avoid.is_empty() {
            format!("When {trigger}: {preferred}")
        } else {
            format!("When {trigger}: avoid {avoid}. Instead: {preferred}")
        };
        if !seen.insert((avoid.to_lowercase(), preferred.to_lowercase())) {
            continue;
        }
        let cost = line.chars().count() as i32;
        if used + cost > budget {
            continue;
        }
        used += cost;
        ids.push(r.get(0));
        selected.push(json!({
            "learningId": r.get::<_, String>(1), "versionId": r.get::<_, String>(0),
            "digest": r.get::<_, String>(5), "text": line,
        }));
    }
    // Approved skills whose binding applies here; drafts are never candidates.
    let skills = crate::skills::applicable(&tx, &b.issue_id, &task).await?;
    let skill_ids: Vec<String> = skills.iter().map(|s| s.0.clone()).collect();
    let id: String = tx
        .query_one(
            "INSERT INTO context_manifest(workspace_id, specialist_actor_id, issue_id,
                 task_trigger, learning_version_ids, budget_chars, used_chars, skill_version_ids)
             SELECT id, $1, $2, $3, $4, $5, $6, $7 FROM local_workspace RETURNING id",
            &[
                &actor.id,
                &b.issue_id,
                &task,
                &ids,
                &budget,
                &used,
                &skill_ids,
            ],
        )
        .await?
        .get(0);
    tx.commit().await?;
    let skills: Vec<Value> = skills
        .into_iter()
        .map(|(id, key, instructions, digest)| {
            json!({"skillVersionId": id, "key": key, "instructions": instructions, "digest": digest})
        })
        .collect();
    Ok(json!({
        "manifest": {"id": id, "issueId": b.issue_id, "budgetChars": budget, "usedChars": used,
            "learnings": selected, "skills": skills}
    }))
}

/// A manifest exposes private guidance, so only its specialist and the owner can read it.
pub async fn manifest(actor: &auth::Actor, id: &str) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT m.specialist_actor_id, jsonb_build_object('id', m.id, 'issueId', m.issue_id,
                 'taskTrigger', m.task_trigger, 'learningVersionIds', to_jsonb(m.learning_version_ids),
                 'skillVersionIds', to_jsonb(m.skill_version_ids),
                 'budgetChars', m.budget_chars, 'usedChars', m.used_chars, 'createdAt', m.created_at)
             FROM context_manifest m JOIN local_workspace w ON w.id = m.workspace_id
             WHERE m.id = $1",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let specialist: String = row.get(0);
    if !may_read(&tx, actor, &specialist).await? {
        return Err(missing());
    }
    tx.commit().await?;
    Ok(json!({ "manifest": row.get::<_, Value>(1) }))
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn who(a: Option<Extension<auth::Actor>>) -> auth::Actor {
    a.map_or_else(auth::Actor::owner, |Extension(a)| a)
}

fn json_body(body: std::result::Result<Json<Value>, JsonRejection>) -> Result<Value> {
    body.map(|Json(v)| v).map_err(|_| invalid())
}

pub fn routes() -> Router {
    Router::new()
        .route(
            "/api/learnings",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    list(&who(a), q.as_deref()).await.map(Json)
                },
            )
            .post(|a: Option<Extension<auth::Actor>>, b| async move {
                save(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/learnings/{id}",
            get(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>| async move {
                    get_one(&who(a), &id).await.map(Json)
                },
            ),
        )
        .route(
            "/api/learnings/{id}/update",
            post(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>, b| async move {
                    update(&who(a), &id, json_body(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/experience",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                record_experience(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/experience/search",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                search_experience(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/context",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                assemble(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/context/{id}",
            get(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>| async move {
                    manifest(&who(a), &id).await.map(Json)
                },
            ),
        )
}
