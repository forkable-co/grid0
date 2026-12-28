//! `/v1/workbooks` — the tenant-scoped workbook resource.
//!
//! The active tenant comes from the caller's session; every DB access goes through
//! `zero_tenant::begin_tenant` so row-level security scopes it. Per-workbook
//! sharing is the `zero-authz` ReBAC authorizer: `view` to read, `edit` to write,
//! `manage` (owner) to share. Creating a workbook writes its row and its owner
//! tuple in one tenant transaction; byte/metadata reads go through the
//! [`crate::store::WorkbookStore`] seam (ADR 0001).

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::WorkbookCtx;
use crate::error::{AppError, Result};
use crate::format;
use crate::routes::AppState;
use crate::store::{HistoryMove, WorkbookSummary};

/// A workbook's metadata, as the API returns it.
#[derive(Serialize, utoipa::ToSchema)]
pub struct WorkbookDto {
    pub id: Uuid,
    pub title: String,
    pub format: String,
    pub byte_len: i32,
    pub sheet_count: i32,
    pub created_at: String,
    pub version: i64,
    /// Whether the workbook has an edit to undo / redo (drives the buttons).
    pub can_undo: bool,
    pub can_redo: bool,
    /// Set when this workbook was opened from a file0 library document (its
    /// content-plane origin). The SPA shows "Save to suite" only when present;
    /// see `crate::file0::save`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file0_id: Option<Uuid>,
}

impl From<WorkbookSummary> for WorkbookDto {
    fn from(s: WorkbookSummary) -> Self {
        WorkbookDto {
            id: s.id,
            title: s.title,
            format: s.format,
            byte_len: s.byte_len,
            sheet_count: s.sheet_count,
            created_at: s.created_at,
            version: s.version,
            can_undo: s.can_undo,
            can_redo: s.can_redo,
            file0_id: s.file0_id,
        }
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateReq {
    pub title: String,
    /// Storage format for the new (blank) workbook; defaults to `xlsx`.
    #[serde(default)]
    pub format: Option<String>,
}

/// The caller's permission engine for this tenant, built in its own RLS-scoped
/// transaction and committed before it is returned (so a following store call
/// never holds a second pool connection at the same time).
async fn engine_for(st: &AppState, tenant: Uuid) -> Result<std::sync::Arc<authz::GridEngine>> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, tenant).await?;
    tx.commit().await?;
    Ok(engine)
}

