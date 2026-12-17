use super::*;
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Restores the process-global test defaults even when an assertion fails.
struct ModeGuard;

impl Drop for ModeGuard {
    fn drop(&mut self) {
        auth::set_mode(auth::Mode::LocalTestStub);
        set_fixtures(true);
        coordinator::uninstall();
        auth::reset_failures();
        crate::connection::set_config_dir(None);
        crate::connection::set_env_managed(false);
    }
}

struct Reply {
    status: u16,
    body: Value,
    cookie: Option<String>,
}

#[derive(Default)]
struct Req<'a> {
    cookie: Option<&'a str>,
    bearer: Option<&'a str>,
    origin: Option<&'a str>,
    no_csrf: bool,
}

async fn send(method: &str, path: &str, body: Value, opts: Req<'_>) -> Reply {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/{path}"))
        .header("host", "shores.test")
        .header("content-type", "application/json");
    if !opts.no_csrf {
        req = req.header(auth::CSRF_HEADER, auth::CSRF_VALUE);
    }
    if let Some(cookie) = opts.cookie {
        req = req.header("cookie", cookie);
    }
    if let Some(token) = opts.bearer {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    if let Some(origin) = opts.origin {
        req = req.header("origin", origin);
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let res = api::service(get(ready))
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let cookie = res
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned());
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    Reply {
        status,
        body,
        cookie,
    }
}

async fn get_as(path: &str, cookie: Option<&str>) -> Reply {
    send(
        "GET",
        path,
        Value::Null,
        Req {
            cookie,
            ..Req::default()
        },
    )
    .await
}

async fn post_as(path: &str, body: Value, cookie: Option<&str>) -> Reply {
    send(
        "POST",
        path,
        body,
        Req {
            cookie,
            origin: Some("https://shores.test"),
            ..Req::default()
        },
    )
    .await
}

const PASSWORD: &str = "correct horse battery staple";

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn owner_session_required_for_private_routes() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("auth_required", &lock).await?;
    let _mode = ModeGuard;
    auth::set_mode(auth::Mode::Required);
    auth::reset_failures();

    // Readiness and session probing stay public; private reads and writes do not.
    assert_eq!(get_as("ready", None).await.status, 200);
    let probe = get_as("auth/session", None).await;
    assert_eq!(probe.status, 200);
    assert_eq!(probe.body["authenticated"], false);
    assert_eq!(probe.body["setupRequired"], true);
    assert_eq!(probe.body["mode"], "required");
    for path in [
        "projects",
        "projects/WEB/board",
        "conversations",
        "artifacts",
    ] {
        let res = get_as(path, None).await;
        assert_eq!(res.status, 401, "{path}");
        assert_eq!(res.body["error"], "unauthenticated");
        assert!(!res.body.to_string().contains("Atlas"));
    }
    let create = json!({"idempotencyKey":"p1","expectedVersion":0,"key":"OPS","name":"Operations"});
    assert_eq!(post_as("projects", create.clone(), None).await.status, 401);

    // First sign-in needs the one-time token printed by the operator command.
    let token = auth::create_setup_token(30).await?;
    let setup = |token: &str| json!({"token": token, "password": PASSWORD, "name": "Ada"});
    let no_csrf = send(
        "POST",
        "auth/setup",
        setup(&token),
        Req {
            no_csrf: true,
            ..Req::default()
        },
    )
    .await;
    assert_eq!(no_csrf.status, 403);
    assert_eq!(no_csrf.body["error"], "csrf_failed");
    let bad = post_as("auth/setup", setup("bs_setup_wrong"), None).await;
    assert_eq!(bad.status, 401);
    assert_eq!(bad.body["error"], "invalid_setup_token");
    let weak = post_as(
        "auth/setup",
        json!({"token": token, "password": "short"}),
        None,
    )
    .await;
    assert_eq!(weak.body["error"], "weak_password");
    let ok = post_as("auth/setup", setup(&token), None).await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["actor"]["name"], "Ada");
    let cookie = ok.cookie.expect("session cookie");
    assert!(cookie.starts_with("bs_session="));
    let again = post_as("auth/setup", setup(&token), None).await;
    assert_eq!(again.body["error"], "already_set_up");
    assert!(auth::create_setup_token(30).await.is_err());

    // The stored credential is a salted Argon2id hash, never the password or token.
    let db = connect().await?;
    let stored: String = db
        .query_one("SELECT password_hash FROM owner_credential", &[])
        .await?
        .get(0);
    assert!(stored.starts_with("$argon2id$") && !stored.contains(PASSWORD));
    let leaked: i64 = db
        .query_one(
            "SELECT count(*) FROM auth_session
             WHERE token_hash = convert_to($1, 'UTF8')",
            &[&cookie.split_once('=').unwrap().1],
        )
        .await?
        .get(0);
    assert_eq!(leaked, 0);

    let session = get_as("auth/session", Some(&cookie)).await;
    assert_eq!(session.body["authenticated"], true);
    assert_eq!(session.body["setupRequired"], false);
    assert_eq!(get_as("projects", Some(&cookie)).await.status, 200);

    // Writes need the custom header, and Origin when sent must match the host.
    let cross = send(
        "POST",
        "projects",
        create.clone(),
        Req {
            cookie: Some(&cookie),
            origin: Some("https://evil.test"),
            ..Req::default()
        },
    )
    .await;
    assert_eq!(cross.status, 403);
    assert_eq!(cross.body["error"], "untrusted_origin");
    let headerless = send(
        "POST",
        "projects",
        create.clone(),
        Req {
            cookie: Some(&cookie),
            no_csrf: true,
            ..Req::default()
        },
    )
    .await;
    assert_eq!(headerless.body["error"], "csrf_failed");
    let created = post_as("projects", create.clone(), Some(&cookie)).await;
    assert_eq!(created.status, 200, "{}", created.body);
    // The command receipt is attributed to the session's actor.
    let receipt_actor: String = db
        .query_one(
            "SELECT actor_id FROM command_receipt WHERE idempotency_key = 'p1'",
            &[],
        )
        .await?
        .get(0);
    assert_eq!(receipt_actor, "owner");
    // A request cannot claim a different actor.
    let spoof = post_as(
        "projects",
        json!({"idempotencyKey":"p2","expectedVersion":0,"key":"ALT","name":"Alt","actor":"specialist"}),
        Some(&cookie),
    )
    .await;
    assert_eq!(spoof.status, 400);

    // Wrong passwords fail; logout revokes the session server-side.
    let wrong = post_as("auth/login", json!({"password": "not the password!"}), None).await;
    assert_eq!(wrong.status, 401);
    assert_eq!(wrong.body["error"], "invalid_credentials");
    let second = post_as("auth/login", json!({"password": PASSWORD}), None).await;
    assert_eq!(second.status, 200);
    let second = second.cookie.unwrap();
    let out = post_as("auth/logout", Value::Null, Some(&cookie)).await;
    assert_eq!(out.status, 200);
    assert!(out.cookie.unwrap().ends_with('='));
    assert_eq!(get_as("projects", Some(&cookie)).await.status, 401);
    assert_eq!(get_as("projects", Some(&second)).await.status, 200);

    // Changing the password ends every other session.
    let changed = post_as(
        "auth/password",
        json!({"currentPassword": PASSWORD, "newPassword": "a different passphrase"}),
        Some(&second),
    )
    .await;
    assert_eq!(changed.status, 200);
    let third = changed.cookie.unwrap();
    assert_eq!(get_as("projects", Some(&second)).await.status, 401);
    assert_eq!(get_as("projects", Some(&third)).await.status, 200);

    // An operator reset revokes everything; disabling the owner locks them out.
    auth::set_owner_password("operator reset passphrase").await?;
    assert_eq!(get_as("projects", Some(&third)).await.status, 401);
    let fourth = post_as(
        "auth/login",
        json!({"password": "operator reset passphrase"}),
        None,
    )
    .await
    .cookie
    .unwrap();
    db.execute(
        "UPDATE actor SET disabled_at = now() WHERE id = 'owner'",
        &[],
    )
    .await?;
    assert_eq!(get_as("projects", Some(&fourth)).await.status, 401);
    assert_eq!(
        post_as(
            "auth/login",
            json!({"password": "operator reset passphrase"}),
            None
        )
        .await
        .status,
        401
    );

    // Repeated failures are throttled.
    auth::reset_failures();
    for _ in 0..10 {
        post_as("auth/login", json!({"password": "wrong wrong wrong"}), None).await;
    }
    let throttled = post_as("auth/login", json!({"password": "wrong wrong wrong"}), None).await;
    assert_eq!(throttled.status, 429);
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn expired_sessions_and_tokens_are_rejected() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("auth_expiry", &lock).await?;
    let _mode = ModeGuard;
    auth::set_mode(auth::Mode::Required);
    auth::reset_failures();
    let db = connect().await?;
    let token = auth::create_setup_token(5).await?;
    db.execute("UPDATE auth_setup_token SET expires_at = now()", &[])
        .await?;
    let expired = post_as(
        "auth/setup",
        json!({"token": token, "password": PASSWORD}),
        None,
    )
    .await;
    assert_eq!(expired.body["error"], "invalid_setup_token");

    auth::set_owner_password(PASSWORD).await?;
    let cookie = post_as("auth/login", json!({"password": PASSWORD}), None)
        .await
        .cookie
        .unwrap();
    db.execute(
        "UPDATE auth_session SET last_seen_at = now() - interval '8 days'",
        &[],
    )
    .await?;
    assert_eq!(get_as("projects", Some(&cookie)).await.status, 401);
    let cookie = post_as("auth/login", json!({"password": PASSWORD}), None)
        .await
        .cookie
        .unwrap();
    db.execute(
        "UPDATE auth_session SET expires_at = now() WHERE revoked_at IS NULL",
        &[],
    )
    .await?;
    assert_eq!(get_as("projects", Some(&cookie)).await.status, 401);
    Ok(())
}

