use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::fs;

use crate::auth::CurrentUser;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct FileQuery {
    pub download: Option<String>,
}

pub async fn serve_berkas(
    _cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT path, original_name, mime FROM application_attachments WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((rel_path, original_name, mime)) = row else {
        return Err(AppError::NotFound("Berkas tidak ditemukan".into()));
    };

    serve_disk_file(&state.config.upload_dir.join(rel_path), &original_name, &mime, q.download.is_some()).await
}

pub async fn serve_photo(
    _cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<FileQuery>,
) -> Result<Response, AppError> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT path, original_name, mime FROM handover_photos WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((rel_path, original_name, mime)) = row else {
        return Err(AppError::NotFound("Foto tidak ditemukan".into()));
    };

    serve_disk_file(&state.config.upload_dir.join(rel_path), &original_name, &mime, q.download.is_some()).await
}

async fn serve_disk_file(
    full_path: &std::path::Path,
    original_name: &str,
    mime: &str,
    as_attachment: bool,
) -> Result<Response, AppError> {
    let bytes = fs::read(full_path)
        .await
        .map_err(|_| AppError::NotFound("File fisik tidak ditemukan di penyimpanan.".into()))?;

    let disp = if as_attachment {
        format!("attachment; filename=\"{}\"", original_name.replace('"', ""))
    } else {
        format!("inline; filename=\"{}\"", original_name.replace('"', ""))
    };

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_DISPOSITION, disp)
        .body(Body::from(bytes))
        .unwrap()
        .into_response())
}
