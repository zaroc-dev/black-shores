//! PC-11: Forge account identity, redacted credential bindings, per-project
//! forge settings, setup templates, and trusted typed broker endpoints
//! (ADR-0018, F1, F2, B3, T1).
use crate::{
    api::{Error, Result, database, invalid, missing},
    auth,
    authority::record_workspace_event,
    commands::{check_version, conflict},
    forge_broker::{
        self, BindingContext, BrokerError, BrokerOperation, GitIdentity, IsolatedInvocationSpec,
        redact_secrets, validate_secret_ref,
    },
    forge_templates::{self, ProjectSetupContext},
    projects,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Transaction};

const MAX_SHORT: usize = 200;
const MAX_REASON: usize = 1000;

const KNOWN_CAPABILITIES: &[&str] = &["read_issue", "create_pr", "comment_pr", "push", "merge"];

fn forbidden_reason(reason: &str) -> Error {
    Error(
        StatusCode::FORBIDDEN,
        json!({ "error": "forbidden", "reason": reason }),
    )
}

fn require_owner(actor: &auth::Actor) -> Result<()> {
    if actor.id != "owner" || actor.kind != "human" {
        return Err(forbidden_reason("owner_required"));
    }
    Ok(())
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
        let Some(token_gen) = actor.coordinator_generation else {
            return Err(forbidden_reason("active_coordinator_required"));
        };
        let cb = tx
            .query_opt(
                "SELECT cb.actor_id, cb.generation
                 FROM coordinator_binding cb
                 JOIN local_workspace w ON w.id = cb.workspace_id",
                &[],
            )
            .await?
            .ok_or_else(|| forbidden_reason("no_active_coordinator"))?;
        let bound_actor: String = cb.get(0);
        let bound_gen: i32 = cb.get(1);
        if bound_actor != actor.id || bound_gen != token_gen {
            return Err(forbidden_reason("coordinator_replaced"));
        }
    }
    Ok(())
}

