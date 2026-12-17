use crate::{
    api::{Result, invalid, missing},
    commands::{check_version, conflict},
    projects::{record_planning_event, validate_description, validate_name},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateEpic {
    title: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateEpic {
    title: String,
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyBody {}

#[derive(Deserialize)]
struct NullableString(Option<String>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetIssueEpic {
    epic_id: NullableString,
}

#[allow(clippy::too_many_arguments)]
pub async fn execute(
    tx: &Transaction<'_>,
    op: &str,
    target: &str,
    actor: &str,
    idempotency_key: &str,
    expected: i64,
    original: &Value,
    body: Value,
) -> Result<Value> {
    if target.len() > 200 {
        return Err(invalid());
    }
    match op {
        "epic.create" => {
            let cmd: CreateEpic = serde_json::from_value(body).map_err(|_| invalid())?;
            let title = validate_name(&cmd.title)?;
            validate_description(&cmd.description)?;
            let row = tx
                .query_opt(
                    "SELECT p.id::text, p.version, p.archived_at IS NOT NULL
                     FROM project p
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE p.key = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let project_id: String = row.get(0);
            let project_version: i32 = row.get(1);
            let archived: bool = row.get(2);
            check_version(project_version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            tx.execute(
                "UPDATE project SET version = version + 1 WHERE id = $1::text::uuid",
                &[&project_id],
            )
            .await?;
            let epic_row = tx
                .query_one(
                    "INSERT INTO epic(project_id, title, description, position)
                     VALUES (
                         $1::text::uuid,
                         $2,
                         $3,
                         coalesce((SELECT max(position) FROM epic WHERE project_id = $1::text::uuid), 0) + 1
                     )
                     RETURNING id, version",
                    &[&project_id, &title, &cmd.description],
                )
                .await?;
            let epic_id: String = epic_row.get(0);
            let epic_version: i32 = epic_row.get(1);
            record_planning_event(
                tx,
                "project",
                &project_id,
                project_version + 1,
                actor,
                "project.epic_created",
                original,
                idempotency_key,
            )
            .await?;
            record_planning_event(
                tx,
                "epic",
                &epic_id,
                epic_version,
                actor,
                "epic.created",
                original,
                idempotency_key,
            )
            .await?;
            let result: Value = tx
                .query_one(
                    "SELECT jsonb_build_object(
                         'epic', (SELECT doc FROM epic_json WHERE id = $1),
                         'project', (SELECT doc FROM project_json WHERE id = $2::text::uuid)
                     )",
                    &[&epic_id, &project_id],
                )
                .await?
                .get(0);
            Ok(result)
        }
        "epic.update" => {
            let cmd: UpdateEpic = serde_json::from_value(body).map_err(|_| invalid())?;
            let title = validate_name(&cmd.title)?;
            validate_description(&cmd.description)?;
            let row = tx
                .query_opt(
                    "SELECT e.version, p.archived_at IS NOT NULL
                     FROM epic e
                     JOIN project p ON p.id = e.project_id
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE e.id = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let version: i32 = row.get(0);
            let archived: bool = row.get(1);
            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            tx.execute(
                "UPDATE epic SET title = $2, description = $3, version = version + 1
                 WHERE id = $1",
                &[&target, &title, &cmd.description],
            )
            .await?;
            record_planning_event(
                tx,
                "epic",
                target,
                version + 1,
                actor,
                "epic.updated",
                original,
                idempotency_key,
            )
            .await?;
            let result: Value = tx
                .query_one(
                    "SELECT jsonb_build_object('epic', doc) FROM epic_json WHERE id = $1",
                    &[&target],
                )
                .await?
                .get(0);
            Ok(result)
        }
        "epic.delete" => {
            let _: EmptyBody = serde_json::from_value(body).map_err(|_| invalid())?;
            let row = tx
                .query_opt(
                    "SELECT e.project_id::text, e.version, p.archived_at IS NOT NULL
                     FROM epic e
                     JOIN project p ON p.id = e.project_id
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE e.id = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let project_id: String = row.get(0);
            let version: i32 = row.get(1);
            let archived: bool = row.get(2);
            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            if tx
                .query_opt(
                    "SELECT 1 FROM issue
                     WHERE project_id = $1::text::uuid AND epic_id = $2
                     LIMIT 1",
                    &[&project_id, &target],
                )
                .await?
                .is_some()
            {
                return Err(conflict("epic_not_empty"));
            }
            tx.execute("DELETE FROM epic WHERE id = $1", &[&target])
                .await?;
            record_planning_event(
                tx,
                "epic",
                target,
                version + 1,
                actor,
                "epic.deleted",
                original,
                idempotency_key,
            )
            .await?;
            Ok(json!({
                "deletedEpicId": target,
                "version": version + 1
            }))
        }
        "issue.epic" => {
            let cmd: SetIssueEpic = serde_json::from_value(body.clone()).map_err(|_| invalid())?;
            let next_epic = cmd.epic_id.0;
            if let Some(eid) = &next_epic
                && eid.len() > 200
            {
                return Err(invalid());
            }
            let row = tx
                .query_opt(
                    "SELECT i.project_id::text, i.parent_id, i.version, p.archived_at IS NOT NULL
                     FROM issue i
                     JOIN project p ON p.id = i.project_id
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE i.id = $1",
                    &[&target],
                )
                .await?
                .ok_or_else(missing)?;
            let project_id: String = row.get(0);
            let parent_id: Option<String> = row.get(1);
            let version: i32 = row.get(2);
            let archived: bool = row.get(3);
            if parent_id.is_some() {
                return Err(invalid());
            }
            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            if let Some(eid) = &next_epic {
                tx.query_opt(
                    "SELECT 1 FROM epic WHERE id = $1 AND project_id = $2::text::uuid",
                    &[eid, &project_id],
                )
                .await?
                .ok_or_else(invalid)?;
            }
            if tx
                .query_opt(
                    "SELECT 1
                     FROM run r
                     JOIN issue i ON i.id = r.issue_id
                     WHERE r.state = 'running'
                       AND (i.id = $1 OR i.parent_id = $1)
                     LIMIT 1",
                    &[&target],
                )
                .await?
                .is_some()
            {
                return Err(conflict("active_run"));
            }
            tx.execute(
                "UPDATE issue SET epic_id = $2, version = version + 1 WHERE id = $1",
                &[&target, &next_epic],
            )
            .await?;
            tx.execute(
                "INSERT INTO domain_event(workspace_id, issue_id, version, actor_id, kind, payload, correlation_id)
                 SELECT w.id, i.id, i.version, $2, 'issue.epic_changed', $3, $4
                 FROM local_workspace w, issue i
                 WHERE i.id = $1",
                &[&target, &actor, &body, &idempotency_key],
            )
            .await?;
            let child_rows = tx
                .query(
                    "WITH updated_children AS (
                         UPDATE issue SET version = version + 1
                         WHERE parent_id = $1
                         RETURNING id, version
                     )
                     SELECT id, version FROM updated_children ORDER BY id",
                    &[&target],
                )
                .await?;
            let child_payload = json!({"epicId": next_epic, "rootIssueId": target});
            for child in &child_rows {
                let child_id: &str = child.get(0);
                let child_version: i32 = child.get(1);
                tx.execute(
                    "INSERT INTO domain_event(workspace_id, issue_id, version, actor_id, kind, payload, correlation_id)
                     SELECT w.id, $1, $2, $3, 'issue.epic_changed', $4, $5
                     FROM local_workspace w",
                    &[&child_id, &child_version, &actor, &child_payload, &idempotency_key],
                )
                .await?;
            }
            let result: Value = tx
                .query_one(
                    "SELECT jsonb_build_object(
                         'issue', (SELECT doc FROM issue_json WHERE id = $1),
                         'affectedIssues', coalesce(
                             (SELECT jsonb_agg(ij.doc ORDER BY ij.id)
                              FROM issue c
                              JOIN issue_json ij ON ij.id = c.id
                              WHERE c.parent_id = $1),
                             '[]'::jsonb
                         )
                     )",
                    &[&target],
                )
                .await?
                .get(0);
            Ok(result)
        }
        _ => Err(invalid()),
    }
}
