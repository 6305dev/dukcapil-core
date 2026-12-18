use askama::Template;
use axum::{
    extract::{Multipart, Path, Query, State},
    response::{IntoResponse, Redirect, Response},
    Form,
};
use chrono::Utc;
use serde::Deserialize;
use tokio::fs;
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::error::AppError;
use crate::handlers::{HtmlTemplate, LayoutContext};
use crate::models::{
    role_matches_tahapan, tahapan_label, BerkasItem, DokumenItem, PenyerahanPhotoItem, Permohonan,
    PermohonanListItem, PermohonanStatus, TahapanView, TolakHistoryItem, JENIS_DOKUMEN,
    JENIS_PERMOHONAN, TIPE_PERMOHONAN,
};
use crate::services::permohonan::{
    claim_lock, complete_tahapan, create_permohonan, reject_permohonan, release_lock,
    toggle_dokumen, CreatePermohonanInput,
};
use crate::state::AppState;

const MAX_UPLOAD_BYTES: usize = 5 * 1024 * 1024;

#[derive(Deserialize)]
pub struct QueueQuery {
    pub tab: Option<String>,
    pub q: Option<String>,
}

struct QueueItemView {
    id: i64,
    nomor_antrian: String,
    nik: String,
    nama: String,
    tipe_permohonan: String,
    jenis_permohonan: Vec<String>,
    status_code: String,
    current_cycle: i32,
    current_tahapan_label: String,
    lock_label: Option<String>,
}

#[derive(Template)]
#[template(path = "permohonan/index.html")]
struct PermohonanIndexTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    active_tab: String,
    search_query: String,
    items: Vec<QueueItemView>,
}

#[derive(Template)]
#[template(path = "permohonan/_queue_list.html")]
struct QueueListTemplate {
    items: Vec<QueueItemView>,
}

#[derive(Template)]
#[template(path = "permohonan/create.html")]
struct PermohonanCreateTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    error_msg: Option<String>,
    tipe_list: &'static [(&'static str, &'static str, &'static str)],
    jenis_permohonan_list: &'static [&'static str],
    jenis_dokumen_list: &'static [&'static str],
}

struct StepperStepView {
    label: String,
    oleh_name: Option<String>,
    is_done: bool,
    is_active: bool,
}

struct PermohonanDetailView {
    id: i64,
    nomor_antrian: String,
    nik: String,
    nama: String,
    email: String,
    telpon_display: String,
    tipe_permohonan: String,
    jenis_permohonan: Vec<String>,
    keterangan: Option<String>,
    status_code: String,
    current_cycle: i32,
}

struct DokumenView {
    id: i64,
    jenis_dokumen: String,
    mulai_oleh_name: Option<String>,
    is_done: bool,
}

struct TolakView {
    cycle_no: i32,
    ditolak_di_label: String,
    oleh_name: String,
    alasan: String,
    created_at_text: String,
}

#[derive(Template)]
#[template(path = "permohonan/show.html")]
struct PermohonanShowTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    p: PermohonanDetailView,
    flash_error: Option<String>,
    active_steps: Vec<StepperStepView>,
    is_locked_by_me: bool,
    is_locked_by_other: bool,
    lock_owner_name: String,
    lock_ttl_text: String,
    can_claim: bool,
    claimable_tahapan_code: String,
    claimable_tahapan_label: String,
    dokumens: Vec<DokumenView>,
    docs_done_count: usize,
    can_toggle_dokumen: bool,
    berkas: Vec<BerkasItem>,
    can_upload_berkas: bool,
    photos: Vec<PenyerahanPhotoItem>,
    can_act_on_active: bool,
    active_tahapan_code: String,
    active_tahapan_label: String,
    complete_guard_reason: Option<String>,
    tolak_history: Vec<TolakView>,
}

