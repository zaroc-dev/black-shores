use crate::{
    api::{Error, Result, database, forbidden, invalid, missing},
    epics, fake, projects, scopes, worker,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

fn deserialize_some<'de, T, D>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Create {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        acceptance_criteria: String,
        priority: Option<String>,
        parent_id: Option<String>,
        #[serde(default, deserialize_with = "deserialize_some")]
        epic_id: Option<Option<String>>,
    },
    Priority {
        priority: String,
    },
    Move {
        status: String,
        next_sibling_id: Option<String>,
        action: String,
        scope_id: String,
        reason: Option<String>,
    },
    Assign {
        profile_id: String,
        scope_id: String,
    },
    Reviews {
        revision_id: String,
        verdict: String,
        #[serde(default)]
        feedback: String,
    },
    Complete {},
    Finish {
        run_id: String,
    },
}

pub(crate) fn conflict(name: &str) -> Error {
    Error(StatusCode::CONFLICT, json!({"error":name}))
}

fn priority(value: &str) -> Result<&str> {
    match value {
        "none" | "low" | "medium" | "high" | "urgent" => Ok(value),
        _ => Err(invalid()),
    }
}

pub(crate) fn check_version(actual: i32, expected: i64) -> Result<()> {
    if i64::from(actual) != expected {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error":"stale_version","currentVersion":actual}),
        ));
    }
    Ok(())
}

