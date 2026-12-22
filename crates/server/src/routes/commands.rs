//! HTTP surface for the workbook-command registry (`crate::commands`).
//!
//! `GET /v1/commands` lists the catalog (for UIs and agents to introspect).
//! `POST /v1/workbooks/{id}/commands` runs one command against a workbook:
//! authorize (`view` to run anything, `edit` for a writing command), load the
//! workbook, dispatch, and — for a write — persist the edited bytes. Load, edit
//! and save happen in one tenant transaction.
//!
//! Every response carries the workbook's `version`, a monotonic optimistic-
//! concurrency token. A writing request may include `expected_version`: if it is
//! present and no longer matches the stored version (a concurrent editor wrote in
//! between), the write is rejected with 409 Conflict instead of silently
//! clobbering that edit.

use axum::extract::{Path, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;
use zero_command::{CommandError, CommandMeta};

use crate::auth::require_user;
use crate::authz;
use crate::commands::{registry, WorkbookCtx};
use crate::error::{AppError, Result};
use crate::routes::AppState;
use crate::store::{UndoSnapshot, WorkbookBody, Written};

/// OpenAPI mirror of `zero_command::CommandMeta` (an external type that cannot
/// derive `ToSchema` here), so the catalog's shape is in the published contract.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct CommandMetaDoc {
    /// Command id, e.g. `engine.execute` or `workbook.inspect`.
    id: String,
    summary: String,
    /// Human-readable parameter shape.
    params: String,
    /// Whether the command mutates the workbook (needs `edit`).
    writes: bool,
    /// How much care the command needs before running: `safe`, `guarded` or
    /// `costly`. This server's commands are all `safe`.
    risk: String,
}

