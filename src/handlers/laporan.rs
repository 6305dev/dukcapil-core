use askama::Template;
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;

use crate::auth::CurrentUser;
use crate::error::AppError;
use crate::handlers::{HtmlTemplate, LayoutContext};
use crate::models::tahapan_label;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct DateFilterQuery {
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub q: Option<String>,
}

struct HistoryRowView {
    permohonan_id: i64,
    nomor_antrian: String,
    nama: String,
    nik: String,
    item_label: String,
    selesai_text: String,
}

#[derive(Template)]
#[template(path = "history/index.html")]
struct HistoryTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    start_date: String,
    end_date: String,
    search: String,
    rows: Vec<HistoryRowView>,
}

struct StageCountView {
    label: String,
    count: i64,
    percent: i64,
}

struct SlaRowView {
    label: String,
    avg_minutes_text: String,
}

#[derive(Template)]
#[template(path = "statistik/index.html")]
struct StatistikTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    start_date: String,
    end_date: String,
    total_permohonan: i64,
    total_completed: i64,
    total_in_progress: i64,
    total_returned: i64,
    stage_counts: Vec<StageCountView>,
    sla_rows: Vec<SlaRowView>,
}

struct RekapDokumenView {
    jenis_dokumen: String,
    total: i64,
    selesai: i64,
    belum: i64,
}

struct ProduktivitasView {
    name: String,
    role_code: String,
    total_done: i64,
}

#[derive(Template)]
#[template(path = "laporan/index.html")]
struct LaporanTemplate {
    user_name: String,
    user_role: String,
    user_role_label: String,
    is_impersonating: bool,
    impersonator_name: String,
    active_nav: String,
    start_date: String,
    end_date: String,
    rekap_dokumen: Vec<RekapDokumenView>,
    produktivitas: Vec<ProduktivitasView>,
}

fn parse_date_range(q: &DateFilterQuery, default_days: i64) -> (String, String, DateTime<Utc>, DateTime<Utc>) {
    let today = Utc::now().date_naive();
    let default_start = today - Duration::days(default_days);

    let start_naive = q
        .start_date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or(default_start);
    let end_naive = q
        .end_date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or(today);

    let start_dt = start_naive.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let end_dt = end_naive.and_hms_opt(23, 59, 59).unwrap().and_utc();

    (
        start_naive.format("%Y-%m-%d").to_string(),
        end_naive.format("%Y-%m-%d").to_string(),
        start_dt,
        end_dt,
    )
}

pub async fn history_page(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<DateFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let (start_str, end_str, start_dt, end_dt) = parse_date_range(&q, 30);
    let search = q.q.unwrap_or_default();
    let search_like = format!("%{}%", search.trim().to_lowercase());

    let rows: Vec<HistoryRowView> = if cu.user.role_code == "operator" {
        let raw: Vec<(i64, String, String, String, String, DateTime<Utc>)> = sqlx::query_as(
            r#"
            SELECT p.id, p.queue_number, p.applicant_name, p.nik, d.document_type, d.completed_at
            FROM application_documents d
            JOIN applications p ON p.id = d.application_id
            WHERE d.started_by = ?
              AND d.completed_at BETWEEN ? AND ?
              AND (LOWER(p.applicant_name) LIKE ? OR p.nik LIKE ? OR LOWER(p.queue_number) LIKE ?)
            ORDER BY d.completed_at DESC
            LIMIT 200
            "#,
        )
        .bind(cu.user.id)
        .bind(start_dt)
        .bind(end_dt)
        .bind(&search_like)
        .bind(&search_like)
        .bind(&search_like)
        .fetch_all(&state.pool)
        .await?;

        raw.into_iter()
            .map(|(pid, antrian, nama, nik, doc, selesai)| HistoryRowView {
                permohonan_id: pid,
                nomor_antrian: antrian,
                nama,
                nik,
                item_label: format!("Dokumen: {}", doc),
                selesai_text: selesai
                    .with_timezone(&state.config.timezone)
                    .format("%d/%m/%Y %H:%M")
                    .to_string(),
            })
            .collect()
    } else {
        let raw: Vec<(i64, String, String, String, String, DateTime<Utc>)> = sqlx::query_as(
            r#"
            SELECT p.id, p.queue_number, p.applicant_name, p.nik, t.stage_code, t.completed_at
            FROM application_stages t
            JOIN applications p ON p.id = t.application_id
            WHERE t.processed_by = ?
              AND t.completed_at BETWEEN ? AND ?
              AND (LOWER(p.applicant_name) LIKE ? OR p.nik LIKE ? OR LOWER(p.queue_number) LIKE ?)
            ORDER BY t.completed_at DESC
            LIMIT 200
            "#,
        )
        .bind(cu.user.id)
        .bind(start_dt)
        .bind(end_dt)
        .bind(&search_like)
        .bind(&search_like)
        .bind(&search_like)
        .fetch_all(&state.pool)
        .await?;

        raw.into_iter()
            .map(|(pid, antrian, nama, nik, code, selesai)| HistoryRowView {
                permohonan_id: pid,
                nomor_antrian: antrian,
                nama,
                nik,
                item_label: format!("Tahap: {}", tahapan_label(&code)),
                selesai_text: selesai
                    .with_timezone(&state.config.timezone)
                    .format("%d/%m/%Y %H:%M")
                    .to_string(),
            })
            .collect()
    };

    let ctx = LayoutContext::from_user(&cu, "history");
    Ok(HtmlTemplate(HistoryTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        start_date: start_str,
        end_date: end_str,
        search,
        rows,
    }))
}