// One owner and one workspace. Serialize receipt lookup, issue changes, sibling
// positioning and worker submissions on this row, including across processes.
pub async fn submit(actor: &str, op: &str, target: &str, mut body: Value) -> Result<Value> {
    // Only the deterministic fixture worker finishes runs; every public command is the
    // owner's. The caller derives the actor from authenticated context.
    if (op == "finish") != (actor == "specialist") || !matches!(actor, "owner" | "specialist") {
        return Err(forbidden());
    }
    let mut client = database().await?;
    let tx = client.transaction().await?;
    tx.query_opt(
        "SELECT
            FROM actor a
            JOIN local_workspace w ON a.workspace_id=w.id
            WHERE a.id='owner' AND disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(forbidden)?;
    if actor == "specialist" {
        eligible(&tx).await?;
    }
    let request = json!([target, body]).to_string();
    let original = body.clone();
    let fields = body.as_object_mut().ok_or_else(invalid)?;
    let key = fields
        .remove("idempotencyKey")
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|k| !k.trim().is_empty() && k.len() <= 200)
        .ok_or_else(invalid)?;
    let expected = fields
        .remove("expectedVersion")
        .and_then(|v| v.as_i64())
        .ok_or_else(invalid)?;
    if let Some(row) = tx
        .query_opt(
            "SELECT result,request_digest=sha256(convert_to($4,'UTF8'))
            FROM command_receipt
            WHERE workspace_id=(SELECT id
            FROM local_workspace) AND actor_id=$1 AND operation=$2 AND idempotency_key=$3",
            &[&actor, &op, &key, &request],
        )
        .await?
    {
        return if row.get(1) {
            Ok(row.get(0))
        } else {
            Err(conflict("idempotency_conflict"))
        };
    }
    let result: Value = if op.starts_with("project.") {
        projects::execute(&tx, op, target, actor, &key, expected, &original, body).await?
    } else if op.starts_with("epic.") || op == "issue.epic" {
        epics::execute(&tx, op, target, actor, &key, expected, &original, body).await?
    } else if op == "issue.update" || op == "issue.dependencies" {
        scopes::execute(&tx, op, target, actor, &key, expected, body).await?
    } else {
        let cmd: Command = serde_json::from_value(json!({(op):body})).map_err(|_| invalid())?;
        let (id, kind) = match cmd {
            Command::Create {
                title,
                description,
                acceptance_criteria,
                priority: level,
                parent_id,
                epic_id,
            } => {
                if target.len() > 200 {
                    return Err(invalid());
                }
                let p = tx
                    .query_opt(
                        "SELECT p.id::text, p.version, p.archived_at IS NOT NULL
                        FROM project p
                        JOIN local_workspace w ON p.workspace_id=w.id
                        WHERE key=$1",
                        &[&target],
                    )
                    .await?
                    .ok_or_else(missing)?;
                let project_id: String = p.get(0);
                let project_version: i32 = p.get(1);
                let archived: bool = p.get(2);
                check_version(project_version, expected)?;
                if archived {
                    return Err(conflict("archived_project"));
                }
                let trimmed_title = projects::validate_name(&title)?;
                projects::validate_description(&description)?;
                projects::validate_description(&acceptance_criteria)?;
                let stored_epic_id: Option<&str> = if let Some(parent) = &parent_id {
                    if parent.len() > 200 {
                        return Err(invalid());
                    }
                    let parent_row = tx
                        .query_opt(
                            "SELECT i.epic_id
                             FROM issue i
                             WHERE i.id=$1 AND i.project_id=$2::text::uuid
                               AND i.parent_id IS NULL
                               AND i.status NOT IN ('done','cancelled')",
                            &[parent, &project_id],
                        )
                        .await?
                        .ok_or_else(invalid)?;
                    let root_epic_id: Option<String> = parent_row.get(0);
                    match &epic_id {
                        None => {}
                        Some(None) if root_epic_id.is_some() => return Err(invalid()),
                        Some(Some(eid))
                            if eid.len() > 200 || root_epic_id.as_deref() != Some(eid.as_str()) =>
                        {
                            return Err(invalid());
                        }
                        Some(_) => {}
                    }
                    None
                } else if let Some(Some(eid)) = &epic_id {
                    if eid.len() > 200 {
                        return Err(invalid());
                    }
                    tx.query_opt(
                        "SELECT 1 FROM epic WHERE id=$1 AND project_id=$2::text::uuid",
                        &[eid, &project_id],
                    )
                    .await?
                    .ok_or_else(invalid)?;
                    Some(eid.as_str())
                } else {
                    None
                };
                let level = priority(level.as_deref().unwrap_or("none"))?;
                let id: String = tx
                    .query_one(
                        "WITH p AS (
                        UPDATE project SET next_issue_number=next_issue_number+1, version=version+1
                        WHERE key=$1 AND workspace_id=(SELECT id FROM local_workspace)
                        RETURNING id,next_issue_number-1 AS num
                     )
                     INSERT INTO issue(project_id,number,title,parent_id,epic_id,priority,position)
                     SELECT p.id,p.num,$2,$3,$4,$5,
                            coalesce((SELECT max(position) FROM issue WHERE project_id=p.id),0)+1
                     FROM p RETURNING id",
                        &[&target, &trimmed_title, &parent_id, &stored_epic_id, &level],
                    )
                    .await?
                    .get(0);
                tx.query_one(
                    "SELECT add_scope($1,$2,$3)",
                    &[&id, &description, &acceptance_criteria],
                )
                .await?;
                projects::record_planning_event(
                    &tx,
                    "project",
                    &project_id,
                    project_version + 1,
                    actor,
                    "project.issue_created",
                    &original,
                    &key,
                )
                .await?;
                (id, "issue.created")
            }
            other => {
                let issue: Value = tx
                    .query_opt("SELECT doc FROM issue_json WHERE id=$1", &[&target])
                    .await?
                    .ok_or_else(missing)?
                    .get(0);
                check_version(issue["version"].as_i64().unwrap() as i32, expected)?;
                let kind = apply(&tx, target, &issue, other).await?;
                tx.execute("UPDATE issue SET version=version+1 WHERE id=$1", &[&target])
                    .await?;
                (target.to_owned(), kind)
            }
        };
        let result: Value = tx
            .query_one(
                "SELECT jsonb_build_object('issue',doc) FROM issue_json WHERE id=$1",
                &[&id],
            )
            .await?
            .get(0);
        tx.execute(
            "INSERT INTO
                domain_event(workspace_id,issue_id,version,actor_id,kind,payload,correlation_id)
                SELECT w.id,i.id,i.version,$2,$3,$4,$5
                FROM local_workspace w,issue i
                WHERE i.id=$1",
            &[&id, &actor, &kind, &body, &key],
        )
        .await?;
        result
    };
    tx.execute(
        "INSERT INTO
            command_receipt(workspace_id,actor_id,operation,idempotency_key,request_digest,result)
            SELECT id,$1,$2,$3,sha256(convert_to($4,'UTF8')),$5
            FROM local_workspace",
        &[&actor, &op, &key, &request, &result],
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

async fn eligible(tx: &Transaction<'_>) -> Result<()> {
    tx.query_opt(
        "SELECT FROM actor WHERE id='specialist' AND disabled_at IS NULL FOR SHARE",
        &[],
    )
    .await?
    .ok_or_else(forbidden)?;
    Ok(())
}

async fn apply(
    tx: &Transaction<'_>,
    id: &str,
    issue: &Value,
    cmd: Command,
) -> Result<&'static str> {
    let status = issue["status"].as_str().unwrap();
    if matches!(
        cmd,
        Command::Priority { .. } | Command::Move { .. } | Command::Assign { .. }
    ) && projects::issue_project_archived(tx, id).await?
    {
        return Err(conflict("archived_project"));
    }
    if issue["activeRun"] == true
        && !matches!(cmd, Command::Finish { .. } | Command::Priority { .. })
    {
        return Err(conflict("active_run"));
    }
    match cmd {
        Command::Priority { priority: level } => {
            tx.execute(
                "UPDATE issue SET priority=$2 WHERE id=$1",
                &[&id, &priority(&level)?],
            )
            .await?;
            Ok("issue.prioritized")
        }
        Command::Move {
            status: dest,
            next_sibling_id,
            action,
            scope_id,
            reason,
        } => {
            if issue["scopeId"] != scope_id {
                return Err(conflict("stale_scope"));
            }
            let blocked = match (status, action.as_str(), dest.as_str()) {
                (a, "reorder", b) if a == b => issue["blockedReason"].as_str(),
                ("backlog", "authorize", "todo")
                | ("todo", "withdraw", "backlog")
                | ("blocked", "resolve", "todo")
                | ("done" | "cancelled", "reopen", "backlog") => None,
                ("todo", "block", "blocked") => Some(
                    reason
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(invalid)?,
                ),
                (s, "cancel", "cancelled") if !matches!(s, "done" | "cancelled") => None,
                _ => return Err(conflict("invalid_transition")),
            };
            if matches!(action.as_str(), "authorize" | "resolve") {
                scopes::ensure_dependencies_done(tx, id).await?;
            }
            if matches!(action.as_str(), "withdraw" | "cancel") {
                worker::cancel_queued(tx, id, &action).await?;
            }
            let changed = tx
                .execute(
                    "WITH siblings AS (
                        SELECT s.id,s.position FROM issue i JOIN issue s
                          ON s.project_id=i.project_id
                         AND s.parent_id IS NOT DISTINCT FROM i.parent_id
                        WHERE i.id=$1 AND s.id<>i.id AND s.status=$2
                     ), anchor AS (
                        SELECT position AS pos FROM siblings WHERE id=$3
                        UNION ALL SELECT NULL::numeric WHERE $3 IS NULL
                     )
                     UPDATE issue SET status=$2,blocked_reason=$4,
                        position=CASE WHEN pos IS NULL
                          THEN coalesce((SELECT max(position) FROM siblings),0)+1
                          ELSE (pos+coalesce(
                             (SELECT max(position) FROM siblings WHERE position<pos),pos-2
                          ))*0.5 END
                     FROM anchor WHERE issue.id=$1",
                    &[&id, &dest, &next_sibling_id, &blocked],
                )
                .await?;
            if changed == 0 {
                return Err(conflict("invalid_anchor"));
            }
            Ok("issue.moved")
        }
        Command::Assign {
            profile_id,
            scope_id,
        } => {
            if issue["scopeId"] != scope_id {
                return Err(conflict("stale_scope"));
            }
            if profile_id.trim().is_empty() || profile_id.len() > 200 {
                return Err(invalid());
            }
            if !matches!(status, "todo" | "backlog") {
                return Err(conflict("invalid_transition"));
            }
            assign_profile(tx, id, &profile_id, None, issue["title"].as_str().unwrap()).await?;
            Ok("assignment.started")
        }
        Command::Reviews {
            revision_id,
            verdict,
            feedback,
        } => {
            if !matches!(
                verdict.as_str(),
                "feedback" | "accept" | "reject" | "request_changes"
            ) || (verdict != "accept" && feedback.trim().is_empty())
            {
                return Err(invalid());
            }
            let row = tx
                .query_opt(
                    "SELECT a.current_revision_id, asg.scope_id, i.current_scope_id
                    FROM artifact a
                    JOIN issue i ON i.id=a.issue_id
                    JOIN revision r ON r.artifact_id=a.id
                    JOIN run rn ON rn.id=r.run_id AND rn.issue_id=r.issue_id
                    JOIN assignment asg ON asg.id=rn.assignment_id AND asg.issue_id=rn.issue_id
                    WHERE a.issue_id=$1 AND r.id=$2",
                    &[&id, &revision_id],
                )
                .await?
                .ok_or_else(missing)?;
            let head: String = row.get(0);
            let rev_scope_id: String = row.get(1);
            let current_scope_id: String = row.get(2);
            if head != revision_id {
                return Err(Error(
                    StatusCode::CONFLICT,
                    json!({"error":"stale_revision","revisionId":revision_id,"currentRevisionId":head}),
                ));
            }
            if rev_scope_id != current_scope_id {
                return Err(conflict("stale_scope"));
            }
            if status != "in_review" {
                return Err(conflict("invalid_transition"));
            }
            let (kind, follow) = match verdict.as_str() {
                "feedback" => ("revision.feedback", None),
                "accept" => ("revision.accepted", None),
                "reject" => ("revision.rejected", None),
                "request_changes" => {
                    if projects::issue_project_archived(tx, id).await? {
                        return Err(conflict("archived_project"));
                    }
                    // The follow-up goes to the specialist that produced this issue's work.
                    let profile: String = tx
                        .query_one(
                            "SELECT coalesce(assignee_profile_id, 'fake') FROM issue WHERE id = $1",
                            &[&id],
                        )
                        .await?
                        .get(0);
                    (
                        "revision.changes_requested",
                        Some(
                            assign_profile(tx, id, &profile, Some(&revision_id), &feedback).await?,
                        ),
                    )
                }
                _ => return Err(invalid()),
            };
            tx.execute(
                "INSERT INTO review(revision_id,actor_id,verdict,feedback,followup_assignment_id)
                 VALUES ($1,'owner',$2,$3,$4)",
                &[&revision_id, &verdict, &feedback, &follow],
            )
            .await?;
            Ok(kind)
        }
        Command::Complete {} => {
            if status != "in_review" {
                return Err(conflict("completion_blocked"));
            }
            scopes::ensure_dependencies_done(tx, id).await?;
            scopes::ensure_required_artifacts_current_scope(tx, id).await?;
            if tx
                .execute(
                    "UPDATE issue SET status='done',position=(SELECT max(position)+1 FROM issue)
                     WHERE id=$1 AND blocked_reason IS NULL
                     AND NOT EXISTS (
                        SELECT FROM issue WHERE parent_id=$1 AND status NOT IN ('done','cancelled')
                     )
                     AND NOT EXISTS (
                        SELECT FROM issue_dependency d
                        JOIN issue req ON req.id=d.requires_issue_id AND req.project_id=d.project_id
                        WHERE d.issue_id=$1 AND req.status<>'done'
                     )
                     AND EXISTS (SELECT FROM artifact WHERE issue_id=$1)
                     AND NOT EXISTS (
                        SELECT FROM artifact a
                        JOIN revision r ON r.id=a.current_revision_id AND r.artifact_id=a.id
                        JOIN run rn ON rn.id=r.run_id AND rn.issue_id=r.issue_id
                        JOIN assignment asg ON asg.id=rn.assignment_id AND asg.issue_id=rn.issue_id
                        WHERE a.issue_id=$1 AND a.required
                        AND (
                            asg.scope_id IS DISTINCT FROM issue.current_scope_id
                            OR (SELECT verdict FROM review
                                WHERE revision_id=a.current_revision_id AND verdict<>'feedback'
                                ORDER BY id DESC LIMIT 1) IS DISTINCT FROM 'accept'
                        )
                     )",
                    &[&id],
                )
                .await?
                == 0
            {
                return Err(conflict("completion_blocked"));
            }
            Ok("issue.completed")
        }
        Command::Finish { run_id } => {
            fake::finish(tx, id, &run_id).await?;
            Ok("revision.submitted")
        }
        Command::Create { .. } => unreachable!(),
    }
}