async fn lock_owner(tx: &Transaction<'_>) -> Result<()> {
    tx.query_opt(
        "SELECT FROM actor a
         JOIN local_workspace w ON a.workspace_id = w.id
         WHERE a.id = 'owner' AND a.disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(|| forbidden_reason("owner_required"))?;
    Ok(())
}

async fn check_receipt(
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

async fn store_receipt(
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

fn validate_short(raw: &str, required: bool) -> Result<String> {
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if (required && len == 0) || len > MAX_SHORT {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_host(raw: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return Err(invalid());
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err(invalid());
    }
    Ok(trimmed)
}

fn validate_email(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid());
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(invalid());
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_repo_path(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty()
        || trimmed.len() > 300
        || trimmed.contains("://")
        || trimmed.contains("..")
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid());
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn validate_provider(raw: &str) -> Result<&'static str> {
    match raw.trim() {
        "github" => Ok("github"),
        "gitlab" => Ok("gitlab"),
        _ => Err(invalid()),
    }
}

fn validate_account_kind(raw: &str) -> Result<&'static str> {
    match raw.trim() {
        "dedicated_automation" => Ok("dedicated_automation"),
        "existing_personal" => Ok("existing_personal"),
        _ => Err(invalid()),
    }
}

fn validate_binding_role_and_mode(
    provider: &str,
    role: &str,
    mode: &str,
) -> Result<(&'static str, &'static str)> {
    match (provider, role.trim(), mode.trim()) {
        ("github", "forge_cli", "gh_cli") => Ok(("forge_cli", "gh_cli")),
        ("github", "forge_cli", "github_app") => Ok(("forge_cli", "github_app")),
        ("gitlab", "forge_cli", "glab_cli") => Ok(("forge_cli", "glab_cli")),
        ("gitlab", "forge_cli", "gitlab_token") => Ok(("forge_cli", "gitlab_token")),
        ("github" | "gitlab", "git_https", "git_https") => Ok(("git_https", "git_https")),
        ("github" | "gitlab", "git_ssh", "git_ssh") => Ok(("git_ssh", "git_ssh")),
        _ => Err(invalid()),
    }
}

fn validate_secret_ref_kind(raw: &str) -> Result<&'static str> {
    match raw.trim() {
        "agenix_file" => Ok("agenix_file"),
        "sops_file" => Ok("sops_file"),
        "broker_cli_profile" => Ok("broker_cli_profile"),
        "env_ref" => Ok("env_ref"),
        "fake_test_ref" => Ok("fake_test_ref"),
        _ => Err(invalid()),
    }
}

fn validate_repos(repos: &[String]) -> Result<Vec<String>> {
    if repos.len() > 100 {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(repos.len());
    for r in repos {
        let norm = validate_repo_path(r)?;
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    Ok(out)
}

fn validate_capabilities(caps: &[String]) -> Result<Vec<String>> {
    if caps.len() > 20 {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(caps.len());
    for c in caps {
        let trimmed = c.trim();
        if !KNOWN_CAPABILITIES.contains(&trimmed) {
            return Err(invalid());
        }
        if !out.iter().any(|x| x == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    Ok(out)
}

const ACCOUNT_SELECT_SQL: &str = "
    jsonb_build_object(
        'id', a.id,
        'provider', a.provider,
        'host', a.host,
        'accountKind', a.account_kind,
        'expectedAccountId', a.expected_account_id,
        'accountLogin', a.account_login,
        'gitAuthorName', a.git_author_name,
        'gitAuthorEmail', a.git_author_email,
        'gitCommitterName', a.git_committer_name,
        'gitCommitterEmail', a.git_committer_email,
        'version', a.version,
        'createdBy', a.created_by,
        'createdAt', a.created_at,
        'updatedAt', a.updated_at
    )
";

const BINDING_SELECT_SQL: &str = "
    jsonb_build_object(
        'id', b.id,
        'accountId', b.account_id,
        'accountLogin', fa.account_login,
        'accountKind', fa.account_kind,
        'label', b.label,
        'provider', b.provider,
        'bindingRole', b.binding_role,
        'integrationMode', b.integration_mode,
        'allowedHost', b.allowed_host,
        'expectedAccountId', b.expected_account_id,
        'secretRefKind', b.secret_ref_kind,
        'secretRef', b.secret_ref,
        'webhookSecretRef', b.webhook_secret_ref,
        'permittedRepositories', b.permitted_repositories,
        'capabilities', b.capabilities,
        'status', CASE
            WHEN b.status = 'revoked' THEN 'revoked'
            WHEN b.expires_at IS NOT NULL AND b.expires_at <= clock_timestamp() THEN 'expired'
            ELSE b.status
        END,
        'setupBlocked', (
            b.status <> 'verified'
            OR (b.expires_at IS NOT NULL AND b.expires_at <= clock_timestamp())
        ),
        'setupBlockedReason', CASE
            WHEN b.status = 'revoked' THEN 'revoked'
            WHEN b.expires_at IS NOT NULL AND b.expires_at <= clock_timestamp() THEN 'expired'
            ELSE b.setup_blocked_reason
        END,
        'verifiedAccountId', b.verified_account_id,
        'verifiedAccountLogin', b.verified_account_login,
        'verifiedAt', b.verified_at,
        'rotatedAt', b.rotated_at,
        'rotationCount', b.rotation_count,
        'lastUsedAt', b.last_used_at,
        'lastError', b.last_error,
        'expiresAt', b.expires_at,
        'revokedAt', b.revoked_at,
        'revokedBy', b.revoked_by,
        'revokedReason', b.revoked_reason,
        'version', b.version,
        'createdBy', b.created_by,
        'createdAt', b.created_at,
        'updatedAt', b.updated_at
    )
";

async fn fetch_account(client: &impl GenericClient, id: &str) -> Result<Value> {
    let sql = format!(
        "SELECT {ACCOUNT_SELECT_SQL}
         FROM forge_account a
         JOIN local_workspace w ON w.id = a.workspace_id
         WHERE a.id = $1"
    );
    Ok(client
        .query_opt(&sql, &[&id])
        .await?
        .ok_or_else(missing)?
        .get(0))
}

async fn fetch_binding(client: &impl GenericClient, id: &str) -> Result<Value> {
    let sql = format!(
        "SELECT {BINDING_SELECT_SQL}
         FROM credential_binding b
         JOIN forge_account fa ON fa.id = b.account_id
         JOIN local_workspace w ON w.id = b.workspace_id
         WHERE b.id = $1"
    );
    Ok(client
        .query_opt(&sql, &[&id])
        .await?
        .ok_or_else(missing)?
        .get(0))
}

#[allow(clippy::too_many_arguments)]
async fn insert_broker_audit(
    tx: &Transaction<'_>,
    project_id: Option<&str>,
    issue_id: Option<&str>,
    actor_id: &str,
    binding_id: Option<&str>,
    binding_version: Option<i32>,
    action: &str,
    target_host: &str,
    target_repo: &str,
    target_digest: &str,
    outcome: &str,
    reason: &str,
    effective_account_id: Option<&str>,
    sanitized_receipt: &Value,
    idempotency_key: &str,
) -> Result<String> {
    let safe_reason = redact_secrets(reason, &[]);
    let id: String = tx
        .query_one(
            "INSERT INTO broker_audit_log(
                 workspace_id, project_id, issue_id, actor_id, credential_binding_id,
                 binding_version, action, target_host, target_repo, target_digest,
                 outcome, reason, effective_account_id, sanitized_receipt, idempotency_key
             )
             SELECT id, $1::text::uuid, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14
             FROM local_workspace
             RETURNING id",
            &[
                &project_id,
                &issue_id,
                &actor_id,
                &binding_id,
                &binding_version,
                &action,
                &target_host,
                &target_repo,
                &target_digest,
                &outcome,
                &safe_reason,
                &effective_account_id,
                &sanitized_receipt,
                &idempotency_key,
            ],
        )
        .await?
        .get(0);
    Ok(id)
}

// ---------------------------------------------------------------------------
// 1. Forge Accounts (F1 / ADR-0018)
// ---------------------------------------------------------------------------

pub async fn list_accounts(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let c = database().await?;
    let sql = format!(
        "SELECT jsonb_build_object(
             'accounts',
             coalesce(jsonb_agg({ACCOUNT_SELECT_SQL} ORDER BY a.created_at ASC, a.id ASC), '[]'::jsonb)
         )
         FROM forge_account a
         JOIN local_workspace w ON w.id = a.workspace_id"
    );
    Ok(c.query_one(&sql, &[]).await?.get(0))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateAccountBody {
    idempotency_key: String,
    expected_version: i64,
    provider: String,
    host: String,
    account_kind: String,
    expected_account_id: String,
    account_login: String,
    git_author_name: String,
    git_author_email: String,
    git_committer_name: String,
    git_committer_email: String,
}

pub async fn create_account(actor: &auth::Actor, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let request_str = json!(["forge_account.create", &body]).to_string();
    let cmd: CreateAccountBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    if cmd.expected_version != 0 {
        return Err(invalid());
    }
    let provider = validate_provider(&cmd.provider)?;
    let host = validate_host(&cmd.host)?;
    let account_kind = validate_account_kind(&cmd.account_kind)?;
    let expected_account_id = validate_short(&cmd.expected_account_id, true)?;
    let account_login = validate_short(&cmd.account_login, true)?;
    let git_author_name = validate_short(&cmd.git_author_name, true)?;
    let git_author_email = validate_email(&cmd.git_author_email)?;
    let git_committer_name = validate_short(&cmd.git_committer_name, true)?;
    let git_committer_email = validate_email(&cmd.git_committer_email)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "forge_account.create", &key, &request_str).await?
    {
        return Ok(cached);
    }

    if tx
        .query_opt(
            "SELECT FROM forge_account a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.provider = $1 AND a.host = $2 AND a.expected_account_id = $3",
            &[&provider, &host, &expected_account_id],
        )
        .await?
        .is_some()
    {
        return Err(conflict("duplicate_forge_account"));
    }

    let id: String = tx
        .query_one(
            "INSERT INTO forge_account(
                 workspace_id, provider, host, account_kind, expected_account_id,
                 account_login, git_author_name, git_author_email,
                 git_committer_name, git_committer_email, created_by
             )
             SELECT id, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10 FROM local_workspace
             RETURNING id",
            &[
                &provider,
                &host,
                &account_kind,
                &expected_account_id,
                &account_login,
                &git_author_name,
                &git_author_email,
                &git_committer_name,
                &git_committer_email,
                &actor.id,
            ],
        )
        .await?
        .get(0);

    record_workspace_event(
        &tx,
        None,
        None,
        "forge_account",
        &id,
        1,
        &actor.id,
        "forge_account.created",
        &json!({
            "accountId": id,
            "provider": provider,
            "host": host,
            "accountKind": account_kind,
            "expectedAccountId": expected_account_id,
            "accountLogin": account_login,
            "gitAuthorEmail": git_author_email,
            "gitCommitterEmail": git_committer_email
        }),
        &key,
    )
    .await?;

    let result = json!({ "account": fetch_account(&tx, &id).await? });
    store_receipt(
        &tx,
        &actor.id,
        "forge_account.create",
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
struct UpdateAccountBody {
    idempotency_key: String,
    expected_version: i64,
    account_kind: String,
    account_login: String,
    git_author_name: String,
    git_author_email: String,
    git_committer_name: String,
    git_committer_email: String,
}

pub async fn update_account(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let id = validate_short(id, true)?;
    let request_str = json!(["forge_account.update", &id, &body]).to_string();
    let cmd: UpdateAccountBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let account_kind = validate_account_kind(&cmd.account_kind)?;
    let account_login = validate_short(&cmd.account_login, true)?;
    let git_author_name = validate_short(&cmd.git_author_name, true)?;
    let git_author_email = validate_email(&cmd.git_author_email)?;
    let git_committer_name = validate_short(&cmd.git_committer_name, true)?;
    let git_committer_email = validate_email(&cmd.git_committer_email)?;

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "forge_account.update", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT a.version
             FROM forge_account a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.id = $1 FOR UPDATE OF a",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    check_version(version, cmd.expected_version)?;

    tx.execute(
        "UPDATE forge_account
         SET account_kind = $2, account_login = $3,
             git_author_name = $4, git_author_email = $5,
             git_committer_name = $6, git_committer_email = $7,
             version = version + 1, updated_at = clock_timestamp()
         WHERE id = $1",
        &[
            &id,
            &account_kind,
            &account_login,
            &git_author_name,
            &git_author_email,
            &git_committer_name,
            &git_committer_email,
        ],
    )
    .await?;

    record_workspace_event(
        &tx,
        None,
        None,
        "forge_account",
        &id,
        version + 1,
        &actor.id,
        "forge_account.updated",
        &json!({
            "accountId": id,
            "accountKind": account_kind,
            "accountLogin": account_login,
            "gitAuthorEmail": git_author_email,
            "gitCommitterEmail": git_committer_email
        }),
        &key,
    )
    .await?;

    let result = json!({ "account": fetch_account(&tx, &id).await? });
    store_receipt(
        &tx,
        &actor.id,
        "forge_account.update",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 2. Redacted Credential Bindings & Lifecycle (F2)
// ---------------------------------------------------------------------------

pub async fn list_bindings(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let c = database().await?;
    let sql = format!(
        "SELECT jsonb_build_object(
             'bindings',
             coalesce(jsonb_agg({BINDING_SELECT_SQL} ORDER BY b.created_at ASC, b.id ASC), '[]'::jsonb)
         )
         FROM credential_binding b
         JOIN forge_account fa ON fa.id = b.account_id
         JOIN local_workspace w ON w.id = b.workspace_id"
    );
    Ok(c.query_one(&sql, &[]).await?.get(0))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateBindingBody {
    idempotency_key: String,
    expected_version: i64,
    account_id: String,
    label: String,
    binding_role: String,
    integration_mode: String,
    allowed_host: String,
    secret_ref_kind: String,
    secret_ref: String,
    #[serde(default)]
    webhook_secret_ref: Option<String>,
    #[serde(default)]
    permitted_repositories: Vec<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    expires_at: Option<String>,
}

pub async fn create_binding(actor: &auth::Actor, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let request_str = json!(["credential.bind", &body]).to_string();
    let cmd: CreateBindingBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    if cmd.expected_version != 0 {
        return Err(invalid());
    }
    let account_id = validate_short(&cmd.account_id, true)?;
    let label = validate_short(&cmd.label, true)?;
    let allowed_host = validate_host(&cmd.allowed_host)?;
    let secret_ref_kind = validate_secret_ref_kind(&cmd.secret_ref_kind)?;
    let secret_ref = validate_secret_ref(&cmd.secret_ref)?;
    let webhook_secret_ref = match cmd
        .webhook_secret_ref
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_secret_ref(raw)?),
        None => None,
    };
    let repos = validate_repos(&cmd.permitted_repositories)?;
    let caps = validate_capabilities(&cmd.capabilities)?;
    let expires_at_str = cmd
        .expires_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "credential.bind", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let acct = tx
        .query_opt(
            "SELECT a.provider, a.host, a.expected_account_id
             FROM forge_account a
             JOIN local_workspace w ON w.id = a.workspace_id
             WHERE a.id = $1",
            &[&account_id],
        )
        .await?
        .ok_or_else(missing)?;
    let provider: String = acct.get(0);
    let account_host: String = acct.get(1);
    let expected_account_id: String = acct.get(2);

    if !account_host.eq_ignore_ascii_case(&allowed_host) {
        return Err(invalid());
    }
    let (binding_role, integration_mode) =
        validate_binding_role_and_mode(&provider, &cmd.binding_role, &cmd.integration_mode)?;

    if let Some(ref ts) = expires_at_str {
        tx.query_one("SELECT $1::text::timestamptz", &[ts])
            .await
            .map_err(|_| invalid())?;
    }

    let repos_json = Value::Array(repos.into_iter().map(Value::String).collect());
    let caps_json = Value::Array(caps.into_iter().map(Value::String).collect());

    let id: String = tx
        .query_one(
            "INSERT INTO credential_binding(
                 workspace_id, account_id, label, provider, binding_role, integration_mode,
                 allowed_host, expected_account_id, secret_ref_kind, secret_ref,
                 webhook_secret_ref, permitted_repositories, capabilities,
                 status, setup_blocked_reason, expires_at, created_by
             )
             SELECT id, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                    'unverified', 'awaiting_verification', $13::text::timestamptz, $14
             FROM local_workspace
             RETURNING id",
            &[
                &account_id,
                &label,
                &provider,
                &binding_role,
                &integration_mode,
                &allowed_host,
                &expected_account_id,
                &secret_ref_kind,
                &secret_ref,
                &webhook_secret_ref,
                &repos_json,
                &caps_json,
                &expires_at_str,
                &actor.id,
            ],
        )
        .await?
        .get(0);

    record_workspace_event(
        &tx,
        None,
        None,
        "credential_binding",
        &id,
        1,
        &actor.id,
        "credential_binding.created",
        &json!({
            "bindingId": id,
            "accountId": account_id,
            "provider": provider,
            "bindingRole": binding_role,
            "integrationMode": integration_mode,
            "allowedHost": allowed_host,
            "expectedAccountId": expected_account_id,
            "secretRefKind": secret_ref_kind,
            "secretRef": secret_ref,
            "status": "unverified"
        }),
        &key,
    )
    .await?;

    let result = json!({ "binding": fetch_binding(&tx, &id).await? });
    store_receipt(
        &tx,
        &actor.id,
        "credential.bind",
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
struct VersionedActionBody {
    idempotency_key: String,
    expected_version: i64,
}

async fn load_binding_context(
    client: &impl GenericClient,
    binding_id: &str,
) -> Result<(BindingContext, String, bool, i32, Vec<String>, Vec<String>)> {
    let row = client
        .query_opt(
            "SELECT b.id, b.version, b.provider, b.binding_role, b.integration_mode,
                    b.allowed_host, b.expected_account_id, b.secret_ref_kind, b.secret_ref,
                    b.status,
                    (b.expires_at IS NOT NULL AND b.expires_at <= clock_timestamp()),
                    b.permitted_repositories, b.capabilities,
                    fa.git_author_name, fa.git_author_email,
                    fa.git_committer_name, fa.git_committer_email
             FROM credential_binding b
             JOIN forge_account fa ON fa.id = b.account_id
             JOIN local_workspace w ON w.id = b.workspace_id
             WHERE b.id = $1",
            &[&binding_id],
        )
        .await?
        .ok_or_else(missing)?;

    let ctx = BindingContext {
        binding_id: row.get(0),
        binding_version: row.get(1),
        provider: row.get(2),
        binding_role: row.get(3),
        integration_mode: row.get(4),
        allowed_host: row.get(5),
        expected_account_id: row.get(6),
        secret_ref_kind: row.get(7),
        secret_ref: row.get(8),
        git_identity: GitIdentity {
            author_name: row.get(13),
            author_email: row.get(14),
            committer_name: row.get(15),
            committer_email: row.get(16),
        },
    };
    let status: String = row.get(9);
    let is_expired: bool = row.get(10);
    let version: i32 = ctx.binding_version;
    let repos: Vec<String> = serde_json::from_value(row.get(11)).unwrap_or_default();
    let caps: Vec<String> = serde_json::from_value(row.get(12)).unwrap_or_default();
    Ok((ctx, status, is_expired, version, repos, caps))
}

pub async fn verify_binding(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let id = validate_short(id, true)?;
    let request_str = json!(["credential.verify", &id, &body]).to_string();
    let cmd: VersionedActionBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;

    let mut client = database().await?;
    {
        let tx = client.transaction().await?;
        lock_owner(&tx).await?;
        if let Some(cached) =
            check_receipt(&tx, &actor.id, "credential.verify", &key, &request_str).await?
        {
            return Ok(cached);
        }
        tx.rollback().await?;
    }

    let (ctx, status, is_expired, version, _repos, _caps) =
        load_binding_context(&client, &id).await?;
    check_version(version, cmd.expected_version)?;

    if status == "revoked" {
        return Err(conflict("binding_revoked"));
    }
    if status == "expired" || is_expired {
        let tx = client.transaction().await?;
        lock_owner(&tx).await?;
        tx.execute(
            "UPDATE credential_binding
             SET status = 'expired', setup_blocked_reason = 'expired',
                 last_error = 'Credential binding is expired; verification blocked with no fallback.',
                 version = version + 1, updated_at = clock_timestamp()
             WHERE id = $1 AND version = $2",
            &[&id, &version],
        )
        .await?;
        insert_broker_audit(
            &tx,
            None,
            None,
            &actor.id,
            Some(&id),
            Some(version + 1),
            "verify_account",
            &ctx.allowed_host,
            "",
            "",
            "blocked",
            "binding_expired",
            None,
            &json!({ "error": "binding_expired" }),
            &key,
        )
        .await?;
        tx.commit().await?;
        return Err(conflict("binding_expired"));
    }

    let spec = IsolatedInvocationSpec::build(&ctx, &BrokerOperation::VerifyAccount, "");
    let outcome = forge_broker::adapter().verify(&ctx, &spec);

    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "credential.verify", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let cur_ver: i32 = tx
        .query_one(
            "SELECT version FROM credential_binding WHERE id = $1 FOR UPDATE",
            &[&id],
        )
        .await?
        .get(0);
    check_version(cur_ver, cmd.expected_version)?;

    match outcome {
        Err(BrokerError::ExternalSetupBlocked(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            tx.execute(
                "UPDATE credential_binding
                 SET setup_blocked_reason = 'external_setup_required',
                     last_error = $2, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&id, &safe_msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "blocked",
                "external_setup_blocked",
                None,
                &json!({ "detail": safe_msg, "invocation": spec.redacted_summary() }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "external_setup_blocked", "message": safe_msg }),
            ))
        }
        Err(BrokerError::MissingSecretRef(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'unverified', setup_blocked_reason = 'missing_secret_ref',
                     last_error = $2, version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&id, &safe_msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver + 1),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "blocked",
                "binding_missing",
                None,
                &json!({ "detail": safe_msg }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "binding_missing", "message": safe_msg }),
            ))
        }
        Err(BrokerError::ExpiredCredential(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'expired', setup_blocked_reason = 'expired',
                     last_error = $2, version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&id, &safe_msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver + 1),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "blocked",
                "binding_expired",
                None,
                &json!({ "detail": safe_msg }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "binding_expired", "message": safe_msg }),
            ))
        }
        Err(BrokerError::HostMismatch { expected, actual }) => {
            let msg = format!("Host mismatch: expected {expected}, resolved {actual}");
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'mismatch', setup_blocked_reason = 'host_mismatch',
                     last_error = $2, version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&id, &msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver + 1),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "blocked",
                "host_not_allowed",
                None,
                &json!({ "expectedHost": expected, "actualHost": actual }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "host_not_allowed", "expectedHost": expected, "actualHost": actual }),
            ))
        }
        Err(BrokerError::AccountMismatch { expected, actual }) => {
            let msg = format!("Account mismatch: expected {expected}, resolved {actual}");
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'mismatch', setup_blocked_reason = 'account_mismatch',
                     verified_account_id = $2, last_error = $3,
                     version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&id, &actual, &msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver + 1),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "blocked",
                "account_mismatch",
                Some(&actual),
                &json!({ "expectedAccountId": expected, "actualAccountId": actual }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({
                    "error": "account_mismatch",
                    "expectedAccountId": expected,
                    "actualAccountId": actual
                }),
            ))
        }
        Ok(verified) => {
            if verified.expired {
                tx.execute(
                    "UPDATE credential_binding
                     SET status = 'expired', setup_blocked_reason = 'expired',
                         last_error = 'Credential expired.', version = version + 1,
                         updated_at = clock_timestamp()
                     WHERE id = $1",
                    &[&id],
                )
                .await?;
                tx.commit().await?;
                return Err(conflict("binding_expired"));
            }
            if verified.effective_account_id != ctx.expected_account_id {
                let msg = format!(
                    "Unexpected remote account {} (expected {}); blocked with no fallback.",
                    verified.effective_account_id, ctx.expected_account_id
                );
                tx.execute(
                    "UPDATE credential_binding
                     SET status = 'mismatch', setup_blocked_reason = 'account_mismatch',
                         verified_account_id = $2, verified_account_login = $3,
                         last_error = $4, version = version + 1, updated_at = clock_timestamp()
                     WHERE id = $1",
                    &[
                        &id,
                        &verified.effective_account_id,
                        &verified.effective_login,
                        &msg,
                    ],
                )
                .await?;
                insert_broker_audit(
                    &tx,
                    None,
                    None,
                    &actor.id,
                    Some(&id),
                    Some(cur_ver + 1),
                    "verify_account",
                    &ctx.allowed_host,
                    "",
                    "",
                    "blocked",
                    "account_mismatch",
                    Some(&verified.effective_account_id),
                    &verified.sanitized_receipt,
                    &key,
                )
                .await?;
                record_workspace_event(
                    &tx,
                    None,
                    None,
                    "credential_binding",
                    &id,
                    cur_ver + 1,
                    &actor.id,
                    "credential_binding.mismatch",
                    &json!({
                        "bindingId": id,
                        "expectedAccountId": ctx.expected_account_id,
                        "actualAccountId": verified.effective_account_id
                    }),
                    &key,
                )
                .await?;
                tx.commit().await?;
                return Err(Error(
                    StatusCode::CONFLICT,
                    json!({
                        "error": "account_mismatch",
                        "expectedAccountId": ctx.expected_account_id,
                        "actualAccountId": verified.effective_account_id
                    }),
                ));
            }

            tx.execute(
                "UPDATE credential_binding
                 SET status = 'verified', setup_blocked_reason = '',
                     verified_account_id = $2, verified_account_login = $3,
                     verified_at = clock_timestamp(), last_error = '',
                     version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[
                    &id,
                    &verified.effective_account_id,
                    &verified.effective_login,
                ],
            )
            .await?;

            insert_broker_audit(
                &tx,
                None,
                None,
                &actor.id,
                Some(&id),
                Some(cur_ver + 1),
                "verify_account",
                &ctx.allowed_host,
                "",
                "",
                "succeeded",
                "verified",
                Some(&verified.effective_account_id),
                &verified.sanitized_receipt,
                &key,
            )
            .await?;

            record_workspace_event(
                &tx,
                None,
                None,
                "credential_binding",
                &id,
                cur_ver + 1,
                &actor.id,
                "credential_binding.verified",
                &json!({
                    "bindingId": id,
                    "effectiveAccountId": verified.effective_account_id,
                    "effectiveLogin": verified.effective_login,
                    "host": verified.host
                }),
                &key,
            )
            .await?;

            let result = json!({
                "binding": fetch_binding(&tx, &id).await?,
                "verification": {
                    "verified": true,
                    "effectiveAccountId": verified.effective_account_id,
                    "effectiveLogin": verified.effective_login,
                    "host": verified.host,
                    "receipt": verified.sanitized_receipt
                }
            });
            store_receipt(
                &tx,
                &actor.id,
                "credential.verify",
                &key,
                &request_str,
                &result,
            )
            .await?;
            tx.commit().await?;
            Ok(result)
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RotateBindingBody {
    idempotency_key: String,
    expected_version: i64,
    secret_ref: String,
    #[serde(default)]
    expires_at: Option<String>,
}

pub async fn rotate_binding(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let id = validate_short(id, true)?;
    let request_str = json!(["credential.rotate", &id, &body]).to_string();
    let cmd: RotateBindingBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let secret_ref = validate_secret_ref(&cmd.secret_ref)?;
    let expires_at_str = cmd
        .expires_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "credential.rotate", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT b.version, b.status
             FROM credential_binding b
             JOIN local_workspace w ON w.id = b.workspace_id
             WHERE b.id = $1 FOR UPDATE OF b",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let status: String = row.get(1);
    check_version(version, cmd.expected_version)?;
    if status == "revoked" {
        return Err(conflict("binding_revoked"));
    }

    if let Some(ref ts) = expires_at_str {
        tx.query_one("SELECT $1::text::timestamptz", &[ts])
            .await
            .map_err(|_| invalid())?;
    }

    // Rotation requires re-verification before broker actions can resume.
    tx.execute(
        "UPDATE credential_binding
         SET secret_ref = $2,
             expires_at = $3::text::timestamptz,
             status = 'unverified',
             setup_blocked_reason = 'awaiting_verification',
             rotated_at = clock_timestamp(),
             rotation_count = rotation_count + 1,
             last_error = '',
             version = version + 1,
             updated_at = clock_timestamp()
         WHERE id = $1",
        &[&id, &secret_ref, &expires_at_str],
    )
    .await?;

    record_workspace_event(
        &tx,
        None,
        None,
        "credential_binding",
        &id,
        version + 1,
        &actor.id,
        "credential_binding.rotated",
        &json!({
            "bindingId": id,
            "secretRef": secret_ref,
            "status": "unverified"
        }),
        &key,
    )
    .await?;

    let result = json!({ "binding": fetch_binding(&tx, &id).await? });
    store_receipt(
        &tx,
        &actor.id,
        "credential.rotate",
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
struct RevokeBindingBody {
    idempotency_key: String,
    expected_version: i64,
    #[serde(default)]
    reason: String,
}

pub async fn revoke_binding(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    require_owner(actor)?;
    let id = validate_short(id, true)?;
    let request_str = json!(["credential.revoke", &id, &body]).to_string();
    let cmd: RevokeBindingBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let reason = cmd.reason.trim();
    if reason.chars().count() > MAX_REASON {
        return Err(invalid());
    }
    let safe_reason = redact_secrets(reason, &[]);

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "credential.revoke", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let row = tx
        .query_opt(
            "SELECT b.version, b.status
             FROM credential_binding b
             JOIN local_workspace w ON w.id = b.workspace_id
             WHERE b.id = $1 FOR UPDATE OF b",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let version: i32 = row.get(0);
    let status: String = row.get(1);
    check_version(version, cmd.expected_version)?;
    if status == "revoked" {
        return Err(conflict("binding_revoked"));
    }

    tx.execute(
        "UPDATE credential_binding
         SET status = 'revoked',
             setup_blocked_reason = 'revoked',
             revoked_at = clock_timestamp(),
             revoked_by = $2,
             revoked_reason = $3,
             version = version + 1,
             updated_at = clock_timestamp()
         WHERE id = $1",
        &[&id, &actor.id, &safe_reason],
    )
    .await?;

    record_workspace_event(
        &tx,
        None,
        None,
        "credential_binding",
        &id,
        version + 1,
        &actor.id,
        "credential_binding.revoked",
        &json!({
            "bindingId": id,
            "reason": safe_reason
        }),
        &key,
    )
    .await?;

    let result = json!({ "binding": fetch_binding(&tx, &id).await? });
    store_receipt(
        &tx,
        &actor.id,
        "credential.revoke",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 3. Per-Project Forge & Repository Settings (F1 / B3)
// ---------------------------------------------------------------------------

async fn build_project_settings_doc(
    client: &impl GenericClient,
    project_key: &str,
) -> Result<Value> {
    let proj = client
        .query_opt(
            "SELECT p.id::text, p.key, p.name
             FROM project p
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE p.key = $1",
            &[&project_key],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = proj.get(0);
    let key: String = proj.get(1);

    let row = client
        .query_opt(
            "SELECT s.account_id, s.forge_binding_id, s.git_binding_id, s.repository_path,
                    s.setup_mode, s.assignment_intake_enabled, s.mention_intake_enabled,
                    s.webhook_secret_ref, s.callback_verified, s.version, s.updated_at
             FROM project_forge_settings s
             WHERE s.project_id = $1::text::uuid",
            &[&project_id],
        )
        .await?;

    let Some(row) = row else {
        return Ok(json!({
            "projectKey": key,
            "configured": false,
            "account": Value::Null,
            "forgeBinding": Value::Null,
            "gitBinding": Value::Null,
            "repositoryPath": "",
            "setupMode": "gh_cli",
            "assignmentIntakeEnabled": false,
            "mentionIntakeEnabled": false,
            "webhookSecretRef": Value::Null,
            "callbackVerified": false,
            "setupBlocked": true,
            "setupBlockedReason": "external_setup_required",
            "version": 0,
            "updatedAt": Value::Null
        }));
    };

    let account_id: Option<String> = row.get(0);
    let forge_binding_id: Option<String> = row.get(1);
    let git_binding_id: Option<String> = row.get(2);
    let repository_path: String = row.get(3);
    let setup_mode: String = row.get(4);
    let assignment_intake_enabled: bool = row.get(5);
    let mention_intake_enabled: bool = row.get(6);
    let webhook_secret_ref: Option<String> = row.get(7);
    let callback_verified: bool = row.get(8);
    let version: i32 = row.get(9);
    let updated_at: Option<Value> = client
        .query_one(
            "SELECT to_jsonb(updated_at) FROM project_forge_settings WHERE project_id = $1::text::uuid",
            &[&project_id],
        )
        .await?
        .get(0);

    let account = match &account_id {
        Some(aid) => fetch_account(client, aid).await?,
        None => Value::Null,
    };
    let forge_binding = match &forge_binding_id {
        Some(bid) => fetch_binding(client, bid).await?,
        None => Value::Null,
    };
    let git_binding = match &git_binding_id {
        Some(bid) => fetch_binding(client, bid).await?,
        None => Value::Null,
    };

    let forge_verified = forge_binding
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| s == "verified")
        && !forge_binding
            .get("setupBlocked")
            .and_then(Value::as_bool)
            .unwrap_or(true);
    let webhook_required = matches!(setup_mode.as_str(), "github_app" | "gitlab_token");
    let setup_blocked = account.is_null()
        || !forge_verified
        || (webhook_required && (webhook_secret_ref.is_none() || !callback_verified));
    let setup_blocked_reason = if !setup_blocked {
        ""
    } else if account.is_null() {
        "account_not_configured"
    } else if !forge_verified {
        forge_binding
            .get("setupBlockedReason")
            .and_then(Value::as_str)
            .unwrap_or("awaiting_verification")
    } else {
        "callback_verification_required"
    };

    Ok(json!({
        "projectKey": key,
        "configured": !account.is_null(),
        "account": account,
        "forgeBinding": forge_binding,
        "gitBinding": git_binding,
        "repositoryPath": repository_path,
        "setupMode": setup_mode,
        "assignmentIntakeEnabled": assignment_intake_enabled,
        "mentionIntakeEnabled": mention_intake_enabled,
        "webhookSecretRef": webhook_secret_ref,
        "callbackVerified": callback_verified,
        "setupBlocked": setup_blocked,
        "setupBlockedReason": setup_blocked_reason,
        "version": version,
        "updatedAt": updated_at
    }))
}

pub async fn get_project_settings(actor: &auth::Actor, project_key: &str) -> Result<Value> {
    require_owner(actor)?;
    let project_key = validate_short(project_key, true)?;
    let c = database().await?;
    Ok(json!({
        "settings": build_project_settings_doc(&c, &project_key).await?
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateProjectForgeSettingsBody {
    idempotency_key: String,
    expected_version: i64,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    forge_binding_id: Option<String>,
    #[serde(default)]
    git_binding_id: Option<String>,
    #[serde(default)]
    repository_path: String,
    setup_mode: String,
    #[serde(default)]
    assignment_intake_enabled: bool,
    #[serde(default)]
    mention_intake_enabled: bool,
    #[serde(default)]
    webhook_secret_ref: Option<String>,
    #[serde(default)]
    callback_verified: bool,
}

pub async fn update_project_settings(
    actor: &auth::Actor,
    project_key: &str,
    body: Value,
) -> Result<Value> {
    require_owner(actor)?;
    let project_key = validate_short(project_key, true)?;
    let request_str = json!(["project.forge_settings", &project_key, &body]).to_string();
    let cmd: UpdateProjectForgeSettingsBody =
        serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;

    let account_id = cmd
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| validate_short(s, true))
        .transpose()?;
    let forge_binding_id = cmd
        .forge_binding_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| validate_short(s, true))
        .transpose()?;
    let git_binding_id = cmd
        .git_binding_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| validate_short(s, true))
        .transpose()?;
    let repository_path = if cmd.repository_path.trim().is_empty() {
        String::new()
    } else {
        validate_repo_path(&cmd.repository_path)?
    };
    let setup_mode = match cmd.setup_mode.trim() {
        s @ ("gh_cli" | "github_app" | "glab_cli" | "gitlab_token") => s,
        _ => return Err(invalid()),
    };
    let webhook_secret_ref = match cmd
        .webhook_secret_ref
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_secret_ref(raw)?),
        None => None,
    };

    if (cmd.assignment_intake_enabled || cmd.mention_intake_enabled)
        && (account_id.is_none() || repository_path.is_empty())
    {
        return Err(invalid());
    }

    let mut client = database().await?;
    let tx = client.transaction().await?;
    lock_owner(&tx).await?;

    if let Some(cached) =
        check_receipt(&tx, &actor.id, "project.forge_settings", &key, &request_str).await?
    {
        return Ok(cached);
    }

    let proj = tx
        .query_opt(
            "SELECT p.id::text, p.archived_at IS NOT NULL
             FROM project p
             JOIN local_workspace w ON w.id = p.workspace_id
             WHERE p.key = $1 FOR UPDATE OF p",
            &[&project_key],
        )
        .await?
        .ok_or_else(missing)?;
    let project_id: String = proj.get(0);
    let archived: bool = proj.get(1);
    if archived {
        return Err(conflict("archived_project"));
    }

    let existing_ver: i32 = tx
        .query_opt(
            "SELECT version FROM project_forge_settings WHERE project_id = $1::text::uuid FOR UPDATE",
            &[&project_id],
        )
        .await?
        .map_or(0, |r| r.get(0));
    check_version(existing_ver, cmd.expected_version)?;

    let account_provider: Option<String> = if let Some(ref aid) = account_id {
        let arow = tx
            .query_opt(
                "SELECT a.provider FROM forge_account a
                 JOIN local_workspace w ON w.id = a.workspace_id
                 WHERE a.id = $1",
                &[aid],
            )
            .await?
            .ok_or_else(missing)?;
        let provider: String = arow.get(0);
        forge_templates::validate_provider_mode(&provider, setup_mode)?;
        Some(provider)
    } else {
        if forge_binding_id.is_some() || git_binding_id.is_some() {
            return Err(invalid());
        }
        None
    };

    if let Some(ref fbid) = forge_binding_id {
        let brow = tx
            .query_opt(
                "SELECT account_id, binding_role, provider FROM credential_binding
                 WHERE id = $1 AND workspace_id = (SELECT id FROM local_workspace)",
                &[fbid],
            )
            .await?
            .ok_or_else(missing)?;
        let b_acct: String = brow.get(0);
        let b_role: String = brow.get(1);
        let b_prov: String = brow.get(2);
        if Some(&b_acct) != account_id.as_ref()
            || b_role != "forge_cli"
            || Some(&b_prov) != account_provider.as_ref()
        {
            return Err(invalid());
        }
    }

    if let Some(ref gbid) = git_binding_id {
        let brow = tx
            .query_opt(
                "SELECT account_id, binding_role, provider FROM credential_binding
                 WHERE id = $1 AND workspace_id = (SELECT id FROM local_workspace)",
                &[gbid],
            )
            .await?
            .ok_or_else(missing)?;
        let b_acct: String = brow.get(0);
        let b_role: String = brow.get(1);
        let b_prov: String = brow.get(2);
        if Some(&b_acct) != account_id.as_ref()
            || !matches!(b_role.as_str(), "git_https" | "git_ssh")
            || Some(&b_prov) != account_provider.as_ref()
        {
            return Err(invalid());
        }
    }

    let next_version = existing_ver + 1;
    tx.execute(
        "INSERT INTO project_forge_settings(
             project_id, workspace_id, account_id, forge_binding_id, git_binding_id,
             repository_path, setup_mode, assignment_intake_enabled, mention_intake_enabled,
             webhook_secret_ref, callback_verified, version, updated_by
         )
         SELECT $1::text::uuid, id, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12
         FROM local_workspace
         ON CONFLICT (project_id) DO UPDATE SET
             account_id = excluded.account_id,
             forge_binding_id = excluded.forge_binding_id,
             git_binding_id = excluded.git_binding_id,
             repository_path = excluded.repository_path,
             setup_mode = excluded.setup_mode,
             assignment_intake_enabled = excluded.assignment_intake_enabled,
             mention_intake_enabled = excluded.mention_intake_enabled,
             webhook_secret_ref = excluded.webhook_secret_ref,
             callback_verified = excluded.callback_verified,
             version = project_forge_settings.version + 1,
             updated_by = excluded.updated_by,
             updated_at = clock_timestamp()",
        &[
            &project_id,
            &account_id,
            &forge_binding_id,
            &git_binding_id,
            &repository_path,
            &setup_mode,
            &cmd.assignment_intake_enabled,
            &cmd.mention_intake_enabled,
            &webhook_secret_ref,
            &cmd.callback_verified,
            &next_version,
            &actor.id,
        ],
    )
    .await?;

    record_workspace_event(
        &tx,
        Some(&project_id),
        None,
        "project_forge_settings",
        &project_id,
        next_version,
        &actor.id,
        "project.forge_settings_updated",
        &json!({
            "projectKey": project_key,
            "accountId": account_id,
            "forgeBindingId": forge_binding_id,
            "gitBindingId": git_binding_id,
            "repositoryPath": repository_path,
            "setupMode": setup_mode,
            "assignmentIntakeEnabled": cmd.assignment_intake_enabled,
            "mentionIntakeEnabled": cmd.mention_intake_enabled,
            "callbackVerified": cmd.callback_verified
        }),
        &key,
    )
    .await?;

    let result = json!({ "settings": build_project_settings_doc(&tx, &project_key).await? });
    store_receipt(
        &tx,
        &actor.id,
        "project.forge_settings",
        &key,
        &request_str,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 4. Setup Templates & Checklists
// ---------------------------------------------------------------------------

pub async fn setup_template(
    actor: &auth::Actor,
    provider: &str,
    mode: &str,
    project_key: Option<&str>,
) -> Result<Value> {
    require_owner(actor)?;
    let provider = validate_provider(provider)?;
    forge_templates::validate_provider_mode(provider, mode.trim())?;

    let mut ctx = ProjectSetupContext::default();
    if let Some(pk) = project_key.filter(|s| !s.trim().is_empty()) {
        let c = database().await?;
        let doc = build_project_settings_doc(&c, pk.trim()).await?;
        ctx.project_key = Some(pk.trim().to_owned());
        if let Some(acct) = doc.get("account").filter(|v| !v.is_null())
            && acct.get("provider").and_then(Value::as_str) == Some(provider)
        {
            ctx.account_configured = true;
            ctx.host = acct.get("host").and_then(Value::as_str).map(str::to_owned);
            ctx.account_kind = acct
                .get("accountKind")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        ctx.repository_path = doc
            .get("repositoryPath")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        ctx.forge_binding_verified = doc
            .get("forgeBinding")
            .and_then(|b| b.get("status"))
            .and_then(Value::as_str)
            .is_some_and(|s| s == "verified")
            && doc
                .get("forgeBinding")
                .and_then(|b| b.get("provider"))
                .and_then(Value::as_str)
                == Some(provider);
        ctx.git_binding_verified = doc
            .get("gitBinding")
            .and_then(|b| b.get("status"))
            .and_then(Value::as_str)
            .is_some_and(|s| s == "verified");
        ctx.webhook_secret_configured = doc
            .get("webhookSecretRef")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        ctx.callback_verified = doc
            .get("callbackVerified")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }

    Ok(json!({
        "template": forge_templates::build_template(provider, mode.trim(), &ctx)?
    }))
}

// ---------------------------------------------------------------------------
// 5. Trusted Typed Broker Execution & Redacted Audit Log (F2 / T1)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrokerExecuteBody {
    idempotency_key: String,
    project_key: String,
    #[serde(default)]
    issue_id: Option<String>,
    #[serde(default)]
    scope_id: Option<String>,
    #[serde(default)]
    decision_id: Option<String>,
    binding_id: String,
    operation: String,
    target_host: String,
    target_repo: String,
    target_digest: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    head_branch: Option<String>,
    #[serde(default)]
    base_branch: Option<String>,
    #[serde(default)]
    ref_name: Option<String>,
    #[serde(default)]
    contributor_aliases: Vec<String>,
    #[serde(default)]
    pr_number: Option<u64>,
    #[serde(default)]
    comment_body: Option<String>,
}

fn build_operation(cmd: &BrokerExecuteBody) -> Result<BrokerOperation> {
    match cmd.operation.trim() {
        "open_pr" => Ok(BrokerOperation::OpenPullRequest {
            title: validate_short(cmd.title.as_deref().unwrap_or(""), true)?,
            head_branch: validate_short(cmd.head_branch.as_deref().unwrap_or(""), true)?,
            base_branch: validate_short(cmd.base_branch.as_deref().unwrap_or("main"), true)?,
            target_digest: validate_short(&cmd.target_digest, true)?,
        }),
        "git_push" => Ok(BrokerOperation::GitPush {
            ref_name: validate_short(cmd.ref_name.as_deref().unwrap_or(""), true)?,
            target_digest: validate_short(&cmd.target_digest, true)?,
            contributor_aliases: cmd
                .contributor_aliases
                .iter()
                .map(|a| validate_short(a, true))
                .collect::<Result<Vec<_>>>()?,
        }),
        "comment_pr" => {
            let pr_number = cmd.pr_number.filter(|n| *n > 0).ok_or_else(invalid)?;
            let body = cmd.comment_body.as_deref().unwrap_or("").trim();
            if body.is_empty() || body.chars().count() > 10_000 {
                return Err(invalid());
            }
            Ok(BrokerOperation::CommentPullRequest {
                pr_number,
                body: body.to_owned(),
                target_digest: validate_short(&cmd.target_digest, true)?,
            })
        }
        // Reject arbitrary shell commands or unknown operations.
        _ => Err(invalid()),
    }
}

pub async fn broker_execute(actor: &auth::Actor, body: Value) -> Result<Value> {
    let request_str = json!(["forge.broker_execute", &body]).to_string();
    let cmd: BrokerExecuteBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = validate_short(&cmd.idempotency_key, true)?;
    let project_key = validate_short(&cmd.project_key, true)?;
    let binding_id = validate_short(&cmd.binding_id, true)?;
    let target_host = validate_host(&cmd.target_host)?;
    let target_repo = validate_repo_path(&cmd.target_repo)?;
    let target_digest = validate_short(&cmd.target_digest, true)?;
    let op = build_operation(&cmd)?;

    let mut client = database().await?;

    // Phase 1: Validate actor, receipt, project authority, and binding preconditions.
    let (project_id, ctx) = {
        let tx = client.transaction().await?;
        verify_actor_enabled(&tx, actor).await?;

        if let Some(cached) =
            check_receipt(&tx, &actor.id, "forge.broker_execute", &key, &request_str).await?
        {
            return Ok(cached);
        }

        let proj = tx
            .query_opt(
                "SELECT p.id::text, p.archived_at IS NOT NULL, pv.rules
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
        let rules: Value = proj.get(2);
        if archived {
            return Err(conflict("archived_project"));
        }

        // Verify issue & scope if provided.
        let current_scope: Option<String> = if let Some(ref issue_id) = cmd.issue_id {
            let row = tx
                .query_opt(
                    "SELECT current_scope_id FROM issue
                     WHERE id = $1 AND project_id = $2::text::uuid",
                    &[issue_id, &project_id],
                )
                .await?
                .ok_or_else(missing)?;
            let scope: String = row.get(0);
            if let Some(ref req_scope) = cmd.scope_id
                && req_scope != &scope
            {
                return Err(conflict("stale_scope"));
            }
            Some(scope)
        } else {
            None
        };

        // Check project policy & exact-target decision authority at point of use (T1/F2).
        if let Some(policy_action) = op.policy_action() {
            match projects::policy_rule(&rules, policy_action) {
                "allow" => {}
                "deny" => {
                    insert_broker_audit(
                        &tx,
                        Some(&project_id),
                        cmd.issue_id.as_deref(),
                        &actor.id,
                        None,
                        None,
                        op.action_name(),
                        &target_host,
                        &target_repo,
                        &target_digest,
                        "blocked",
                        "policy_denied",
                        None,
                        &json!({ "policyAction": policy_action }),
                        &key,
                    )
                    .await?;
                    tx.commit().await?;
                    return Err(Error(
                        StatusCode::FORBIDDEN,
                        json!({ "error": "policy_denied", "action": policy_action }),
                    ));
                }
                _ => {
                    // "ask": require an approved, non-revoked, non-expired exact-target decision.
                    let Some(ref decision_id) = cmd.decision_id else {
                        insert_broker_audit(
                            &tx,
                            Some(&project_id),
                            cmd.issue_id.as_deref(),
                            &actor.id,
                            None,
                            None,
                            op.action_name(),
                            &target_host,
                            &target_repo,
                            &target_digest,
                            "blocked",
                            "decision_not_approved",
                            None,
                            &json!({ "policyAction": policy_action }),
                            &key,
                        )
                        .await?;
                        tx.commit().await?;
                        return Err(conflict("decision_not_approved"));
                    };
                    let drow = tx
                        .query_opt(
                            "SELECT d.project_id::text, d.issue_id, d.scope_id, d.action,
                                    d.target_digest, d.status,
                                    (d.expires_at IS NOT NULL AND d.expires_at <= clock_timestamp())
                             FROM decision_request d
                             JOIN local_workspace w ON w.id = d.workspace_id
                             WHERE d.id = $1",
                            &[decision_id],
                        )
                        .await?
                        .ok_or_else(missing)?;
                    let d_proj: String = drow.get(0);
                    let d_issue: Option<String> = drow.get(1);
                    let d_scope: Option<String> = drow.get(2);
                    let d_action: String = drow.get(3);
                    let d_digest: String = drow.get(4);
                    let d_status: String = drow.get(5);
                    let d_expired: bool = drow.get(6);

                    if d_proj != project_id || d_action != policy_action || d_issue != cmd.issue_id
                    {
                        return Err(invalid());
                    }
                    if d_digest != target_digest {
                        return Err(conflict("stale_target_digest"));
                    }
                    if let (Some(ds), Some(cs)) = (&d_scope, &current_scope)
                        && ds != cs
                    {
                        return Err(conflict("stale_scope"));
                    }
                    if d_status == "revoked" {
                        return Err(Error(
                            StatusCode::FORBIDDEN,
                            json!({ "error": "decision_revoked" }),
                        ));
                    }
                    if d_expired || d_status == "expired" {
                        return Err(conflict("decision_expired"));
                    }
                    if d_status != "approved" {
                        return Err(conflict("decision_not_approved"));
                    }
                }
            }
        }

        // Load binding strictly — ZERO fallback on missing, revoked, expired, unverified, or mismatched!
        let loaded = match load_binding_context(&tx, &binding_id).await {
            Ok(v) => v,
            Err(Error(StatusCode::NOT_FOUND, _)) => {
                insert_broker_audit(
                    &tx,
                    Some(&project_id),
                    cmd.issue_id.as_deref(),
                    &actor.id,
                    None,
                    None,
                    op.action_name(),
                    &target_host,
                    &target_repo,
                    &target_digest,
                    "blocked",
                    "binding_missing",
                    None,
                    &json!({ "requestedBindingId": binding_id }),
                    &key,
                )
                .await?;
                tx.commit().await?;
                return Err(conflict("binding_missing"));
            }
            Err(e) => return Err(e),
        };
        let (ctx, status, is_expired, version, repos, caps) = loaded;

        let block = |code: &'static str, http_status: StatusCode| -> Error {
            Error(http_status, json!({ "error": code }))
        };

        let violation: Option<(&'static str, StatusCode)> = if status == "revoked" {
            Some(("binding_revoked", StatusCode::CONFLICT))
        } else if status == "expired" || is_expired {
            Some(("binding_expired", StatusCode::CONFLICT))
        } else if status == "mismatch" {
            Some(("account_mismatch", StatusCode::CONFLICT))
        } else if status != "verified" {
            Some(("binding_unverified", StatusCode::CONFLICT))
        } else if op.requires_git_transport()
            && !matches!(ctx.binding_role.as_str(), "git_https" | "git_ssh")
        {
            Some(("transport_binding_required", StatusCode::CONFLICT))
        } else if op.requires_forge_cli() && ctx.binding_role != "forge_cli" {
            Some(("forge_cli_binding_required", StatusCode::CONFLICT))
        } else if !ctx.allowed_host.eq_ignore_ascii_case(&target_host) {
            Some(("host_not_allowed", StatusCode::FORBIDDEN))
        } else if !repos.iter().any(|r| r.eq_ignore_ascii_case(&target_repo)) {
            Some(("repository_not_permitted", StatusCode::FORBIDDEN))
        } else if let Some(req_cap) = op.required_capability()
            && !caps.iter().any(|c| c == req_cap)
        {
            Some(("capability_denied", StatusCode::FORBIDDEN))
        } else {
            None
        };

        if let Some((code, http_status)) = violation {
            if code == "binding_expired" && status != "expired" {
                tx.execute(
                    "UPDATE credential_binding
                     SET status = 'expired', setup_blocked_reason = 'expired',
                         version = version + 1, updated_at = clock_timestamp()
                     WHERE id = $1",
                    &[&binding_id],
                )
                .await?;
            }
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&binding_id),
                Some(version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                code,
                None,
                &json!({ "reason": code, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            return Err(block(code, http_status));
        }

        tx.commit().await?;
        (project_id, ctx)
    };

    // Phase 2: Build isolated CLI/Git invocation spec and call trusted broker adapter.
    let spec = IsolatedInvocationSpec::build(&ctx, &op, &target_repo);
    let exec_result = forge_broker::adapter().execute(&ctx, &op, &target_repo, &key, &spec);

    // Phase 3: Persist audit trail, last_used_at, events, and receipt.
    let tx = client.transaction().await?;
    match exec_result {
        Err(BrokerError::ExternalSetupBlocked(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                "external_setup_blocked",
                None,
                &json!({ "detail": safe_msg, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "external_setup_blocked", "message": safe_msg }),
            ))
        }
        Err(BrokerError::MissingSecretRef(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                "binding_missing",
                None,
                &json!({ "detail": safe_msg, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "binding_missing", "message": safe_msg }),
            ))
        }
        Err(BrokerError::ExpiredCredential(msg)) => {
            let safe_msg = redact_secrets(&msg, &[]);
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'expired', setup_blocked_reason = 'expired',
                     last_error = $2, version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&ctx.binding_id, &safe_msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                "binding_expired",
                None,
                &json!({ "detail": safe_msg, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({ "error": "binding_expired", "message": safe_msg }),
            ))
        }
        Err(BrokerError::HostMismatch { expected, actual }) => {
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                "host_not_allowed",
                None,
                &json!({ "expectedHost": expected, "actualHost": actual, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::FORBIDDEN,
                json!({ "error": "host_not_allowed", "expectedHost": expected, "actualHost": actual }),
            ))
        }
        Err(BrokerError::AccountMismatch { expected, actual }) => {
            let msg = format!(
                "Effective remote account {actual} did not match expected {expected}; blocked without fallback."
            );
            tx.execute(
                "UPDATE credential_binding
                 SET status = 'mismatch', setup_blocked_reason = 'account_mismatch',
                     verified_account_id = $2, last_error = $3,
                     version = version + 1, updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&ctx.binding_id, &actual, &msg],
            )
            .await?;
            insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "blocked",
                "account_mismatch",
                Some(&actual),
                &json!({ "expectedAccountId": expected, "actualAccountId": actual, "fallbackAttempted": false }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::CONFLICT,
                json!({
                    "error": "account_mismatch",
                    "expectedAccountId": expected,
                    "actualAccountId": actual
                }),
            ))
        }
        Ok(forge_broker::ExecutionOutcome::Uncertain {
            effective_account_id,
            detail,
        }) => {
            let safe_detail = redact_secrets(&detail, &[]);
            let audit_id = insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                "uncertain",
                "provider_outcome_uncertain",
                Some(&effective_account_id),
                &json!({ "detail": safe_detail, "invocation": spec.redacted_summary() }),
                &key,
            )
            .await?;
            tx.commit().await?;
            Err(Error(
                StatusCode::BAD_GATEWAY,
                json!({
                    "error": "provider_outcome_uncertain",
                    "auditId": audit_id,
                    "reconcileRequired": true,
                    "detail": safe_detail
                }),
            ))
        }
        Ok(forge_broker::ExecutionOutcome::Succeeded {
            effective_account_id,
            provider_ref,
            reconciled,
            sanitized_receipt,
        }) => {
            tx.execute(
                "UPDATE credential_binding
                 SET last_used_at = clock_timestamp(), updated_at = clock_timestamp()
                 WHERE id = $1",
                &[&ctx.binding_id],
            )
            .await?;

            let outcome_kind = if reconciled {
                "reconciled"
            } else {
                "succeeded"
            };
            let audit_id = insert_broker_audit(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                &actor.id,
                Some(&ctx.binding_id),
                Some(ctx.binding_version),
                op.action_name(),
                &target_host,
                &target_repo,
                &target_digest,
                outcome_kind,
                if reconciled { "reconciled" } else { "ok" },
                Some(&effective_account_id),
                &sanitized_receipt,
                &key,
            )
            .await?;

            record_workspace_event(
                &tx,
                Some(&project_id),
                cmd.issue_id.as_deref(),
                "broker_action",
                &audit_id,
                1,
                &actor.id,
                if reconciled {
                    "action.reconciled"
                } else {
                    "broker.action_executed"
                },
                &json!({
                    "auditId": audit_id,
                    "bindingId": ctx.binding_id,
                    "bindingVersion": ctx.binding_version,
                    "action": op.action_name(),
                    "targetHost": target_host,
                    "targetRepo": target_repo,
                    "targetDigest": target_digest,
                    "effectiveAccountId": effective_account_id,
                    "providerRef": provider_ref,
                    "reconciled": reconciled
                }),
                &key,
            )
            .await?;

            let result = json!({
                "execution": {
                    "auditId": audit_id,
                    "actorId": actor.id,
                    "bindingId": ctx.binding_id,
                    "bindingVersion": ctx.binding_version,
                    "action": op.action_name(),
                    "targetHost": target_host,
                    "targetRepo": target_repo,
                    "targetDigest": target_digest,
                    "effectiveAccountId": effective_account_id,
                    "providerRef": provider_ref,
                    "reconciled": reconciled,
                    "receipt": sanitized_receipt
                }
            });
            store_receipt(
                &tx,
                &actor.id,
                "forge.broker_execute",
                &key,
                &request_str,
                &result,
            )
            .await?;
            tx.commit().await?;
            Ok(result)
        }
    }
}

pub async fn list_broker_audit(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let c = database().await?;
    Ok(c.query_one(
        "SELECT jsonb_build_object(
             'entries',
             coalesce(jsonb_agg(jsonb_build_object(
                 'id', l.id,
                 'projectKey', p.key,
                 'issueId', l.issue_id,
                 'actorId', l.actor_id,
                 'bindingId', l.credential_binding_id,
                 'bindingVersion', l.binding_version,
                 'action', l.action,
                 'targetHost', l.target_host,
                 'targetRepo', l.target_repo,
                 'targetDigest', l.target_digest,
                 'outcome', l.outcome,
                 'reason', l.reason,
                 'effectiveAccountId', l.effective_account_id,
                 'receipt', l.sanitized_receipt,
                 'createdAt', l.created_at
             ) ORDER BY l.created_at DESC, l.id DESC), '[]'::jsonb)
         )
         FROM broker_audit_log l
         JOIN local_workspace w ON w.id = l.workspace_id
         LEFT JOIN project p ON p.id = l.project_id",
        &[],
    )
    .await?
    .get(0))
}
