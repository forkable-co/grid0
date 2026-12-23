//! HTTP surface for live, per-workbook editing sessions (ADR 0005, Phase 1).
//!
//! `POST /v1/workbooks/{id}/session/open` starts or rejoins a warm session and
//! returns its current version. `POST …/session/run` runs a command against that
//! **persistent** session: reads are O(viewport) off the already-parsed engine,
//! and multi-step edits compound across requests — unlike the stateless
//! `…/commands` path, which rebuilds a `Session` from the full bytes every call. A
//! writing command re-serializes and persists through the [`crate::store`] seam
//! under an optimistic guard (recording the undo snapshot) and bumps the version;
//! a conflict drops the session so the next open reloads. `POST …/session/close`
//! drops it (its last write is already saved).
//!
//! Authorization matches the rest of the workbooks resource: `view` to open/run,
//! `edit` for a writing command, 404 to hide non-viewable workbooks. The session
//! key is `(tenant_id, workbook_id)`, so a warm session never crosses tenants.
//!
//! While a warm session is held it is authoritative; a write through the
//! stateless `…/commands` path (or an undo/redo) moves the stored version, which
//! this path detects on the next write (optimistic guard → the session is dropped
//! and reloaded). The SPA uses one path per workbook, so the two do not race.
//!
//! **Live multi-writer (ADR 0005, Phase 2).** The warm session is the single
//! linearization point for a workbook, so concurrent writers from the same tenant
//! share one authoritative engine and the server's apply order decides the
//! outcome. `expected_version` on `…/run` is therefore a *hint*, not a gate: a
//! writer is not rejected for not having seen a peer's edit — its command applies
//! on top of current state (server total order / last-writer-wins per command),
//! which is also what keeps formula recalc exact. The only hard conflict left is
//! the warm session diverging from the store underneath it (a stateless write or
//! an undo/redo landed first), still caught by the store's optimistic guard. On
//! every successful write the new version is published to `…/session/events`
//! (SSE) so other watchers re-read their viewport.

use axum::Json;
use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::{WorkbookCtx, registry};
use crate::error::{AppError, Result};
use crate::live::{Handle, Patch};
use crate::routes::AppState;
use crate::routes::commands::{CommandResult, map_cmd_err};
use crate::store::{UndoSnapshot, Written, WorkbookBody};

/// Authorize against the workbook: 404 if not viewable, else whether the caller
/// may `edit`. Mirrors the stateless command path's gate.
async fn authorize(st: &AppState, tenant: Uuid, user: Uuid, id: Uuid) -> Result<bool> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, tenant).await?;
    tx.commit().await?;
    let obj = ObjectRef::new(authz::WORKBOOK, id);
    if !engine.check(tenant, user, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    Ok(engine.check(tenant, user, authz::EDIT, &obj))
}