async fn assign_profile(
    tx: &Transaction<'_>,
    id: &str,
    profile_id: &str,
    base: Option<&str>,
    instructions: &str,
) -> Result<String> {
    if projects::issue_project_archived(tx, id).await? {
        return Err(conflict("archived_project"));
    }
    scopes::ensure_dependencies_done(tx, id).await?;

    let prof_row = tx
        .query_opt(
            "SELECT p.version, p.current_version_id, p.origin, p.temporary_issue_id,
                    a.disabled_at IS NOT NULL,
                    jsonb_build_object(
                        'profileId', p.id,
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
             FROM profile p
             JOIN local_workspace w ON w.id = p.workspace_id
             JOIN actor a ON a.workspace_id = p.workspace_id AND a.id = p.specialist_actor_id
             JOIN profile_version pv ON pv.profile_id = p.id AND pv.id = p.current_version_id
             WHERE p.id = $1 AND a.kind = 'specialist'
             FOR SHARE OF a",
            &[&profile_id],
        )
        .await?
        .ok_or_else(invalid)?;

    let prof_version: i32 = prof_row.get(0);
    let prof_version_id: String = prof_row.get(1);
    let origin: String = prof_row.get(2);
    let temp_issue_id: Option<String> = prof_row.get(3);
    let disabled: bool = prof_row.get(4);
    let snapshot: Value = prof_row.get(5);

    if disabled {
        return Err(forbidden());
    }
    if origin == "temporary"
        && let Some(bound_issue) = temp_issue_id
        && bound_issue != id
    {
        return Err(conflict("invalid_transition"));
    }

    let assignment: String = tx
        .query_one(
            "INSERT INTO assignment(
                 issue_id, scope_id, profile_id, profile_version, profile_version_id,
                 config_snapshot, requested_by, base_revision_id, instructions
             )
             SELECT i.id, i.current_scope_id, $2, $3, $4, $5, 'owner', $6, $7
             FROM issue i WHERE i.id = $1 RETURNING id",
            &[
                &id,
                &profile_id,
                &prof_version,
                &prof_version_id,
                &snapshot,
                &base,
                &instructions,
            ],
        )
        .await?
        .get(0);

    if profile_id == "fake" {
        worker::cancel_queued(tx, id, "superseded").await?;
        tx.execute(
            "INSERT INTO run(issue_id,assignment_id) VALUES ($1,$2)",
            &[&id, &assignment],
        )
        .await?;
        tx.execute(
            "UPDATE issue SET status='in_progress',assignee_profile_id=$2,position=(SELECT
                max(position)+1
                FROM issue)
                WHERE id=$1",
            &[&id, &profile_id],
        )
        .await?;
    } else {
        // Other profiles queue a run with a pinned manifest for a leased worker. Nothing
        // executes until an eligible worker claims it.
        worker::enqueue(tx, id, &assignment).await?;
        tx.execute(
            "UPDATE issue
             SET status = CASE WHEN status IN ('backlog', 'in_review') THEN 'todo' ELSE status END,
                 assignee_profile_id = $2
             WHERE id = $1",
            &[&id, &profile_id],
        )
        .await?;
    }
    Ok(assignment)
}