async fn fetch_queue_items(
    state: &AppState,
    cu: &CurrentUser,
    tab: &str,
    search: &str,
) -> Result<Vec<QueueItemView>, AppError> {
    let rows: Vec<PermohonanListItem> = sqlx::query_as(
        r#"
        SELECT p.id, p.queue_number, p.nik, p.applicant_name, p.application_type, p.service_types,
               p.status, p.current_stage_code, p.current_cycle, p.locked_by,
               u.name AS locked_by_name, p.locked_until, p.created_at
        FROM applications p
        LEFT JOIN users u ON u.id = p.locked_by
        ORDER BY p.created_at DESC
        LIMIT 200
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    let q_lower = search.trim().to_lowercase();
    let role = cu.user.role_code.as_str();

    let filtered = rows
        .into_iter()
        .filter(|r| {
            if !q_lower.is_empty() {
                let hit = r.queue_number.to_lowercase().contains(&q_lower)
                    || r.nik.to_lowercase().contains(&q_lower)
                    || r.applicant_name.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }

            let is_locked_active = r.locked_by.is_some()
                && r.locked_until.map(|t| t > now).unwrap_or(false);
            let locked_by_me = is_locked_active && r.locked_by == Some(cu.user.id);
            let locked_by_other = is_locked_active && r.locked_by != Some(cu.user.id);

            let matches_role_stage = match r.current_stage_code.as_deref() {
                Some(code) => {
                    if matches!(role, "verifikator_dafduk" | "verifikator_capil") {
                        matches!(code, "verifikator_dafduk" | "verifikator_capil")
                    } else {
                        role_matches_tahapan(role, code)
                    }
                }
                None => false,
            };

            match tab {
                "mine" => locked_by_me && r.status != PermohonanStatus::Completed,
                "locked_other" => locked_by_other && r.status != PermohonanStatus::Completed,
                "returned" => r.status == PermohonanStatus::Returned,
                "all" => matches!(role, "admin" | "viewer"),
                _ => {
                    // 'ready'
                    if matches!(role, "admin" | "viewer") {
                        r.status != PermohonanStatus::Completed && !locked_by_other
                    } else {
                        r.status != PermohonanStatus::Completed
                            && matches_role_stage
                            && !is_locked_active
                    }
                }
            }
        })
        .map(|r| {
            let is_locked_active = r.locked_by.is_some()
                && r.locked_until.map(|t| t > now).unwrap_or(false);
            let lock_label = if is_locked_active {
                r.locked_by_name.clone()
            } else {
                None
            };
            let current_tahapan_label = r
                .current_stage_code
                .as_deref()
                .map(tahapan_label)
                .unwrap_or("Selesai")
                .to_string();

            QueueItemView {
                id: r.id,
                nomor_antrian: r.queue_number,
                nik: r.nik,
                nama: r.applicant_name,
                tipe_permohonan: r.application_type,
                jenis_permohonan: r.service_types.0,
                status_code: r.status.as_str().to_string(),
                current_cycle: r.current_cycle,
                current_tahapan_label,
                lock_label,
            }
        })
        .collect();

    Ok(filtered)
}

pub async fn index(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<QueueQuery>,
) -> Result<impl IntoResponse, AppError> {
    let tab = q.tab.unwrap_or_else(|| "ready".to_string());
    let search = q.q.unwrap_or_default();
    let items = fetch_queue_items(&state, &cu, &tab, &search).await?;
    let ctx = LayoutContext::from_user(&cu, "permohonan");

    Ok(HtmlTemplate(PermohonanIndexTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        active_tab: tab,
        search_query: search,
        items,
    }))
}

pub async fn list_partial(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<QueueQuery>,
) -> Result<impl IntoResponse, AppError> {
    let tab = q.tab.unwrap_or_else(|| "ready".to_string());
    let search = q.q.unwrap_or_default();
    let items = fetch_queue_items(&state, &cu, &tab, &search).await?;
    Ok(HtmlTemplate(QueueListTemplate { items }))
}

pub async fn create_page(cu: CurrentUser) -> Result<impl IntoResponse, AppError> {
    if !matches!(cu.user.role_code.as_str(), "front_desk" | "admin") {
        return Err(AppError::Forbidden("Hanya Front Desk atau Admin yang dapat membuat permohonan.".into()));
    }
    let ctx = LayoutContext::from_user(&cu, "create");
    Ok(HtmlTemplate(PermohonanCreateTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        error_msg: None,
        tipe_list: TIPE_PERMOHONAN,
        jenis_permohonan_list: JENIS_PERMOHONAN,
        jenis_dokumen_list: JENIS_DOKUMEN,
    }))
}

