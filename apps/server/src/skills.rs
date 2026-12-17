//! PC-10 reviewed skills (L3 and the registry part of S1).
//!
//! A specialist drafts a skill from at least two distinct owner corrections. Before drafting,
//! an active skill or open draft with the same key or trigger is reused instead of duplicated.
//! The owner edits the full text, then approves the exact digest shown; a stale digest is
//! refused. Approval publishes an immutable pinned version and moves only that key's binding.
//! Drafts never enter runtime selection.

use crate::api::{self, Error, Result, forbidden, invalid, missing};
use crate::{auth, knowledge, learnings};
use axum::{
    Extension, Json, Router,
    extract::{Path as UrlPath, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

fn fail(status: StatusCode, code: &str) -> Error {
    Error(status, json!({ "error": code }))
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    !key.is_empty()
        && key.len() <= 80
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn draft_digest(key: &str, trigger: &str, instructions: &str, project: Option<&str>) -> String {
    knowledge::digest(
        json!([key, trigger, instructions, project])
            .to_string()
            .as_bytes(),
    )
}

const DRAFT_JSON: &str = "jsonb_build_object('id', d.id, 'key', d.key, 'state', d.state,
    'projectKey', p.key, 'proposedBy', d.proposed_by, 'proposedByName', a.name,
    'baseSkillVersionId', d.base_skill_version_id,
    'publishedSkillVersionId', d.published_skill_version_id,
    'current', (SELECT jsonb_build_object('id', v.id, 'number', v.number, 'trigger', v.trigger,
        'instructions', v.instructions, 'digest', v.digest)
        FROM skill_draft_version v WHERE v.draft_id = d.id ORDER BY v.number DESC LIMIT 1),
    'evidence', (SELECT coalesce(jsonb_agg(jsonb_build_object('feedbackRef',
        e.canonical_feedback_ref, 'sourceIssueId', e.source_issue_id)
        ORDER BY e.canonical_feedback_ref), '[]') FROM skill_draft_evidence e
        WHERE e.draft_id = d.id),
    'createdAt', d.created_at)";

async fn draft_doc(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    Ok(tx
        .query_opt(
            &format!(
                "SELECT {DRAFT_JSON} FROM skill_draft d LEFT JOIN project p ON p.id = d.project_id
                 JOIN actor a ON a.id = d.proposed_by
                 JOIN local_workspace w ON w.id = d.workspace_id WHERE d.id = $1"
            ),
            &[&id],
        )
        .await?
        .ok_or_else(missing)?
        .get(0))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProposeBody {
    key: String,
    trigger: String,
    instructions: String,
    evidence_refs: Vec<String>,
    /// `project` (default: the evidence's project) or `global`.
    #[serde(default)]
    scope: Option<String>,
}

/// Draft a skill for owner review, or explain why none was created.
pub async fn propose(actor: &auth::Actor, body: Value) -> Result<Value> {
    if actor.kind != "specialist" {
        return Err(forbidden());
    }
    let b: ProposeBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = b.key.trim().to_owned();
    let trigger = b.trigger.trim().to_owned();
    let instructions = b.instructions.trim().to_owned();
    if !valid_key(&key)
        || trigger.is_empty()
        || trigger.chars().count() > 200
        || instructions.is_empty()
        || instructions.chars().count() > 20_000
        || b.evidence_refs.is_empty()
        || b.evidence_refs.len() > 20
    {
        return Err(invalid());
    }
    let global = match b.scope.as_deref() {
        None | Some("project") => false,
        Some("global") => true,
        Some(_) => return Err(invalid()),
    };
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    knowledge::actor_kind(&tx, actor).await?;
    // Canonical evidence: each owner feedback counts once, however often it is repeated.
    let mut refs = std::collections::BTreeMap::new();
    let mut project = None;
    for r in &b.evidence_refs {
        let (issue, proj) = learnings::resolve_feedback(&tx, actor, r.trim()).await?;
        project.get_or_insert(proj);
        refs.insert(r.trim().to_owned(), issue);
    }
    let project = if global { None } else { project };
    // An active skill already covers this key or trigger: propose nothing, report it.
    if let Some(row) = tx
        .query_opt(
            "SELECT v.id, v.key, v.revision FROM skill_binding b
             JOIN skill_version v ON v.id = b.skill_version_id
             JOIN local_workspace w ON w.id = b.workspace_id
             WHERE b.key = $1 OR lower(v.trigger) = lower($2) LIMIT 1",
            &[&key, &trigger],
        )
        .await?
    {
        tx.commit().await?;
        return Ok(json!({
            "status": "covered",
            "skill": {"id": row.get::<_, String>(0), "key": row.get::<_, String>(1),
                      "revision": row.get::<_, i32>(2)},
        }));
    }
    // Dismissed with the same evidence: suppressed.
    let dismissed: Option<String> = tx
        .query_opt(
            "SELECT d.id FROM skill_draft d JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.key = $1 AND d.state = 'dismissed'
               AND NOT EXISTS (SELECT 1 FROM unnest($2::text[]) r(ref)
                   WHERE r.ref NOT IN (SELECT canonical_feedback_ref FROM skill_draft_evidence e
                                       WHERE e.draft_id = d.id))
             LIMIT 1",
            &[&key, &refs.keys().cloned().collect::<Vec<_>>()],
        )
        .await?
        .map(|r| r.get(0));
    if let Some(id) = dismissed {
        tx.commit().await?;
        return Ok(json!({"status": "suppressed", "dismissedDraftId": id}));
    }
    // Reuse the one open draft for this key or trigger, adding any new distinct evidence.
    let existing: Option<String> = tx
        .query_opt(
            "SELECT d.id FROM skill_draft d JOIN local_workspace w ON w.id = d.workspace_id
             WHERE d.state = 'pending' AND (d.key = $1 OR EXISTS (
                 SELECT 1 FROM skill_draft_version v WHERE v.draft_id = d.id
                 AND lower(v.trigger) = lower($2)))
             LIMIT 1 FOR UPDATE",
            &[&key, &trigger],
        )
        .await?
        .map(|r| r.get(0));
    let (id, created) = match existing {
        Some(id) => (id, false),
        None => {
            if refs.len() < 2 {
                return Err(Error(
                    StatusCode::CONFLICT,
                    json!({"error": "insufficient_evidence", "distinctFeedback": refs.len()}),
                ));
            }
            let id: String = tx
                .query_one(
                    "INSERT INTO skill_draft(workspace_id, key, project_id, proposed_by)
                     SELECT id, $1, $2::text::uuid, $3 FROM local_workspace RETURNING id",
                    &[&key, &project, &actor.id],
                )
                .await?
                .get(0);
            tx.execute(
                "INSERT INTO skill_draft_version(draft_id, number, trigger, instructions, digest,
                     editor_id) VALUES ($1, 1, $2, $3, $4, $5)",
                &[
                    &id,
                    &trigger,
                    &instructions,
                    &draft_digest(&key, &trigger, &instructions, project.as_deref()),
                    &actor.id,
                ],
            )
            .await?;
            (id, true)
        }
    };
    for (r, issue) in &refs {
        tx.execute(
            "INSERT INTO skill_draft_evidence(draft_id, canonical_feedback_ref, source_issue_id)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            &[&id, r, issue],
        )
        .await?;
    }
    let doc = draft_doc(&tx, &id).await?;
    tx.commit().await?;
    Ok(json!({"status": if created { "drafted" } else { "existing" }, "draft": doc}))
}

async fn require_owner(tx: &Transaction<'_>, actor: &auth::Actor) -> Result<()> {
    if knowledge::actor_kind(tx, actor).await?.0 {
        Ok(())
    } else {
        Err(forbidden())
    }
}

/// Owner inbox of drafts. Specialists cannot browse drafts.
pub async fn list_drafts(actor: &auth::Actor) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    require_owner(&tx, actor).await?;
    let rows = tx
        .query(
            &format!(
                "SELECT {DRAFT_JSON} FROM skill_draft d LEFT JOIN project p ON p.id = d.project_id
                 JOIN actor a ON a.id = d.proposed_by
                 JOIN local_workspace w ON w.id = d.workspace_id
                 ORDER BY d.state <> 'pending', d.created_at DESC LIMIT 200"
            ),
            &[],
        )
        .await?;
    tx.commit().await?;
    Ok(json!({"drafts": rows.iter().map(|r| r.get::<_, Value>(0)).collect::<Vec<_>>()}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviseBody {
    expected_digest: String,
    trigger: String,
    instructions: String,
}

/// Owner edit: a new immutable draft version with a new digest.
pub async fn revise(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    let b: ReviseBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let (trigger, instructions) = (b.trigger.trim(), b.instructions.trim());
    if trigger.is_empty() || instructions.is_empty() || instructions.chars().count() > 20_000 {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    require_owner(&tx, actor).await?;
    let doc = locked_draft(&tx, id).await?;
    check_pending(&doc, &b.expected_digest)?;
    let key = doc["key"].as_str().unwrap_or_default();
    let project = project_id(&tx, id).await?;
    tx.execute(
        "INSERT INTO skill_draft_version(draft_id, number, trigger, instructions, digest, editor_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
        &[
            &id,
            &(doc["current"]["number"].as_i64().unwrap_or(0) as i32 + 1),
            &trigger,
            &instructions,
            &draft_digest(key, trigger, instructions, project.as_deref()),
            &actor.id,
        ],
    )
    .await?;
    let doc = draft_doc(&tx, id).await?;
    tx.commit().await?;
    Ok(json!({ "draft": doc }))
}

async fn locked_draft(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    tx.query_opt(
        "SELECT 1 FROM skill_draft d JOIN local_workspace w ON w.id = d.workspace_id
         WHERE d.id = $1 FOR UPDATE",
        &[&id],
    )
    .await?
    .ok_or_else(missing)?;
    draft_doc(tx, id).await
}

async fn project_id(tx: &Transaction<'_>, id: &str) -> Result<Option<String>> {
    Ok(tx
        .query_one(
            "SELECT project_id::text FROM skill_draft WHERE id = $1",
            &[&id],
        )
        .await?
        .get(0))
}

fn check_pending(doc: &Value, expected: &str) -> Result<()> {
    if doc["state"] != "pending" {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "not_pending", "draft": doc}),
        ));
    }
    if doc["current"]["digest"] != expected {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "stale_draft", "draft": doc}),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewBody {
    expected_digest: String,
    verdict: String,
}

/// Approve the exact displayed draft (publishing a pinned version) or dismiss it.
pub async fn review(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    let b: ReviewBody = serde_json::from_value(body).map_err(|_| invalid())?;
    if !["approve", "dismiss"].contains(&b.verdict.as_str()) {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = c.transaction().await?;
    require_owner(&tx, actor).await?;
    let doc = locked_draft(&tx, id).await?;
    check_pending(&doc, &b.expected_digest)?;
    if b.verdict == "dismiss" {
        tx.execute(
            "UPDATE skill_draft SET state='dismissed', reviewed_by=$2,
                 reviewed_at=clock_timestamp() WHERE id=$1",
            &[&id, &actor.id],
        )
        .await?;
        let doc = draft_doc(&tx, id).await?;
        tx.commit().await?;
        return Ok(json!({ "draft": doc }));
    }
    let key = doc["key"].as_str().unwrap_or_default().to_owned();
    let cur = &doc["current"];
    let project = project_id(&tx, id).await?;
    // The binding must still be at the draft's base, or the approval is stale.
    let bound: Option<String> = tx
        .query_opt(
            "SELECT b.skill_version_id FROM skill_binding b
             JOIN local_workspace w ON w.id = b.workspace_id WHERE b.key = $1 FOR UPDATE",
            &[&key],
        )
        .await?
        .map(|r| r.get(0));
    if bound.as_deref() != doc["baseSkillVersionId"].as_str() {
        return Err(fail(StatusCode::CONFLICT, "stale_base"));
    }
    let version: String = tx
        .query_one(
            "INSERT INTO skill_version(workspace_id, key, revision, trigger, instructions, digest,
                 source_ref)
             SELECT w.id, $1, coalesce((SELECT max(revision) FROM skill_version s
                 WHERE s.workspace_id = w.id AND s.key = $1), 0) + 1, $2, $3, $4, $5
             FROM local_workspace w RETURNING id",
            &[
                &key,
                &cur["trigger"].as_str().unwrap_or_default(),
                &cur["instructions"].as_str().unwrap_or_default(),
                &cur["digest"].as_str().unwrap_or_default(),
                &format!("draft:{id}"),
            ],
        )
        .await?
        .get(0);
    tx.execute(
        "INSERT INTO skill_binding(workspace_id, key, project_id, skill_version_id, updated_by)
         SELECT id, $1, $2::text::uuid, $3, $4 FROM local_workspace
         ON CONFLICT (workspace_id, key) DO UPDATE SET project_id = EXCLUDED.project_id,
             skill_version_id = EXCLUDED.skill_version_id, updated_by = EXCLUDED.updated_by,
             updated_at = clock_timestamp()",
        &[&key, &project, &version, &actor.id],
    )
    .await?;
    tx.execute(
        "UPDATE skill_draft SET state='approved', reviewed_by=$2, reviewed_at=clock_timestamp(),
             published_skill_version_id=$3 WHERE id=$1",
        &[&id, &actor.id, &version],
    )
    .await?;
    let doc = draft_doc(&tx, id).await?;
    tx.commit().await?;
    Ok(json!({ "draft": doc, "skillVersionId": version }))
}

/// Active skills that apply to an issue's project and match the task trigger.
pub async fn applicable(
    tx: &Transaction<'_>,
    issue_id: &str,
    task: &str,
) -> Result<Vec<(String, String, String, String)>> {
    let rows = tx
        .query(
            "SELECT v.id, v.key, v.trigger, v.instructions, v.digest FROM skill_binding b
             JOIN skill_version v ON v.id = b.skill_version_id
             JOIN local_workspace w ON w.id = b.workspace_id
             JOIN issue i ON i.id = $1
             WHERE b.project_id IS NULL OR b.project_id = i.project_id
             ORDER BY b.key",
            &[&issue_id],
        )
        .await?;
    Ok(rows
        .into_iter()
        .filter(|r| {
            let t = r.get::<_, String>(2).to_lowercase();
            task.contains(&t) || t.contains(task)
        })
        .map(|r| (r.get(0), r.get(1), r.get(3), r.get(4)))
        .collect())
}

fn who(a: Option<Extension<auth::Actor>>) -> auth::Actor {
    a.map_or_else(auth::Actor::owner, |Extension(a)| a)
}

fn json_body(body: std::result::Result<Json<Value>, JsonRejection>) -> Result<Value> {
    body.map(|Json(v)| v).map_err(|_| invalid())
}

pub fn routes() -> Router {
    Router::new()
        .route(
            "/api/skills/drafts",
            get(|a: Option<Extension<auth::Actor>>| async move {
                list_drafts(&who(a)).await.map(Json)
            })
            .post(|a: Option<Extension<auth::Actor>>, b| async move {
                propose(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/skills/drafts/{id}/revise",
            post(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>, b| async move {
                    revise(&who(a), &id, json_body(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/skills/drafts/{id}/review",
            post(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>, b| async move {
                    review(&who(a), &id, json_body(b)?).await.map(Json)
                },
            ),
        )
}