pub async fn statistik_page(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<DateFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    if !matches!(cu.user.role_code.as_str(), "admin" | "viewer" | "root") {
        return Err(AppError::Forbidden("Akses statistik hanya untuk Admin/Viewer.".into()));
    }
    let (start_str, end_str, start_dt, end_dt) = parse_date_range(&q, 30);

    let totals: (i64, i64, i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*),
            CAST(COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0) AS SIGNED),
            CAST(COALESCE(SUM(CASE WHEN status = 'in_progress' THEN 1 ELSE 0 END), 0) AS SIGNED),
            CAST(COALESCE(SUM(CASE WHEN status = 'returned' THEN 1 ELSE 0 END), 0) AS SIGNED)
        FROM applications
        WHERE created_at BETWEEN ? AND ?
        "#,
    )
    .bind(start_dt)
    .bind(end_dt)
    .fetch_one(&state.pool)
    .await?;

    let active_total = (totals.2 + totals.3).max(1);
    let stages = [
        "front_desk",
        "verifikator_dafduk",
        "verifikator_capil",
        "operator",
        "penyerahan",
    ];

    let mut stage_counts = Vec::new();
    let mut sla_rows = Vec::new();

    for code in stages {
        let cnt: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM applications WHERE status != 'completed' AND current_stage_code = ? AND created_at BETWEEN ? AND ?",
        )
        .bind(code)
        .bind(start_dt)
        .bind(end_dt)
        .fetch_one(&state.pool)
        .await?;

        stage_counts.push(StageCountView {
            label: tahapan_label(code).to_string(),
            count: cnt.0,
            percent: (cnt.0 * 100) / active_total,
        });

        let avg_mins: (Option<f64>,) = sqlx::query_as(
            r#"
            SELECT CAST(AVG(TIMESTAMPDIFF(SECOND, started_at, completed_at)) / 60.0 AS DOUBLE)
            FROM application_stages
            WHERE stage_code = ? AND started_at IS NOT NULL AND completed_at IS NOT NULL
              AND completed_at BETWEEN ? AND ?
            "#,
        )
        .bind(code)
        .bind(start_dt)
        .bind(end_dt)
        .fetch_one(&state.pool)
        .await?;

        let avg_text = match avg_mins.0 {
            Some(m) => format!("{:.1} menit", m),
            None => "-".to_string(),
        };
        sla_rows.push(SlaRowView {
            label: tahapan_label(code).to_string(),
            avg_minutes_text: avg_text,
        });
    }

    let ctx = LayoutContext::from_user(&cu, "statistik");
    Ok(HtmlTemplate(StatistikTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        start_date: start_str,
        end_date: end_str,
        total_permohonan: totals.0,
        total_completed: totals.1,
        total_in_progress: totals.2,
        total_returned: totals.3,
        stage_counts,
        sla_rows,
    }))
}