/// An installation that applied migrations 1–5 with the old built-in examples, ran
/// their fixture work, and then upgrades: every demonstration record disappears while
/// real owner data stays.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn upgrade_removes_demonstration_data() -> Result<()> {
    let _lock = DB_TEST_LOCK.lock().await;
    let admin = connect_db("postgres").await?;
    admin
        .execute("DROP DATABASE IF EXISTS demo_upgrade", &[])
        .await?;
    admin.execute("CREATE DATABASE demo_upgrade", &[]).await?;
    drop(admin);
    *TEST_DB.write().unwrap() = Some("demo_upgrade".into());
    let _db = crate::tests::DbGuard;
    let _mode = ModeGuard;
    {
        let mut c = connect().await?;
        let tx = c.transaction().await?;
        tx.batch_execute(
            "CREATE TABLE schema_migrations (
                 version integer PRIMARY KEY,
                 applied_at timestamptz NOT NULL DEFAULT now())",
        )
        .await?;
        for (version, sql) in [
            (1, include_str!("../migrations/001_workspace.sql")),
            (2, include_str!("../migrations/002_review.sql")),
            (3, include_str!("../migrations/003_projects.sql")),
            (4, include_str!("../migrations/004_epics.sql")),
            (5, include_str!("../migrations/005_scopes_dependencies.sql")),
        ] {
            tx.batch_execute(sql).await?;
            tx.execute(
                "INSERT INTO schema_migrations(version) VALUES ($1)",
                &[&version],
            )
            .await?;
        }
        tx.commit().await?;
    }
    // Old fixture runs finish, producing revisions, blobs and specialist receipts.
    fake::drain().await?;
    let c = connect().await?;
    let revisions: i64 = c
        .query_one("SELECT count(*) FROM revision", &[])
        .await?
        .get(0);
    assert_eq!(revisions, 2);
    // Real owner work created before the upgrade.
    crate::tests::post(
        "projects",
        json!({"idempotencyKey":"real","expectedVersion":0,"key":"REAL","name":"Real work"}),
    )
    .await;
    crate::tests::post(
        "projects/REAL/issues",
        json!({"idempotencyKey":"real-issue","expectedVersion":1,"title":"Keep me"}),
    )
    .await;

    set_fixtures(false);
    migrate().await?;
    assert_eq!(ready().await.0, StatusCode::OK);
    let count = |table: &'static str| {
        let c = &c;
        async move {
            c.query_one(&format!("SELECT count(*) FROM {table}"), &[])
                .await
                .unwrap()
                .get::<_, i64>(0)
        }
    };
    for table in [
        "revision",
        "revision_file",
        "blob",
        "artifact",
        "run",
        "assignment",
        "review",
        "profile",
    ] {
        assert_eq!(count(table).await, 0, "{table}");
    }
    // Only the real issue's own creation event remains.
    assert_eq!(count("domain_event").await, 1);
    assert_eq!(count("issue").await, 1);
    assert_eq!(count("project").await, 1);
    assert_eq!(count("project_policy_version").await, 1);
    let actors: Vec<String> = c
        .query("SELECT id FROM actor ORDER BY id", &[])
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(actors, ["owner"]);
    let projects = crate::tests::get("projects").await;
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    assert_eq!(projects["projects"][0]["key"], "REAL");
    let board = crate::tests::get("projects/REAL/board").await;
    assert_eq!(board["profiles"], json!([]));
    assert_eq!(board["issues"][0]["title"], "Keep me");
    let conversations = crate::tests::get("conversations").await;
    assert_eq!(conversations["threads"].as_array().unwrap().len(), 1);
    assert_eq!(conversations["threads"][0]["messages"], json!([]));
    assert_eq!(
        conversations["primaryId"],
        conversations["threads"][0]["id"]
    );
    assert_eq!(crate::tests::get("decisions").await["decisions"], json!([]));
    assert_eq!(crate::tests::get("artifacts").await["artifacts"], json!([]));
    // Normal planning keeps working on the cleaned installation.
    crate::tests::post(
        "projects",
        json!({"idempotencyKey":"after","expectedVersion":0,"key":"WEB","name":"Website"}),
    )
    .await;
    Ok(())
}