pub async fn create_submit(
    cu: CurrentUser,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Response, AppError> {
    if !matches!(cu.user.role_code.as_str(), "front_desk" | "admin") {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }

    let mut nomor_antrian = String::new();
    let mut nik = String::new();
    let mut nama = String::new();
    let mut email = String::new();
    let mut telpon = None;
    let mut tipe_permohonan = "reguler".to_string();
    let mut jenis_permohonan = Vec::new();
    let mut jenis_dokumen = Vec::new();
    let mut keterangan = None;
    let mut with_dafduk = false;
    let mut with_capil = false;
    let mut uploaded_files: Vec<(String, Vec<u8>)> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("Gagal membaca form upload: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "berkas" {
            let orig = field.file_name().unwrap_or("berkas").to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(format!("Gagal membaca file: {}", e)))?;
            if !data.is_empty() {
                if data.len() > MAX_UPLOAD_BYTES {
                    return render_create_err(&cu, "Ukuran file maksimal 5 MB per berkas.");
                }
                uploaded_files.push((orig, data.to_vec()));
            }
            continue;
        }

        let val = field.text().await.unwrap_or_default();
        match name.as_str() {
            "nomor_antrian" => nomor_antrian = val,
            "nik" => nik = val,
            "nama" => nama = val,
            "email" => email = val,
            "telpon" => telpon = Some(val),
            "tipe_permohonan" => tipe_permohonan = val,
            "jenis_permohonan" => jenis_permohonan.push(val),
            "jenis_dokumen" => jenis_dokumen.push(val),
            "keterangan" => keterangan = Some(val),
            "with_dafduk" => with_dafduk = val == "1" || val == "on",
            "with_capil" => with_capil = val == "1" || val == "on",
            _ => {}
        }
    }

    // Validasi magic bytes sebelum insert DB
    for (orig, bytes) in &uploaded_files {
        if validate_allowed_file(bytes, false).is_none() {
            return render_create_err(
                &cu,
                &format!("Format file '{}' tidak didukung. Gunakan JPG, PNG, atau PDF.", orig),
            );
        }
    }

    let input = CreatePermohonanInput {
        nomor_antrian,
        nik,
        nama,
        email,
        telpon,
        tipe_permohonan,
        jenis_permohonan,
        jenis_dokumen,
        keterangan,
        with_dafduk,
        with_capil,
    };

    let permohonan_id = match create_permohonan(
        &state.pool,
        &state.config,
        cu.user.id,
        &cu.user.role_code,
        input,
    )
    .await
    {
        Ok(id) => id,
        Err(AppError::BadRequest(msg)) => return render_create_err(&cu, &msg),
        Err(e) => return Err(e),
    };

    for (orig, bytes) in uploaded_files {
        if let Some(mime) = validate_allowed_file(&bytes, false) {
            save_berkas_file(&state, permohonan_id, cu.user.id, &orig, mime, &bytes).await?;
        }
    }

    Ok(Redirect::to(&format!("/permohonan/{}", permohonan_id)).into_response())
}

fn render_create_err(cu: &CurrentUser, msg: &str) -> Result<Response, AppError> {
    let ctx = LayoutContext::from_user(cu, "create");
    Ok(HtmlTemplate(PermohonanCreateTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        error_msg: Some(msg.to_string()),
        tipe_list: TIPE_PERMOHONAN,
        jenis_permohonan_list: JENIS_PERMOHONAN,
        jenis_dokumen_list: JENIS_DOKUMEN,
    })
    .into_response())
}