/// `GET /v1/commands` — the command catalog (id, summary, params, writes).
#[utoipa::path(
    get, path = "/v1/commands", tag = "commands",
    responses(
        (status = 200, description = "The workbook-command catalog", body = Vec<CommandMetaDoc>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list_commands(session: Session) -> Result<Json<Vec<CommandMeta>>> {
    require_user(&session).await?;
    Ok(Json(registry().metas()))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RunReq {
    /// Command id to run (see `GET /v1/commands`).
    command: String,
    /// Command parameters; shape depends on the command.
    #[serde(default)]
    #[schema(value_type = Object)]
    params: Value,
    /// Optimistic-concurrency guard for a writing command: the `version` the
    /// client last read. Absent = unconditional write.
    #[serde(default)]
    expected_version: Option<i64>,
}

/// Response of a command run: the workbook's (possibly bumped) version and the
/// command's own result payload. `can_undo`/`can_redo` are present only after a
/// successful write (a non-writing or no-op command omits them) — the handler
/// serialises this struct, so the published contract matches the response byte
/// for byte.
#[derive(Serialize, utoipa::ToSchema)]
pub struct CommandResult {
    /// Workbook version after the call (bumped if the command wrote).
    pub(crate) version: i64,
    /// The command's result; shape depends on the command.
    #[schema(value_type = Object)]
    pub(crate) result: Value,
    /// After a successful write: whether there is now an edit to undo. Absent for
    /// a read, a no-op or a refused command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) can_undo: Option<bool>,
    /// After a successful write: whether there is an undone edit to redo. Absent
    /// otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) can_redo: Option<bool>,
}

/// Decide an optimistic-concurrency write against the stored version.
pub(crate) fn version_ok(expected: Option<i64>, current: i64) -> bool {
    match expected {
        None => true,
        Some(v) => v == current,
    }
}

/// `POST /v1/workbooks/{id}/commands` — run one command against the workbook.
#[utoipa::path(
    post, path = "/v1/workbooks/{id}/commands", tag = "commands",
    params(("id" = Uuid, Path, description = "Workbook id")),
    request_body = RunReq,
    responses(
        (status = 200, description = "Command ran; current/bumped version + result", body = CommandResult),
        (status = 400, description = "Unknown command or invalid parameters"),
        (status = 403, description = "A writing command but caller lacks edit"),
        (status = 404, description = "Workbook not found or not viewable"),
        (status = 409, description = "Stale expected_version (concurrent write)"),
    ),
)]
pub async fn run_command(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<RunReq>,
) -> Result<Json<CommandResult>> {
    let user = require_user(&session).await?;
    let reg = registry();
    let writes = reg
        .get(&req.command)
        .map(|c| c.meta().writes)
        .ok_or(AppError::BadRequest("unknown command"))?;

    // Authorize (own RLS-scoped transaction, committed before the store reads):
    // `view` to run anything (404 hides non-viewable workbooks), `edit` for a
    // writing command.
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    tx.commit().await?;
    let obj = ObjectRef::new(authz::WORKBOOK, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }

    // Load the workbook through the store seam (RLS-scoped).
    let stored = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;

    if writes && !version_ok(req.expected_version, stored.version) {
        return Err(AppError::Conflict(
            "workbook was modified by another write; re-read and retry",
        ));
    }

    let wb = crate::format::read(&stored.format, &stored.bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored workbook failed to parse")))?;
    // Capture the pre-edit sheet count for the undo snapshot before `wb` moves into
    // the engine session.
    let pre_sheet_count = wb.sheets.len() as i32;
    let ctx = WorkbookCtx::open(&stored.format, wb, &stored.title);

    // The history label names what an undo would reverse. For the catch-all
    // `engine.execute` that is the wrapped engine command, not the bridge itself.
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
        .dispatch(&ctx, &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    // Persist only when the command actually CHANGED the workbook. `engine.execute`
    // reports this in `result.changed`: a command that merely opened a dialog,
    // toggled front-end-only view state, or was refused by the engine returns `Ok`
    // but leaves the workbook untouched, and must not mint a spurious version or
    // look like a successful edit. A writing command that does not report `changed`
    // defaults to persisting (there are none today besides `engine.execute`).
    let changed = result
        .get("changed")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    // The store's write is optimistic (guarded on `stored.version`), so a
    // concurrent write that landed since the read is a clean 409, not a clobber.
    // A changed write also records the pre-edit bytes for undo (one transaction).
    if writes && changed {
        let out = ctx
            .serialize()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("re-serialize failed: {e:?}")))?;
        let body = WorkbookBody {
            bytes: &out,
            sheet_count: ctx.sheet_count(),
            version: stored.version + 1,
        };
        let undo = UndoSnapshot {
            bytes: &stored.bytes,
            sheet_count: pre_sheet_count,
            label: &label,
        };
        let version = match st
            .store
            .write_edit(user.tenant_id, id, body, stored.version, undo)
            .await?
        {
            Written::Ok(v) => v,
            Written::Conflict => {
                return Err(AppError::Conflict(
                    "workbook was modified by another write; re-read and retry",
                ));
            }
        };
        // After an edit there is always something to undo and nothing to redo.
        return Ok(Json(CommandResult {
            version,
            result,
            can_undo: Some(true),
            can_redo: Some(false),
        }));
    }
    Ok(Json(CommandResult {
        version: stored.version,
        result,
        can_undo: None,
        can_redo: None,
    }))
}

pub(crate) fn map_cmd_err(e: CommandError) -> AppError {
    match e {
        CommandError::Unknown(_) => AppError::BadRequest("unknown command"),
        CommandError::BadParams(_) => AppError::BadRequest("invalid command parameters"),
        CommandError::Denied => AppError::Forbidden,
        CommandError::NotFound => AppError::NotFound,
        CommandError::Failed(_) => AppError::Internal(anyhow::anyhow!("command failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::version_ok;

    #[test]
    fn version_guard_semantics() {
        assert!(version_ok(None, 7));
        assert!(version_ok(Some(7), 7));
        assert!(!version_ok(Some(6), 7));
        assert!(!version_ok(Some(8), 7));
    }
}
