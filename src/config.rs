use std::env;
use std::path::PathBuf;
use chrono_tz::Tz;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub database_url: String,
    pub app_addr: String,
    pub upload_dir: PathBuf,
    pub timezone: Tz,
    pub lock_ttl_minutes: i64,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "mysql://root:@localhost:3306/dukcapil_core".to_string());
        let app_addr = env::var("APP_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
        let upload_dir = PathBuf::from(
            env::var("UPLOAD_DIR").unwrap_or_else(|_| "./storage/uploads".to_string()),
        );
        let tz_str = env::var("APP_TIMEZONE").unwrap_or_else(|_| "Asia/Makassar".to_string());
        let timezone: Tz = tz_str.parse().unwrap_or(chrono_tz::Asia::Makassar);
        let lock_ttl_minutes: i64 = env::var("LOCK_TTL_MINUTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);

        Self {
            database_url,
            app_addr,
            upload_dir,
            timezone,
            lock_ttl_minutes,
        }
    }
}
