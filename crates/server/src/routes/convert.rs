//! `POST /v1/convert` — stateless engine proof: raw spreadsheet bytes in, a JSON
//! summary out, plus a write→re-read round-trip. No database, no tenant: this just
//! proves the GridCraft engine runs inside a request.

use axum::Json;
use axum::body::Bytes;
use serde::Serialize;

use crate::error::{AppError, Result};
use crate::format;

#[derive(Serialize, utoipa::ToSchema)]
pub struct ConvertResponse {
    parsed: bool,
    sheets: usize,
    bytes_in: usize,
    roundtrip_bytes: usize,
    roundtrip_ok: bool,
}

#[utoipa::path(
    post, path = "/v1/convert", tag = "engine",
    request_body(content = Vec<u8>, description = "Raw .xlsx bytes", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "Parse summary + round-trip proof", body = ConvertResponse),
        (status = 400, description = "Body is not a parseable .xlsx"),
    ),
)]
pub async fn convert(body: Bytes) -> Result<Json<ConvertResponse>> {
    let wb = format::read("xlsx", &body)
        .map_err(|_| AppError::BadRequest("could not parse .xlsx"))?;
    let sheets = wb.sheets.len();

    let out = format::write("xlsx", &wb)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("xlsx write failed: {e}")))?;
    let roundtrip_ok = format::read("xlsx", &out).is_ok();

    Ok(Json(ConvertResponse {
        parsed: true,
        sheets,
        bytes_in: body.len(),
        roundtrip_bytes: out.len(),
        roundtrip_ok,
    }))
}
