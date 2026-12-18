use sqlx::MySqlPool;
use tokio::sync::broadcast;

use crate::config::AppConfig;
use crate::models::ChatMessageItem;

#[derive(Clone)]
pub struct AppState {
    pub pool: MySqlPool,
    pub config: AppConfig,
    pub chat_tx: broadcast::Sender<ChatMessageItem>,
}

impl AppState {
    pub fn new(pool: MySqlPool, config: AppConfig) -> Self {
        let (chat_tx, _) = broadcast::channel(128);
        Self {
            pool,
            config,
            chat_tx,
        }
    }
}