/// Authorize `perm` on workbook `id` for the caller. 404 (not 403) on a missing
/// `view`, so a non-viewable workbook is indistinguishable from a missing one.
async fn require_perm(st: &AppState, tenant: Uuid, user: Uuid, id: Uuid, perm: &str) -> Result<()> {
    let engine = engine_for(st, tenant).await?;
    let obj = ObjectRef::new(authz::WORKBOOK, id);
    if !engine.check(tenant, user, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    if perm != authz::VIEW && !engine.check(tenant, user, perm, &obj) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// Insert a workbook row and its owner tuple in one tenant transaction, returning
/// the created metadata. Shared by the create (blank) and import paths. (The store
/// trait has no `create` yet — it writes the row and the authz owner-tuple in one
/// transaction, which a cloud store can't share; that moves with the first cloud
/// store, see ADR 0001.)
pub(crate) async fn insert_workbook(
    st: &AppState,
    tenant: Uuid,
    owner: Uuid,
    title: &str,
    fmt: &str,
    bytes: &[u8],
    sheet_count: i32,
) -> Result<WorkbookDto> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let row = sqlx::query(
        "insert into workbooks (tenant_id, title, format, byte_len, sheet_count, bytes) \
         values ($1, $2, $3, $4, $5, $6) \
         returning id, created_at::text as created_at, version",
    )
    .bind(tenant)
    .bind(title)
    .bind(fmt)
    .bind(bytes.len() as i32)
    .bind(sheet_count)
    .bind(bytes)
    .fetch_one(&mut *tx)
    .await?;
    let id: Uuid = row.get("id");
    authz::grant_user(&mut tx, tenant, authz::WORKBOOK, id, "owner", owner).await?;
    tx.commit().await?;
    st.authz.invalidate(tenant);
    Ok(WorkbookDto {
        id,
        title: title.to_string(),
        format: fmt.to_string(),
        byte_len: bytes.len() as i32,
        sheet_count,
        created_at: row.get("created_at"),
        version: row.get("version"),
        // A brand-new workbook has no edits yet.
        can_undo: false,
        can_redo: false,
        // The caller (file0::open) links it to its content-plane origin afterwards.
        file0_id: None,
    })
}

/// `POST /v1/workbooks` — create a new blank workbook owned by the caller.
#[utoipa::path(
    post, path = "/v1/workbooks", tag = "workbooks",
    request_body = CreateReq,
    responses(
        (status = 200, description = "Workbook created; caller is owner", body = WorkbookDto),
        (status = 400, description = "Unsupported format"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn create(
    State(st): State<AppState>,
    session: Session,
    Json(req): Json<CreateReq>,
) -> Result<Json<WorkbookDto>> {
    let user = require_user(&session).await?;
    let fmt = format::normalize(req.format.as_deref().unwrap_or(format::DEFAULT_FORMAT));
    if !format::is_exportable(&fmt) {
        return Err(AppError::BadRequest("unsupported workbook format"));
    }
    let ctx = WorkbookCtx::new_blank(&fmt);
    let bytes = ctx
        .serialize()
        .map_err(|_| AppError::Internal(anyhow::anyhow!("failed to serialise new workbook")))?;
    let sheet_count = ctx.sheet_count();
    let dto =
        insert_workbook(&st, user.tenant_id, user.user_id, &req.title, &fmt, &bytes, sheet_count)
            .await?;
    Ok(Json(dto))
}

#[derive(Deserialize)]
pub struct ImportQuery {
    /// Original filename, used to detect the format (e.g. `budget.xlsx`).
    pub filename: String,
    /// Optional title; defaults to the filename.
    #[serde(default)]
    pub title: Option<String>,
}

/// `POST /v1/workbooks/import` — import an uploaded spreadsheet as a new workbook.
#[utoipa::path(
    post, path = "/v1/workbooks/import", tag = "workbooks",
    params(
        ("filename" = String, Query, description = "Original filename (for format detection)"),
        ("title" = Option<String>, Query, description = "Optional title (defaults to the filename)"),
    ),
    request_body(content = Vec<u8>, description = "Raw spreadsheet bytes", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "Workbook imported; caller is owner", body = WorkbookDto),
        (status = 400, description = "Unsupported or unparseable file"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn import(
    State(st): State<AppState>,
    session: Session,
    Query(q): Query<ImportQuery>,
    body: Bytes,
) -> Result<Json<WorkbookDto>> {
    let user = require_user(&session).await?;
    let fmt = format::detect_from_filename(&q.filename)
        .ok_or(AppError::BadRequest("unsupported file type"))?;
    let wb = format::read(&fmt, &body).map_err(|_| AppError::BadRequest("could not parse file"))?;
    let sheet_count = wb.sheets.len() as i32;
    let title = q.title.unwrap_or_else(|| q.filename.clone());
    let dto =
        insert_workbook(&st, user.tenant_id, user.user_id, &title, &fmt, &body, sheet_count).await?;
    Ok(Json(dto))
}

/// `GET /v1/workbooks` — list the workbooks the caller can view, newest first.
#[utoipa::path(
    get, path = "/v1/workbooks", tag = "workbooks",
    responses(
        (status = 200, description = "Viewable workbooks", body = Vec<WorkbookDto>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list(State(st): State<AppState>, session: Session) -> Result<Json<Vec<WorkbookDto>>> {
    let user = require_user(&session).await?;
    let engine = engine_for(&st, user.tenant_id).await?;
    let all = st.store.list(user.tenant_id).await?;
    let out: Vec<WorkbookDto> = all
        .into_iter()
        .filter(|s| {
            engine.check(
                user.tenant_id,
                user.user_id,
                authz::VIEW,
                &ObjectRef::new(authz::WORKBOOK, s.id),
            )
        })
        .map(WorkbookDto::from)
        .collect();
    Ok(Json(out))
}

/// `GET /v1/workbooks/{id}` — a workbook's metadata, if the caller can view it.
#[utoipa::path(
    get, path = "/v1/workbooks/{id}", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    responses(
        (status = 200, description = "Workbook metadata", body = WorkbookDto),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn get_one(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<WorkbookDto>> {
    let user = require_user(&session).await?;
    require_perm(&st, user.tenant_id, user.user_id, id, authz::VIEW).await?;
    let summary = st
        .store
        .head(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Json(summary.into()))
}

/// Body of an undo/redo: the optimistic-concurrency guard, as a writing command.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct HistoryReq {
    /// The `version` the client last read; absent = unconditional. A stale value
    /// is rejected 409, exactly like a writing command.
    #[serde(default)]
    pub expected_version: Option<i64>,
}

/// Result of an undo / redo: the new version, whether anything actually moved
/// (`changed=false` when the stack was empty), the label of the reversed action,
/// and the history flags afterwards. The handler serialises this struct, so the
/// published contract matches the response byte for byte.
#[derive(Serialize, utoipa::ToSchema)]
pub struct HistoryResult {
    /// Workbook version after the move (bumped when something moved).
    pub version: i64,
    /// Whether an edit was actually undone/redone (false when the stack was empty).
    pub changed: bool,
    /// The label of the action that moved, when one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Whether there is now an edit to undo.
    pub can_undo: bool,
    /// Whether there is an undone edit to redo.
    pub can_redo: bool,
}

/// `POST /v1/workbooks/{id}/undo` — undo the last edit (restore the previous
/// snapshot). A write, so it needs `edit` and bumps `version`.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/undo", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = HistoryReq,
    responses(
        (status = 200, description = "New version + history flags (changed=false if nothing to undo)", body = HistoryResult),
        (status = 403, description = "Caller lacks edit"),
        (status = 404, description = "Not found or not viewable"),
        (status = 409, description = "Stale expected_version (concurrent write)"),
    ),
)]
pub async fn undo(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<HistoryReq>,
) -> Result<Json<HistoryResult>> {
    history_op(&st, &session, id, req, false).await
}

/// `POST /v1/workbooks/{id}/redo` — redo the last undone edit. The mirror of undo.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/redo", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = HistoryReq,
    responses(
        (status = 200, description = "New version + history flags (changed=false if nothing to redo)", body = HistoryResult),
        (status = 403, description = "Caller lacks edit"),
        (status = 404, description = "Not found or not viewable"),
        (status = 409, description = "Stale expected_version (concurrent write)"),
    ),
)]
pub async fn redo(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<HistoryReq>,
) -> Result<Json<HistoryResult>> {
    history_op(&st, &session, id, req, true).await
}

/// Shared undo (`redo = false`) / redo (`redo = true`) handler: authorize `edit`,
/// run the store's history move, and report the new version with the `canUndo` /
/// `canRedo` flags (and `changed=false` when the stack was empty).
async fn history_op(
    st: &AppState,
    session: &Session,
    id: Uuid,
    req: HistoryReq,
    redo: bool,
) -> Result<Json<HistoryResult>> {
    let user = require_user(session).await?;
    require_perm(st, user.tenant_id, user.user_id, id, authz::EDIT).await?;
    let outcome = if redo {
        st.store.redo(user.tenant_id, id, req.expected_version).await?
    } else {
        st.store.undo(user.tenant_id, id, req.expected_version).await?
    };
    match outcome {
        HistoryMove::Ok { version, label, flags } => {
            // An undo/redo rewrote the stored bytes, so any warm editing session
            // (ADR 0005) is now stale: drop it, and the next session/open reloads
            // from the restored workbook.
            st.live.remove((user.tenant_id, id));
            // Tell live watchers the version moved so they re-read (Phase 2). An
            // undo/redo replaces the whole workbook, so no precise region — `None`
            // has every watcher re-read its viewport, as before.
            st.channels
                .broadcast((user.tenant_id, id), crate::live::Patch { version, region: None });
            Ok(Json(HistoryResult {
                version,
                changed: true,
                label: Some(label),
                can_undo: flags.can_undo,
                can_redo: flags.can_redo,
            }))
        }
        HistoryMove::Empty { version, flags } => Ok(Json(HistoryResult {
            version,
            changed: false,
            label: None,
            can_undo: flags.can_undo,
            can_redo: flags.can_redo,
        })),
        HistoryMove::Conflict => Err(AppError::Conflict(
            "workbook was modified by another write; re-read and retry",
        )),
    }
}

/// `GET /v1/workbooks/{id}/raw` — the workbook's stored bytes, in its stored format.
#[utoipa::path(
    get, path = "/v1/workbooks/{id}/raw", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    responses(
        (status = 200, description = "Stored workbook bytes"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn get_raw(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_perm(&st, user.tenant_id, user.user_id, id, authz::VIEW).await?;
    let doc = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((
        [(header::CONTENT_TYPE, format::content_type(&doc.format))],
        doc.bytes,
    ))
}

#[derive(Deserialize)]
pub struct DownloadQuery {
    /// Target export format; defaults to the stored format.
    #[serde(default)]
    pub format: Option<String>,
}

/// `GET /v1/workbooks/{id}/download` — export the workbook, converting to `format`
/// if given (and exportable). Otherwise serves the stored bytes.
#[utoipa::path(
    get, path = "/v1/workbooks/{id}/download", tag = "workbooks",
    params(
        ("id" = Uuid, Path, description = "Workbook id"),
        ("format" = Option<String>, Query, description = "Target export format (default: stored format)"),
    ),
    responses(
        (status = 200, description = "Exported workbook bytes"),
        (status = 400, description = "Unsupported target format"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn download(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Query(q): Query<DownloadQuery>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_perm(&st, user.tenant_id, user.user_id, id, authz::VIEW).await?;
    let doc = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let target = format::normalize(q.format.as_deref().unwrap_or(&doc.format));
    // PDF is an export-only format: it does not round-trip back into the workbook
    // model, so it is not in the io-codec set the `format` gateway writes. The
    // engine's `print` module renders the whole workbook to PDF server-side (see
    // `crate::pdf`) — charts, images and all — with no filesystem access.
    let (out, content_type) = if target == "pdf" {
        let wb = format::read(&doc.format, &doc.bytes).map_err(|e| {
            AppError::Internal(anyhow::anyhow!("stored workbook failed to parse: {e}"))
        })?;
        let bytes = crate::pdf::render(&wb, &doc.title)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("PDF export failed: {e}")))?;
        (bytes, crate::pdf::CONTENT_TYPE.to_string())
    } else if target == doc.format {
        (doc.bytes, format::content_type(&target).to_string())
    } else {
        if !format::is_exportable(&target) {
            return Err(AppError::BadRequest("unsupported target format"));
        }
        let wb = format::read(&doc.format, &doc.bytes).map_err(|e| {
            AppError::Internal(anyhow::anyhow!("stored workbook failed to parse: {e}"))
        })?;
        let bytes = format::write(&target, &wb)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("export failed: {e}")))?;
        (bytes, format::content_type(&target).to_string())
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"workbook.{target}\""),
            ),
        ],
        out,
    ))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GrantReq {
    /// The user to grant a relation to.
    pub user_id: Uuid,
    /// One of `viewer`, `editor`, `owner`.
    pub relation: String,
}

/// `POST /v1/workbooks/{id}/grants` — share the workbook (owner only).
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/grants", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant added"),
        (status = 400, description = "Unknown relation"),
        (status = 403, description = "Caller is not an owner"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn add_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<serde_json::Value>> {
    let user = require_user(&session).await?;
    if !authz::GRANTABLE.contains(&req.relation.as_str()) {
        return Err(AppError::BadRequest("unknown relation"));
    }
    require_perm(&st, user.tenant_id, user.user_id, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::grant_user(&mut tx, user.tenant_id, authz::WORKBOOK, id, &req.relation, req.user_id)
        .await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `DELETE /v1/workbooks/{id}/grants` — revoke a share (owner only).
#[utoipa::path(
    delete, path = "/v1/workbooks/{id}/grants", tag = "workbooks",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant revoked"),
        (status = 403, description = "Caller is not an owner"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn remove_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<serde_json::Value>> {
    let user = require_user(&session).await?;
    require_perm(&st, user.tenant_id, user.user_id, id, authz::MANAGE).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    authz::revoke_user(&mut tx, authz::WORKBOOK, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(Json(serde_json::json!({ "ok": true })))
}
