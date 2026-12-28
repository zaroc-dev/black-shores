//! Owner authentication: password sign-in, database-backed sessions and request
//! origin checks. The actor always comes from the verified session, never the request.
use crate::{
    api::{Error, Result, forbidden, invalid},
    connect,
};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json,
    extract::{Request, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock, RwLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every private request needs an owner session.
    Required,
    /// Loopback development and fixture tests only: requests act as the owner.
    LocalTestStub,
}

static MODE: RwLock<Option<Mode>> = RwLock::new(None);

pub fn mode() -> Mode {
    if let Some(mode) = *MODE.read().unwrap() {
        return mode;
    }
    if cfg!(test) {
        Mode::LocalTestStub
    } else {
        Mode::Required
    }
}

pub fn set_mode(mode: Mode) {
    *MODE.write().unwrap() = Some(mode);
}

pub fn parse_mode(raw: Option<&str>) -> crate::Result<Mode> {
    match raw {
        None | Some("required") => Ok(Mode::Required),
        Some("local_test_stub") => Ok(Mode::LocalTestStub),
        Some(other) => Err(format!("unknown BS_AUTH_MODE: {other}").into()),
    }
}

struct Settings {
    cookie_secure: bool,
    trusted_origins: Vec<String>,
}

fn settings() -> &'static Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    SETTINGS.get_or_init(|| Settings {
        cookie_secure: matches!(
            std::env::var("BS_COOKIE_SECURE").as_deref(),
            Ok("1" | "true")
        ),
        trusted_origins: std::env::var("BS_TRUSTED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(|o| o.trim().trim_end_matches('/').to_owned())
            .filter(|o| !o.is_empty())
            .collect(),
    })
}

/// Validate operator-supplied settings at startup so a typo fails closed.
pub fn validate_settings() -> crate::Result<()> {
    for origin in &settings().trusted_origins {
        let ok = (origin.starts_with("https://") || origin.starts_with("http://"))
            && !origin.contains('*')
            && origin.splitn(4, '/').nth(3).is_none();
        if !ok {
            return Err(format!("invalid BS_TRUSTED_ORIGINS entry: {origin}").into());
        }
    }
    Ok(())
}

const SESSION_DAYS: i32 = 30;
const IDLE_DAYS: i32 = 7;
pub const CSRF_HEADER: &str = "x-requested-with";
pub const CSRF_VALUE: &str = "black-shores";

/// The authenticated actor of the current request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    pub id: String,
    pub kind: String,
    pub coordinator_generation: Option<i32>,
}

impl Actor {
    pub fn owner() -> Self {
        Self {
            id: "owner".to_owned(),
            kind: "human".to_owned(),
            coordinator_generation: None,
        }
    }
}

fn error(status: StatusCode, code: &str) -> Error {
    Error(status, json!({ "error": code }))
}

pub fn unauthenticated() -> Error {
    error(StatusCode::UNAUTHORIZED, "unauthenticated")
}

fn cookie_name() -> &'static str {
    if settings().cookie_secure {
        "__Host-bs_session"
    } else {
        "bs_session"
    }
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    let name = cookie_name();
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?
        .trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_owned())
    }
}

fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Issue a hashed bearer token for a non-browser actor (coordinator, specialist, service).
pub async fn issue_service_token(
    tx: &tokio_postgres::Transaction<'_>,
    actor_id: &str,
    coordinator_generation: Option<i32>,
    label: &str,
) -> Result<String> {
    let token = format!("bs_tok_{}", new_token());
    let label: String = label.trim().chars().take(200).collect();
    tx.execute(
        "INSERT INTO service_token(workspace_id, actor_id, coordinator_generation, token_hash, label)
         SELECT id, $1, $2, $3, $4 FROM local_workspace",
        &[&actor_id, &coordinator_generation, &digest(&token), &label],
    )
    .await?;
    Ok(token)
}

fn cookie(value: &str, max_age: i64) -> HeaderValue {
    let secure = if settings().cookie_secure {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}",
        cookie_name()
    ))
    .expect("cookie header")
}

