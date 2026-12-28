use rusqlite::Connection;

pub const SCHEMA_SQL: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;

CREATE TABLE IF NOT EXISTS watched_roots (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS assets (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES watched_roots(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'pdf', 'text')),
    volume_serial INTEGER NOT NULL,
    file_id_128 BLOB NOT NULL,
    size_bytes INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    blake3_hash BLOB NOT NULL,
    width INTEGER,
    height INTEGER,
    page_count INTEGER,
    dominant_rgb INTEGER,
    missing_since_ms INTEGER,
    UNIQUE(root_id, rel_path)
);

CREATE INDEX IF NOT EXISTS idx_assets_ntfs_id
    ON assets(volume_serial, file_id_128);
CREATE INDEX IF NOT EXISTS idx_assets_hash
    ON assets(size_bytes, blake3_hash);
CREATE INDEX IF NOT EXISTS idx_assets_missing
    ON assets(missing_since_ms);

CREATE TABLE IF NOT EXISTS units (
    id INTEGER PRIMARY KEY,
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    unit_index INTEGER NOT NULL DEFAULT 0,
    extracted_text TEXT NOT NULL DEFAULT '',
    thumb_key TEXT,
    UNIQUE(asset_id, unit_index)
);

CREATE VIRTUAL TABLE IF NOT EXISTS units_fts USING fts5(
    extracted_text,
    rel_path_tokens,
    content='',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS unit_embeddings (
    unit_id INTEGER PRIMARY KEY REFERENCES units(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    vec_int8 BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS boards (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    updated_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS board_nodes (
    id INTEGER PRIMARY KEY,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    unit_id INTEGER NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    x REAL NOT NULL,
    y REAL NOT NULL,
    w REAL NOT NULL,
    h REAL NOT NULL,
    note TEXT
);

CREATE INDEX IF NOT EXISTS idx_board_nodes_board
    ON board_nodes(board_id);

CREATE TABLE IF NOT EXISTS ingest_jobs (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    priority INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_retry_ms INTEGER NOT NULL DEFAULT 0,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    color_tag TEXT NOT NULL DEFAULT 'emerald'
        CHECK (color_tag IN ('emerald', 'cobalt', 'ochre', 'carmine')),
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS collection_assets (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    added_ms INTEGER NOT NULL,
    PRIMARY KEY (collection_id, asset_id)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_collection_assets_asset
    ON collection_assets(asset_id);

CREATE TABLE IF NOT EXISTS saved_searches (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    query TEXT NOT NULL,
    kind TEXT CHECK (kind IS NULL OR kind IN ('image', 'pdf', 'text')),
    root_id INTEGER REFERENCES watched_roots(id) ON DELETE SET NULL,
    collection_id INTEGER REFERENCES collections(id) ON DELETE SET NULL,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL
);
"#;

pub fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA_SQL)
}
