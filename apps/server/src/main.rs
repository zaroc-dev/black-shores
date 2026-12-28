mod api;
mod auth;
#[cfg(test)]
mod auth_tests;
mod authority;
#[cfg(test)]
mod authority_tests;
mod commands;
mod connection;
mod conversations;
#[cfg(test)]
mod conversations_tests;
mod coordinator;
mod epics;
#[cfg(test)]
mod epics_tests;
mod fake;
mod forge;
mod forge_broker;
mod forge_templates;
#[cfg(test)]
mod forge_tests;
mod knowledge;
#[cfg(test)]
mod knowledge_tests;
mod learnings;
#[cfg(test)]
mod learnings_tests;
mod mcp;
mod profiles;
#[cfg(test)]
mod profiles_tests;
mod projects;
mod scopes;
#[cfg(test)]
mod scopes_tests;
mod skills;
#[cfg(test)]
mod skills_tests;
#[cfg(test)]
mod tests;
mod worker;
#[cfg(test)]
mod worker_tests;
use axum::{http::StatusCode, routing::get};
use std::{env, error::Error, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_postgres::{Client, Config, NoTls};

pub(crate) const LATEST_MIGRATION: i32 = 16;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

#[cfg(test)]
static TEST_DB: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

fn db_name() -> String {
    #[cfg(test)]
    if let Some(name) = TEST_DB.read().unwrap().as_ref() {
        return name.clone();
    }
    "postgres".to_owned()
}

async fn connect() -> Result<Client> {
    connect_db(&db_name()).await
}

async fn connect_db(dbname: &str) -> Result<Client> {
    let (client, connection) = Config::new()
        .host(env::var("BS_SOCKET")?)
        .user("shores")
        .dbname(dbname)
        .connect(NoTls)
        .await?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            eprintln!("Database connection failed: {error}");
        }
    });
    Ok(client)
}

