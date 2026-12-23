//! The OpenAPI 3.1 contract, derived from the handler/type annotations. Published
//! at `GET /v1/openapi.json` and dumped by `grid0-server openapi` so CI and the
//! client generator can snapshot it.

use axum::Json;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "grid0",
        description = "grid0 — a multi-tenant, self-hostable web spreadsheet: GridCraft's engine driven server-side on the forkable platform.",
    ),
    paths(
        crate::auth::signup,
        crate::auth::login,
        crate::auth::logout,
        crate::auth::me,
        crate::routes::convert::convert,
        crate::routes::commands::list_commands,
        crate::routes::commands::run_command,
        crate::routes::workbooks::create,
        crate::routes::workbooks::import,
        crate::routes::workbooks::list,
        crate::routes::workbooks::get_one,
        crate::routes::workbooks::get_raw,
        crate::routes::workbooks::download,
        crate::routes::workbooks::undo,
        crate::routes::workbooks::redo,
        crate::routes::workbooks::add_grant,
        crate::routes::workbooks::remove_grant,
        crate::routes::session::open,
        crate::routes::session::run,
        crate::routes::session::events,
        crate::routes::session::close,
    ),
    components(schemas(
        crate::auth::AuthResponse,
        crate::auth::SignupReq,
        crate::auth::LoginReq,
        crate::routes::convert::ConvertResponse,
        crate::routes::commands::CommandMetaDoc,
        crate::routes::commands::RunReq,
        crate::routes::commands::CommandResult,
        crate::routes::workbooks::CreateReq,
        crate::routes::workbooks::GrantReq,
        crate::routes::workbooks::HistoryReq,
        crate::routes::workbooks::HistoryResult,
        crate::routes::workbooks::WorkbookDto,
        crate::routes::session::SessionState,
        crate::routes::session::SessionRunReq,
    )),
    tags(
        (name = "auth", description = "Session authentication"),
        (name = "engine", description = "Stateless engine proof"),
        (name = "commands", description = "Workbook command registry"),
        (name = "editing", description = "Live per-workbook editing sessions"),
        (name = "workbooks", description = "Tenant-scoped workbook resource"),
    ),
)]
pub struct ApiDoc;

/// `GET /v1/openapi.json` — serve the contract at runtime.
pub async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    /// The committed `openapi.json` must match what the server generates, so the
    /// published contract — and the TS types generated from it (`web/src/api`) —
    /// can't silently drift from the routes. Regenerate with
    /// `cargo run -p grid0-server -- openapi > openapi.json`.
    #[test]
    fn committed_contract_is_current() {
        let generated = ApiDoc::openapi().to_pretty_json().expect("serialize contract");
        let committed = include_str!("../../../openapi.json");
        assert_eq!(
            generated.trim_end(),
            committed.trim_end(),
            "openapi.json is stale — run `cargo run -p grid0-server -- openapi > openapi.json`",
        );
    }
}
