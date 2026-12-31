//! HTTP routes.
//!
//! `/v1/auth/*` is session-based authentication. `/v1/convert` is the stateless
//! engine proof (no DB, no auth). `/v1/workbooks` is the tenant-scoped resource:
//! the active tenant comes from the caller's session, and every DB access goes
//! through `zero_tenant::begin_tenant` so row-level security scopes it.

pub(crate) mod commands;
pub(crate) mod convert;
pub(crate) mod session;
pub(crate) mod workbooks;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use anyhow::Context;
use sqlx::PgPool;
use tower_http::services::ServeDir;
use tower_sessions::{ExpiredDeletion, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

/// How long a tenant's built permission engine is reused before it is reloaded
/// from Postgres. Short: a grant change invalidates the cache explicitly, so this
/// is only a backstop (and bounds how stale a check can be if an invalidation is
/// ever missed).
const AUTHZ_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// The workbook backing store (ADR 0001). Today a `PgStore` over `pool`; the
    /// seam cloud/local stores will implement. Byte/metadata reads go through this.
    pub store: std::sync::Arc<dyn crate::store::WorkbookStore>,
    /// Short-lived per-tenant cache of built permission engines, so a request
    /// doesn't reload the tenant's grant set from Postgres to re-confirm a
    /// permission that hasn't changed.
    pub authz: crate::authz::AuthzCache,
    /// Warm per-`(tenant, workbook)` editing sessions (ADR 0005, Phase 1): the
    /// `…/session/*` routes read/edit off an already-parsed engine instead of
    /// rebuilding one from the stored bytes each request. Save-on-write keeps it
    /// in step with the store, and an idle sweeper bounds memory.
    pub live: crate::live::LiveStore,
    /// Per-`(tenant, workbook)` live patch channels (ADR 0005, Phase 2): a write
    /// publishes the new version here and every watcher of that workbook (the
    /// `…/session/events` SSE stream) re-reads its viewport. Keyed and
    /// tenant-scoped exactly like `live`.
    pub channels: crate::live::LiveChannels,
    /// When set, grid0 also accepts id0-issued bearer tokens (validated against
    /// id0's JWKS). `None` → password login only. The `bearer_auth` middleware
    /// reads this; everything else is unchanged.
    pub id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    /// When set, grid0 is a client of file0 (the suite document service): the
    /// `/v1/file0/*` routes browse and open spreadsheets from the shared content
    /// plane. `None` → those routes return empty/404 and the SPA hides the library.
    pub file0: Option<std::sync::Arc<crate::file0::Client>>,
}

/// How long a warm editing session may sit idle before the sweeper evicts it
/// (lossless — every write already persisted).
const LIVE_SESSION_TTL: std::time::Duration = std::time::Duration::from_secs(900);
/// How often the idle-session sweeper runs.
const LIVE_SWEEP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(300);

/// Build the session-manager layer over a Postgres-backed store.
///
/// Sessions live in Postgres (its own `tower_sessions.session` table, created
/// here), so a login survives a server restart and is shared across replicas —
/// unlike the in-memory store, where every restart logged everyone out. The
/// table holds only session id → payload (no tenant data), so it needs no RLS.
pub async fn session_layer(
    pool: &PgPool,
    secure_cookies: bool,
) -> anyhow::Result<SessionManagerLayer<PostgresStore>> {
    let store = PostgresStore::new(pool.clone());
    store
        .migrate()
        .await
        .context("creating the session store table")?;

    // Sweep expired sessions so the table doesn't grow without bound. One
    // best-effort background loop per process; the delete is idempotent, so
    // overlapping sweeps across replicas are harmless.
    let reaper = store.clone();
    tokio::spawn(async move {
        if let Err(e) = reaper
            .continuously_delete_expired(tokio::time::Duration::from_secs(600))
            .await
        {
            tracing::warn!("session store expiry sweep stopped: {e}");
        }
    });

    Ok(SessionManagerLayer::new(store).with_secure(secure_cookies))
}