pub async fn laporan_page(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<DateFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    if !matches!(cu.user.role_code.as_str(), "admin" | "viewer" | "root") {
        return Err(AppError::Forbidden("Akses laporan hanya untuk Admin/Viewer.".into()));
    }
    let (start_str, end_str, start_dt, end_dt) = parse_date_range(&q, 30);

    let rekap_raw: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        r#"
        SELECT d.document_type,
               COUNT(*),
               CAST(COALESCE(SUM(CASE WHEN d.completed_at IS NOT NULL THEN 1 ELSE 0 END), 0) AS SIGNED),
               CAST(COALESCE(SUM(CASE WHEN d.completed_at IS NULL THEN 1 ELSE 0 END), 0) AS SIGNED)
        FROM application_documents d
        JOIN applications p ON p.id = d.application_id
        WHERE p.created_at BETWEEN ? AND ?
        GROUP BY d.document_type
        ORDER BY COUNT(*) DESC
        "#,
    )
    .bind(start_dt)
    .bind(end_dt)
    .fetch_all(&state.pool)
    .await?;

    let rekap_dokumen = rekap_raw
        .into_iter()
        .map(|(jenis_dokumen, total, selesai, belum)| RekapDokumenView {
            jenis_dokumen,
            total,
            selesai,
            belum,
        })
        .collect();

    let prod_raw: Vec<(String, String, i64)> = sqlx::query_as(
        r#"
        SELECT u.name, u.role_code,
               CASE WHEN u.role_code = 'operator' THEN (
                   SELECT COUNT(*) FROM application_documents d
                   WHERE d.started_by = u.id AND d.completed_at BETWEEN ? AND ?
               ) ELSE (
                   SELECT COUNT(*) FROM application_stages t
                   WHERE t.processed_by = u.id AND t.completed_at BETWEEN ? AND ?
               ) END AS total_done
        FROM users u
        WHERE u.deleted_at IS NULL AND u.role_code NOT IN ('root', 'viewer')
        ORDER BY total_done DESC, u.name ASC
        "#,
    )
    .bind(start_dt)
    .bind(end_dt)
    .bind(start_dt)
    .bind(end_dt)
    .fetch_all(&state.pool)
    .await?;

    let produktivitas = prod_raw
        .into_iter()
        .map(|(name, role_code, total_done)| ProduktivitasView {
            name,
            role_code,
            total_done,
        })
        .collect();

    let ctx = LayoutContext::from_user(&cu, "laporan");
    Ok(HtmlTemplate(LaporanTemplate {
        user_name: ctx.user_name,
        user_role: ctx.user_role,
        user_role_label: ctx.user_role_label,
        is_impersonating: ctx.is_impersonating,
        impersonator_name: ctx.impersonator_name,
        active_nav: ctx.active_nav,
        start_date: start_str,
        end_date: end_str,
        rekap_dokumen,
        produktivitas,
    }))
}

pub async fn laporan_export(
    cu: CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<DateFilterQuery>,
) -> Result<Response, AppError> {
    if !matches!(cu.user.role_code.as_str(), "admin" | "viewer" | "root") {
        return Err(AppError::Forbidden("Akses ditolak.".into()));
    }
    let (start_str, end_str, start_dt, end_dt) = parse_date_range(&q, 30);

    let rows: Vec<(String, String, String, String, String, DateTime<Utc>)> = sqlx::query_as(
        r#"
        SELECT queue_number, nik, applicant_name, application_type, CAST(status AS CHAR), created_at
        FROM applications
        WHERE created_at BETWEEN ? AND ?
        ORDER BY created_at DESC
        "#,
    )
    .bind(start_dt)
    .bind(end_dt)
    .fetch_all(&state.pool)
    .await?;

    let mut csv = String::from("Nomor Antrian,NIK,Nama,Tipe,Status,Tanggal Buat\n");
    for (antrian, nik, nama, tipe, status, created) in rows {
        let dt = created.with_timezone(&state.config.timezone).format("%Y-%m-%d %H:%M");
        csv.push_str(&format!(
            "\"{}\",\"{}\",\"{}\",\"{}\",\"{}\",\"{}\"\n",
            antrian,
            nik,
            nama.replace('"', "\"\""),
            tipe,
            status,
            dt
        ));
    }

    let filename = format!("laporan-simpati-{}-to-{}.csv", start_str, end_str);
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", filename),
        )
        .body(axum::body::Body::from(csv))
        .unwrap())
}
