-- Dukcapil Simpati (Rust Edition) - Initial MySQL Schema

CREATE TABLE roles (
    code VARCHAR(50) PRIMARY KEY,
    name VARCHAR(100) NOT NULL,
    description TEXT
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

INSERT INTO roles (code, name, description) VALUES
    ('root', 'Root', 'Akses penuh manajemen user & impersonation'),
    ('admin', 'Admin', 'Akses penuh semua permohonan, tahapan, dokumen, user, statistik, laporan, dan impersonation'),
    ('front_desk', 'Front Desk', 'Membuat, mengedit, menghapus permohonan sebelum tahap Front Desk selesai, upload berkas awal'),
    ('verifikator_dafduk', 'Verifikator Dafduk', 'Memproses tahap Verifikator Dafduk dan menolak permohonan'),
    ('verifikator_capil', 'Verifikator Capil', 'Memproses tahap Verifikator Capil dan menolak permohonan'),
    ('operator', 'Operator', 'Menandai dokumen selesai/batal, memproses tahap Operator, dan menolak permohonan'),
    ('penyerahan', 'Penyerahan Berkas', 'Upload foto bukti penyerahan, memproses tahap Penyerahan, dan menolak permohonan'),
    ('viewer', 'Viewer', 'Melihat seluruh daftar permohonan dan statistik (read-only)');

CREATE TABLE users (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    nik CHAR(16) NOT NULL UNIQUE,
    name VARCHAR(255) NOT NULL,
    email VARCHAR(255),
    password_hash VARCHAR(255) NOT NULL,
    role_code VARCHAR(50) NOT NULL,
    deleted_at DATETIME(6),
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT fk_users_role FOREIGN KEY (role_code) REFERENCES roles(code)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE applications (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    queue_number VARCHAR(40) NOT NULL,
    nik CHAR(16) NOT NULL,
    applicant_name VARCHAR(255) NOT NULL,
    email VARCHAR(255) NOT NULL,
    phone VARCHAR(20),
    application_type VARCHAR(50) NOT NULL,
    service_types JSON NOT NULL,
    notes TEXT,
    status ENUM('in_progress', 'completed', 'returned') NOT NULL DEFAULT 'in_progress',
    current_stage_code VARCHAR(50),
    current_cycle INT NOT NULL DEFAULT 1,
    created_by BIGINT NOT NULL,
    locked_by BIGINT,
    locked_until DATETIME(6),
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6) ON UPDATE CURRENT_TIMESTAMP(6),
    -- Prevent duplicate regular queue numbers on the same day (anti race condition)
    regular_queue_date DATE GENERATED ALWAYS AS (
        CASE
            WHEN application_type = 'reguler' THEN DATE(CONVERT_TZ(created_at, '+00:00', '+08:00'))
            ELSE NULL
        END
    ) VIRTUAL,
    UNIQUE KEY uq_applications_regular_daily (queue_number, regular_queue_date),
    INDEX idx_applications_queue (status, current_stage_code, created_at DESC),
    INDEX idx_applications_nik (nik),
    CONSTRAINT fk_applications_created_by FOREIGN KEY (created_by) REFERENCES users(id),
    CONSTRAINT fk_applications_locked_by FOREIGN KEY (locked_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE application_stages (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    application_id BIGINT NOT NULL,
    cycle_no INT NOT NULL DEFAULT 1,
    stage_code VARCHAR(50) NOT NULL, -- 'front_desk', 'verifikator_dafduk', 'verifikator_capil', 'operator', 'penyerahan'
    sequence SMALLINT NOT NULL,      -- 1..5
    started_at DATETIME(6),
    completed_at DATETIME(6),
    processed_by BIGINT,
    notes TEXT,
    UNIQUE KEY uq_application_stages_cycle_code (application_id, cycle_no, stage_code),
    INDEX idx_application_stages_app_cycle (application_id, cycle_no, sequence),
    CONSTRAINT fk_application_stages_application FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    CONSTRAINT fk_application_stages_processed_by FOREIGN KEY (processed_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE application_documents (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    application_id BIGINT NOT NULL,
    document_type VARCHAR(100) NOT NULL,
    path TEXT,
    completed_at DATETIME(6),
    started_by BIGINT,
    INDEX idx_application_documents_app (application_id),
    CONSTRAINT fk_application_documents_application FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    CONSTRAINT fk_application_documents_started_by FOREIGN KEY (started_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE application_attachments (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    application_id BIGINT NOT NULL,
    filename VARCHAR(255) NOT NULL,
    original_name VARCHAR(255) NOT NULL,
    mime VARCHAR(100) NOT NULL,
    size BIGINT NOT NULL,
    path TEXT NOT NULL,
    uploaded_by BIGINT NOT NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    INDEX idx_application_attachments_app (application_id),
    CONSTRAINT fk_application_attachments_application FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    CONSTRAINT fk_application_attachments_user FOREIGN KEY (uploaded_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE handover_photos (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    application_id BIGINT NOT NULL,
    filename VARCHAR(255) NOT NULL,
    original_name VARCHAR(255) NOT NULL,
    mime VARCHAR(100) NOT NULL,
    size BIGINT NOT NULL,
    path TEXT NOT NULL,
    uploaded_by BIGINT NOT NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    INDEX idx_handover_photos_app (application_id),
    CONSTRAINT fk_handover_photos_application FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    CONSTRAINT fk_handover_photos_user FOREIGN KEY (uploaded_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE application_rejections (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    application_id BIGINT NOT NULL,
    cycle_no INT NOT NULL,
    rejected_at_stage VARCHAR(50) NOT NULL,
    rejected_by BIGINT NOT NULL,
    reason TEXT NOT NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    INDEX idx_application_rejections_app (application_id),
    CONSTRAINT fk_application_rejections_application FOREIGN KEY (application_id) REFERENCES applications(id) ON DELETE CASCADE,
    CONSTRAINT fk_application_rejections_user FOREIGN KEY (rejected_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE conversations (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    type VARCHAR(50) NOT NULL DEFAULT 'global'
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

INSERT INTO conversations (name, type) VALUES ('Chat Umum', 'global');

CREATE TABLE messages (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    conversation_id BIGINT NOT NULL,
    sender_id BIGINT NOT NULL,
    body TEXT NOT NULL,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    INDEX idx_messages_conv_created (conversation_id, created_at DESC),
    CONSTRAINT fk_messages_conv FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE,
    CONSTRAINT fk_messages_sender FOREIGN KEY (sender_id) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE audit_logs (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    actor_id BIGINT NOT NULL,
    impersonated_by BIGINT,
    action VARCHAR(100) NOT NULL,
    entity_type VARCHAR(100) NOT NULL,
    entity_id BIGINT,
    detail JSON,
    created_at DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT fk_audit_actor FOREIGN KEY (actor_id) REFERENCES users(id),
    CONSTRAINT fk_audit_impersonator FOREIGN KEY (impersonated_by) REFERENCES users(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