pub fn router(
    pool: PgPool,
    store: std::sync::Arc<dyn crate::store::WorkbookStore>,
    sessions: SessionManagerLayer<PostgresStore>,
    web_dist: &str,
    id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    file0: Option<std::sync::Arc<crate::file0::Client>>,
) -> Router {
    let live = crate::live::LiveStore::new();
    // One best-effort idle-session sweeper per process, so warm sessions don't
    // grow without bound. Writes already persist, so eviction loses nothing.
    {
        let sweeper = live.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(LIVE_SWEEP_INTERVAL).await;
                sweeper.sweep(LIVE_SESSION_TTL);
            }
        });
    }
    let state = AppState {
        store,
        pool,
        authz: crate::authz::AuthzCache::new(AUTHZ_CACHE_TTL),
        live,
        channels: crate::live::LiveChannels::new(),
        id0,
        file0,
    };

    // Central-serving catalog dir: I18N_DIR (an init-container-populated volume),
    // else a conventional {web_dist}/i18n. Its /app/i18n/<locale>.json files are
    // served below and fetched lazily by the i18n runtime; locales.json there is
    // injected as window.__SUITE_LOCALES_INDEX__. Absent (an embedded build) ⇒ the
    // nest 404s and nothing is injected, so the SPA uses its bundled catalogs.
    let i18n_dir = std::env::var("I18N_DIR").unwrap_or_else(|_| format!("{web_dist}/i18n"));

    // The built SPA under /app: real files in /app/assets/* are served from disk;
    // any other /app path (the SPA's own client-side routes) serves index.html
    // with 200 so the app boots and routes client-side. index.html is read once at
    // startup; if the frontend isn't built it is absent and /app paths 404,
    // leaving the API unaffected.
    let index_html = std::fs::read_to_string(format!("{web_dist}/index.html"))
        .ok()
        .map(inject_suite_widget)
        .map(inject_suite_locales)
        .map(|h| inject_suite_locales_index(h, &i18n_dir));
    let spa_fallback = move |uri: axum::http::Uri| {
        let html = index_html.clone();
        async move {
            match html {
                Some(h) if uri.path().starts_with("/app") => Html(h).into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    };

    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/", get(|| async { Redirect::temporary("/app/") }))
        .nest_service(
            "/app/assets",
            ServeDir::new(format!("{web_dist}/assets"))
                .precompressed_br()
                .precompressed_gzip(),
        )
        // Central-serving catalogs: /app/i18n/<locale>.json from the i18n volume.
        // A missing file 404s here (not the SPA fallback), so the runtime's fetch
        // fails cleanly to English. Empty/absent dir ⇒ all 404 (embedded build).
        .nest_service("/app/i18n", ServeDir::new(&i18n_dir))
        .route("/v1/auth/signup", post(crate::auth::signup))
        .route("/v1/auth/login", post(crate::auth::login))
        .route("/v1/auth/logout", post(crate::auth::logout))
        .route("/v1/auth/me", get(crate::auth::me))
        .route("/v1/suite", get(crate::id0::suite))
        .route("/enter", get(crate::id0::enter))
        .route("/v1/file0/documents", get(crate::file0::library))
        .route("/v1/file0/documents/{id}/open", post(crate::file0::open))
        .route("/v1/workbooks/{id}/save-to-suite", post(crate::file0::save))
        .route(
            "/v1/workbooks/{id}/lock",
            post(crate::file0::lock).delete(crate::file0::unlock),
        )
        .route("/v1/convert", post(convert::convert))
        .route("/v1/openapi.json", get(crate::openapi::openapi_json))
        .route("/v1/commands", get(commands::list_commands))
        .route(
            "/v1/workbooks",
            post(workbooks::create).get(workbooks::list),
        )
        .route("/v1/workbooks/import", post(workbooks::import))
        .route("/v1/workbooks/{id}", get(workbooks::get_one))
        .route("/v1/workbooks/{id}/raw", get(workbooks::get_raw))
        .route("/v1/workbooks/{id}/undo", post(workbooks::undo))
        .route("/v1/workbooks/{id}/redo", post(workbooks::redo))
        .route("/v1/workbooks/{id}/download", get(workbooks::download))
        .route(
            "/v1/workbooks/{id}/grants",
            post(workbooks::add_grant).delete(workbooks::remove_grant),
        )
        .route("/v1/workbooks/{id}/commands", post(commands::run_command))
        .route("/v1/workbooks/{id}/session/open", post(session::open))
        .route("/v1/workbooks/{id}/session/run", post(session::run))
        .route("/v1/workbooks/{id}/session/events", get(session::events))
        .route("/v1/workbooks/{id}/session/close", post(session::close))
        .fallback(spa_fallback)
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        // Runs inside the session layer (so `Session` is available): when id0 is
        // enabled, a valid id0 bearer token establishes the session. A no-op when
        // id0 is unset or no/invalid token is present.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::id0::bearer_auth,
        ))
        .layer(sessions)
        .with_state(state)
}