async fn ready() -> (StatusCode, &'static str) {
    let check = async {
        connect()
            .await?
            .query_one(
                "SELECT version FROM schema_migrations WHERE version = $1",
                &[&LATEST_MIGRATION],
            )
            .await?;
        Ok::<_, Box<dyn Error + Send + Sync>>(())
    };
    match timeout(Duration::from_secs(2), check).await {
        Ok(Ok(())) => (StatusCode::OK, "ready"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
    }
}

static FIXTURES: std::sync::RwLock<Option<bool>> = std::sync::RwLock::new(None);

/// Demonstration data (example projects, the deterministic specialist and fixture
/// conversations) exists only in tests and the explicit `BS_FIXTURES=demo` mode.
fn fixtures_enabled() -> bool {
    if let Some(value) = *FIXTURES.read().unwrap() {
        return value;
    }
    cfg!(test)
}

fn set_fixtures(enabled: bool) {
    *FIXTURES.write().unwrap() = Some(enabled);
}

fn parse_fixtures(raw: Option<&str>) -> Result<bool> {
    match raw {
        None | Some("") | Some("off") => Ok(false),
        Some("demo") => Ok(true),
        Some(other) => Err(format!("unknown BS_FIXTURES: {other}").into()),
    }
}

async fn migrate() -> Result<()> {
    let mut client = connect().await?;
    let tx = client.transaction().await?;
    if fixtures_enabled() {
        tx.batch_execute("SET LOCAL bs.keep_fixtures = 'on'")
            .await?;
    }
    tx.batch_execute(
        "SELECT pg_advisory_xact_lock(132405);
         CREATE TABLE IF NOT EXISTS schema_migrations (
           version integer PRIMARY KEY,
           applied_at timestamptz NOT NULL DEFAULT now()
         )",
    )
    .await?;
    for (version, sql) in [
        (1, include_str!("../migrations/001_workspace.sql")),
        (2, include_str!("../migrations/002_review.sql")),
        (3, include_str!("../migrations/003_projects.sql")),
        (4, include_str!("../migrations/004_epics.sql")),
        (5, include_str!("../migrations/005_scopes_dependencies.sql")),
        (6, include_str!("../migrations/006_auth.sql")),
        (7, include_str!("../migrations/007_conversations.sql")),
        (
            8,
            include_str!("../migrations/008_profiles_and_coordinator.sql"),
        ),
        (
            9,
            include_str!("../migrations/009_authority_events_inbox.sql"),
        ),
        (
            10,
            include_str!("../migrations/010_conversation_approvals_activity.sql"),
        ),
        (
            11,
            include_str!("../migrations/011_coordinator_connection.sql"),
        ),
        (12, include_str!("../migrations/012_knowledge_vault.sql")),
        (
            13,
            include_str!("../migrations/013_experience_learnings.sql"),
        ),
        (14, include_str!("../migrations/014_skill_drafts.sql")),
        (15, include_str!("../migrations/015_forge_credentials.sql")),
        (16, include_str!("../migrations/016_worker_leases.sql")),
    ] {
        if tx
            .query_opt(
                "SELECT version FROM schema_migrations WHERE version=$1",
                &[&version],
            )
            .await?
            .is_none()
        {
            tx.batch_execute(sql).await?;
            tx.execute(
                "INSERT INTO schema_migrations(version) VALUES ($1)",
                &[&version],
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

fn parse_bind_addr(raw: Option<&str>) -> Result<std::net::SocketAddr> {
    // The API is reached through a local reverse proxy, so only loopback addresses are accepted.
    let addr: std::net::SocketAddr = raw.unwrap_or("127.0.0.1:3210").parse()?;
    if !addr.ip().is_loopback() {
        return Err("BS_ADDR must be a loopback address".into());
    }
    Ok(addr)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

fn env_opt(name: &str) -> Result<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn configure() -> Result<()> {
    set_fixtures(parse_fixtures(env_opt("BS_FIXTURES")?.as_deref())?);
    let mode = auth::parse_mode(env_opt("BS_AUTH_MODE")?.as_deref())?;
    if fixtures_enabled() && mode == auth::Mode::Required {
        return Err("BS_FIXTURES=demo requires BS_AUTH_MODE=local_test_stub".into());
    }
    auth::set_mode(mode);
    coordinator::install(coordinator::from_env(mode == auth::Mode::LocalTestStub)?);
    forge_broker::install(forge_broker::parse_env(
        env_opt("BS_FORGE_BROKER")?.as_deref(),
        mode == auth::Mode::LocalTestStub,
    )?);
    connection::set_env_managed(env_opt("BS_COORDINATOR")?.is_some_and(|v| !v.trim().is_empty()));
    auth::validate_settings()
}

const USAGE: &str =
    "usage: black-shores [migrate | create-setup-token [--ttl-minutes N] | set-owner-password]";

#[tokio::main]
async fn main() -> Result<()> {
    configure()?;
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {}
        Some("migrate") => return migrate().await,
        Some("create-setup-token") => {
            let ttl = match args.get(1..).unwrap_or_default() {
                [] => 60,
                [flag, value] if flag == "--ttl-minutes" => value.parse()?,
                _ => return Err(USAGE.into()),
            };
            migrate().await?;
            println!("{}", auth::create_setup_token(ttl).await?);
            return Ok(());
        }
        Some("set-owner-password") => {
            // Read from stdin so the password never appears in process arguments.
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            migrate().await?;
            auth::set_owner_password(line.trim_end_matches(['\r', '\n'])).await?;
            eprintln!("Owner password set; existing sessions were revoked.");
            return Ok(());
        }
        Some(_) => return Err(USAGE.into()),
    }
    let addr = parse_bind_addr(env_opt("BS_ADDR")?.as_deref())?;
    knowledge::prepare()?;
    migrate().await?;
    connection::load().await?;
    let listener = TcpListener::bind(addr).await?;
    connection::set_listen_addr(listener.local_addr()?);
    println!(
        "Black Shores API on http://{}/api/ready",
        listener.local_addr()?
    );
    serve(listener).await
}

async fn serve(listener: TcpListener) -> Result<()> {
    let fixtures = fixtures_enabled();
    if fixtures {
        fake::drain().await?;
    }
    let worker = async {
        let mut tick: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if fixtures && let Err(e) = fake::drain().await {
                eprintln!("Fixture run pending: {e:?}");
            }
            if let Err(e) = worker::expire_leases().await {
                eprintln!("Lease expiry pending: {e:?}");
            }
            if tick.is_multiple_of(50) {
                conversations::refresh_health().await;
            }
            if tick.is_multiple_of(3) {
                if let Err(e) = conversations::dispatch().await {
                    eprintln!("Conversation delivery pending: {e:?}");
                }
                if let Err(e) = profiles::dispatch().await {
                    eprintln!("Agent request dispatch pending: {e:?}");
                }
            }
            tick += 1;
        }
    };
    let server =
        axum::serve(listener, api::service(get(ready))).with_graceful_shutdown(shutdown_signal());
    tokio::select! {
        result = std::future::IntoFuture::into_future(server) => result?,
        () = worker => unreachable!(),
    }
    Ok(())
}
