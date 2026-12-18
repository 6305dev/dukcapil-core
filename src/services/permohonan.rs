use chrono::{DateTime, Duration, Utc};
use sqlx::MySqlPool;

use crate::config::AppConfig;
use crate::error::AppError;
use crate::models::{role_matches_tahapan, tahapan_urutan, Permohonan, PermohonanStatus};

pub struct CreatePermohonanInput {
    pub nomor_antrian: String,
    pub nik: String,
    pub nama: String,
    pub email: String,
    pub telpon: Option<String>,
    pub tipe_permohonan: String,
    pub jenis_permohonan: Vec<String>,
    pub jenis_dokumen: Vec<String>,
    pub keterangan: Option<String>,
    pub with_dafduk: bool,
    pub with_capil: bool,
}

/// Menentukan daftar tahapan berurutan untuk satu siklus permohonan.
pub fn build_tahapan_codes(with_dafduk: bool, with_capil: bool) -> Vec<&'static str> {
    let mut codes = vec!["front_desk"];
    if with_dafduk {
        codes.push("verifikator_dafduk");
    }
    if with_capil {
        codes.push("verifikator_capil");
    }
    codes.push("operator");
    codes.push("penyerahan");
    codes
}

/// Menentukan `current_tahapan_code` berikutnya berdasarkan tahapan yang belum selesai pada siklus aktif.
pub fn determine_next_tahapan(pending_codes: &[String]) -> Option<String> {
    pending_codes
        .iter()
        .min_by_key(|c| tahapan_urutan(c))
        .cloned()
}

pub fn validate_create_input(input: &CreatePermohonanInput) -> Result<(), AppError> {
    let nik = input.nik.trim();
    if nik.len() != 16 || !nik.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::BadRequest("NIK harus tepat 16 digit angka.".into()));
    }
    if input.nama.trim().is_empty() {
        return Err(AppError::BadRequest("Nama pemohon wajib diisi.".into()));
    }
    if input.email.trim().is_empty() {
        return Err(AppError::BadRequest("Email pemohon wajib diisi.".into()));
    }
    if input.jenis_permohonan.is_empty() {
        return Err(AppError::BadRequest("Pilih minimal 1 jenis permohonan.".into()));
    }
    if input.jenis_dokumen.is_empty() {
        return Err(AppError::BadRequest("Pilih minimal 1 jenis dokumen target.".into()));
    }
    if input.tipe_permohonan == "reguler" {
        let antrian = input.nomor_antrian.trim();
        if antrian.is_empty() || antrian.len() > 20 || !antrian.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(AppError::BadRequest(
                "Untuk tipe reguler, nomor antrian wajib diisi (maks 20 karakter alfanumerik).".into(),
            ));
        }
    }
    Ok(())
}

