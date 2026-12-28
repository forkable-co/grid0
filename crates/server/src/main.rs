//! grid0 backend — GridCraft's spreadsheet engine on the forkable platform.
//!
//! Phase-1 backend: Axum + Postgres with row-level-security tenant isolation
//! (`zero-tenant`), session auth (`zero-auth`), the shared error contract
//! (`zero-http`), a workbooks resource, the `zero-authz` ReBAC sharing model, and
//! the engine `/v1/convert` proof.
//!
//! grid0 v0 is server-authoritative: the GridCraft engine runs here (every edit is
//! an `engine.execute` command against a headless `Session`); a client-side wasm
//! engine for instant local editing is a later slice.
//!
//! `grid0-server openapi` prints the OpenAPI 3.1 document to stdout and exits (no
//! database needed), so CI and the client generator can snapshot the contract.
#![forbid(unsafe_code)]

mod auth;
mod authz;
mod commands;
mod config;
mod error;
mod file0;
mod format;
mod id0;
mod live;
mod openapi;
mod pdf;
mod routes;
mod store;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `openapi` subcommand: dump the contract and exit, before any DB work.
    if std::env::args().nth(1).as_deref() == Some("openapi") {
        use utoipa::OpenApi;
        let doc = openapi::ApiDoc::openapi()
            .to_pretty_json()
            .context("serializing OpenAPI document")?;
        println!("{doc}");
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = config::Config::from_env()?;

    // State the live-editing deployment assumption loudly (ADR 0006). Warm sessions
    // and the live broadcast channel are per-process, so correctness across replicas
    // needs workbook→node edge affinity; the binary can't count its own replicas, so
    // this is an operator assertion, not an enforced guard.
    if cfg.multinode {
        tracing::warn!(
            "GRID0_MULTINODE set: assuming workbook→node edge affinity is configured \
             (ADR 0006). Without it, clients of one workbook on different nodes diverge \
             and live updates don't cross nodes."
        );
    } else {
        tracing::info!(
            "single-node live editing (ADR 0005/0006): one replica holds all warm \
             sessions and broadcast channels. Set GRID0_MULTINODE=1 only with \
             workbook→node edge affinity in place."
        );
    }

    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .connect(&cfg.database_url)
        .await
        .context("connecting to Postgres")?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("running migrations")?;

    // The workbook backing store (ADR 0001), built once and shared by the router.
    let store: std::sync::Arc<dyn store::WorkbookStore> =
        std::sync::Arc::new(store::pg::PgStore::new(pool.clone()));

    // Optional id0 client path (0-contrib docs/platform-identity-and-shell.md): when
    // id0's JWKS is configured, grid0 also accepts id0 bearer tokens. Default: off,
    // password login only.
    let id0 = match cfg.id0.as_ref() {
        Some(c) => {
            tracing::info!(
                "id0 client enabled: accepting id0 bearer tokens (issuer {}, audience {})",
                c.issuer,
                c.audience
            );
            Some(std::sync::Arc::new(id0::Verifier::from_config(c).await?))
        }
        None => {
            tracing::info!(
                "id0 client disabled (neither ID0_JWKS_URL nor ID0_JWKS_JSON set): password login only"
            );
            None
        }
    };

    // Optional file0 client: when FILE0_URL is set, grid0 can browse and open
    // spreadsheets from the suite content plane. Default: off (suite library absent).
    let file0 = cfg.file0_url.as_ref().map(|url| {
        tracing::info!("file0 client enabled: suite library at {url}");
        std::sync::Arc::new(file0::Client::new(url.clone()))
    });

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(pool, store, sessions, &cfg.web_dist, id0, file0);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("grid0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
