use askama::Template;
use axum::{
    extract::State,
    response::{IntoResponse, Redirect, Response},
    Form,
};
use serde::Deserialize;
use tower_sessions::Session;

use crate::auth::{verify_password, OptionalUser, SESSION_IMPERSONATOR_ID, SESSION_USER_ID};
use crate::error::AppError;
use crate::handlers::HtmlTemplate;
use crate::models::User;
use crate::state::AppState;

#[derive(Template)]
#[template(path = "auth/login.html")]
struct LoginTemplate {
    error_msg: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginForm {
    pub nik: String,
    pub password: String,
}

pub async fn root_redirect(OptionalUser(user): OptionalUser) -> Redirect {
    if user.is_some() {
        Redirect::to("/permohonan")
    } else {
        Redirect::to("/login")
    }
}

pub async fn login_page(OptionalUser(user): OptionalUser) -> Response {
    if user.is_some() {
        return Redirect::to("/permohonan").into_response();
    }
    HtmlTemplate(LoginTemplate { error_msg: None }).into_response()
}

pub async fn login_submit(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<LoginForm>,
) -> Result<Response, AppError> {
    let nik = form.nik.trim();
    let user: Option<User> =
        sqlx::query_as("SELECT * FROM users WHERE nik = ? AND deleted_at IS NULL")
            .bind(nik)
            .fetch_optional(&state.pool)
            .await?;

    let Some(u) = user else {
        return Ok(HtmlTemplate(LoginTemplate {
            error_msg: Some("NIK tidak ditemukan atau akun tidak aktif.".into()),
        })
        .into_response());
    };

    if !verify_password(&form.password, &u.password_hash) {
        return Ok(HtmlTemplate(LoginTemplate {
            error_msg: Some("Kata sandi salah.".into()),
        })
        .into_response());
    }

    session
        .insert(SESSION_USER_ID, u.id)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let _ = session.remove::<i64>(SESSION_IMPERSONATOR_ID).await;

    Ok(Redirect::to("/permohonan").into_response())
}

pub async fn logout(session: Session) -> Redirect {
    let _ = session.flush().await;
    Redirect::to("/login")
}