fn is_write(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Browsers cannot attach a custom header to a cross-site request without a CORS
/// preflight, which this server never grants. Origin, when sent, must also match.
fn check_origin(headers: &HeaderMap) -> Result<()> {
    if headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok()) != Some(CSRF_VALUE) {
        return Err(error(StatusCode::FORBIDDEN, "csrf_failed"));
    }
    let Some(origin) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let origin = origin
        .to_str()
        .map_err(|_| error(StatusCode::FORBIDDEN, "untrusted_origin"))?;
    if settings().trusted_origins.iter().any(|o| o == origin) {
        return Ok(());
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let origin_host = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    match (origin_host, host) {
        (Some(o), Some(h)) if o.eq_ignore_ascii_case(h) => Ok(()),
        _ => Err(error(StatusCode::FORBIDDEN, "untrusted_origin")),
    }
}

const PUBLIC: &[&str] = &[
    "/api/ready",
    "/api/auth/session",
    "/api/auth/login",
    "/api/auth/setup",
    "/api/auth/logout",
];

/// The only routes a worker token may call: claim and its own leased run's reports.
fn worker_route(path: &str) -> bool {
    path == "/api/worker/claim" || path.starts_with("/api/worker/runs/")
}

/// Resolve the authenticated actor (bearer service token or owner cookie session) for every route.
pub async fn guard(mut req: Request, next: Next) -> Response {
    if let Some(token) = bearer_token(req.headers()) {
        let mut res = async {
            if PUBLIC.contains(&req.uri().path()) {
                return Ok(next.run(req).await);
            }
            let actor = verify_bearer(&token).await?;
            if actor.kind == "worker" && !worker_route(req.uri().path()) {
                // A worker token authorizes the lease protocol and nothing else: no
                // reads, actions, events, MCP or supervisory commands.
                return Err(Error(
                    StatusCode::FORBIDDEN,
                    json!({ "error": "forbidden", "reason": "worker_scope" }),
                ));
            }
            req.extensions_mut().insert(actor);
            Ok::<_, Error>(next.run(req).await)
        }
        .await
        .unwrap_or_else(IntoResponse::into_response);
        let headers = res.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::VARY, HeaderValue::from_static("Authorization"));
        return res;
    }
    if mode() == Mode::LocalTestStub {
        req.extensions_mut().insert(Actor::owner());
        return next.run(req).await;
    }
    let mut res = async {
        if is_write(req.method()) {
            check_origin(req.headers())?;
        }
        if PUBLIC.contains(&req.uri().path()) {
            return Ok(next.run(req).await);
        }
        let actor_id = verify_session(req.headers())
            .await?
            .ok_or_else(unauthenticated)?;
        req.extensions_mut().insert(Actor {
            id: actor_id,
            kind: "human".to_owned(),
            coordinator_generation: None,
        });
        Ok::<_, Error>(next.run(req).await)
    }
    .await
    .unwrap_or_else(IntoResponse::into_response);
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::VARY, HeaderValue::from_static("Cookie"));
    res
}

