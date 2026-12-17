use crate::{
    api::{Result, invalid, missing},
    commands::{check_version, conflict},
    projects::{validate_description, validate_name},
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateIssue {
    scope_id: String,
    title: String,
    description: String,
    acceptance_criteria: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetDependencies {
    scope_id: String,
    requires_issue_ids: Vec<String>,
}

fn validate_id(id: &str) -> Result<()> {
    if id.trim().is_empty() || id.len() > 200 {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) async fn ensure_dependencies_done(tx: &Transaction<'_>, issue_id: &str) -> Result<()> {
    if tx
        .query_opt(
            "SELECT 1
             FROM issue_dependency d
             JOIN issue req ON req.id = d.requires_issue_id AND req.project_id = d.project_id
             WHERE d.issue_id = $1 AND req.status <> 'done'
             LIMIT 1",
            &[&issue_id],
        )
        .await?
        .is_some()
    {
        return Err(conflict("dependency_blocked"));
    }
    Ok(())
}

pub(crate) async fn ensure_required_artifacts_current_scope(
    tx: &Transaction<'_>,
    issue_id: &str,
) -> Result<()> {
    if tx
        .query_opt(
            "SELECT 1
             FROM artifact a
             JOIN issue i ON i.id = a.issue_id
             JOIN revision r ON r.id = a.current_revision_id AND r.artifact_id = a.id
             JOIN run rn ON rn.id = r.run_id AND rn.issue_id = r.issue_id
             JOIN assignment asg ON asg.id = rn.assignment_id AND asg.issue_id = rn.issue_id
             WHERE a.issue_id = $1 AND a.required
               AND asg.scope_id IS DISTINCT FROM i.current_scope_id
             LIMIT 1",
            &[&issue_id],
        )
        .await?
        .is_some()
    {
        return Err(conflict("stale_scope"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn execute(
    tx: &Transaction<'_>,
    op: &str,
    target: &str,
    actor: &str,
    idempotency_key: &str,
    expected: i64,
    body: Value,
) -> Result<Value> {
    if target.len() > 200 {
        return Err(invalid());
    }
    match op {
        "issue.update" => {
            let cmd: UpdateIssue = serde_json::from_value(body.clone()).map_err(|_| invalid())?;
            validate_id(&cmd.scope_id)?;
            let trimmed_title = validate_name(&cmd.title)?;
            validate_description(&cmd.description)?;
            validate_description(&cmd.acceptance_criteria)?;

            let row = tx
                .query_opt(
                    "SELECT i.version, i.current_scope_id, i.title,
                            s.number, s.description, s.acceptance_criteria,
                            p.archived_at IS NOT NULL,
                            EXISTS(SELECT 1 FROM run r WHERE r.issue_id = i.id AND r.state = 'running')
                     FROM issue i
                     JOIN project p ON p.id = i.project_id
                     JOIN local_workspace w ON p.workspace_id = w.id
                     JOIN scope_version s ON s.id = i.current_scope_id AND s.issue_id = i.id
                     WHERE i.id = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let version: i32 = row.get(0);
            let current_scope_id: String = row.get(1);
            let stored_title: String = row.get(2);
            let current_scope_number: i32 = row.get(3);
            let stored_description: String = row.get(4);
            let stored_criteria: String = row.get(5);
            let archived: bool = row.get(6);
            let active_run: bool = row.get(7);

            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            if active_run {
                return Err(conflict("active_run"));
            }
            if current_scope_id != cmd.scope_id {
                return Err(conflict("stale_scope"));
            }

            let material = trimmed_title != stored_title
                || cmd.description != stored_description
                || cmd.acceptance_criteria != stored_criteria;

            if material {
                let new_scope_id: String = tx
                    .query_one(
                        "INSERT INTO scope_version(
                             id, issue_id, number, title, description, acceptance_criteria, author_id, digest
                         )
                         VALUES (
                             gen_random_uuid()::text, $1, $2, $3, $4, $5, $6,
                             sha256(convert_to(jsonb_build_array($3::text, $4::text, $5::text)::text, 'UTF8'))
                         )
                         RETURNING id",
                        &[
                            &target,
                            &(current_scope_number + 1),
                            &trimmed_title,
                            &cmd.description,
                            &cmd.acceptance_criteria,
                            &actor,
                        ],
                    )
                    .await?
                    .get(0);
                tx.execute(
                    "UPDATE issue
                     SET title = $2, current_scope_id = $3, status = 'backlog',
                         blocked_reason = NULL, version = version + 1
                     WHERE id = $1",
                    &[&target, &trimmed_title, &new_scope_id],
                )
                .await?;
            } else {
                tx.execute(
                    "UPDATE issue
                     SET status = 'backlog', blocked_reason = NULL, version = version + 1
                     WHERE id = $1",
                    &[&target],
                )
                .await?;
            }

            tx.execute(
                "INSERT INTO domain_event(
                     workspace_id, issue_id, version, actor_id, kind, payload, correlation_id
                 )
                 SELECT w.id, i.id, i.version, $2, 'issue.updated', $3, $4
                 FROM local_workspace w, issue i
                 WHERE i.id = $1",
                &[&target, &actor, &body, &idempotency_key],
            )
            .await?;

            let result: Value = tx
                .query_one(
                    "SELECT jsonb_build_object('issue', doc) FROM issue_json WHERE id = $1",
                    &[&target],
                )
                .await?
                .get(0);
            Ok(result)
        }
        "issue.dependencies" => {
            let cmd: SetDependencies =
                serde_json::from_value(body.clone()).map_err(|_| invalid())?;
            validate_id(&cmd.scope_id)?;
            if cmd.requires_issue_ids.len() > 100 {
                return Err(invalid());
            }
            let mut seen = HashSet::with_capacity(cmd.requires_issue_ids.len());
            for req_id in &cmd.requires_issue_ids {
                validate_id(req_id)?;
                if req_id == target || !seen.insert(req_id.as_str()) {
                    return Err(invalid());
                }
            }

            let row = tx
                .query_opt(
                    "SELECT i.project_id::text, i.version, i.current_scope_id,
                            p.archived_at IS NOT NULL,
                            EXISTS(SELECT 1 FROM run r WHERE r.issue_id = i.id AND r.state = 'running')
                     FROM issue i
                     JOIN project p ON p.id = i.project_id
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE i.id = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let project_id: String = row.get(0);
            let version: i32 = row.get(1);
            let current_scope_id: String = row.get(2);
            let archived: bool = row.get(3);
            let active_run: bool = row.get(4);

            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            if active_run {
                return Err(conflict("active_run"));
            }
            if current_scope_id != cmd.scope_id {
                return Err(conflict("stale_scope"));
            }

            if !cmd.requires_issue_ids.is_empty() {
                let matched: i64 = tx
                    .query_one(
                        "SELECT count(*) FROM issue
                         WHERE project_id = $1::text::uuid AND id = ANY($2::text[])",
                        &[&project_id, &cmd.requires_issue_ids],
                    )
                    .await?
                    .get(0);
                if matched != cmd.requires_issue_ids.len() as i64 {
                    return Err(invalid());
                }

                if tx
                    .query_opt(
                        "WITH RECURSIVE edges(src, dst) AS (
                             SELECT d.issue_id, d.requires_issue_id
                             FROM issue_dependency d
                             WHERE d.project_id = $1::text::uuid AND d.issue_id <> $2
                             UNION ALL
                             SELECT i.parent_id, i.id
                             FROM issue i
                             WHERE i.project_id = $1::text::uuid AND i.parent_id IS NOT NULL
                         ),
                         reach(node) AS (
                             SELECT unnest($3::text[])
                             UNION
                             SELECT e.dst
                             FROM reach r
                             JOIN edges e ON e.src = r.node
                         )
                         SELECT 1 FROM reach WHERE node = $2 LIMIT 1",
                        &[&project_id, &target, &cmd.requires_issue_ids],
                    )
                    .await?
                    .is_some()
                {
                    return Err(conflict("dependency_cycle"));
                }
            }

            tx.execute(
                "DELETE FROM issue_dependency WHERE issue_id = $1",
                &[&target],
            )
            .await?;
            if !cmd.requires_issue_ids.is_empty() {
                tx.execute(
                    "INSERT INTO issue_dependency(project_id, issue_id, requires_issue_id)
                     SELECT $1::text::uuid, $2, req_id
                     FROM unnest($3::text[]) AS req_id",
                    &[&project_id, &target, &cmd.requires_issue_ids],
                )
                .await?;
            }

            tx.execute(
                "UPDATE issue
                 SET status = 'backlog', blocked_reason = NULL, version = version + 1
                 WHERE id = $1",
                &[&target],
            )
            .await?;
            tx.execute(
                "INSERT INTO domain_event(
                     workspace_id, issue_id, version, actor_id, kind, payload, correlation_id
                 )
                 SELECT w.id, i.id, i.version, $2, 'issue.dependencies_updated', $3, $4
                 FROM local_workspace w, issue i
                 WHERE i.id = $1",
                &[&target, &actor, &body, &idempotency_key],
            )
            .await?;

            let result: Value = tx
                .query_one(
                    "SELECT jsonb_build_object('issue', doc) FROM issue_json WHERE id = $1",
                    &[&target],
                )
                .await?
                .get(0);
            Ok(result)
        }
        _ => Err(invalid()),
    }
}