pub async fn show(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<impl IntoResponse, AppError> {
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    let tahapans: Vec<TahapanView> = sqlx::query_as(
        r#"
        SELECT t.id, t.application_id, t.cycle_no, t.stage_code, t.sequence,
               t.started_at, t.completed_at, t.processed_by, u.name AS processed_by_name, t.notes
        FROM application_stages t
        LEFT JOIN users u ON u.id = t.processed_by
        WHERE t.application_id = ? AND t.cycle_no = ?
        ORDER BY t.sequence ASC
        "#,
    )
    .bind(id)
    .bind(p.current_cycle)
    .fetch_all(&state.pool)
    .await?;

    let active_tahapan_code = p.current_stage_code.clone().unwrap_or_default();
    let active_steps: Vec<StepperStepView> = tahapans
        .iter()
        .map(|t| {
            let is_done = t.completed_at.is_some();
            let is_active = !is_done && t.stage_code == active_tahapan_code;
            StepperStepView {
                label: tahapan_label(&t.stage_code).to_string(),
                oleh_name: t.processed_by_name.clone(),
                is_done,
                is_active,
            }
        })
        .collect();

    let now = Utc::now();
    let is_lock_valid = p.locked_by.is_some() && p.locked_until.map(|t| t > now).unwrap_or(false);
    let is_locked_by_me = is_lock_valid && p.locked_by == Some(cu.user.id);
    let is_locked_by_other = is_lock_valid && p.locked_by != Some(cu.user.id);

    let lock_owner_name: String = if let Some(lid) = p.locked_by {
        sqlx::query_scalar("SELECT name FROM users WHERE id = ?")
            .bind(lid)
            .fetch_optional(&state.pool)
            .await?
            .unwrap_or_else(|| "Petugas".to_string())
    } else {
        String::new()
    };

    let lock_ttl_text = if let Some(until) = p.locked_until {
        let mins = (until - now).num_minutes().max(0);
        format!("Sisa {} menit", mins)
    } else {
        String::new()
    };

    // Cek tahapan yang bisa diklaim oleh user ini
    let claimable_tahapan_code = if p.status != PermohonanStatus::Completed && !is_lock_valid {
        tahapans
            .iter()
            .find(|t| t.completed_at.is_none() && role_matches_tahapan(&cu.user.role_code, &t.stage_code))
            .map(|t| t.stage_code.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let can_claim = !claimable_tahapan_code.is_empty();
    let claimable_tahapan_label = tahapan_label(&claimable_tahapan_code).to_string();

    let docs_raw: Vec<DokumenItem> = sqlx::query_as(
        r#"
        SELECT d.id, d.application_id, d.document_type, d.path, d.completed_at, d.started_by,
               u.name AS started_by_name
        FROM application_documents d
        LEFT JOIN users u ON u.id = d.started_by
        WHERE d.application_id = ?
        ORDER BY d.id ASC
        "#,
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let docs_done_count = docs_raw.iter().filter(|d| d.completed_at.is_some()).count();
    let dokumens: Vec<DokumenView> = docs_raw
        .into_iter()
        .map(|d| DokumenView {
            id: d.id,
            jenis_dokumen: d.document_type,
            mulai_oleh_name: d.started_by_name,
            is_done: d.completed_at.is_some(),
        })
        .collect();

    let berkas: Vec<BerkasItem> = sqlx::query_as(
        r#"
        SELECT b.id, b.application_id, b.filename, b.original_name, b.mime, b.size, b.path,
               b.uploaded_by, u.name AS uploaded_by_name, b.created_at
        FROM application_attachments b
        JOIN users u ON u.id = b.uploaded_by
        WHERE b.application_id = ?
        ORDER BY b.created_at ASC
        "#,
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let photos: Vec<PenyerahanPhotoItem> = sqlx::query_as(
        r#"
        SELECT ph.id, ph.application_id, ph.filename, ph.original_name, ph.mime, ph.size, ph.path,
               ph.uploaded_by, u.name AS uploaded_by_name, ph.created_at
        FROM handover_photos ph
        JOIN users u ON u.id = ph.uploaded_by
        WHERE ph.application_id = ?
        ORDER BY ph.created_at ASC
        "#,
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let tolak_raw: Vec<TolakHistoryItem> = sqlx::query_as(
        r#"
        SELECT t.id, t.application_id, t.cycle_no, t.rejected_at_stage, t.rejected_by,
               u.name AS rejected_by_name, t.reason, t.created_at
        FROM application_rejections t
        JOIN users u ON u.id = t.rejected_by
        WHERE t.application_id = ?
        ORDER BY t.created_at DESC
        "#,
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let tolak_history = tolak_raw
        .into_iter()
        .map(|t| TolakView {
            cycle_no: t.cycle_no,
            ditolak_di_label: tahapan_label(&t.rejected_at_stage).to_string(),
            oleh_name: t.rejected_by_name,
            alasan: t.reason,
            created_at_text: t
                .created_at
                .with_timezone(&state.config.timezone)
                .format("%d/%m/%Y %H:%M")
                .to_string(),
        })
        .collect();

    let can_act_on_active = p.status != PermohonanStatus::Completed
        && (is_locked_by_me || cu.is_admin())
        && role_matches_tahapan(&cu.user.role_code, &active_tahapan_code);

    let can_toggle_dokumen = (is_locked_by_me || cu.is_admin())
        && matches!(cu.user.role_code.as_str(), "operator" | "admin")
        && active_tahapan_code == "operator";

    let can_upload_berkas = (is_locked_by_me || cu.is_admin())
        && matches!(cu.user.role_code.as_str(), "front_desk" | "admin")
        && active_tahapan_code == "front_desk";

    let complete_guard_reason = if active_tahapan_code == "operator" && docs_done_count < dokumens.len() {
        Some(format!(
            "Selesaikan seluruh target dokumen terlebih dahulu ({}/{} selesai).",
            docs_done_count,
            dokumens.len()
        ))
    } else if active_tahapan_code == "penyerahan" && photos.is_empty() {
        Some("Unggah minimal 1 foto bukti penyerahan sebelum menyelesaikan tahap ini.".to_string())
    } else {
        None
    };

    let ctx = LayoutContext::from_user(&cu, "permohonan");
    Ok(HtmlTemplate(PermohonanShowTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        p: PermohonanDetailView {
            id: p.id,
            nomor_antrian: p.queue_number,
            nik: p.nik,
            nama: p.applicant_name,
            email: p.email,
            telpon_display: p.phone.unwrap_or_else(|| "-".to_string()),
            tipe_permohonan: p.application_type,
            jenis_permohonan: p.service_types.0,
            keterangan: p.notes,
            status_code: p.status.as_str().to_string(),
            current_cycle: p.current_cycle,
        },
        flash_error: q.get("err").cloned(),
        active_steps,
        is_locked_by_me,
        is_locked_by_other,
        lock_owner_name,
        lock_ttl_text,
        can_claim,
        claimable_tahapan_code,
        claimable_tahapan_label,
        dokumens,
        docs_done_count,
        can_toggle_dokumen,
        berkas,
        can_upload_berkas,
        photos,
        can_act_on_active,
        active_tahapan_label: tahapan_label(&active_tahapan_code).to_string(),
        active_tahapan_code,
        complete_guard_reason,
        tolak_history,
    }))
}

#[derive(Deserialize)]
pub struct ClaimForm {
    pub tahapan_code: String,
}

pub async fn claim(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<ClaimForm>,
) -> Result<Redirect, AppError> {
    claim_lock(
        &state.pool,
        &state.config,
        id,
        cu.user.id,
        &cu.user.role_code,
        &form.tahapan_code,
    )
    .await?;
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

pub async fn unlock(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Redirect, AppError> {
    release_lock(&state.pool, id, cu.user.id, &cu.user.role_code).await?;
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

pub async fn toggle_doc(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path((id, doc_id)): Path<(i64, i64)>,
) -> Result<Redirect, AppError> {
    toggle_dokumen(
        &state.pool,
        &state.config,
        id,
        doc_id,
        cu.user.id,
        &cu.user.role_code,
    )
    .await?;
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

#[derive(Deserialize)]
pub struct CompleteForm {
    pub tahapan_code: String,
    pub catatan: Option<String>,
}

pub async fn complete(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<CompleteForm>,
) -> Result<Redirect, AppError> {
    complete_tahapan(
        &state.pool,
        id,
        cu.user.id,
        &cu.user.role_code,
        &form.tahapan_code,
        form.catatan,
    )
    .await?;
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

#[derive(Deserialize)]
pub struct RejectForm {
    pub tahapan_code: String,
    pub alasan: String,
}

pub async fn reject(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Form(form): Form<RejectForm>,
) -> Result<Redirect, AppError> {
    reject_permohonan(
        &state.pool,
        id,
        cu.user.id,
        &cu.user.role_code,
        &form.tahapan_code,
        &form.alasan,
    )
    .await?;
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

pub async fn upload_berkas(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    mut multipart: Multipart,
) -> Result<Redirect, AppError> {
    if !matches!(cu.user.role_code.as_str(), "front_desk" | "admin") {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?
    {
        if field.name() == Some("berkas") {
            let orig = field.file_name().unwrap_or("berkas").to_string();
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(e.to_string()))?;
            if bytes.len() > MAX_UPLOAD_BYTES {
                return Err(AppError::BadRequest("Ukuran file maksimal 5 MB.".into()));
            }
            let mime = validate_allowed_file(&bytes, false)
                .ok_or_else(|| AppError::BadRequest("Hanya file JPG, PNG, atau PDF yang diizinkan.".into()))?;
            save_berkas_file(&state, id, cu.user.id, &orig, mime, &bytes).await?;
        }
    }
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

pub async fn upload_photo(
    cu: CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    mut multipart: Multipart,
) -> Result<Redirect, AppError> {
    if !matches!(cu.user.role_code.as_str(), "penyerahan" | "admin") {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?
    {
        if field.name() == Some("photo") {
            let orig = field.file_name().unwrap_or("foto.jpg").to_string();
            let bytes = field
                .bytes()
                .await
                .map_err(|e| AppError::BadRequest(e.to_string()))?;
            if bytes.len() > MAX_UPLOAD_BYTES {
                return Err(AppError::BadRequest("Ukuran foto maksimal 5 MB.".into()));
            }
            let mime = validate_allowed_file(&bytes, true)
                .ok_or_else(|| AppError::BadRequest("Hanya file gambar (JPG/PNG) yang diizinkan.".into()))?;

            let ext = if mime == "image/png" { "png" } else { "jpg" };
            let filename = format!("{}.{}", Uuid::new_v4(), ext);
            let rel_path = format!("photos/{}", filename);
            let full_path = state.config.upload_dir.join(&rel_path);
            if let Some(parent) = full_path.parent() {
                fs::create_dir_all(parent).await.map_err(|e| AppError::Internal(e.to_string()))?;
            }
            fs::write(&full_path, &bytes)
                .await
                .map_err(|e| AppError::Internal(e.to_string()))?;

            sqlx::query(
                r#"
                INSERT INTO handover_photos (application_id, filename, original_name, mime, size, path, uploaded_by)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                "#,
            )
            .bind(id)
            .bind(&filename)
            .bind(&orig)
            .bind(mime)
            .bind(bytes.len() as i64)
            .bind(&rel_path)
            .bind(cu.user.id)
            .execute(&state.pool)
            .await?;
        }
    }
    Ok(Redirect::to(&format!("/permohonan/{}", id)))
}

fn validate_allowed_file(bytes: &[u8], image_only: bool) -> Option<&'static str> {
    let kind = infer::get(bytes)?;
    match kind.mime_type() {
        "image/jpeg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "application/pdf" if !image_only => Some("application/pdf"),
        _ => None,
    }
}

async fn save_berkas_file(
    state: &AppState,
    permohonan_id: i64,
    user_id: i64,
    orig_name: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<(), AppError> {
    let ext = match mime {
        "image/png" => "png",
        "application/pdf" => "pdf",
        _ => "jpg",
    };
    let filename = format!("{}.{}", Uuid::new_v4(), ext);
    let rel_path = format!("berkas/{}", filename);
    let full_path = state.config.upload_dir.join(&rel_path);
    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| AppError::Internal(e.to_string()))?;
    }
    fs::write(&full_path, bytes)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

    sqlx::query(
        r#"
        INSERT INTO application_attachments (application_id, filename, original_name, mime, size, path, uploaded_by)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(permohonan_id)
    .bind(&filename)
    .bind(orig_name)
    .bind(mime)
    .bind(bytes.len() as i64)
    .bind(&rel_path)
    .bind(user_id)
    .execute(&state.pool)
    .await?;

    Ok(())
}
