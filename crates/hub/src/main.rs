//! lockdown-hub: a self-hosted, PagerDuty-style incident system
//! (docs/architecture.md).

mod agents;
mod api;
mod backup;
mod db;
mod engine;
mod ha;
mod health;
mod metrics;
mod model;
mod outside;
mod time;
mod web;

use anyhow::{anyhow, Context, Result};
use engine::Engine;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Connection details and secrets only (architecture.md § Environment).
struct Config {
    listen: String,
    data_dir: PathBuf,
    public_url: String,
    oidc: Option<web::OidcConfig>,
    /// Where the hourly health check reports, e.g. a Cronitor telemetry URL.
    heartbeat_url: Option<String>,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

impl Config {
    fn from_env() -> Result<Config> {
        let listen = env("LOCKDOWN_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into());
        let port = listen.rsplit(':').next().unwrap_or("8080").to_string();
        let oidc = match (
            env("OIDC_ISSUER"),
            env("OIDC_CLIENT_ID"),
            env("OIDC_CLIENT_SECRET"),
        ) {
            (Some(issuer), Some(client_id), Some(client_secret)) => Some(web::OidcConfig {
                issuer,
                client_id,
                client_secret,
                admin_group: env("LOCKDOWN_ADMIN_GROUP").unwrap_or_else(|| "lockdown-admin".into()),
                groups_claim: env("OIDC_GROUPS_CLAIM").unwrap_or_else(|| "groups".into()),
            }),
            (None, None, None) => None,
            _ => {
                return Err(anyhow!(
                    "set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET together"
                ))
            }
        };
        Ok(Config {
            public_url: env("LOCKDOWN_PUBLIC_URL")
                .unwrap_or_else(|| format!("http://localhost:{port}"))
                .trim_end_matches('/')
                .to_string(),
            listen,
            data_dir: env("LOCKDOWN_DATA")
                .unwrap_or_else(|| "/data".into())
                .into(),
            oidc,
            heartbeat_url: env("LOCKDOWN_HEARTBEAT_URL").map(|u| u.trim().to_string()),
        })
    }
}

async fn serve(cfg: Config) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("creating {}", cfg.data_dir.display()))?;
    let pool = db::open(&cfg.data_dir.join("lockdown.db")).await?;
    let ha = Arc::new(ha::HaHub::new(pool.clone()));
    let agents = Arc::new(agents::AgentHub::new(pool.clone()));
    agents.load().await?;
    let outside = Arc::new(outside::Outside {
        ha: ha.clone(),
        ha_presence: ha.clone(),
        agents: agents.clone(),
    });
    let engine = Arc::new(
        Engine::new(pool, Arc::new(time::SystemClock), &cfg.public_url)
            .with_outside(outside.clone(), outside),
    );
    tokio::spawn(backup::run(
        engine.db.clone(),
        Arc::new(time::SystemClock),
        cfg.data_dir.clone(),
    ));
    tokio::spawn(engine::run_timers(engine.clone()));
    tokio::spawn(ha::follow(engine.clone(), ha.clone()));
    tokio::spawn(agents::follow(engine.clone(), agents.clone()));
    if let Some(u) = &cfg.heartbeat_url {
        url::Url::parse(u).context("LOCKDOWN_HEARTBEAT_URL isn't a URL")?;
    }
    let health = Arc::new(health::Heartbeat::new(cfg.heartbeat_url));
    tokio::spawn(health::run(engine.clone(), health.clone()));
    let oidc = match cfg.oidc {
        Some(c) => Some(web::Oidc::new(c, &cfg.public_url)?),
        None => {
            tracing::warn!(
                "OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET aren't set: nobody can sign in"
            );
            None
        }
    };
    let state = Arc::new(web::AppState {
        engine,
        ha,
        agents,
        oidc,
        logins: Default::default(),
        health,
    });
    let listener = tokio::net::TcpListener::bind(&cfg.listen)
        .await
        .with_context(|| format!("listening on {}", cfg.listen))?;
    tracing::info!(
        "lockdown-hub listening on {} ({})",
        cfg.listen,
        cfg.public_url
    );
    axum::serve(listener, web::router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

/// The image's HEALTHCHECK: `GET /healthz` on the local port, without a shell or curl.
async fn healthcheck() -> Result<()> {
    let listen = env("LOCKDOWN_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into());
    let port = listen.rsplit(':').next().unwrap_or("8080");
    let mut s = tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")).await?;
    s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .await?;
    let mut buf = String::new();
    s.read_to_string(&mut buf).await?;
    if buf.starts_with("HTTP/1.0 200") || buf.starts_with("HTTP/1.1 200") {
        Ok(())
    } else {
        Err(anyhow!("unhealthy: {}", buf.lines().next().unwrap_or("")))
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lockdown_hub=info".into()),
        )
        .init();
    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve(Config::from_env()?).await,
        Some("healthcheck") => healthcheck().await,
        Some(other) => Err(anyhow!(
            "unknown command {other:?}: use serve or healthcheck"
        )),
    }
}