/// Inject the suite monitor-widget config into the served index.html, if configured.
///
/// When `TYPE0_WIDGET_URL` + `TYPE0_WIDGET_CHANNEL` are set, emit a
/// `window.__TYPE0_WIDGET__` global that the shared kit's `autoMountSupportWidget`
/// (@forkable-co/ui) reads to load type0's widget with telemetry — the suite's
/// per-app monitoring. Unset ⇒ returned unchanged (no widget). Values are
/// operator-set env, not user input.
fn inject_suite_widget(html: String) -> String {
    let (Ok(url), Ok(channel)) = (
        std::env::var("TYPE0_WIDGET_URL"),
        std::env::var("TYPE0_WIDGET_CHANNEL"),
    ) else {
        return html;
    };
    if url.is_empty() || channel.is_empty() {
        return html;
    }
    let telemetry = std::env::var("TYPE0_WIDGET_TELEMETRY")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    let cfg = serde_json::json!({ "baseUrl": url, "channelToken": channel, "telemetry": telemetry });
    let snippet = format!("<script>window.__TYPE0_WIDGET__={cfg};</script>");
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}

/// Inject the install's enabled-locales allowlist into the served index.html.
///
/// `SUITE_LOCALES` (comma-separated locale codes, operator-set env) emits a
/// `window.__SUITE_LOCALES__` global that the i18n runtime reads to restrict the
/// language picker to exactly the locales this install enables — so a turnkey
/// deployment ticks a few languages and every app offers precisely those. Unset or
/// empty ⇒ returned unchanged (the app offers every embedded locale). English is
/// always available regardless. Values are operator-set env, not user input.
/// Inject the central-serving locale index into the served index.html.
///
/// Central serving does not bake catalogs into the image: an init-container (the
/// 0-i18n catalog image) writes the enabled locales to the I18N_DIR volume, whose
/// `locales.json` ([{locale,name}]) we serve at /app/i18n and also inject here as
/// `window.__SUITE_LOCALES_INDEX__` so the runtime can build the picker before any
/// catalog fetch. Absent (an embedded/standalone build) ⇒ returned unchanged and
/// the SPA uses its bundled index. The file is operator-provisioned, not user input.
fn inject_suite_locales_index(html: String, i18n_dir: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(format!("{i18n_dir}/locales.json")) else {
        return html;
    };
    let raw = raw.trim();
    if raw.is_empty() || raw == "[]" {
        return html;
    }
    let snippet = format!("<script>window.__SUITE_LOCALES_INDEX__={raw};</script>");
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}

fn inject_suite_locales(html: String) -> String {
    let Ok(raw) = std::env::var("SUITE_LOCALES") else {
        return html;
    };
    let locales: Vec<String> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if locales.is_empty() {
        return html;
    }
    let snippet = format!(
        "<script>window.__SUITE_LOCALES__={};</script>",
        serde_json::json!(locales)
    );
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}
