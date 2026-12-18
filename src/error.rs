use axum::{
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Tidak terautentikasi")]
    Unauthorized,
    #[error("Akses ditolak: {0}")]
    Forbidden(String),
    #[error("Data tidak ditemukan: {0}")]
    NotFound(String),
    #[error("Validasi gagal: {0}")]
    BadRequest(String),
    #[error("Konflik: {0}")]
    Conflict(String),
    #[error("Kesalahan database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("Kesalahan internal: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Unauthorized => Redirect::to("/login").into_response(),
            AppError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg).into_response(),
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, msg).into_response(),
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg).into_response(),
            AppError::Conflict(msg) => (StatusCode::CONFLICT, msg).into_response(),
            AppError::Database(err) => {
                tracing::error!("Database error: {:?}", err);
                if let sqlx::Error::Database(db_err) = &err {
                    if db_err.is_unique_violation() {
                        return (
                            StatusCode::CONFLICT,
                            "Nomor antrian atau data unik sudah terdaftar hari ini.",
                        )
                            .into_response();
                    }
                }
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Terjadi kesalahan pada database.",
                )
                    .into_response()
            }
            AppError::Internal(msg) => {
                tracing::error!("Internal error: {}", msg);
                (StatusCode::INTERNAL_SERVER_ERROR, msg).into_response()
            }
        }
    }
}
