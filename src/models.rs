use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum PermohonanStatus {
    InProgress,
    Completed,
    Returned,
}

impl PermohonanStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Returned => "returned",
        }
    }
}

pub const TIPE_PERMOHONAN: &[(&str, &str, &str)] = &[
    ("reguler", "Tatap Muka (Reguler)", ""),
    ("mpp", "MPP", "MPP"),
    ("prioritas", "Prioritas", "PRIORITAS"),
    ("pondok", "Pondok", "PONDOK"),
    ("dokter_cinta", "Dokter Cinta", "DCI"),
    ("petugas_desa", "Petugas Desa", "PDE"),
    ("desa_adminduk", "Desa Adminduk", "DSA"),
    ("pengantin", "Pengantin", "PGTN"),
    ("pensiun", "Pensiun", "PNS"),
    ("pelangi", "Pelangi", "PLG"),
    ("pelangi_ektrim", "Pelangi Ekstrim", "PLE"),
    ("lentera_pian", "Lentera Pian", "LPI"),
    ("jebol_pelosok", "Jebol Pelosok", "JPK"),
    ("jempol_perkasa", "Jempol Perkasa", "JPA"),
    ("dc_pkm", "DC PKM", "DCPKM"),
    ("kolektif_desa", "Kolektif Desa", "KOD"),
    ("lainnya", "Lainnya", "LAINNYA"),
];

pub const JENIS_PERMOHONAN: &[&str] = &[
    "Pelayanan KTP",
    "Pelayanan KIA",
    "Pelayanan Kartu Keluarga",
    "Pelayanan Akta Kelahiran",
    "Pelayanan Akta Kematian",
    "Pelayanan Akta Perkawinan",
    "Pelayanan Surat Pindah",
    "Pelayanan IKD",
    "Perekaman",
    "Lainnya",
];

pub const JENIS_DOKUMEN: &[&str] = &[
    "Akta Kelahiran",
    "Akta Kematian",
    "Akta Perkawinan",
    "Kartu Keluarga",
    "Surat Keterangan Domisili",
    "Surat Pindah",
    "Kartu Tanda Penduduk",
    "Kartu Identitas Anak",
    "IKD",
    "Perekaman",
];

pub fn tahapan_label(code: &str) -> &'static str {
    match code {
        "front_desk" => "Front Desk",
        "verifikator_dafduk" => "Verifikator Dafduk",
        "verifikator_capil" => "Verifikator Capil",
        "operator" => "Operator",
        "penyerahan" => "Penyerahan Berkas",
        _ => "Tidak Diketahui",
    }
}

pub fn tahapan_urutan(code: &str) -> i16 {
    match code {
        "front_desk" => 1,
        "verifikator_dafduk" => 2,
        "verifikator_capil" => 3,
        "operator" => 4,
        "penyerahan" => 5,
        _ => 99,
    }
}

pub fn role_matches_tahapan(role_code: &str, tahapan_code: &str) -> bool {
    if role_code == "admin" {
        return true;
    }
    matches!(
        (role_code, tahapan_code),
        ("front_desk", "front_desk")
            | ("verifikator_dafduk", "verifikator_dafduk")
            | ("verifikator_capil", "verifikator_capil")
            | ("operator", "operator")
            | ("penyerahan", "penyerahan")
    )
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct User {
    pub id: i64,
    pub nik: String,
    pub name: String,
    pub email: Option<String>,
    pub password_hash: String,
    pub role_code: String,
    pub deleted_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Role {
    pub code: String,
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Permohonan {
    pub id: i64,
    pub queue_number: String,
    pub nik: String,
    pub applicant_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub application_type: String,
    pub service_types: sqlx::types::Json<Vec<String>>,
    pub notes: Option<String>,
    pub status: PermohonanStatus,
    pub current_stage_code: Option<String>,
    pub current_cycle: i32,
    pub created_by: i64,
    pub locked_by: Option<i64>,
    pub locked_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct PermohonanListItem {
    pub id: i64,
    pub queue_number: String,
    pub nik: String,
    pub applicant_name: String,
    pub application_type: String,
    pub service_types: sqlx::types::Json<Vec<String>>,
    pub status: PermohonanStatus,
    pub current_stage_code: Option<String>,
    pub current_cycle: i32,
    pub locked_by: Option<i64>,
    pub locked_by_name: Option<String>,
    pub locked_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct TahapanView {
    pub id: i64,
    pub application_id: i64,
    pub cycle_no: i32,
    pub stage_code: String,
    pub sequence: i16,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub processed_by: Option<i64>,
    pub processed_by_name: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct DokumenItem {
    pub id: i64,
    pub application_id: i64,
    pub document_type: String,
    pub path: Option<String>,
    pub completed_at: Option<DateTime<Utc>>,
    pub started_by: Option<i64>,
    pub started_by_name: Option<String>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct BerkasItem {
    pub id: i64,
    pub application_id: i64,
    pub filename: String,
    pub original_name: String,
    pub mime: String,
    pub size: i64,
    pub path: String,
    pub uploaded_by: i64,
    pub uploaded_by_name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct PenyerahanPhotoItem {
    pub id: i64,
    pub application_id: i64,
    pub filename: String,
    pub original_name: String,
    pub mime: String,
    pub size: i64,
    pub path: String,
    pub uploaded_by: i64,
    pub uploaded_by_name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct TolakHistoryItem {
    pub id: i64,
    pub application_id: i64,
    pub cycle_no: i32,
    pub rejected_at_stage: String,
    pub rejected_by: i64,
    pub rejected_by_name: String,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ChatMessageItem {
    pub id: i64,
    pub conversation_id: i64,
    pub sender_id: i64,
    pub sender_name: String,
    pub sender_role: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}
