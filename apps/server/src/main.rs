mod api;
mod commands;
mod fake;
#[cfg(test)]
mod tests;
use axum::{http::StatusCode, routing::get};
use std::{env, error::Error, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_postgres::{Client, Config, NoTls};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

async fn connect() -> Result<Client> {
    let (client, connection) = Config::new()
        .host(env::var("BS_SOCKET")?)
        .user("shores")
        .dbname("postgres")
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
                "SELECT version FROM schema_migrations WHERE version = 2",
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

#[tokio::main]
async fn main() -> Result<()> {
    migrate().await?;
    if env::args().nth(1).as_deref() == Some("migrate") {
        return Ok(());
    }
    // The owner identity is a development stub, so only loopback addresses are accepted.
    let addr: std::net::SocketAddr = env::var("BS_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:3210".into())
        .parse()?;
    if !addr.ip().is_loopback() {
        return Err("BS_ADDR must be a loopback address".into());
    }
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
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        });
    tokio::select! {
        result = std::future::IntoFuture::into_future(server) => result?,
        () = worker => unreachable!(),
    }
    Ok(())
}
