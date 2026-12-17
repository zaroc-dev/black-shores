mod api;
mod commands;
mod epics;
#[cfg(test)]
mod epics_tests;
mod fake;
mod projects;
mod scopes;
#[cfg(test)]
mod scopes_tests;
#[cfg(test)]
mod tests;
use axum::{http::StatusCode, routing::get};
use std::{env, error::Error, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_postgres::{Client, Config, NoTls};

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
                "SELECT version FROM schema_migrations WHERE version = 5",
                &[],
            )
            .await?;
        Ok::<_, Box<dyn Error + Send + Sync>>(())
    };
    match timeout(Duration::from_secs(2), check).await {
        Ok(Ok(())) => (StatusCode::OK, "ready"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
    }
}

async fn migrate() -> Result<()> {
    let mut client = connect().await?;
    let tx = client.transaction().await?;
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
    // The owner identity is a development stub, so only loopback addresses are accepted.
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

#[tokio::main]
async fn main() -> Result<()> {
    if env::args().nth(1).as_deref() == Some("migrate") {
        return migrate().await;
    }
    let raw_addr = match env::var("BS_ADDR") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let addr = parse_bind_addr(raw_addr.as_deref())?;
    migrate().await?;
    let listener = TcpListener::bind(addr).await?;
    println!(
        "Black Shores API on http://{}/api/ready",
        listener.local_addr()?
    );
    serve(listener).await
}

async fn serve(listener: TcpListener) -> Result<()> {
    fake::drain().await?;
    let worker = async {
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Err(e) = fake::drain().await {
                eprintln!("Fixture run pending: {e:?}");
            }
        }
    };
    let server = axum::serve(listener, api::router().route("/api/ready", get(ready)))
        .with_graceful_shutdown(shutdown_signal());
    tokio::select! {
        result = std::future::IntoFuture::into_future(server) => result?,
        () = worker => unreachable!(),
    }
    Ok(())
}
