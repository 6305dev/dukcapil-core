use askama::Template;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Redirect},
    Form,
};
use serde::Deserialize;
use tower_sessions::Session;

use crate::auth::{
    hash_password, CurrentUser, Permission, SESSION_IMPERSONATOR_ID, SESSION_USER_ID,
};
use crate::error::AppError;
use crate::handlers::{HtmlTemplate, LayoutContext};
use crate::models::{Role, User};
use crate::state::AppState;

struct UserRowView {
    id: i64,
    nik: String,
    name: String,
    role_code: String,
    can_manage: bool,
}

#[derive(Template)]
#[template(path = "users/index.html")]
struct UsersIndexTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    current_user_id: i64,
    users: Vec<UserRowView>,
    assignable_roles: Vec<Role>,
}

#[derive(Deserialize)]
pub struct CreateUserForm {
    pub nik: String,
    pub name: String,
    pub role_code: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct ToggleRoleForm {
    pub role_code: String,
}

#[derive(Deserialize)]
pub struct ChangePasswordForm {
    pub password: String,
}

pub async fn index(
    cu: CurrentUser,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    if !cu.has_permission(Permission::ManageUsers) {
        return Err(AppError::Forbidden("Akses manajemen user hanya untuk Root/Admin.".into()));
    }

    let raw_users: Vec<User> =
        sqlx::query_as("SELECT * FROM users WHERE deleted_at IS NULL ORDER BY id ASC")
            .fetch_all(&state.pool)
            .await?;
    let all_roles: Vec<Role> = sqlx::query_as("SELECT * FROM roles ORDER BY code ASC")
        .fetch_all(&state.pool)
        .await?;

    let users = raw_users
        .into_iter()
        .map(|u| {
            let can_manage = cu.can_manage_user(&u.role_code);
            UserRowView {
                id: u.id,
                nik: u.nik,
                name: u.name,
                role_code: u.role_code,
                can_manage,
            }
        })
        .collect();

    let assignable_roles = all_roles
        .into_iter()
        .filter(|r| cu.can_manage_user(&r.code))
        .collect();

    let ctx = LayoutContext::from_user(&cu, "users");
    Ok(HtmlTemplate(UsersIndexTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        current_user_id: cu.user.id,
        users,
        assignable_roles,
    }))
}

pub async fn create(
    cu: CurrentUser,
    State(state): State<AppState>,
    Form(form): Form<CreateUserForm>,
) -> Result<Redirect, AppError> {
    if !cu.has_permission(Permission::ManageUsers) {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    let nik = form.nik.trim();
    if nik.len() != 16 || !nik.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::BadRequest("NIK harus 16 digit angka.".into()));
    }
    let name = form.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Nama lengkap wajib diisi.".into()));
    }
    if form.password.len() < 6 {
        return Err(AppError::BadRequest("Password minimal 6 karakter.".into()));
    }
    if !cu.can_manage_user(&form.role_code) {
        return Err(AppError::Forbidden("Anda tidak berwenang menetapkan role tersebut.".into()));
    }
    ensure_role_exists(&state.pool, &form.role_code).await?;

    let pass_hash = hash_password(&form.password)?;

    sqlx::query(
        "INSERT INTO users (nik, name, password_hash, role_code) VALUES (?, ?, ?, ?)",
    )
    .bind(nik)
    .bind(name)
    .bind(pass_hash)
    .bind(&form.role_code)
    .execute(&state.pool)
    .await?;

    Ok(Redirect::to("/users"))
}

pub async fn toggle_role(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<ToggleRoleForm>,
) -> Result<Redirect, AppError> {
    if !cu.has_permission(Permission::ManageUsers) {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    if id == cu.user.id {
        return Err(AppError::BadRequest("Tidak dapat mengubah role akun sendiri.".into()));
    }

    let target: User = sqlx::query_as("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("User tidak ditemukan.".into()))?;

    if !cu.can_manage_user(&target.role_code) || !cu.can_manage_user(&form.role_code) {
        return Err(AppError::Forbidden("Anda tidak berwenang mengatur role tersebut.".into()));
    }
    ensure_role_exists(&state.pool, &form.role_code).await?;

    sqlx::query("UPDATE users SET role_code = ? WHERE id = ?")
        .bind(&form.role_code)
        .bind(id)
        .execute(&state.pool)
        .await?;

    Ok(Redirect::to("/users"))
}

pub async fn change_password(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<ChangePasswordForm>,
) -> Result<Redirect, AppError> {
    if !cu.has_permission(Permission::ManageUsers) {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    if form.password.len() < 6 {
        return Err(AppError::BadRequest("Password minimal 6 karakter.".into()));
    }

    let target: User = sqlx::query_as("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("User tidak ditemukan.".into()))?;

    if !cu.can_manage_user(&target.role_code) {
        return Err(AppError::Forbidden("Anda tidak berwenang mengubah password user ini.".into()));
    }

    let pass_hash = hash_password(&form.password)?;
    sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(pass_hash)
        .bind(id)
        .execute(&state.pool)
        .await?;

    Ok(Redirect::to("/users"))
}

pub async fn delete_user(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Redirect, AppError> {
    if !cu.has_permission(Permission::ManageUsers) {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    if id == cu.user.id {
        return Err(AppError::BadRequest("Tidak dapat menghapus akun sendiri.".into()));
    }

    let target: User = sqlx::query_as("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("User tidak ditemukan.".into()))?;

    if !cu.can_manage_user(&target.role_code) {
        return Err(AppError::Forbidden("Anda tidak berwenang menonaktifkan user dengan role ini.".into()));
    }

    sqlx::query("UPDATE users SET deleted_at = NOW(6) WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Redirect::to("/users"))
}

pub async fn impersonate(
    cu: CurrentUser,
    State(state): State<AppState>,
    session: Session,
    Path(target_id): Path<i64>,
) -> Result<Redirect, AppError> {
    if !cu.has_permission(Permission::ImpersonateUsers) || cu.is_impersonating() {
        return Err(AppError::Forbidden("Tidak diizinkan melakukan impersonate.".into()));
    }
    let target: Option<User> =
        sqlx::query_as("SELECT * FROM users WHERE id = ? AND deleted_at IS NULL")
            .bind(target_id)
            .fetch_optional(&state.pool)
            .await?;

    let Some(t) = target else {
        return Err(AppError::NotFound("User target tidak ditemukan.".into()));
    };

    if !cu.can_manage_user(&t.role_code) {
        return Err(AppError::Forbidden("Anda tidak berwenang melakukan impersonate terhadap role ini.".into()));
    }

    session
        .insert(SESSION_IMPERSONATOR_ID, cu.user.id)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
    session
        .insert(SESSION_USER_ID, t.id)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

    Ok(Redirect::to("/permohonan"))
}

pub async fn stop_impersonate(
    cu: CurrentUser,
    session: Session,
) -> Result<Redirect, AppError> {
    if let Some(imp) = cu.impersonator {
        session
            .insert(SESSION_USER_ID, imp.id)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let _ = session.remove::<i64>(SESSION_IMPERSONATOR_ID).await;
    }
    Ok(Redirect::to("/users"))
}

async fn ensure_role_exists(pool: &sqlx::MySqlPool, role_code: &str) -> Result<(), AppError> {
    let exists: Option<(String,)> = sqlx::query_as("SELECT code FROM roles WHERE code = ?")
        .bind(role_code)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        return Err(AppError::BadRequest("Role tidak valid.".into()));
    }
    Ok(())
}
