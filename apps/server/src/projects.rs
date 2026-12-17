use crate::{
    api::{Result, invalid, missing},
    commands::{check_version, conflict},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateProject {
    key: String,
    name: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateProject {
    name: String,
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyBody {}

pub fn starting_policy_rules() -> Value {
    json!({
        "propose_issue": "allow",
        "start_self_proposed": "ask",
        "run_authorized": "allow",
        "create_agent": "deny",
        "change_lead_roster": "deny",
        "message_specialist": "deny",
        "new_provider": "ask",
        "wake_host": "ask",
        "api_spend": "ask",
        "push": "ask",
        "create_pr": "ask",
        "merge": "ask",
        "publish": "ask",
        "deploy": "ask",
        "vault_write": "deny"
    })
}

/// Conservative policy lookup: any missing or unrecognized rule defaults to `"deny"`.
#[allow(dead_code)]
pub fn policy_rule<'a>(rules: &'a Value, action: &str) -> &'a str {
    match rules.get(action).and_then(Value::as_str) {
        Some("allow") => "allow",
        Some("ask") => "ask",
        _ => "deny",
    }
}

pub(crate) fn valid_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 10
        && bytes[0].is_ascii_uppercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub(crate) fn validate_name(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if count == 0 || count > 200 {
        return Err(invalid());
    }
    Ok(trimmed)
}

pub(crate) fn validate_description(desc: &str) -> Result<()> {
    if desc.chars().count() > 20_000 {
        return Err(invalid());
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
    original: &Value,
    body: Value,
) -> Result<Value> {
    match op {
        "project.create" => {
            if expected != 0 {
                return Err(invalid());
            }
            let cmd: CreateProject = serde_json::from_value(body).map_err(|_| invalid())?;
            if !valid_key(&cmd.key) {
                return Err(invalid());
            }
            let name = validate_name(&cmd.name)?;
            validate_description(&cmd.description)?;
            if tx
                .query_opt(
                    "SELECT 1 FROM project p
                     JOIN local_workspace w ON p.workspace_id = w.id
                     WHERE p.key = $1",
                    &[&cmd.key],
                )
                .await?
                .is_some()
            {
                return Err(conflict("duplicate_project_key"));
            }
            let row = tx
                .query_one(
                    "INSERT INTO project(workspace_id, key, name, description)
                     SELECT id, $1, $2, $3 FROM local_workspace
                     RETURNING id::text, version, current_policy_id",
                    &[&cmd.key, &name, &cmd.description],
                )
                .await?;
            let id: String = row.get(0);
            let version: i32 = row.get(1);
            let policy_id: String = row.get(2);
            let rules = starting_policy_rules();
            tx.execute(
                "INSERT INTO project_policy_version(id, project_id, number, rules, author_id, digest)
                 VALUES ($1, $2::text::uuid, 1, $3::jsonb, $4, sha256(convert_to(($3::jsonb)::text, 'UTF8')))",
                &[&policy_id, &id, &rules, &actor],
            )
            .await?;
            record_planning_event(
                tx,
                "project",
                &id,
                version,
                actor,
                "project.created",
                original,
                idempotency_key,
            )
            .await?;
            project_reply(tx, &id).await
        }
        "project.update" => {
            if target.len() > 200 {
                return Err(invalid());
            }
            let cmd: UpdateProject = serde_json::from_value(body).map_err(|_| invalid())?;
            let name = validate_name(&cmd.name)?;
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
            let id: String = row.get(0);
            let version: i32 = row.get(1);
            let archived: bool = row.get(2);
            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            tx.execute(
                "UPDATE project SET name = $2, description = $3, version = version + 1
                 WHERE id = $1::text::uuid",
                &[&id, &name, &cmd.description],
            )
            .await?;
            record_planning_event(
                tx,
                "project",
                &id,
                version + 1,
                actor,
                "project.updated",
                original,
                idempotency_key,
            )
            .await?;
            project_reply(tx, &id).await
        }
        "project.archive" => {
            if target.len() > 200 {
                return Err(invalid());
            }
            let _: EmptyBody = serde_json::from_value(body).map_err(|_| invalid())?;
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
            let id: String = row.get(0);
            let version: i32 = row.get(1);
            let archived: bool = row.get(2);
            check_version(version, expected)?;
            if archived {
                return Err(conflict("archived_project"));
            }
            if tx
                .query_opt(
                    "SELECT 1 FROM run r
                     JOIN issue i ON i.id = r.issue_id
                     WHERE i.project_id = $1::text::uuid AND r.state = 'running'
                     LIMIT 1",
                    &[&id],
                )
                .await?
                .is_some()
            {
                return Err(conflict("active_run"));
            }
            tx.execute(
                "UPDATE project SET archived_at = clock_timestamp(), version = version + 1
                 WHERE id = $1::text::uuid",
                &[&id],
            )
            .await?;
            record_planning_event(
                tx,
                "project",
                &id,
                version + 1,
                actor,
                "project.archived",
                original,
                idempotency_key,
            )
            .await?;
            project_reply(tx, &id).await
        }
        "project.restore" => {
            if target.len() > 200 {
                return Err(invalid());
            }
            let _: EmptyBody = serde_json::from_value(body).map_err(|_| invalid())?;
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
            let id: String = row.get(0);
            let version: i32 = row.get(1);
            let archived: bool = row.get(2);
            check_version(version, expected)?;
            if !archived {
                return Err(conflict("invalid_transition"));
            }
            tx.execute(
                "UPDATE project SET archived_at = NULL, version = version + 1
                 WHERE id = $1::text::uuid",
                &[&id],
            )
            .await?;
            record_planning_event(
                tx,
                "project",
                &id,
                version + 1,
                actor,
                "project.restored",
                original,
                idempotency_key,
            )
            .await?;
            project_reply(tx, &id).await
        }
        _ => Err(invalid()),
    }
}

pub(crate) async fn issue_project_archived(tx: &Transaction<'_>, issue_id: &str) -> Result<bool> {
    let archived: bool = tx
        .query_one(
            "SELECT p.archived_at IS NOT NULL
             FROM issue i
             JOIN project p ON p.id = i.project_id
             WHERE i.id = $1",
            &[&issue_id],
        )
        .await?
        .get(0);
    Ok(archived)
}

async fn project_reply(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    let result: Value = tx
        .query_one(
            "SELECT jsonb_build_object('project', doc) FROM project_json WHERE id = $1::text::uuid",
            &[&id],
        )
        .await?
        .get(0);
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub async fn record_planning_event(
    tx: &Transaction<'_>,
    aggregate_kind: &str,
    aggregate_id: &str,
    version: i32,
    actor: &str,
    kind: &str,
    payload: &Value,
    correlation_id: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO planning_event(
             workspace_id, aggregate_kind, aggregate_id, version,
             actor_id, kind, payload, correlation_id
         )
         SELECT id, $1, $2, $3, $4, $5, $6, $7 FROM local_workspace",
        &[
            &aggregate_kind,
            &aggregate_id,
            &version,
            &actor,
            &kind,
            &payload,
            &correlation_id,
        ],
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_policy_rules_always_deny() {
        let rules = starting_policy_rules();
        assert_eq!(policy_rule(&rules, "propose_issue"), "allow");
        assert_eq!(policy_rule(&rules, "start_self_proposed"), "ask");
        assert_eq!(policy_rule(&rules, "create_agent"), "deny");
        assert_eq!(policy_rule(&rules, "unknown_future_action"), "deny");
        assert_eq!(policy_rule(&json!({}), "propose_issue"), "deny");
        assert_eq!(
            policy_rule(&json!({"custom": "unexpected"}), "custom"),
            "deny"
        );
    }
}
