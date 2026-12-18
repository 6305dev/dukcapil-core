mod auth;
mod config;
mod error;
mod handlers;
mod models;
mod services;
mod state;

use axum::{
    routing::{get, post},
    Router,
};
use sqlx::mysql::MySqlPoolOptions;
use tower_http::trace::TraceLayer;
use tower_sessions::{Expiry, MemoryStore, SessionManagerLayer};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::auth::seed_default_users;
use crate::config::AppConfig;
use crate::state::AppState;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "dukcapil_core=debug,tower_http=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = AppConfig::from_env();

    let pool = MySqlPoolOptions::new()
        .max_connections(15)
        .connect(&config.database_url)
        .await
        .expect("Gagal terhubung ke MySQL. Periksa DATABASE_URL di .env");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Gagal menjalankan migrasi database");

    seed_default_users(&pool)
        .await
        .expect("Gagal melakukan seed user awal");

    let session_store = MemoryStore::default();
    let session_layer = SessionManagerLayer::new(session_store)
        .with_secure(false)
        .with_expiry(Expiry::OnInactivity(tower_sessions::cookie::time::Duration::hours(12)));

    let app_state = AppState::new(pool, config.clone());

    let app = Router::new()
        .route("/", get(handlers::auth::root_redirect))
        .route("/static/{*path}", get(handlers::static_handler))
        // Auth
        .route("/login", get(handlers::auth::login_page).post(handlers::auth::login_submit))
        .route("/logout", post(handlers::auth::logout))
        // Permohonan & Workspace
        .route("/permohonan", get(handlers::permohonan::index))
        .route("/permohonan/list", get(handlers::permohonan::list_partial))
        .route(
            "/permohonan/baru",
            get(handlers::permohonan::create_page).post(handlers::permohonan::create_submit),
        )
        .route("/permohonan/{id}", get(handlers::permohonan::show))
        .route("/permohonan/{id}/claim", post(handlers::permohonan::claim))
        .route("/permohonan/{id}/unlock", post(handlers::permohonan::unlock))
        .route(
            "/permohonan/{id}/dokumen/{doc_id}/toggle",
            post(handlers::permohonan::toggle_doc),
        )
        .route("/permohonan/{id}/berkas", post(handlers::permohonan::upload_berkas))
        .route("/permohonan/{id}/photo", post(handlers::permohonan::upload_photo))
        .route("/permohonan/{id}/complete", post(handlers::permohonan::complete))
        .route("/permohonan/{id}/reject", post(handlers::permohonan::reject))
        // Files
        .route("/files/berkas/{id}", get(handlers::files::serve_berkas))
        .route("/files/photo/{id}", get(handlers::files::serve_photo))
        // History, Statistik, Laporan
        .route("/history", get(handlers::laporan::history_page))
        .route("/statistik", get(handlers::laporan::statistik_page))
        .route("/laporan", get(handlers::laporan::laporan_page))
        .route("/laporan/export", get(handlers::laporan::laporan_export))
        // Users & Impersonation
        .route("/users", get(handlers::users::index))
        .route("/users/create", post(handlers::users::create))
        .route("/users/{id}/role", post(handlers::users::toggle_role))
        .route("/users/{id}/password", post(handlers::users::change_password))
        .route("/users/{id}/delete", post(handlers::users::delete_user))
        .route("/users/{id}/impersonate", post(handlers::users::impersonate))
        .route("/users/stop-impersonate", post(handlers::users::stop_impersonate))
        // Chat Internal (SSE)
        .route("/chat", get(handlers::chat::index))
        .route("/chat/send", post(handlers::chat::send_message))
        .route("/chat/stream", get(handlers::chat::stream))
        .layer(session_layer)
        .layer(TraceLayer::new_for_http())
        .with_state(app_state);

    let listener = tokio::net::TcpListener::bind(&config.app_addr)
        .await
        .expect("Gagal bind alamat server");
    tracing::info!("Dukcapil Core berjalan di http://{}", config.app_addr);

    axum::serve(listener, app).await.unwrap();
}