/// The warm session for `(tenant, id)`, loading the workbook from the store
/// (RLS-scoped) into a new session if none is live yet.
async fn ensure_handle(st: &AppState, tenant: Uuid, id: Uuid) -> Result<Handle> {
    if let Some(h) = st.live.get((tenant, id)) {
        return Ok(h);
    }
    let stored = st.store.read(tenant, id).await?.ok_or(AppError::NotFound)?;
    let wb = crate::format::read(&stored.format, &stored.bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored workbook failed to parse")))?;
    let ctx = WorkbookCtx::open(&stored.format, wb, &stored.title);
    Ok(st.live.get_or_insert((tenant, id), ctx, stored.version))
}

/// `POST /v1/workbooks/{id}/session/open` — start or rejoin a live editing session.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/session/open", tag = "editing",
    params(("id" = Uuid, Path, description = "Workbook id")),
    responses(
        (status = 200, description = "Live session opened; current version", body = SessionState),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn open(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<SessionState>> {
    let user = require_user(&session).await?;
    authorize(&st, user.tenant_id, user.user_id, id).await?;
    let handle = ensure_handle(&st, user.tenant_id, id).await?;
    Ok(Json(SessionState {
        version: handle.version.load(Ordering::SeqCst),
    }))
}

/// The state returned when a session opens.
#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct SessionState {
    /// The workbook version the warm session is synced to.
    pub version: i64,
}

/// Body of `…/session/run`: the command, its params, and an optional
/// optimistic-concurrency guard (the version the client last saw).
#[derive(Deserialize, utoipa::ToSchema)]
pub struct SessionRunReq {
    /// Command id to run (see `GET /v1/commands`).
    pub command: String,
    /// Command parameters; shape depends on the command.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub params: Value,
    /// The version the client last read; absent = unconditional write.
    #[serde(default)]
    pub expected_version: Option<i64>,
}

/// `POST /v1/workbooks/{id}/session/run` — run a command against the warm session.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/session/run", tag = "editing",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = SessionRunReq,
    responses(
        (status = 200, description = "Command ran; current/bumped version + result", body = CommandResult),
        (status = 400, description = "Unknown command or invalid parameters"),
        (status = 403, description = "A writing command but caller lacks edit"),
        (status = 404, description = "Workbook not found or not viewable"),
        (status = 409, description = "Concurrent write; session dropped, reopen"),
    ),
)]
pub async fn run(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<SessionRunReq>,
) -> Result<Json<CommandResult>> {
    let user = require_user(&session).await?;
    let reg = registry();
    let writes = reg
        .get(&req.command)
        .map(|c| c.meta().writes)
        .ok_or(AppError::BadRequest("unknown command"))?;
    let can_edit = authorize(&st, user.tenant_id, user.user_id, id).await?;
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }

    let handle = ensure_handle(&st, user.tenant_id, id).await?;
    let base = handle.version.load(Ordering::SeqCst);
    // `expected_version` is a *hint*, not a gate (ADR 0005 Phase 2): the warm
    // session is the single linearization point, so a writer that hasn't yet seen
    // a peer's edit is not rejected — its command applies on current state and the
    // server's order decides. The real conflict (warm session vs the store under
    // it) is still caught by the store's optimistic guard on `base` below.
    let _ = req.expected_version;

    // The undo snapshot is the warm session's state *before* this command. Since
    // save-on-write keeps the session in step with the store, that equals the
    // stored bytes at `base` — captured here, before the command mutates it.
    let (pre_bytes, pre_sheet_count) = if writes {
        let pre = handle
            .ctx
            .serialize()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("pre-edit serialize failed: {e:?}")))?;
        (Some(pre), handle.ctx.sheet_count())
    } else {
        (None, 0)
    };

    // The history label names what an undo would reverse; for the `engine.execute`
    // bridge that is the wrapped engine command, not the bridge itself.
    let label = if req.command == "engine.execute" {
        req.params
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("engine.execute")
            .to_string()
    } else {
        req.command.clone()
    };

    let result = reg
        .dispatch(handle.ctx.as_ref(), &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    // Persist only when the command actually CHANGED the workbook (the honest
    // `engine.execute` outcome; a dialog-only / no-op / refused command leaves it
    // untouched and must not mint a version).
    let changed = result
        .get("changed")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    // The precise changed region (a plain cell edit); absent/`None` for a
    // structural or non-cell change, where a watcher re-reads its whole viewport.
    let region: Option<crate::live::ChangedRegion> = result
        .get("region")
        .and_then(|r| serde_json::from_value(r.clone()).ok());

    if writes && changed {
        let out = handle
            .ctx
            .serialize()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("re-serialize failed: {e:?}")))?;
        let pre = pre_bytes.expect("pre-edit bytes are captured for a writing command");
        let body = WorkbookBody {
            bytes: &out,
            sheet_count: handle.ctx.sheet_count(),
            version: base + 1,
        };
        let undo = UndoSnapshot {
            bytes: &pre,
            sheet_count: pre_sheet_count,
            label: &label,
        };
        match st.store.write_edit(user.tenant_id, id, body, base, undo).await? {
            Written::Ok(v) => {
                handle.version.store(v, Ordering::SeqCst);
                // Tell every other watcher the workbook moved so they re-read
                // their viewport (ADR 0005 Phase 2). Best-effort: no watchers =
                // no-op. The caller learns `v` from this response, so its own
                // echoed patch is a cheap version-equal no-op on the client.
                st.channels
                    .broadcast((user.tenant_id, id), Patch { version: v, region });
                return Ok(Json(CommandResult {
                    version: v,
                    result,
                    can_undo: Some(true),
                    can_redo: Some(false),
                }));
            }
            Written::Conflict => {
                // The warm session is now ahead of a store it no longer matches
                // (a stateless write / undo landed first): drop it so the next
                // open reloads from the authoritative bytes.
                st.live.remove((user.tenant_id, id));
                return Err(AppError::Conflict(
                    "workbook was modified by another write; reopen the session",
                ));
            }
        }
    }
    Ok(Json(CommandResult {
        version: base,
        result,
        can_undo: None,
        can_redo: None,
    }))
}

/// `GET /v1/workbooks/{id}/session/events` — the workbook's live patch stream
/// (ADR 0005, Phase 2).
///
/// A `view`-gated Server-Sent Events channel: each `version` event carries the
/// workbook version reached by some writer, so the client re-reads its viewport
/// off the warm session. One-way (server→client); edits keep flowing through
/// `…/session/run`. A `resync` event means this watcher fell behind the channel
/// buffer and should re-read from scratch — the same action it takes for any
/// patch, so the client can treat the two alike. The stream is tenant-scoped by
/// the subscription key, so it never carries another tenant's workbook.
#[utoipa::path(
    get, path = "/v1/workbooks/{id}/session/events", tag = "editing",
    params(("id" = Uuid, Path, description = "Workbook id")),
    responses(
        (status = 200, description = "SSE stream of version patches (text/event-stream)", content_type = "text/event-stream"),
        (status = 404, description = "Workbook not found or not viewable"),
    ),
)]
pub async fn events(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    let user = require_user(&session).await?;
    // `view` is enough to watch; 404 hides a non-viewable workbook (the `edit`
    // result is irrelevant to a read-only subscription).
    authorize(&st, user.tenant_id, user.user_id, id).await?;

    let rx = st.channels.subscribe((user.tenant_id, id));
    let stream = BroadcastStream::new(rx).map(|item| {
        Ok(match item {
            // `{version, region}` JSON: a watcher re-reads only `region`'s cells
            // within its viewport, or (region `null`) its whole viewport.
            Ok(patch) => Event::default().event("version").data(
                serde_json::to_string(&json!({ "version": patch.version, "region": patch.region }))
                    .unwrap_or_else(|_| patch.version.to_string()),
            ),
            // The watcher lagged past the buffer: tell it to re-read from scratch.
            Err(_lagged) => Event::default().event("resync").data(""),
        })
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// `POST /v1/workbooks/{id}/session/close` — drop the warm session (its last write
/// is already persisted). Idempotent.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/session/close", tag = "editing",
    params(("id" = Uuid, Path, description = "Workbook id")),
    responses((status = 200, description = "Session closed (or was not open)")),
)]
pub async fn close(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    st.live.remove((user.tenant_id, id));
    Ok(Json(json!({ "ok": true })))
}
