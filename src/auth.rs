use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sqlx::MySqlPool;
use tower_sessions::Session;

use crate::error::AppError;
use crate::models::User;
use crate::state::AppState;

pub const SESSION_USER_ID: &str = "user_id";
pub const SESSION_IMPERSONATOR_ID: &str = "impersonator_id";

#[derive(Debug, Clone)]
pub struct ImpersonatorInfo {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    ManageUsers,
    ImpersonateUsers,
    ManageRootUsers,
    ViewReports,
}

#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub user: User,
    pub impersonator: Option<ImpersonatorInfo>,
}

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.user.role_code == "admin"
    }

    pub fn is_root(&self) -> bool {
        self.user.role_code == "root"
    }

    pub fn is_root_or_admin(&self) -> bool {
        matches!(self.user.role_code.as_str(), "root" | "admin")
    }

    pub fn is_impersonating(&self) -> bool {
        self.impersonator.is_some()
    }

    pub fn has_permission(&self, perm: Permission) -> bool {
        match perm {
            Permission::ManageUsers | Permission::ImpersonateUsers => self.is_root_or_admin(),
            Permission::ManageRootUsers => self.is_root(),
            Permission::ViewReports => matches!(self.user.role_code.as_str(), "root" | "admin" | "viewer"),
        }
    }

    /// Admin can manage all roles except `root`; only `root` can manage `root`.
    pub fn can_manage_user(&self, target_role: &str) -> bool {
        if self.is_root() {
            true
        } else if self.is_admin() {
            target_role != "root"
        } else {
            false
        }
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let session = Session::from_request_parts(parts, state)
            .await
            .map_err(|_| AppError::Unauthorized)?;

        let user_id: i64 = session
            .get(SESSION_USER_ID)
            .await
            .map_err(|_| AppError::Unauthorized)?
            .ok_or(AppError::Unauthorized)?;

        let user: User = sqlx::query_as("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
            .bind(user_id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or(AppError::Unauthorized)?;

        let impersonator_id: Option<i64> = session
            .get(SESSION_IMPERSONATOR_ID)
            .await
            .unwrap_or(None);

        let impersonator = if let Some(imp_id) = impersonator_id {
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
                .bind(imp_id)
                .fetch_optional(&state.pool)
                .await?
                .map(|u| ImpersonatorInfo {
                    id: u.id,
                    name: u.name,
                })
        } else {
            None
        };

        Ok(Self { user, impersonator })
    }
}

pub struct OptionalUser(pub Option<CurrentUser>);

impl FromRequestParts<AppState> for OptionalUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        match CurrentUser::from_request_parts(parts, state).await {
            Ok(user) => Ok(OptionalUser(Some(user))),
            Err(_) => Ok(OptionalUser(None)),
        }
    }
}

pub fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("Gagal hash password: {}", e)))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed_hash) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed_hash)
        .is_ok()
}

/// Seed akun bawaan jika tabel users masih kosong (untuk kemudahan setup awal).
pub async fn seed_default_users(pool: &MySqlPool) -> Result<(), AppError> {
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;

    if count.0 > 0 {
        return Ok(());
    }

    let default_pass = hash_password("password123")?;
    let seed_accounts = [
        ("0000000000000001", "Super Root", "root@dukcapil.go.id", "root"),
        ("1111111111111111", "Admin Simpati", "admin@dukcapil.go.id", "admin"),
        ("2222222222222222", "Petugas Front Desk", "fd@dukcapil.go.id", "front_desk"),
        ("3333333333333333", "Verifikator Dafduk", "dafduk@dukcapil.go.id", "verifikator_dafduk"),
        ("4444444444444444", "Verifikator Capil", "capil@dukcapil.go.id", "verifikator_capil"),
        ("5555555555555555", "Operator Cetak", "operator@dukcapil.go.id", "operator"),
        ("6666666666666666", "Petugas Penyerahan", "penyerahan@dukcapil.go.id", "penyerahan"),
        ("7777777777777777", "Pimpinan Viewer", "viewer@dukcapil.go.id", "viewer"),
    ];

    for (nik, name, email, role_code) in seed_accounts {
        sqlx::query(
            "INSERT INTO users (nik, name, email, password_hash, role_code) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(nik)
        .bind(name)
        .bind(email)
        .bind(&default_pass)
        .bind(role_code)
        .execute(pool)
        .await?;
    }

    tracing::info!("Seeded 8 default role accounts (password: password123)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn make_user(role_code: &str) -> CurrentUser {
        CurrentUser {
            user: User {
                id: 1,
                nik: "1111111111111111".into(),
                name: "Test".into(),
                email: None,
                password_hash: String::new(),
                role_code: role_code.into(),
                deleted_at: None,
                created_at: Utc::now(),
            },
            impersonator: None,
        }
    }

    #[test]
    fn test_rbac_permissions_and_hierarchy() {
        let root = make_user("root");
        let admin = make_user("admin");
        let viewer = make_user("viewer");
        let fd = make_user("front_desk");

        assert!(root.has_permission(Permission::ManageUsers));
        assert!(root.has_permission(Permission::ManageRootUsers));
        assert!(root.can_manage_user("root"));
        assert!(root.can_manage_user("admin"));

        assert!(admin.has_permission(Permission::ManageUsers));
        assert!(!admin.has_permission(Permission::ManageRootUsers));
        assert!(!admin.can_manage_user("root"));
        assert!(admin.can_manage_user("admin"));
        assert!(admin.can_manage_user("front_desk"));

        assert!(viewer.has_permission(Permission::ViewReports));
        assert!(!viewer.has_permission(Permission::ManageUsers));
        assert!(!viewer.can_manage_user("front_desk"));

        assert!(!fd.has_permission(Permission::ManageUsers));
        assert!(!fd.has_permission(Permission::ViewReports));
    }
}