pub async fn create_permohonan(
    pool: &MySqlPool,
    config: &AppConfig,
    user_id: i64,
    role_code: &str,
    input: CreatePermohonanInput,
) -> Result<i64, AppError> {
    if !matches!(role_code, "admin" | "front_desk") {
        return Err(AppError::Forbidden("Hanya Front Desk atau Admin yang dapat membuat permohonan.".into()));
    }
    validate_create_input(&input)?;

    let now_local = Utc::now().with_timezone(&config.timezone);
    let final_antrian = if input.tipe_permohonan == "reguler" {
        input.nomor_antrian.trim().to_uppercase()
    } else {
        let base = input.nomor_antrian.trim();
        if base.is_empty() {
            format!("{}-{}", input.tipe_permohonan.to_uppercase(), now_local.format("%Y%m%d%H%M%S"))
        } else {
            format!("{}-{}", base.to_uppercase(), now_local.format("%Y%m%d%H%M%S"))
        }
    };

    let mut tx = pool.begin().await?;
    let lock_until = Utc::now() + Duration::minutes(config.lock_ttl_minutes);

    let res = sqlx::query(
        r#"
        INSERT INTO applications (
            queue_number, nik, applicant_name, email, phone, application_type,
            service_types, notes, status, current_stage_code,
            current_cycle, created_by, locked_by, locked_until
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'in_progress', 'front_desk', 1, ?, ?, ?)
        "#,
    )
    .bind(&final_antrian)
    .bind(input.nik.trim())
    .bind(input.nama.trim())
    .bind(input.email.trim())
    .bind(input.telpon.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(&input.tipe_permohonan)
    .bind(sqlx::types::Json(&input.jenis_permohonan))
    .bind(input.keterangan.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(user_id)
    .bind(user_id)
    .bind(lock_until)
    .execute(&mut *tx)
    .await?;
    let permohonan_id = res.last_insert_id() as i64;

    for doc in &input.jenis_dokumen {
        sqlx::query("INSERT INTO application_documents (application_id, document_type) VALUES (?, ?)")
            .bind(permohonan_id)
            .bind(doc)
            .execute(&mut *tx)
            .await?;
    }

    let tahapan_codes = build_tahapan_codes(input.with_dafduk, input.with_capil);
    for code in tahapan_codes {
        sqlx::query(
            "INSERT INTO application_stages (application_id, cycle_no, stage_code, sequence) VALUES (?, 1, ?, ?)",
        )
        .bind(permohonan_id)
        .bind(code)
        .bind(tahapan_urutan(code))
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(permohonan_id)
}

pub async fn claim_lock(
    pool: &MySqlPool,
    config: &AppConfig,
    permohonan_id: i64,
    user_id: i64,
    role_code: &str,
    tahapan_code: &str,
) -> Result<(), AppError> {
    if !role_matches_tahapan(role_code, tahapan_code) {
        return Err(AppError::Forbidden("Role Anda tidak sesuai untuk mengklaim tahapan ini.".into()));
    }

    let mut tx = pool.begin().await?;
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ? FOR UPDATE")
        .bind(permohonan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    if p.status == PermohonanStatus::Completed {
        return Err(AppError::Conflict("Permohonan sudah selesai.".into()));
    }

    // Cek lock aktif milik petugas lain
    if let (Some(locker), Some(until)) = (p.locked_by, p.locked_until) {
        if locker != user_id && until > Utc::now() {
            return Err(AppError::Conflict("Berkas sedang dikunci oleh petugas lain.".into()));
        }
    }

    // Pastikan tahapan ini memang aktif (selesai_at IS NULL) dan boleh dikerjakan sekarang
    let can_work = can_work_tahapan(&mut tx, &p, tahapan_code).await?;
    if !can_work {
        return Err(AppError::Conflict("Tahapan ini belum siap diproses atau sudah selesai.".into()));
    }

    let new_until = Utc::now() + Duration::minutes(config.lock_ttl_minutes);
    sqlx::query("UPDATE applications SET locked_by = ?, locked_until = ?, updated_at = NOW(6) WHERE id = ?")
        .bind(user_id)
        .bind(new_until)
        .bind(permohonan_id)
        .execute(&mut *tx)
        .await?;

    // Set started_at jika belum dimulai
    sqlx::query(
        r#"
        UPDATE application_stages
        SET started_at = COALESCE(started_at, NOW(6)), processed_by = COALESCE(processed_by, ?)
        WHERE application_id = ? AND cycle_no = ? AND stage_code = ? AND completed_at IS NULL
        "#,
    )
    .bind(user_id)
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .bind(tahapan_code)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn release_lock(
    pool: &MySqlPool,
    permohonan_id: i64,
    user_id: i64,
    role_code: &str,
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ? FOR UPDATE")
        .bind(permohonan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    if p.locked_by != Some(user_id) && role_code != "admin" {
        return Err(AppError::Forbidden("Hanya pemegang kunci atau Admin yang dapat melepas kunci.".into()));
    }

    sqlx::query("UPDATE applications SET locked_by = NULL, locked_until = NULL, updated_at = NOW(6) WHERE id = ?")
        .bind(permohonan_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn toggle_dokumen(
    pool: &MySqlPool,
    config: &AppConfig,
    permohonan_id: i64,
    dokumen_id: i64,
    user_id: i64,
    role_code: &str,
) -> Result<(), AppError> {
    if !matches!(role_code, "admin" | "operator") {
        return Err(AppError::Forbidden("Hanya Operator atau Admin yang dapat mengubah status dokumen.".into()));
    }

    let mut tx = pool.begin().await?;
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ? FOR UPDATE")
        .bind(permohonan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    ensure_lock_owner(&p, user_id, role_code)?;

    // Pastikan front_desk dan semua verifikator di siklus aktif sudah selesai
    let pending_before_operator: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*) FROM application_stages
        WHERE application_id = ? AND cycle_no = ? AND sequence < 4 AND completed_at IS NULL
        "#,
    )
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .fetch_one(&mut *tx)
    .await?;

    if pending_before_operator.0 > 0 {
        return Err(AppError::Conflict(
            "Tahap Front Desk dan seluruh Verifikator harus selesai sebelum menandai dokumen.".into(),
        ));
    }

    let doc: (Option<DateTime<Utc>>, Option<i64>) = sqlx::query_as(
        "SELECT completed_at, started_by FROM application_documents WHERE id = ? AND application_id = ?",
    )
    .bind(dokumen_id)
    .bind(permohonan_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Dokumen tidak ditemukan".into()))?;

    if doc.0.is_some() {
        // Pembatalan: hanya admin atau operator yang menandai selesai
        if role_code != "admin" && doc.1 != Some(user_id) {
            return Err(AppError::Forbidden(
                "Hanya Admin atau Operator yang menyelesaikan dokumen ini yang dapat membatalkannya.".into(),
            ));
        }
        sqlx::query(
            "UPDATE application_documents SET completed_at = NULL, started_by = NULL WHERE id = ?",
        )
        .bind(dokumen_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE application_documents SET completed_at = NOW(6), started_by = ? WHERE id = ?",
        )
        .bind(user_id)
        .bind(dokumen_id)
        .execute(&mut *tx)
        .await?;
    }

    // Perpanjang TTL lock
    let new_until = Utc::now() + Duration::minutes(config.lock_ttl_minutes);
    sqlx::query("UPDATE applications SET locked_until = ?, updated_at = NOW(6) WHERE id = ?")
        .bind(new_until)
        .bind(permohonan_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn complete_tahapan(
    pool: &MySqlPool,
    permohonan_id: i64,
    user_id: i64,
    role_code: &str,
    tahapan_code: &str,
    catatan: Option<String>,
) -> Result<(), AppError> {
    if !role_matches_tahapan(role_code, tahapan_code) {
        return Err(AppError::Forbidden("Role Anda tidak sesuai untuk menyelesaikan tahapan ini.".into()));
    }

    let mut tx = pool.begin().await?;
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ? FOR UPDATE")
        .bind(permohonan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    ensure_lock_owner(&p, user_id, role_code)?;

    if !can_work_tahapan(&mut tx, &p, tahapan_code).await? {
        return Err(AppError::Conflict("Tahapan ini belum siap diselesaikan.".into()));
    }

    // Guard khusus Operator: semua dokumen harus selesai
    if tahapan_code == "operator" {
        let unfinished_docs: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM application_documents WHERE application_id = ? AND completed_at IS NULL",
        )
        .bind(permohonan_id)
        .fetch_one(&mut *tx)
        .await?;
        if unfinished_docs.0 > 0 {
            return Err(AppError::BadRequest(
                "Seluruh dokumen target harus ditandai selesai sebelum menyelesaikan tahap Operator.".into(),
            ));
        }
    }

    // Guard khusus Penyerahan: minimal 1 foto bukti penyerahan
    if tahapan_code == "penyerahan" {
        let photo_count: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM handover_photos WHERE application_id = ?",
        )
        .bind(permohonan_id)
        .fetch_one(&mut *tx)
        .await?;
        if photo_count.0 == 0 {
            return Err(AppError::BadRequest(
                "Wajib mengunggah minimal 1 foto bukti penyerahan sebelum menyelesaikan tahap ini.".into(),
            ));
        }
    }

    sqlx::query(
        r#"
        UPDATE application_stages
        SET started_at = COALESCE(started_at, NOW(6)),
            completed_at = NOW(6),
            processed_by = ?,
            notes = COALESCE(?, notes)
        WHERE application_id = ? AND cycle_no = ? AND stage_code = ?
        "#,
    )
    .bind(user_id)
    .bind(catatan.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .bind(tahapan_code)
    .execute(&mut *tx)
    .await?;

    // Hitung tahapan berikutnya pada siklus aktif
    let pending: Vec<(String,)> = sqlx::query_as(
        "SELECT stage_code FROM application_stages WHERE application_id = ? AND cycle_no = ? AND completed_at IS NULL",
    )
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .fetch_all(&mut *tx)
    .await?;

    let pending_codes: Vec<String> = pending.into_iter().map(|r| r.0).collect();
    let next_code = determine_next_tahapan(&pending_codes);
    let new_status = if next_code.is_none() {
        PermohonanStatus::Completed
    } else {
        PermohonanStatus::InProgress
    };

    sqlx::query(
        r#"
        UPDATE applications
        SET status = ?,
            current_stage_code = ?,
            locked_by = NULL,
            locked_until = NULL,
            updated_at = NOW(6)
        WHERE id = ?
        "#,
    )
    .bind(new_status)
    .bind(next_code)
    .bind(permohonan_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

pub async fn reject_permohonan(
    pool: &MySqlPool,
    permohonan_id: i64,
    user_id: i64,
    role_code: &str,
    tahapan_code: &str,
    alasan: &str,
) -> Result<(), AppError> {
    if role_code == "front_desk" || tahapan_code == "front_desk" {
        return Err(AppError::Forbidden("Front Desk tidak diperbolehkan menolak permohonan.".into()));
    }
    if !role_matches_tahapan(role_code, tahapan_code) {
        return Err(AppError::Forbidden("Role Anda tidak berwenang menolak pada tahapan ini.".into()));
    }
    let alasan_clean = alasan.trim();
    if alasan_clean.is_empty() {
        return Err(AppError::BadRequest("Alasan penolakan wajib diisi.".into()));
    }

    let mut tx = pool.begin().await?;
    let p: Permohonan = sqlx::query_as("SELECT * FROM applications WHERE id = ? FOR UPDATE")
        .bind(permohonan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("Permohonan tidak ditemukan".into()))?;

    if p.status == PermohonanStatus::Completed {
        return Err(AppError::Conflict("Permohonan yang sudah selesai tidak dapat ditolak.".into()));
    }

    ensure_lock_owner(&p, user_id, role_code)?;

    if !can_work_tahapan(&mut tx, &p, tahapan_code).await? {
        return Err(AppError::Conflict("Tahapan prasyarat belum selesai untuk melakukan penolakan.".into()));
    }

    // 1. Catat riwayat penolakan
    sqlx::query(
        r#"
        INSERT INTO application_rejections (application_id, cycle_no, rejected_at_stage, rejected_by, reason)
        VALUES (?, ?, ?, ?, ?)
        "#,
    )
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .bind(tahapan_code)
    .bind(user_id)
    .bind(alasan_clean)
    .execute(&mut *tx)
    .await?;

    // 2. Ambil daftar tahapan dari siklus saat ini untuk membuat siklus baru (cycle_no + 1)
    let existing_codes: Vec<(String, i16)> = sqlx::query_as(
        "SELECT stage_code, sequence FROM application_stages WHERE application_id = ? AND cycle_no = ? ORDER BY sequence ASC",
    )
    .bind(permohonan_id)
    .bind(p.current_cycle)
    .fetch_all(&mut *tx)
    .await?;

    let next_cycle = p.current_cycle + 1;
    for (code, urutan) in existing_codes {
        sqlx::query(
            "INSERT INTO application_stages (application_id, cycle_no, stage_code, sequence) VALUES (?, ?, ?, ?)",
        )
        .bind(permohonan_id)
        .bind(next_cycle)
        .bind(code)
        .bind(urutan)
        .execute(&mut *tx)
        .await?;
    }

    // 3. Reset status permohonan ke Returned & buka lock agar Front Desk mana saja bisa menindaklanjuti
    sqlx::query(
        r#"
        UPDATE applications
        SET status = 'returned',
            current_stage_code = 'front_desk',
            current_cycle = ?,
            locked_by = NULL,
            locked_until = NULL,
            updated_at = NOW(6)
        WHERE id = ?
        "#,
    )
    .bind(next_cycle)
    .bind(permohonan_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

fn ensure_lock_owner(p: &Permohonan, user_id: i64, role_code: &str) -> Result<(), AppError> {
    if role_code == "admin" {
        return Ok(());
    }
    match (p.locked_by, p.locked_until) {
        (Some(locker), Some(until)) if locker == user_id && until > Utc::now() => Ok(()),
        (Some(_), Some(until)) if until > Utc::now() => Err(AppError::Conflict(
            "Berkas sedang dikunci oleh petugas lain.".into(),
        )),
        _ => Err(AppError::Conflict(
            "Anda harus mengklaim (mengunci) berkas terlebih dahulu sebelum melakukan aksi ini.".into(),
        )),
    }
}

async fn can_work_tahapan(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    p: &Permohonan,
    tahapan_code: &str,
) -> Result<bool, AppError> {
    let target: Option<(Option<DateTime<Utc>>, i16)> = sqlx::query_as(
        "SELECT completed_at, sequence FROM application_stages WHERE application_id = ? AND cycle_no = ? AND stage_code = ?",
    )
    .bind(p.id)
    .bind(p.current_cycle)
    .bind(tahapan_code)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((selesai_at, urutan)) = target else {
        return Ok(false);
    };
    if selesai_at.is_some() {
        return Ok(false);
    }

    // Jika verifikator (urutan 2 atau 3), cukup pastikan front_desk (urutan 1) sudah selesai.
    // Jika operator (4) atau penyerahan (5), seluruh tahapan dengan urutan lebih kecil harus sudah selesai.
    let max_prereq_urutan = if urutan == 2 || urutan == 3 { 1 } else { urutan - 1 };

    let unfinished_prereq: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM application_stages WHERE application_id = ? AND cycle_no = ? AND sequence <= ? AND completed_at IS NULL",
    )
    .bind(p.id)
    .bind(p.current_cycle)
    .bind(max_prereq_urutan)
    .fetch_one(&mut **tx)
    .await?;

    Ok(unfinished_prereq.0 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_tahapan_codes_variants() {
        assert_eq!(
            build_tahapan_codes(false, false),
            vec!["front_desk", "operator", "penyerahan"]
        );
        assert_eq!(
            build_tahapan_codes(true, true),
            vec![
                "front_desk",
                "verifikator_dafduk",
                "verifikator_capil",
                "operator",
                "penyerahan"
            ]
        );
    }

    #[test]
    fn test_determine_next_tahapan_orders_correctly() {
        let pending = vec![
            "penyerahan".to_string(),
            "operator".to_string(),
            "verifikator_capil".to_string(),
        ];
        assert_eq!(
            determine_next_tahapan(&pending),
            Some("verifikator_capil".to_string())
        );
        assert_eq!(determine_next_tahapan(&[]), None);
    }

    #[test]
    fn test_validate_create_input_nik_and_reguler() {
        let invalid_nik = CreatePermohonanInput {
            nomor_antrian: "A01".into(),
            nik: "123".into(),
            nama: "Budi".into(),
            email: "budi@example.com".into(),
            telpon: None,
            tipe_permohonan: "reguler".into(),
            jenis_permohonan: vec!["Pelayanan KTP".into()],
            jenis_dokumen: vec!["Kartu Tanda Penduduk".into()],
            keterangan: None,
            with_dafduk: false,
            with_capil: false,
        };
        assert!(validate_create_input(&invalid_nik).is_err());

        let valid = CreatePermohonanInput {
            nik: "1234567890123456".into(),
            ..invalid_nik
        };
        assert!(validate_create_input(&valid).is_ok());
    }
}
