//! lockdown-hub: decides who hears about each Grafana alarm, runs
//! escalation and keeps history. See `docs/hub.md`.

mod db;
mod defaults;
mod engine;
mod grafana;
mod ha;
mod metrics;
mod mqtt;
mod notify;
mod policy;
mod presence;
mod routing;
mod sync;
mod time;
mod web;

#[cfg(test)]
mod engine_tests;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use engine::{Engine, EngineConfig};
use grafana::{ActiveAlert, ContactPoint, GrafanaClient, GrafanaOps, Labels};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Connection details and secrets only (no behaviour lives in config).
struct Config {
    listen: String,
    data_dir: PathBuf,
    hub_url: String,
    public_url: String,
    grafana: Option<(String, String)>,
    ha: Option<(String, String)>,
    mqtt: Option<mqtt::MqttConfig>,
    oidc: Option<web::OidcConfig>,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn both(a: &str, b: &str) -> Result<Option<(String, String)>> {
    match (env(a), env(b)) {
        (Some(x), Some(y)) => Ok(Some((x, y))),
        (None, None) => Ok(None),
        _ => Err(anyhow!("set both {a} and {b}, or neither")),
    }
}

impl Config {
    fn from_env() -> Result<Config> {
        let hub_url = env("LOCKDOWN_HUB_URL")
            .unwrap_or_else(|| "http://lockdown-hub:8080".into())
            .trim_end_matches('/')
            .to_string();
        Ok(Config {
            listen: env("LOCKDOWN_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into()),
            data_dir: env("LOCKDOWN_DATA")
                .unwrap_or_else(|| "/data".into())
                .into(),
            public_url: env("LOCKDOWN_PUBLIC_URL")
                .map(|u| u.trim_end_matches('/').to_string())
                .unwrap_or_else(|| hub_url.clone()),
            hub_url,
            grafana: both("GRAFANA_URL", "GRAFANA_TOKEN")?,
            ha: both("HA_URL", "HA_TOKEN")?,
            oidc: match (
                env("OIDC_ISSUER"),
                env("OIDC_CLIENT_ID"),
                env("OIDC_CLIENT_SECRET"),
            ) {
                (Some(issuer), Some(client_id), Some(client_secret)) => Some(web::OidcConfig {
                    issuer,
                    client_id,
                    client_secret,
                    admin_group: env("LOCKDOWN_ADMIN_GROUP")
                        .unwrap_or_else(|| "lockdown-admin".into()),
                    groups_claim: env("OIDC_GROUPS_CLAIM").unwrap_or_else(|| "groups".into()),
                }),
                (None, None, None) => None,
                _ => {
                    return Err(anyhow!(
                        "set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET together"
                    ))
                }
            },
            mqtt: env("MQTT_URL").map(|url| mqtt::MqttConfig {
                url,
                username: env("MQTT_USERNAME"),
                password: env("MQTT_PASSWORD"),
            }),
        })
    }
}

/// Stands in when Grafana isn't configured, so the hub still starts.
struct NoGrafana;

#[async_trait]
impl GrafanaOps for NoGrafana {
    async fn policy_tree(&self) -> Result<Value> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn put_policy_tree(&self, _: &Value) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn upsert_contact_point(&self, _: &ContactPoint) -> Result<String> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn delete_contact_point(&self, _: &str) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn create_silence(&self, _: &Labels, _: i64, _: &str) -> Result<String> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn delete_silence(&self, _: &str) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn annotate(&self, _: i64, _: &str, _: &[&str]) -> Result<()> {
        Ok(())
    }
}

async fn open_db(cfg: &Config) -> Result<sqlx::SqlitePool> {
    std::fs::create_dir_all(&cfg.data_dir)
        .with_context(|| format!("creating {}", cfg.data_dir.display()))?;
    db::open(&cfg.data_dir.join("lockdown.db")).await
}

async fn serve(cfg: Config) -> Result<()> {
    let pool = open_db(&cfg).await?;
    let webhook_secret = db::secret(&pool, "webhook_secret").await?;

    let grafana: Arc<dyn GrafanaOps> = match &cfg.grafana {
        Some((url, token)) => Arc::new(GrafanaClient::new(url, token)?),
        None => {
            tracing::warn!(
                "GRAFANA_URL/GRAFANA_TOKEN not set: no contact points, routes or reconciliation"
            );
            Arc::new(NoGrafana)
        }
    };
    let (notifier, ha_conn, ha_cache) = match &cfg.ha {
        Some((url, token)) => {
            let (n, c, cache) = ha::channel(url, token)?;
            cache
                .configured
                .store(true, std::sync::atomic::Ordering::SeqCst);
            (n, Some(c), cache)
        }
        None => {
            tracing::warn!("HA_URL/HA_TOKEN not set: no presence and no iPhone pushes");
            let (n, _c, cache) = ha::channel("http://unset", "")?;
            (n, None, cache)
        }
    };
    let grafana_configured = cfg.grafana.is_some();

    let engine = Engine::new(
        pool,
        Arc::new(time::SystemClock),
        Arc::new(notifier),
        grafana.clone(),
        EngineConfig {
            public_url: cfg.public_url.clone(),
        },
    )
    .await?;

    let sync = Arc::new(sync::Sync {
        engine: engine.clone(),
        grafana,
        hub_url: cfg.hub_url.clone(),
        webhook_secret: webhook_secret.clone(),
        status: Default::default(),
    });

    if let Some(c) = ha_conn {
        tokio::spawn(c.run(engine.clone()));
    }
    let mqtt_connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(m) = cfg.mqtt {
        let engine = engine.clone();
        let connected = mqtt_connected.clone();
        tokio::spawn(async move {
            if let Err(e) = mqtt::run(m, engine, connected).await {
                tracing::error!("MQTT stopped: {e:#}");
            }
        });
    } else {
        tracing::warn!("MQTT_URL not set: no HA entities, no lights, no last-will");
    }
    tokio::spawn(sync.clone().run());
    tokio::spawn(scheduler(engine.clone()));

    let oidc = match cfg.oidc {
        Some(o) => Some(web::auth_client(o, &cfg.public_url)?),
        None => {
            tracing::warn!("OIDC_ISSUER/OIDC_CLIENT_ID/OIDC_CLIENT_SECRET not set: nobody can sign in to the hub page");
            None
        }
    };
    let app = web::router(Arc::new(web::AppState {
        engine,
        sync,
        ha: ha_cache,
        mqtt_connected,
        grafana_configured,
        webhook_secret,
        public_url: cfg.public_url.clone(),
        oidc,
        logins: Default::default(),
    }));
    let listener = tokio::net::TcpListener::bind(&cfg.listen)
        .await
        .with_context(|| format!("binding {}", cfg.listen))?;
    tracing::info!(
        "lockdown-hub {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        cfg.listen
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

/// Runs due timers; sleeps until the next one or until timers change.
async fn scheduler(engine: Arc<Engine>) {
    loop {
        let next = match engine.run_due().await {
            Ok(n) => n,
            Err(e) => {
                tracing::error!("scheduler: {e:#}");
                Some(engine.clock.now() + 5_000)
            }
        };
        let wait = next
            .map(|t| (t - engine.clock.now()).clamp(0, 30_000))
            .unwrap_or(30_000);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(wait as u64)) => {}
            _ = engine.timers_changed.notified() => {}
        }
    }
}

/// For Docker's HEALTHCHECK: the image has no shell or curl.
async fn healthcheck(cfg: &Config) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let port = cfg.listen.rsplit(':').next().unwrap_or("8080");
    let mut s = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")),
    )
    .await??;
    s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .await?;
    let mut buf = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), s.read_to_end(&mut buf)).await??;
    if buf.starts_with(b"HTTP/1.0 200") || buf.starts_with(b"HTTP/1.1 200") {
        Ok(())
    } else {
        Err(anyhow!("unhealthy"))
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lockdown_hub=info".into()),
        )
        // No colour codes in `docker logs`.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr)
        .init();
    let cfg = Config::from_env()?;
    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => serve(cfg).await,
        Some("healthcheck") => healthcheck(&cfg).await,
        Some(other) => Err(anyhow!(
            "unknown command {other:?}; use serve or healthcheck"
        )),
    }
}