/// A stand-in Hermes API server: `/health` answers, `/v1/models` checks the key.
async fn fake_hermes(key: &'static str) -> String {
    use axum::{Router, http::HeaderMap, routing::get as route};
    let app = Router::new()
        .route("/health", route(|| async { "ok" }))
        .route(
            "/v1/models",
            route(move |headers: HeaderMap| async move {
                let ok = headers.get("authorization").and_then(|v| v.to_str().ok())
                    == Some(&format!("Bearer {key}"));
                if ok {
                    axum::http::StatusCode::OK
                } else {
                    axum::http::StatusCode::UNAUTHORIZED
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn mcp(token: &str, body: Value) -> Reply {
    send(
        "POST",
        "mcp",
        body,
        Req {
            bearer: Some(token),
            ..Req::default()
        },
    )
    .await
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn browser_onboarding_connection_and_coordinator_access() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("browser_onboarding", &lock).await?;
    let _mode = ModeGuard;
    auth::set_mode(auth::Mode::Required);
    auth::reset_failures();
    let dir = std::env::temp_dir().join(format!("bs-config-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    crate::connection::set_config_dir(Some(dir.clone()));

    // A fresh installation is claimed by its first visitor, once, without a token.
    let claim = |name: &str| json!({"password": PASSWORD, "name": name});
    let (a, b) = tokio::join!(
        post_as("auth/setup", claim("Ada"), None),
        post_as("auth/setup", claim("Mallory"), None)
    );
    let (won, lost) = if a.status == 200 { (a, b) } else { (b, a) };
    assert_eq!(won.status, 200, "{}", won.body);
    assert_eq!(lost.status, 409);
    assert_eq!(lost.body["error"], "already_set_up");
    let cookie = won.cookie.expect("session cookie");
    let cookie = cookie.as_str();
    assert_eq!(
        post_as("auth/setup", claim("Later"), None).await.body["error"],
        "already_set_up"
    );

    // Connection settings are owner-only and start empty.
    assert_eq!(get_as("coordinator/connection", None).await.status, 401);
    let start = get_as("coordinator/connection", Some(cookie)).await;
    assert_eq!(start.status, 200, "{}", start.body);
    let c = &start.body["connection"];
    assert_eq!(c["source"], "none");
    assert_eq!(c["editable"], true);
    assert_eq!(c["keyStored"], false);
    assert_eq!(c["access"]["bound"], false);

    // Validation: a key is required, must look like a key, and the URL must be http(s).
    let hermes = fake_hermes("hermes-key-0123456789").await;
    let set = |body: Value| post_as("coordinator/connection", body, Some(cookie));
    assert_eq!(
        set(json!({"adapter":"hermes","url":hermes})).await.body["error"],
        "api_key_required"
    );
    assert_eq!(
        set(json!({"adapter":"hermes","url":hermes,"apiKey":"short"}))
            .await
            .body["error"],
        "invalid_api_key"
    );
    assert_eq!(
        set(json!({"adapter":"hermes","url":"ftp://x","apiKey":"hermes-key-0123456789"}))
            .await
            .status,
        400
    );
    assert_eq!(
        set(json!({"adapter":"fake"})).await.status,
        400,
        "the test adapter cannot be chosen in the browser"
    );

    // A wrong key is saved but reported as refused; the right one connects.
    let wrong =
        set(json!({"adapter":"hermes","url":hermes,"apiKey":"not-the-right-key-123"})).await;
    assert_eq!(wrong.status, 200, "{}", wrong.body);
    assert_eq!(wrong.body["check"]["reachable"], true);
    assert_eq!(wrong.body["check"]["authorized"], false);
    let saved = set(
        json!({"adapter":"hermes","url":format!("{hermes}/"),"apiKey":"hermes-key-0123456789"}),
    )
    .await;
    assert_eq!(saved.body["check"]["authorized"], true, "{}", saved.body);
    let c = &saved.body["connection"];
    assert_eq!(c["source"], "browser");
    assert_eq!(c["url"], hermes, "trailing slash trimmed");
    assert_eq!(c["keyStored"], true);
    assert!(!saved.body.to_string().contains("hermes-key-0123456789"));
    assert_eq!(
        get_as("conversations", Some(cookie)).await.body["coordinator"]["configured"],
        true
    );

    // The key lives only in an owner-only file, never in the database or events.
    let key_file = dir.join("coordinator.key");
    assert_eq!(std::fs::read_to_string(&key_file)?, "hermes-key-0123456789");
    assert_eq!(
        std::fs::metadata(&key_file)?.permissions().mode() & 0o777,
        0o600
    );
    let db = connect().await?;
    let leaked: i64 = db
        .query_one(
            "SELECT count(*) FROM planning_event WHERE payload::text LIKE '%0123456789%'",
            &[],
        )
        .await?
        .get(0);
    assert_eq!(leaked, 0);

    // Saving without a key keeps the stored one; a restart reloads it.
    let kept = set(json!({"adapter":"hermes","url":hermes})).await;
    assert_eq!(kept.body["check"]["authorized"], true);
    coordinator::uninstall();
    crate::connection::load().await?;
    assert!(coordinator::settings().adapter.is_some());
    let tested = post_as("coordinator/connection/test", json!({}), Some(cookie)).await;
    assert_eq!(tested.body["check"]["authorized"], true);

    // Hermes gets access through a one-time token; the MCP bridge speaks MCP.
    let handover = post_as(
        "coordinator/handover",
        json!({"idempotencyKey":"h1","expectedVersion":0}),
        Some(cookie),
    )
    .await;
    assert_eq!(handover.status, 200, "{}", handover.body);
    let token = handover.body["token"].as_str().unwrap().to_owned();
    let access = &get_as("coordinator/connection", Some(cookie)).await.body["connection"]["access"];
    assert_eq!(access["bound"], true);
    assert_eq!(access["activeTokens"], 1);
    let init = mcp(
        &token,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
    )
    .await;
    assert_eq!(init.status, 200);
    assert_eq!(init.body["result"]["serverInfo"]["name"], "black-shores");
    let note = mcp(
        &token,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    assert_eq!(note.status, 202);
    let tools = mcp(
        &token,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let tools = tools.body["result"]["tools"].as_array().unwrap().clone();
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    let issue_list = tools.iter().find(|t| t["name"] == "issue.list").unwrap();
    assert_eq!(issue_list["inputSchema"]["required"], json!(["projectKey"]));
    let called = mcp(
        &token,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"project.list","arguments":{}}}),
    )
    .await;
    assert_eq!(called.body["result"]["isError"], false, "{}", called.body);
    assert_eq!(
        mcp(&token, json!({"jsonrpc":"2.0","id":4,"method":"ping"}))
            .await
            .body["result"],
        json!({})
    );

    // Revoking access stops the token at once; only the owner may revoke.
    assert_eq!(
        send(
            "POST",
            "coordinator/access/revoke",
            json!({}),
            Req {
                bearer: Some(&token),
                ..Req::default()
            }
        )
        .await
        .status,
        403
    );
    let revoked = post_as("coordinator/access/revoke", json!({}), Some(cookie)).await;
    assert_eq!(revoked.body["connection"]["access"]["activeTokens"], 0);
    assert_eq!(
        mcp(&token, json!({"jsonrpc":"2.0","id":5,"method":"ping"}))
            .await
            .status,
        401
    );
    assert_eq!(
        post_as("coordinator/access/revoke", json!({}), Some(cookie))
            .await
            .status,
        200,
        "revoking again is harmless"
    );

    // Disconnecting removes the key; an environment-managed connection is read-only.
    let off = set(json!({"adapter":"none"})).await;
    assert_eq!(off.body["connection"]["source"], "none");
    assert!(!key_file.exists());
    assert!(coordinator::settings().adapter.is_none());
    crate::connection::set_env_managed(true);
    let locked =
        set(json!({"adapter":"hermes","url":hermes,"apiKey":"hermes-key-0123456789"})).await;
    assert_eq!(locked.body["error"], "coordinator_managed_by_environment");
    assert_eq!(
        get_as("coordinator/connection", Some(cookie)).await.body["connection"]["editable"],
        false
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
