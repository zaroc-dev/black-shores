//! The coordinator connection, configured by the owner in the browser (ADR-0023).
//!
//! Black Shores → coordinator: the adapter and address are stored in PostgreSQL, the API
//! key in `BS_CONFIG_DIR/coordinator.key` (mode 600, written atomically, never returned).
//! When the deployment sets `BS_COORDINATOR`, the environment wins and the browser only
//! shows it. Coordinator → Black Shores: the owner issues a bearer token through the
//! existing handover and can revoke it here.
use crate::{
    api::{Error, Result, database, forbidden, invalid},
    auth,
    coordinator::{self, Adapter, Hermes, Settings},
    projects,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio_postgres::GenericClient;

const KEY_FILE: &str = "coordinator.key";

static ENV_MANAGED: AtomicBool = AtomicBool::new(false);
static LISTEN: OnceLock<String> = OnceLock::new();

/// Recorded at startup: an explicit `BS_COORDINATOR` makes the connection read-only here.
pub fn set_env_managed(managed: bool) {
    ENV_MANAGED.store(managed, Ordering::Relaxed);
}

fn env_managed() -> bool {
    ENV_MANAGED.load(Ordering::Relaxed)
}

/// The API's own listen address, for the MCP address shown to the owner.
pub fn set_listen_addr(addr: std::net::SocketAddr) {
    let _ = LISTEN.set(addr.to_string());
}

static DIR_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Tests point the key file at a temporary directory instead of `BS_CONFIG_DIR`.
#[cfg(test)]
pub fn set_config_dir(dir: Option<PathBuf>) {
    *DIR_OVERRIDE.write().unwrap() = dir;
}

fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = DIR_OVERRIDE.read().unwrap().clone() {
        return Some(dir);
    }
    std::env::var_os("BS_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
}

fn key_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join(KEY_FILE))
}

