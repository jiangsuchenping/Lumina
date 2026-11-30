PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE scan_roots (
    id              TEXT PRIMARY KEY,
    path            TEXT NOT NULL UNIQUE,
    recursive       INTEGER NOT NULL DEFAULT 1,
    enabled         INTEGER NOT NULL DEFAULT 1,
    last_scan_at    TEXT,
    created_at      TEXT NOT NULL
);

CREATE TABLE photos (
    id              TEXT PRIMARY KEY,
    content_hash    TEXT NOT NULL UNIQUE,
    display_name    TEXT,
    width           INTEGER,
    height          INTEGER,
    duration_ms     INTEGER,
    taken_at        TEXT,
    tz_offset       TEXT,
    latitude        REAL,
    longitude       REAL,
    orientation     INTEGER DEFAULT 1,
    primary_file_id TEXT,
    is_favorite     INTEGER DEFAULT 0,
    rating          INTEGER DEFAULT 0,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE INDEX idx_photos_taken_at ON photos(taken_at);
CREATE INDEX idx_photos_hash ON photos(content_hash);

CREATE TABLE files (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    path            TEXT NOT NULL UNIQUE,
    size_bytes      INTEGER NOT NULL,
    mtime           TEXT NOT NULL,
    file_type       TEXT NOT NULL,
    role            TEXT DEFAULT 'primary',
    is_missing      INTEGER DEFAULT 0,
    indexed_at      TEXT
);
CREATE INDEX idx_files_photo ON files(photo_id);

CREATE TABLE metadata (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    exif_json       TEXT,
    iptc_json       TEXT,
    xmp_json        TEXT,
    camera_make     TEXT,
    camera_model    TEXT,
    lens_model      TEXT,
    aperture        REAL,
    shutter         TEXT,
    iso             INTEGER,
    focal_length    REAL
);

CREATE TABLE thumbnails (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    size            TEXT NOT NULL,
    path            TEXT NOT NULL,
    generated_at    TEXT NOT NULL
);

-- 语义向量：与模型版本强绑定
CREATE TABLE embeddings (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    model_version   TEXT NOT NULL,
    dim             INTEGER NOT NULL,
    vector          BLOB NOT NULL,
    quantized_i8    BLOB,
    normalized      INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT NOT NULL,
    PRIMARY KEY (photo_id, model_version)
);
CREATE INDEX idx_embeddings_model ON embeddings(model_version);

-- 人脸检测记录（v2.0 增加 FIQA 质量字段、聚类轮次）
CREATE TABLE faces (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    bbox_x          REAL NOT NULL,
    bbox_y          REAL NOT NULL,
    bbox_w          REAL NOT NULL,
    bbox_h          REAL NOT NULL,
    quality         REAL,
    blur_score      REAL,
    noise_score     REAL,
    model_version   TEXT NOT NULL,
    vector          BLOB NOT NULL,
    is_excluded     INTEGER DEFAULT 0,
    assigned_round  INTEGER DEFAULT 0,
    created_at      TEXT NOT NULL
);
CREATE INDEX idx_faces_photo ON faces(photo_id);
CREATE INDEX idx_faces_model ON faces(model_version);

CREATE TABLE persons (
    id              TEXT PRIMARY KEY,
    display_name    TEXT,
    is_locked       INTEGER DEFAULT 0,
    is_hidden       INTEGER DEFAULT 0,
    centroids       BLOB,
    cover_photo_id  TEXT REFERENCES photos(id) ON DELETE SET NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

CREATE TABLE face_person (
    face_id         TEXT NOT NULL REFERENCES faces(id) ON DELETE CASCADE,
    person_id       TEXT NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
    confidence      REAL,
    source          TEXT NOT NULL,
    assigned_at     TEXT NOT NULL,
    PRIMARY KEY (face_id, person_id)
);
CREATE INDEX idx_faceperson_person ON face_person(person_id);

-- 感知哈希（v2.0 新增：连拍去重/相似图）
CREATE TABLE image_hashes (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    algorithm       TEXT NOT NULL,
    hash            BLOB NOT NULL,
    created_at      TEXT NOT NULL,
    PRIMARY KEY (photo_id, algorithm)
);

-- OCR：FTS5 外部内容表
CREATE TABLE ocr_docs (
    photo_id        TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    text            TEXT NOT NULL,
    engine_version  TEXT NOT NULL,
    created_at      TEXT NOT NULL
);
CREATE VIRTUAL TABLE ocr_fts USING fts5(
    text,
    content='ocr_docs',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TABLE tags (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL UNIQUE,
    kind            TEXT DEFAULT 'auto',
    source          TEXT,
    confidence      REAL
);
CREATE TABLE photo_tags (
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    tag_id          TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    confidence      REAL,
    source          TEXT,
    PRIMARY KEY (photo_id, tag_id)
);

CREATE TABLE albums (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    rule_json       TEXT NOT NULL,
    is_smart        INTEGER DEFAULT 1,
    created_at      TEXT NOT NULL
);

CREATE TABLE archive_actions (
    id              TEXT PRIMARY KEY,
    photo_id        TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    from_path       TEXT NOT NULL,
    to_path         TEXT NOT NULL,
    rule_id         TEXT,
    executed_at     TEXT NOT NULL,
    undone_at       TEXT,
    is_batch        TEXT
);

CREATE TABLE scan_state (
    root_id         TEXT PRIMARY KEY REFERENCES scan_roots(id) ON DELETE CASCADE,
    last_path       TEXT,
    last_mtime      TEXT,
    pending_count   INTEGER DEFAULT 0,
    updated_at      TEXT NOT NULL
);

CREATE TABLE jobs (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    photo_id        TEXT REFERENCES photos(id) ON DELETE CASCADE,
    payload_json    TEXT,
    priority        INTEGER NOT NULL DEFAULT 5,
    status          TEXT NOT NULL DEFAULT 'pending',
    attempts        INTEGER DEFAULT 0,
    error_msg       TEXT,
    created_at      TEXT NOT NULL,
    started_at      TEXT,
    finished_at     TEXT
);
CREATE INDEX idx_jobs_status_priority ON jobs(status, priority, created_at);

CREATE TABLE model_registry (
    model_version   TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    file_hash       TEXT NOT NULL,
    dim             INTEGER,
    is_active       INTEGER DEFAULT 0,
    download_url    TEXT,
    download_state  TEXT DEFAULT 'not_downloaded',
    installed_at    TEXT NOT NULL
);

-- v2.0 新增：加密索引导出/导入记录（V2 功能预留）
CREATE TABLE index_exports (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    file_path       TEXT NOT NULL,
    photo_count     INTEGER,
    created_at      TEXT NOT NULL,
    imported_at     TEXT
);

CREATE TABLE settings (
    key             TEXT PRIMARY KEY,
    value_json      TEXT NOT NULL
);
