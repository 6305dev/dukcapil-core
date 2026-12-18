pub mod auth;
pub mod chat;
pub mod files;
pub mod laporan;
pub mod permohonan;
pub mod users;

use askama::Template;
use axum::{
    body::Body,
    http::{header, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
};
use rust_embed::Embed;

use crate::auth::CurrentUser;
use crate::models::tahapan_label;

#[derive(Embed)]
#[folder = "static/"]
struct StaticAssets;

pub async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches("/static/");
    match StaticAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref())
                .body(Body::from(content.data))
                .unwrap()
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}

pub struct HtmlTemplate<T>(pub T);

impl<T: Template> IntoResponse for HtmlTemplate<T> {
    fn into_response(self) -> Response {
        match self.0.render() {
            Ok(html) => Html(html).into_response(),
            Err(err) => {
                tracing::error!("Template render error: {}", err);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Gagal merender halaman: {}", err),
                )
                    .into_response()
            }
        }
    }
}

pub struct LayoutContext {
    pub user_name: String,
    pub user_role: String,
    pub user_role_label: String,
    pub is_impersonating: bool,
    pub impersonator_name: String,
    pub active_nav: String,
}

impl LayoutContext {
    pub fn from_user(cu: &CurrentUser, active_nav: &str) -> Self {
        let role_label = match cu.user.role_code.as_str() {
            "root" => "Root",
            "admin" => "Admin",
            "front_desk" => "Front Desk",
            "verifikator_dafduk" => "Verifikator Dafduk",
            "verifikator_capil" => "Verifikator Capil",
            "operator" => "Operator",
            "penyerahan" => "Penyerahan Berkas",
            "viewer" => "Viewer",
            other => tahapan_label(other),
        };
        Self {
            user_name: cu.user.name.clone(),
            user_role: cu.user.role_code.clone(),
            user_role_label: role_label.to_string(),
            is_impersonating: cu.is_impersonating(),
            impersonator_name: cu
                .impersonator
                .as_ref()
                .map(|i| i.name.clone())
                .unwrap_or_default(),
            active_nav: active_nav.to_string(),
        }
    }
}