fn read_key() -> Option<String> {
    let key = std::fs::read_to_string(key_path()?).ok()?;
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

/// Replace the key file atomically with owner-only permissions.
fn write_key(key: &str) -> crate::Result<()> {
    let path = key_path().ok_or("BS_CONFIG_DIR is not set")?;
    let tmp = path.with_extension("key.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(key.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn remove_key() {
    if let Some(path) = key_path() {
        let _ = std::fs::remove_file(path);
    }
}

fn valid_url(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() <= 500
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.split("://").nth(1).is_some_and(|rest| {
            let host = rest.split('/').next().unwrap_or("");
            !host.is_empty() && !host.contains('@')
        })
}

fn valid_key(key: &str) -> bool {
    // Hermes skips its API server for keys shorter than 16 characters.
    (16..=512).contains(&key.chars().count())
        && !key.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn install(adapter: Option<Adapter>) {
    let name = coordinator::settings().name.clone();
    coordinator::install(Settings { name, adapter });
}

/// Install the browser-configured connection at startup, unless the environment set one.
pub async fn load() -> crate::Result<()> {
    if env_managed() {
        return Ok(());
    }
    let c = crate::connect().await?;
    let row = c
        .query_opt(
            "SELECT c.adapter, c.url FROM coordinator_connection c
             JOIN local_workspace w ON w.id = c.workspace_id",
            &[],
        )
        .await?;
    if let Some(row) = row
        && row.get::<_, &str>(0) == "hermes"
    {
        let url: String = row.get(1);
        match read_key() {
            Some(key) => install(Some(Adapter::Hermes(Hermes::new(&url, key)?))),
            None => {
                eprintln!("Coordinator configured without a key; set it again under Integrations.")
            }
        }
    }
    Ok(())
}

async fn doc(c: &impl GenericClient) -> Result<Value> {
    let row = c
        .query_opt(
            "SELECT c.adapter, c.url, c.version FROM coordinator_connection c
             JOIN local_workspace w ON w.id = c.workspace_id",
            &[],
        )
        .await?;
    let settings = coordinator::settings();
    let label = settings.adapter.as_ref().map(Adapter::label);
    let (source, url, version): (&str, Option<String>, i32) = if env_managed() {
        let url = match &settings.adapter {
            Some(Adapter::Hermes(h)) => Some(h.base().to_owned()),
            _ => None,
        };
        ("environment", url, 0)
    } else {
        match &row {
            Some(r) if r.get::<_, &str>(0) == "hermes" => ("browser", r.get(1), r.get(2)),
            Some(r) => ("none", None, r.get(2)),
            None => ("none", None, 0),
        }
    };
    let access: Value = c
        .query_one(
            "SELECT jsonb_build_object(
                 'bound', cb.actor_id IS NOT NULL,
                 'actorId', cb.actor_id,
                 'generation', coalesce(cb.generation, 0),
                 'activeTokens', (SELECT count(*) FROM service_token t
                     WHERE t.workspace_id = w.id AND t.coordinator_generation = cb.generation
                       AND t.revoked_at IS NULL
                       AND (t.expires_at IS NULL OR t.expires_at > now())),
                 'issuedAt', (SELECT max(t.created_at) FROM service_token t
                     WHERE t.workspace_id = w.id AND t.coordinator_generation = cb.generation
                       AND t.revoked_at IS NULL))
             FROM local_workspace w
             LEFT JOIN coordinator_binding cb ON cb.workspace_id = w.id",
            &[],
        )
        .await?
        .get(0);
    Ok(json!({
        "source": source,
        "editable": !env_managed() && config_dir().is_some(),
        "configDirSet": config_dir().is_some(),
        "adapter": if source == "none" { Value::Null } else { json!(label.unwrap_or("hermes")) },
        "url": url,
        "keyStored": match source {
            "environment" => label.is_some(),
            "browser" => read_key().is_some(),
            _ => false,
        },
        "name": settings.name,
        "online": label.is_some() && crate::conversations::is_online(),
        "version": version,
        "access": access,
        "mcpUrl": LISTEN.get().map(|a| format!("http://{a}/api/mcp")),
    }))
}

fn require_owner(actor: &auth::Actor) -> Result<()> {
    if actor.id != "owner" || actor.kind != "human" {
        return Err(forbidden());
    }
    Ok(())
}

fn error(status: StatusCode, code: &str) -> Error {
    Error(status, json!({"error": code}))
}

fn check_doc(check: &coordinator::Check) -> Value {
    json!({
        "reachable": check.reachable,
        "authorized": check.authorized,
        "detail": check.detail,
    })
}

pub async fn get(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let c = database().await?;
    Ok(json!({"connection": doc(&c).await?}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SetConnection {
    adapter: String,
    #[serde(default)]
    url: Option<String>,
    /// Omitted: keep the stored key.
    #[serde(default)]
    api_key: Option<String>,
}

/// Save the connection, install it immediately and test it. Saving the same settings
/// again is harmless, so a retry after a lost response needs no receipt.
pub async fn set(actor: &auth::Actor, body: Value) -> Result<Value> {
    require_owner(actor)?;
    if env_managed() {
        return Err(error(
            StatusCode::CONFLICT,
            "coordinator_managed_by_environment",
        ));
    }
    if config_dir().is_none() {
        return Err(error(StatusCode::CONFLICT, "config_dir_unset"));
    }
    let cmd: SetConnection = serde_json::from_value(body).map_err(|_| invalid())?;
    let (adapter, url) = match cmd.adapter.as_str() {
        "none" if cmd.url.is_none() && cmd.api_key.is_none() => ("none", None),
        "hermes" => {
            let url = cmd.url.as_deref().map(str::trim).unwrap_or("");
            if !valid_url(url) {
                return Err(invalid());
            }
            ("hermes", Some(url.trim_end_matches('/').to_owned()))
        }
        _ => return Err(invalid()),
    };
    let new_key = match cmd.api_key.as_deref().map(str::trim) {
        Some(k) if valid_key(k) => Some(k.to_owned()),
        Some(_) => return Err(error(StatusCode::BAD_REQUEST, "invalid_api_key")),
        None => None,
    };
    let key = new_key.clone().or_else(read_key);
    if adapter == "hermes" && key.is_none() {
        return Err(error(StatusCode::BAD_REQUEST, "api_key_required"));
    }
    // Build the adapter before touching storage, so an invalid address changes nothing.
    let installed = match (&url, &key) {
        (Some(url), Some(key)) => Some(Adapter::Hermes(
            Hermes::new(url, key.clone()).map_err(crate::api::internal)?,
        )),
        _ => None,
    };

    let mut c = database().await?;
    let tx = c.transaction().await?;
    let version: i32 = tx
        .query_one(
            "INSERT INTO coordinator_connection(workspace_id, adapter, url)
             SELECT id, $1, $2 FROM local_workspace
             ON CONFLICT (workspace_id) DO UPDATE SET adapter = excluded.adapter,
                 url = excluded.url, version = coordinator_connection.version + 1,
                 updated_at = clock_timestamp()
             RETURNING version",
            &[&adapter, &url],
        )
        .await?
        .get(0);
    projects::record_planning_event(
        &tx,
        "coordinator",
        "connection",
        version,
        &actor.id,
        "coordinator.connection",
        // The key itself never enters events or the database.
        &json!({"adapter": adapter, "url": url, "keyChanged": new_key.is_some()}),
        &format!("connection-{version}"),
    )
    .await?;
    // Write the key before committing: a failed write leaves the previous settings.
    match &new_key {
        Some(k) => write_key(k).map_err(crate::api::internal)?,
        None if adapter == "none" => remove_key(),
        None => {}
    }
    tx.commit().await?;

    install(installed);
    let check = match &coordinator::settings().adapter {
        Some(a) => Some(a.check().await),
        None => None,
    };
    crate::conversations::set_online(check.as_ref().is_some_and(|c| c.reachable));
    Ok(json!({
        "connection": doc(&c).await?,
        "check": check.as_ref().map(check_doc),
    }))
}

/// Test the current connection without changing it.
pub async fn test(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let check = match &coordinator::settings().adapter {
        Some(a) => a.check().await,
        None => return Err(error(StatusCode::CONFLICT, "coordinator_unavailable")),
    };
    crate::conversations::set_online(check.reachable);
    let c = database().await?;
    Ok(json!({"connection": doc(&c).await?, "check": check_doc(&check)}))
}

/// Revoke the active coordinator's tokens. Issuing a new one is a handover.
pub async fn revoke_access(actor: &auth::Actor) -> Result<Value> {
    require_owner(actor)?;
    let mut c = database().await?;
    let tx = c.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT cb.generation FROM coordinator_binding cb
             JOIN local_workspace w ON w.id = cb.workspace_id FOR UPDATE OF cb",
            &[],
        )
        .await?;
    if let Some(row) = row {
        let generation: i32 = row.get(0);
        let revoked = tx
            .execute(
                "UPDATE service_token SET revoked_at = clock_timestamp()
                 WHERE workspace_id = (SELECT id FROM local_workspace)
                   AND coordinator_generation = $1 AND revoked_at IS NULL",
                &[&generation],
            )
            .await?;
        if revoked > 0 {
            let id = format!("access-{generation}");
            let version: i32 = tx
                .query_one(
                    "SELECT coalesce(max(version), 0) + 1 FROM planning_event
                     WHERE aggregate_kind = 'coordinator' AND aggregate_id = $1",
                    &[&id],
                )
                .await?
                .get(0);
            projects::record_planning_event(
                &tx,
                "coordinator",
                &id,
                version,
                &actor.id,
                "coordinator.access_revoked",
                &json!({"generation": generation, "revoked": revoked}),
                &format!("{id}-{version}"),
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(json!({"connection": doc(&c).await?}))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn urls_and_keys() {
        assert!(valid_url("http://127.0.0.1:8642"));
        assert!(valid_url("https://hermes.lan/base"));
        assert!(!valid_url("ftp://x"));
        assert!(!valid_url("http://"));
        assert!(!valid_url("http://user:pw@host"));
        assert!(!valid_url("http://host name"));
        assert!(valid_key("abcdefghijklmnop"));
        assert!(!valid_key("short"));
        assert!(!valid_key("has a space in it ok"));
    }
}