async fn verify_bearer(token: &str) -> Result<Actor> {
    let c = connect().await.map_err(crate::api::internal)?;
    let row = c
        .query_opt(
            "SELECT a.id, a.kind, a.disabled_at IS NOT NULL, st.coordinator_generation,
                    st.revoked_at IS NOT NULL,
                    st.expires_at IS NOT NULL AND st.expires_at <= now(),
                    cb.actor_id, cb.generation
             FROM service_token st
             JOIN local_workspace w ON w.id = st.workspace_id
             JOIN actor a ON a.workspace_id = st.workspace_id AND a.id = st.actor_id
             LEFT JOIN coordinator_binding cb ON cb.workspace_id = st.workspace_id
             WHERE st.token_hash = $1",
            &[&digest(token)],
        )
        .await?
        .ok_or_else(unauthenticated)?;
    let actor_id: String = row.get(0);
    let kind: String = row.get(1);
    let disabled: bool = row.get(2);
    let token_gen: Option<i32> = row.get(3);
    let revoked: bool = row.get(4);
    let expired: bool = row.get(5);
    let bound_actor: Option<String> = row.get(6);
    let bound_gen: Option<i32> = row.get(7);
    if expired {
        return Err(unauthenticated());
    }
    if let Some(gen_num) = token_gen
        && (bound_actor.as_deref() != Some(actor_id.as_str()) || bound_gen != Some(gen_num))
    {
        return Err(Error(
            StatusCode::FORBIDDEN,
            json!({ "error": "forbidden", "reason": "coordinator_replaced" }),
        ));
    }
    if revoked {
        return Err(unauthenticated());
    }
    if disabled {
        return Err(forbidden());
    }
    Ok(Actor {
        id: actor_id,
        kind,
        coordinator_generation: token_gen,
    })
}

async fn verify_session(headers: &HeaderMap) -> Result<Option<String>> {
    let Some(token) = session_token(headers) else {
        return Ok(None);
    };
    let c = connect().await.map_err(crate::api::internal)?;
    Ok(c.query_opt(
        "UPDATE auth_session s SET last_seen_at = now()
         FROM actor a
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()
           AND s.last_seen_at > now() - make_interval(days => $2)
           AND a.id = s.actor_id AND a.disabled_at IS NULL
         RETURNING s.actor_id",
        &[&digest(&token), &IDLE_DAYS],
    )
    .await?
    .map(|r| r.get(0)))
}

fn validate_password(password: &str) -> Result<()> {
    let len = password.chars().count();
    if !(12..=1024).contains(&len) || password.trim().is_empty() {
        return Err(error(StatusCode::BAD_REQUEST, "weak_password"));
    }
    Ok(())
}

async fn hash_password(password: String) -> crate::Result<String> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| e.to_string())
    })
    .await?
    .map_err(Into::into)
}

async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .map(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

// Failed sign-ins are rate limited across the installation (one owner).
static FAILURES: Mutex<VecDeque<Instant>> = Mutex::new(VecDeque::new());
const MAX_FAILURES: usize = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(600);

fn throttled() -> bool {
    let mut f = FAILURES.lock().unwrap();
    while f.front().is_some_and(|t| t.elapsed() > FAILURE_WINDOW) {
        f.pop_front();
    }
    f.len() >= MAX_FAILURES
}

fn record_failure() {
    FAILURES.lock().unwrap().push_back(Instant::now());
}

#[cfg(test)]
pub fn reset_failures() {
    FAILURES.lock().unwrap().clear();
}

fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect()
}

async fn create_session(
    tx: &tokio_postgres::Transaction<'_>,
    actor: &str,
    headers: &HeaderMap,
) -> Result<HeaderValue> {
    let token = new_token();
    tx.execute(
        "INSERT INTO auth_session(actor_id, token_hash, user_agent, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(days => $4))",
        &[&actor, &digest(&token), &user_agent(headers), &SESSION_DAYS],
    )
    .await?;
    Ok(cookie(&token, i64::from(SESSION_DAYS) * 86_400))
}

fn with_cookie(body: Value, cookie: HeaderValue) -> Response {
    let mut res = Json(body).into_response();
    res.headers_mut().append(header::SET_COOKIE, cookie);
    res
}

async fn owner_name<C: tokio_postgres::GenericClient>(c: &C, actor: &str) -> Result<Value> {
    Ok(c.query_opt(
        "SELECT jsonb_build_object('id', id, 'name', name) FROM actor
         WHERE id = $1 AND disabled_at IS NULL",
        &[&actor],
    )
    .await?
    .map(|r| r.get(0))
    .unwrap_or(Value::Null))
}

pub async fn session(headers: HeaderMap) -> Result<Json<Value>> {
    let c = connect().await.map_err(crate::api::internal)?;
    let setup_required = c
        .query_opt("SELECT FROM owner_credential WHERE actor_id = 'owner'", &[])
        .await?
        .is_none();
    let (mode, actor) = match mode() {
        Mode::LocalTestStub => ("local_test_stub", Some("owner".to_owned())),
        Mode::Required => ("required", verify_session(&headers).await?),
    };
    let actor_doc = match &actor {
        Some(a) => owner_name(&c, a).await?,
        None => Value::Null,
    };
    Ok(Json(json!({
        "mode": mode,
        "authenticated": !actor_doc.is_null(),
        "setupRequired": mode == "required" && setup_required,
        "actor": actor_doc,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    password: String,
}

pub async fn login(
    headers: HeaderMap,
    body: std::result::Result<Json<Login>, JsonRejection>,
) -> Result<Response> {
    if mode() != Mode::Required {
        return Err(error(StatusCode::CONFLICT, "authentication_disabled"));
    }
    let Json(Login { password }) = body.map_err(|_| invalid())?;
    if throttled() {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"));
    }
    let mut c = connect().await.map_err(crate::api::internal)?;
    let hash: Option<String> = c
        .query_opt(
            "SELECT o.password_hash FROM owner_credential o
             JOIN actor a ON a.id = o.actor_id
             WHERE o.actor_id = 'owner' AND a.disabled_at IS NULL",
            &[],
        )
        .await?
        .map(|r| r.get(0));
    let Some(hash) = hash else {
        record_failure();
        return Err(unauthenticated());
    };
    if password.len() > 1024 || !verify_password(password, hash).await {
        record_failure();
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_credentials"));
    }
    let tx = c.transaction().await?;
    let cookie = create_session(&tx, "owner", &headers).await?;
    let actor = owner_name(&tx, "owner").await?;
    tx.commit().await?;
    Ok(with_cookie(
        json!({"authenticated": true, "actor": actor}),
        cookie,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// Optional: an installation without an owner is claimed by its first visitor. A token
    /// from `create-setup-token`, when given, must still be valid.
    #[serde(default)]
    token: Option<String>,
    password: String,
    #[serde(default)]
    name: Option<String>,
}

pub async fn setup(
    headers: HeaderMap,
    body: std::result::Result<Json<Setup>, JsonRejection>,
) -> Result<Response> {
    if mode() != Mode::Required {
        return Err(error(StatusCode::CONFLICT, "authentication_disabled"));
    }
    let Json(Setup {
        token,
        password,
        name,
    }) = body.map_err(|_| invalid())?;
    if throttled() {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"));
    }
    validate_password(&password)?;
    let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
    if name.as_ref().is_some_and(|n| n.chars().count() > 100) {
        return Err(invalid());
    }
    let hash = hash_password(password)
        .await
        .map_err(crate::api::internal)?;
    let mut c = connect().await.map_err(crate::api::internal)?;
    let tx = c.transaction().await?;
    tx.execute(
        "SELECT FROM workspace WHERE owner_actor_id = 'owner' FOR UPDATE",
        &[],
    )
    .await?;
    if tx
        .query_opt("SELECT FROM owner_credential WHERE actor_id = 'owner'", &[])
        .await?
        .is_some()
    {
        return Err(error(StatusCode::CONFLICT, "already_set_up"));
    }
    if let Some(token) = token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let used = tx
            .execute(
                "UPDATE auth_setup_token SET used_at = now()
                 WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()",
                &[&digest(token)],
            )
            .await?;
        if used != 1 {
            record_failure();
            return Err(error(StatusCode::UNAUTHORIZED, "invalid_setup_token"));
        }
    }
    tx.execute(
        "INSERT INTO owner_credential(actor_id, password_hash) VALUES ('owner', $1)",
        &[&hash],
    )
    .await?;
    if let Some(name) = &name {
        tx.execute("UPDATE actor SET name = $1 WHERE id = 'owner'", &[name])
            .await?;
    }
    let cookie = create_session(&tx, "owner", &headers).await?;
    let actor = owner_name(&tx, "owner").await?;
    tx.commit().await?;
    Ok(with_cookie(
        json!({"authenticated": true, "actor": actor}),
        cookie,
    ))
}

pub async fn logout(headers: HeaderMap) -> Result<Response> {
    if let Some(token) = session_token(&headers) {
        let c = connect().await.map_err(crate::api::internal)?;
        c.execute(
            "UPDATE auth_session SET revoked_at = now()
             WHERE token_hash = $1 AND revoked_at IS NULL",
            &[&digest(&token)],
        )
        .await?;
    }
    Ok(with_cookie(json!({"authenticated": false}), cookie("", 0)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PasswordChange {
    current_password: String,
    new_password: String,
}

/// Change the owner password and end every other session.
pub async fn change_password(
    headers: HeaderMap,
    body: std::result::Result<Json<PasswordChange>, JsonRejection>,
) -> Result<Response> {
    if mode() != Mode::Required {
        return Err(error(StatusCode::CONFLICT, "authentication_disabled"));
    }
    let Json(PasswordChange {
        current_password,
        new_password,
    }) = body.map_err(|_| invalid())?;
    validate_password(&new_password)?;
    if throttled() {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"));
    }
    let mut c = connect().await.map_err(crate::api::internal)?;
    let hash: String = c
        .query_opt(
            "SELECT password_hash FROM owner_credential WHERE actor_id = 'owner'",
            &[],
        )
        .await?
        .ok_or_else(forbidden)?
        .get(0);
    if current_password.len() > 1024 || !verify_password(current_password, hash).await {
        record_failure();
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_credentials"));
    }
    let new_hash = hash_password(new_password)
        .await
        .map_err(crate::api::internal)?;
    let tx = c.transaction().await?;
    tx.execute(
        "UPDATE owner_credential SET password_hash = $1, updated_at = now()
         WHERE actor_id = 'owner'",
        &[&new_hash],
    )
    .await?;
    tx.execute(
        "UPDATE auth_session SET revoked_at = now()
         WHERE actor_id = 'owner' AND revoked_at IS NULL",
        &[],
    )
    .await?;
    let cookie = create_session(&tx, "owner", &headers).await?;
    tx.commit().await?;
    Ok(with_cookie(json!({"authenticated": true}), cookie))
}

/// `black-shores create-setup-token`: print a one-time token for first sign-in.
pub async fn create_setup_token(ttl_minutes: i32) -> crate::Result<String> {
    if !(1..=1440).contains(&ttl_minutes) {
        return Err("--ttl-minutes must be between 1 and 1440".into());
    }
    let c = connect().await?;
    if c.query_opt("SELECT FROM owner_credential WHERE actor_id = 'owner'", &[])
        .await?
        .is_some()
    {
        return Err("the owner password is already set; use set-owner-password to reset it".into());
    }
    let token = format!("bs_setup_{}", new_token());
    c.execute(
        "INSERT INTO auth_setup_token(token_hash, expires_at)
         VALUES ($1, now() + make_interval(mins => $2))",
        &[&digest(&token), &ttl_minutes],
    )
    .await?;
    Ok(token)
}

/// `black-shores set-owner-password`: set or reset the password from stdin and
/// revoke all existing sessions.
pub async fn set_owner_password(password: &str) -> crate::Result<()> {
    validate_password(password).map_err(|_| "password must be 12 to 1024 characters")?;
    let hash = hash_password(password.to_owned()).await?;
    let mut c = connect().await?;
    let tx = c.transaction().await?;
    tx.execute(
        "INSERT INTO owner_credential(actor_id, password_hash) VALUES ('owner', $1)
         ON CONFLICT (actor_id) DO UPDATE SET password_hash = excluded.password_hash,
             updated_at = now()",
        &[&hash],
    )
    .await?;
    tx.execute(
        "UPDATE auth_session SET revoked_at = now()
         WHERE actor_id = 'owner' AND revoked_at IS NULL",
        &[],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
