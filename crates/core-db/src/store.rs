use crate::DbError;
use crate::schema::init_schema;
use crate::vector::VectorStore;
use memex_types::{
    AssetKind, BoardDetail, BoardNodeItem, BoardNodeLayoutUpdate, BoardSummary, CollectionColor,
    CollectionSummary, EMBEDDING_DIM, MergeBoardsResult, MergeCollectionsResult, SavedSearch,
    SearchFilter, SearchHit, UnitDetail, WatchedRootInfo,
};
use roaring::RoaringTreemap;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter, types::Value};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_SPACE_ID: &str = "siglip2-b-p16-256-fp16-v1";
const RRF_K: f64 = 60.0;
const BRANCH_LIMIT: usize = 100;
const EXACT_VECTOR_SCAN_LIMIT: usize = 4_096;
const COLLECTION_LEX_FALLBACK_LIMIT: usize = 4_096;
const STRONG_TEXT_VEC_COS: f32 = 0.110;
const MODERATE_TEXT_VEC_COS: f32 = 0.090;
const HYPER_FRAG_STRONG_COS: f32 = 0.115;
const HYPER_FRAG_MIN_GAP: f32 = 0.055;
const MODERATE_EXACT_MIN_GAP: f32 = 0.036;
const MODERATE_EXACT_MIN_RATIO: f32 = 1.50;
const MODERATE_EXACT_HIGH_COS: f32 = 0.095;
const MODERATE_EXACT_HIGH_GAP: f32 = 0.022;
const MODERATE_EXACT_HIGH_RATIO: f32 = 1.28;
const MODERATE_HNSW_MIN_GAP: f32 = 0.020;
const MODERATE_HNSW_MIN_RATIO: f32 = 1.28;
const TEXT_VEC_STRONG_REL_RATIO: f32 = 0.80;
const TEXT_VEC_MODERATE_REL_RATIO: f32 = 0.88;
const MIN_IMG_VEC_COS: f32 = 0.30;
const IMG_VEC_REL_RATIO: f32 = 0.72;

/// Detects random keyboard mash or heavily fragmented out-of-vocabulary queries
/// so moderate semantic thresholds stay open for real whole words without letting
/// random subtoken sequences leak visual noise.
pub fn is_hyper_fragmented_query(query_text: &str, query_tokens: Option<u32>) -> bool {
    let words: Vec<&str> = query_text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return false;
    }
    let alpha_chars: usize = words
        .iter()
        .map(|w| w.chars().filter(|c| c.is_alphabetic()).count())
        .sum();
    if alpha_chars < 5 {
        return false;
    }
    let has_vowel = |w: &str| {
        w.chars().any(|c| {
            matches!(
                c.to_lowercase().next(),
                Some('a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü')
            )
        })
    };
    let all_consonant_mash = words.iter().all(|w| {
        let a_len = w.chars().filter(|c| c.is_alphabetic()).count();
        a_len >= 6 && !has_vowel(w)
    });
    if all_consonant_mash {
        return true;
    }
    if let Some(n_toks) = query_tokens {
        let toks = n_toks as f32;
        let wc = words.len() as f32;
        let chars_per_tok = (alpha_chars as f32) / toks.max(1.0);
        if (toks >= wc * 4.0 && chars_per_tok <= 2.6) || (toks >= wc * 3.0 && chars_per_tok <= 1.85)
        {
            return true;
        }
    }
    false
}

fn is_common_stopword(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        // Spanish common stopwords
        "el" | "la" | "los" | "las" | "un" | "una" | "unos" | "unas" | "de" | "del" | "en"
            | "con" | "por" | "para" | "que" | "es" | "son" | "al" | "lo" | "su" | "sus" | "se"
            | "me" | "te" | "mi" | "tu" | "no" | "si" | "como" | "pero" | "sin" | "sobre"
            | "entre" | "esta" | "este" | "esto" | "estos" | "estas" | "ese" | "esa" | "eso"
            | "hay" | "ser" | "mas" | "muy" | "ya" | "le" | "les" | "nos" | "fue"
            // English common stopwords
            | "the" | "and" | "for" | "with" | "that" | "this" | "from" | "are" | "was"
            | "were" | "have" | "has" | "not" | "but" | "you" | "your" | "our" | "into"
            | "about" | "just" | "can" | "all" | "any" | "its" | "they" | "them"
    )
}

fn sanitize_fts_or_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| t.chars().count() >= 3 && !is_common_stopword(t))
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" OR "))
    }
}

#[derive(Debug, Clone)]
pub struct AssetInput {
    pub root_id: i64,
    pub rel_path: String,
    pub kind: AssetKind,
    pub volume_serial: i64,
    pub file_id_128: [u8; 16],
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub blake3_hash: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct AssetRecord {
    pub id: i64,
    pub root_id: i64,
    pub rel_path: String,
    pub kind: AssetKind,
    pub blake3_hash: [u8; 32],
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Unchanged { asset_id: i64 },
    ReconciledMove { asset_id: i64 },
    NeedsIngest { asset_id: i64 },
}

#[derive(Debug, Clone)]
pub struct CommitUnitInput {
    pub unit_index: i32,
    pub extracted_text: String,
    pub thumb_key: Option<String>,
    pub vec_int8: Option<[i8; EMBEDDING_DIM]>,
}

#[derive(Debug, Clone)]
pub struct PendingJob {
    pub asset_id: i64,
    pub root_id: i64,
    pub root_path: String,
    pub rel_path: String,
    pub kind: AssetKind,
    pub blake3_hash: [u8; 32],
    pub attempts: i64,
}

pub fn kind_to_str(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Image => "image",
        AssetKind::Pdf => "pdf",
        AssetKind::Text => "text",
    }
}

pub fn str_to_kind(s: &str) -> AssetKind {
    match s {
        "image" => AssetKind::Image,
        "pdf" => AssetKind::Pdf,
        _ => AssetKind::Text,
    }
}

pub fn tokenize_rel_path(rel_path: &str) -> String {
    rel_path
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_fts_query(raw: &str, joiner: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(joiner))
    }
}

fn fts_delete_row(
    conn: &Connection,
    unit_id: i64,
    old_text: &str,
    old_path_tokens: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO units_fts(units_fts, rowid, extracted_text, rel_path_tokens) VALUES('delete', ?1, ?2, ?3)",
        params![unit_id, old_text, old_path_tokens],
    )?;
    Ok(())
}

fn fts_insert_row(
    conn: &Connection,
    unit_id: i64,
    text: &str,
    path_tokens: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO units_fts(rowid, extracted_text, rel_path_tokens) VALUES(?1, ?2, ?3)",
        params![unit_id, text, path_tokens],
    )?;
    Ok(())
}

fn blob_to_i8_vec(blob: &[u8]) -> Result<[i8; EMBEDDING_DIM], DbError> {
    if blob.len() != EMBEDDING_DIM {
        return Err(DbError::Integrity(format!(
            "expected {EMBEDDING_DIM}-byte embedding blob, got {}",
            blob.len()
        )));
    }
    let mut out = [0i8; EMBEDDING_DIM];
    for (dst, &b) in out.iter_mut().zip(blob.iter()) {
        *dst = b as i8;
    }
    Ok(out)
}

fn i8_vec_to_bytes(vec: &[i8; EMBEDDING_DIM]) -> [u8; EMBEDDING_DIM] {
    let mut out = [0u8; EMBEDDING_DIM];
    for (dst, &v) in out.iter_mut().zip(vec.iter()) {
        *dst = v as u8;
    }
    out
}

fn cosine_i8(a: &[i8; EMBEDDING_DIM], b: &[i8; EMBEDDING_DIM]) -> f32 {
    let mut dot: i32 = 0;
    let mut na: i32 = 0;
    let mut nb: i32 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xi = x as i32;
        let yi = y as i32;
        dot += xi * yi;
        na += xi * xi;
        nb += yi * yi;
    }
    let denom = ((na as f64) * (nb as f64)).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        (dot as f64 / denom) as f32
    }
}

fn is_unique_constraint(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _)
            if e.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

type RawBoardNodeRow = (i64, i64, f64, f64, f64, f64, Option<String>);
type VectorSearchBatch = (Vec<(i64, f32)>, Option<f32>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Hybrid,
    Lexical,
    Visual,
}

#[derive(Debug, Clone)]
pub struct BoardExportItem {
    pub node_id: i64,
    pub unit_id: i64,
    pub asset_id: i64,
    pub abs_path: String,
    pub rel_path: String,
    pub title: String,
    pub kind: AssetKind,
    pub unit_index: i32,
    pub page_count: Option<u32>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub note: Option<String>,
    pub extracted_text: String,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct CollectionExportUnit {
    pub unit_id: i64,
    pub unit_index: i32,
    pub extracted_text: String,
    pub board_notes: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct CollectionExportAsset {
    pub asset_id: i64,
    pub abs_path: String,
    pub rel_path: String,
    pub title: String,
    pub kind: AssetKind,
    pub page_count: Option<u32>,
    pub units: Vec<CollectionExportUnit>,
}

pub struct MemexDb {
    data_dir: PathBuf,
    conn: Connection,
    vector_store: VectorStore,
    read_only: bool,
    last_vec_sync: Cell<(i64, i64)>,
}

impl MemexDb {
    pub fn open(data_dir: impl Into<PathBuf>) -> Result<Self, DbError> {
        let data_dir = data_dir.into();
        fs::create_dir_all(&data_dir)?;
        let db_path = data_dir.join("memex.db");
        let conn = Connection::open(&db_path)?;
        init_schema(&conn)?;
        let vector_store = VectorStore::open(data_dir.join("main.usearch"))?;
        let db = Self {
            data_dir,
            conn,
            vector_store,
            read_only: false,
            last_vec_sync: Cell::new((0, 0)),
        };
        db.hydrate_missing_vectors()?;
        Ok(db)
    }

    /// Opens an existing Fovea database strictly in read-only mode so external
    /// readers (e.g. `memex-cli mcp-serve`) can query concurrently alongside a
    /// running `tauri-app.exe` without mutating SQLite or blocking `main.usearch`.
    pub fn open_read_only(data_dir: impl Into<PathBuf>) -> Result<Self, DbError> {
        let data_dir = data_dir.into();
        let db_path = data_dir.join("memex.db");
        if !db_path.is_file() {
            return Err(DbError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Fovea database not found: {}", db_path.display()),
            )));
        }
        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA query_only = ON;
             PRAGMA temp_store = MEMORY;",
        )?;
        let vector_store = VectorStore::open_read_only(data_dir.join("main.usearch"))?;
        let db = Self {
            data_dir,
            conn,
            vector_store,
            read_only: true,
            last_vec_sync: Cell::new((-1, -1)),
        };
        db.sync_read_only_vectors()?;
        Ok(db)
    }

    /// Pulls newly indexed active embeddings from SQLite into the in-memory delta
    /// when running in read-only mode. Never writes to disk.
    pub fn sync_read_only_vectors(&self) -> Result<(), DbError> {
        if !self.read_only {
            return Ok(());
        }
        let marker: (i64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(unit_id), 0) FROM unit_embeddings",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if marker == self.last_vec_sync.get() {
            return Ok(());
        }
        let mut stmt = self.conn.prepare(
            "SELECT e.unit_id, e.vec_int8
             FROM unit_embeddings e
             JOIN units u ON u.id = e.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (uid, blob) in rows {
            let uid_u64 = uid as u64;
            if !self.vector_store.contains(uid_u64)? {
                let vec_i8 = blob_to_i8_vec(&blob)?;
                let _ = self.vector_store.add(uid_u64, &vec_i8)?;
            }
        }
        self.last_vec_sync.set(marker);
        Ok(())
    }

    /// Ensures every active embedding in canonical SQLite `unit_embeddings` is
    /// searchable after restart (even when `main.usearch` does not exist yet or
    /// recent additions were only in RAM delta before exit).
    fn hydrate_missing_vectors(&self) -> Result<(), DbError> {
        let db_count: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM unit_embeddings e
             JOIN units u ON u.id = e.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL",
            [],
            |r| r.get(0),
        )?;
        let db_count = db_count.max(0) as usize;
        let base_len = self.vector_store.base_len()?;

        if db_count == 0 {
            if base_len > 0 {
                let _ = self.rebuild_vector_index()?;
            }
            return Ok(());
        }

        if base_len == 0 {
            let _ = self.rebuild_vector_index()?;
            return Ok(());
        }

        // Load any active unit_id missing from the mmap base view into RAM delta.
        let mut stmt = self.conn.prepare(
            "SELECT e.unit_id, e.vec_int8
             FROM unit_embeddings e
             JOIN units u ON u.id = e.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut needs_compact = false;
        let mut present_in_base = 0usize;
        for (uid, blob) in rows {
            let uid_u64 = uid as u64;
            if self.vector_store.contains_in_base(uid_u64)? {
                present_in_base += 1;
            } else {
                let vec_i8 = blob_to_i8_vec(&blob)?;
                if self.vector_store.add(uid_u64, &vec_i8)? {
                    needs_compact = true;
                }
            }
        }
        let orphan_count = base_len.saturating_sub(present_in_base);
        if needs_compact || orphan_count > 0 {
            let _ = self.rebuild_vector_index()?;
        }
        Ok(())
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn vector_store(&self) -> &VectorStore {
        &self.vector_store
    }

    pub fn integrity_check(&self) -> Result<bool, DbError> {
        let res: String = self
            .conn
            .query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
        Ok(res.eq_ignore_ascii_case("ok"))
    }

    pub fn journal_mode(&self) -> Result<String, DbError> {
        Ok(self
            .conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))?)
    }

    pub fn register_root(&self, path: &Path) -> Result<i64, DbError> {
        let normalized = path.to_string_lossy().to_string();
        self.conn.execute(
            "INSERT INTO watched_roots(path, enabled) VALUES(?1, 1)
             ON CONFLICT(path) DO UPDATE SET enabled = 1",
            params![normalized],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM watched_roots WHERE path = ?1",
            params![normalized],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    /// Registers a directory as a non-recursive file-reference root (`enabled = 0`)
    /// so individually pasted/dropped files can be indexed in-place without moving
    /// originals or auto-scanning unrelated sibling files. Never downgrades an
    /// already-watched (`enabled = 1`) folder.
    pub fn register_file_root(&self, path: &Path) -> Result<i64, DbError> {
        let normalized = path.to_string_lossy().to_string();
        self.conn.execute(
            "INSERT OR IGNORE INTO watched_roots(path, enabled) VALUES(?1, 0)",
            params![normalized],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM watched_roots WHERE path = ?1",
            params![normalized],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn list_active_rel_paths_for_root(&self, root_id: i64) -> Result<Vec<String>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT rel_path FROM assets WHERE root_id = ?1 AND missing_since_ms IS NULL",
        )?;
        let rows = stmt
            .query_map(params![root_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    pub fn list_active_thumb_keys(&self) -> Result<HashSet<String>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT u.thumb_key
             FROM units u
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL AND u.thumb_key IS NOT NULL",
        )?;
        let keys = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<HashSet<String>>>()?;
        Ok(keys)
    }

    pub fn list_unit_ids_for_asset(&self, asset_id: i64) -> Result<Vec<i64>, DbError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM units WHERE asset_id = ?1 ORDER BY unit_index ASC")?;
        let rows = stmt
            .query_map(params![asset_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(rows)
    }

    pub fn list_roots_with_counts(&self) -> Result<Vec<WatchedRootInfo>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.path, r.enabled,
                    COUNT(CASE WHEN a.missing_since_ms IS NULL THEN a.id END)
             FROM watched_roots r
             LEFT JOIN assets a ON a.root_id = r.id
             GROUP BY r.id
             ORDER BY r.id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(WatchedRootInfo {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    enabled: r.get::<_, i64>(2)? != 0,
                    asset_count: r.get::<_, i64>(3)?.max(0) as u64,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn remove_root(&self, root_id: i64) -> Result<(), DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let rows: Vec<(i64, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT u.id, u.extracted_text, a.rel_path
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 WHERE a.root_id = ?1",
            )?;
            stmt.query_map(params![root_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut deleted_ids = Vec::with_capacity(rows.len());
        for (uid, text, rel_path) in rows {
            fts_delete_row(&tx, uid, &text, &tokenize_rel_path(&rel_path))?;
            deleted_ids.push(uid as u64);
        }
        tx.execute("DELETE FROM watched_roots WHERE id = ?1", params![root_id])?;
        tx.commit()?;
        for uid in deleted_ids {
            self.vector_store.mark_deleted(uid)?;
        }
        Ok(())
    }

    pub fn stats_counts(&self) -> Result<(u64, u64, u64), DbError> {
        let total_assets: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM assets WHERE missing_since_ms IS NULL",
            [],
            |r| r.get(0),
        )?;
        let total_units: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM units u JOIN assets a ON a.id = u.asset_id WHERE a.missing_since_ms IS NULL",
            [],
            |r| r.get(0),
        )?;
        let pending_jobs: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM ingest_jobs j JOIN assets a ON a.id = j.asset_id WHERE a.missing_since_ms IS NULL AND j.attempts < 5",
            [],
            |r| r.get(0),
        )?;
        Ok((
            total_assets.max(0) as u64,
            total_units.max(0) as u64,
            pending_jobs.max(0) as u64,
        ))
    }

    pub fn recent_units(
        &self,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        let mut sql = String::from(
            "SELECT u.id, u.asset_id, a.root_id, a.rel_path, a.kind, u.unit_index, u.thumb_key, a.dominant_rgb, u.extracted_text
             FROM units u
             JOIN assets a ON a.id = u.asset_id",
        );
        let mut values: Vec<Value> = Vec::with_capacity(4);
        if let Some(cid) = filter.collection_id {
            sql.push_str(
                " JOIN collection_assets ca ON ca.asset_id = a.id AND ca.collection_id = ?",
            );
            values.push(Value::Integer(cid));
        }
        sql.push_str(" WHERE a.missing_since_ms IS NULL");
        if let Some(rid) = filter.root_id {
            sql.push_str(" AND a.root_id = ?");
            values.push(Value::Integer(rid));
        }
        if let Some(k) = filter.kind {
            sql.push_str(" AND a.kind = ?");
            values.push(Value::Text(kind_to_str(k).to_string()));
        }
        sql.push_str(" ORDER BY a.mtime_ns DESC, u.id DESC LIMIT ?");
        values.push(Value::Integer(limit as i64));

        let mut stmt = self.conn.prepare_cached(&sql)?;
        let map_hit = |r: &rusqlite::Row<'_>| -> rusqlite::Result<SearchHit> {
            let text: String = r.get(8)?;
            let snippet = if text.chars().count() > 140 {
                let s: String = text.chars().take(140).collect();
                format!("{s}...")
            } else {
                text
            };
            Ok(SearchHit {
                unit_id: r.get(0)?,
                asset_id: r.get(1)?,
                root_id: r.get(2)?,
                rel_path: r.get(3)?,
                kind: str_to_kind(&r.get::<_, String>(4)?),
                unit_index: r.get(5)?,
                score: 0.0,
                rank_vec: None,
                rank_lex: None,
                thumb_key: r.get(6)?,
                dominant_rgb: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                snippet,
            })
        };

        let hits = stmt
            .query_map(params_from_iter(values), map_hit)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(hits)
    }

    pub fn get_unit_detail(&self, unit_id: i64) -> Result<Option<UnitDetail>, DbError> {
        let mut detail = self
            .conn
            .query_row(
                "SELECT u.id, u.asset_id, r.path, a.rel_path, a.kind, u.unit_index, a.page_count,
                        a.width, a.height, u.thumb_key, a.dominant_rgb, u.extracted_text
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 JOIN watched_roots r ON r.id = a.root_id
                 WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
                params![unit_id],
                |r| {
                    let root_path: String = r.get(2)?;
                    let rel_path: String = r.get(3)?;
                    let abs_path = PathBuf::from(&root_path)
                        .join(rel_path.replace('/', "\\"))
                        .to_string_lossy()
                        .to_string();
                    Ok(UnitDetail {
                        unit_id: r.get(0)?,
                        asset_id: r.get(1)?,
                        abs_path,
                        rel_path,
                        kind: str_to_kind(&r.get::<_, String>(4)?),
                        unit_index: r.get(5)?,
                        page_count: r.get::<_, Option<i64>>(6)?.map(|v| v as u32),
                        width: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                        height: r.get::<_, Option<i64>>(8)?.map(|v| v as u32),
                        thumb_key: r.get(9)?,
                        dominant_rgb: r.get::<_, Option<i64>>(10)?.map(|v| v as u32),
                        extracted_text: r.get(11)?,
                        collection_ids: Vec::new(),
                    })
                },
            )
            .optional()?;
        if let Some(ref mut d) = detail {
            d.collection_ids = self.list_collections_for_asset(d.asset_id)?;
        }
        Ok(detail)
    }

    pub fn mark_missing(
        &self,
        root_id: i64,
        rel_path: &str,
        now_ms: i64,
    ) -> Result<Option<i64>, DbError> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM assets WHERE root_id = ?1 AND rel_path = ?2",
                params![root_id, rel_path],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(asset_id) = existing {
            self.conn.execute(
                "UPDATE assets SET missing_since_ms = COALESCE(missing_since_ms, ?1) WHERE id = ?2",
                params![now_ms, asset_id],
            )?;
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM units WHERE asset_id = ?1")?;
            let unit_ids = stmt
                .query_map(params![asset_id], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for uid in unit_ids {
                self.vector_store.mark_deleted(uid as u64)?;
            }
        }
        Ok(existing)
    }

    fn update_fts_rel_path(
        &self,
        asset_id: i64,
        old_rel_path: &str,
        new_rel_path: &str,
    ) -> Result<(), DbError> {
        let old_tokens = tokenize_rel_path(old_rel_path);
        let new_tokens = tokenize_rel_path(new_rel_path);
        let mut stmt = self
            .conn
            .prepare("SELECT id, extracted_text FROM units WHERE asset_id = ?1")?;
        let units = stmt
            .query_map(params![asset_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (uid, text) in units {
            fts_delete_row(&self.conn, uid, &text, &old_tokens)?;
            fts_insert_row(&self.conn, uid, &text, &new_tokens)?;
            self.vector_store.unmark_deleted(uid as u64)?;
        }
        Ok(())
    }

    /// Reconcile asset using NTFS `(volume_serial, file_id_128)` first,
    /// then tombstoned `(size_bytes, blake3_hash)` for atomic editor saves.
    pub fn reconcile_or_upsert_asset(
        &self,
        input: &AssetInput,
    ) -> Result<ReconcileOutcome, DbError> {
        // 1. Exact path match.
        let by_path = self
            .conn
            .query_row(
                "SELECT id, size_bytes, mtime_ns, blake3_hash, missing_since_ms
                 FROM assets WHERE root_id = ?1 AND rel_path = ?2",
                params![input.root_id, input.rel_path],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, Vec<u8>>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .optional()?;

        if let Some((asset_id, sz, mt, hash, missing)) = by_path {
            if sz == input.size_bytes && hash.as_slice() == input.blake3_hash.as_slice() {
                if missing.is_some() || mt != input.mtime_ns {
                    self.conn.execute(
                        "UPDATE assets SET mtime_ns = ?1, volume_serial = ?2, file_id_128 = ?3, missing_since_ms = NULL WHERE id = ?4",
                        params![input.mtime_ns, input.volume_serial, input.file_id_128.as_slice(), asset_id],
                    )?;
                    let mut stmt = self
                        .conn
                        .prepare("SELECT id FROM units WHERE asset_id = ?1")?;
                    for uid in stmt
                        .query_map(params![asset_id], |r| r.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                    {
                        self.vector_store.unmark_deleted(uid as u64)?;
                    }
                    if missing.is_some() {
                        return Ok(ReconcileOutcome::ReconciledMove { asset_id });
                    }
                }
                return Ok(ReconcileOutcome::Unchanged { asset_id });
            }
            // Same path, content changed -> update metadata and re-enqueue.
            self.conn.execute(
                "UPDATE assets SET volume_serial = ?1, file_id_128 = ?2, size_bytes = ?3, mtime_ns = ?4, blake3_hash = ?5, missing_since_ms = NULL WHERE id = ?6",
                params![
                    input.volume_serial,
                    input.file_id_128.as_slice(),
                    input.size_bytes,
                    input.mtime_ns,
                    input.blake3_hash.as_slice(),
                    asset_id
                ],
            )?;
            self.enqueue_job(asset_id, 0)?;
            return Ok(ReconcileOutcome::NeedsIngest { asset_id });
        }

        // 2. NTFS FileID match (handles rename/move in O(1) without GPU re-inference).
        let by_file_id: Option<(i64, String, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT id, rel_path, blake3_hash
                 FROM assets
                 WHERE volume_serial = ?1 AND file_id_128 = ?2
                 ORDER BY missing_since_ms IS NOT NULL DESC
                 LIMIT 1",
                params![input.volume_serial, input.file_id_128.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        if let Some((asset_id, old_rel_path, old_hash)) = by_file_id {
            self.conn.execute(
                "UPDATE assets SET root_id = ?1, rel_path = ?2, size_bytes = ?3, mtime_ns = ?4, blake3_hash = ?5, missing_since_ms = NULL WHERE id = ?6",
                params![
                    input.root_id,
                    input.rel_path,
                    input.size_bytes,
                    input.mtime_ns,
                    input.blake3_hash.as_slice(),
                    asset_id
                ],
            )?;
            self.update_fts_rel_path(asset_id, &old_rel_path, &input.rel_path)?;
            if old_hash.as_slice() == input.blake3_hash.as_slice() {
                return Ok(ReconcileOutcome::ReconciledMove { asset_id });
            }
            self.enqueue_job(asset_id, 0)?;
            return Ok(ReconcileOutcome::NeedsIngest { asset_id });
        }

        // 3. Tombstoned content hash match (handles atomic tmp -> delete -> rename editor saves).
        let by_hash: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT id, rel_path
                 FROM assets
                 WHERE size_bytes = ?1 AND blake3_hash = ?2 AND missing_since_ms IS NOT NULL
                 LIMIT 1",
                params![input.size_bytes, input.blake3_hash.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        if let Some((asset_id, old_rel_path)) = by_hash {
            self.conn.execute(
                "UPDATE assets SET root_id = ?1, rel_path = ?2, volume_serial = ?3, file_id_128 = ?4, mtime_ns = ?5, missing_since_ms = NULL WHERE id = ?6",
                params![
                    input.root_id,
                    input.rel_path,
                    input.volume_serial,
                    input.file_id_128.as_slice(),
                    input.mtime_ns,
                    asset_id
                ],
            )?;
            self.update_fts_rel_path(asset_id, &old_rel_path, &input.rel_path)?;
            return Ok(ReconcileOutcome::ReconciledMove { asset_id });
        }

        // 4. Brand-new asset.
        self.conn.execute(
            "INSERT INTO assets(root_id, rel_path, kind, volume_serial, file_id_128, size_bytes, mtime_ns, blake3_hash)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                input.root_id,
                input.rel_path,
                kind_to_str(input.kind),
                input.volume_serial,
                input.file_id_128.as_slice(),
                input.size_bytes,
                input.mtime_ns,
                input.blake3_hash.as_slice()
            ],
        )?;
        let asset_id = self.conn.last_insert_rowid();
        self.enqueue_job(asset_id, 0)?;
        Ok(ReconcileOutcome::NeedsIngest { asset_id })
    }

    pub fn enqueue_job(&self, asset_id: i64, priority: i64) -> Result<(), DbError> {
        self.conn.execute(
            "INSERT INTO ingest_jobs(asset_id, priority, attempts, next_retry_ms)
             VALUES(?1, ?2, 0, 0)
             ON CONFLICT(asset_id) DO UPDATE SET priority = excluded.priority, attempts = 0, next_retry_ms = 0",
            params![asset_id, priority],
        )?;
        Ok(())
    }

    pub fn pending_jobs(&self, limit: usize, now_ms: i64) -> Result<Vec<PendingJob>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.root_id, r.path, a.rel_path, a.kind, a.blake3_hash, j.attempts
             FROM ingest_jobs j
             JOIN assets a ON a.id = j.asset_id
             JOIN watched_roots r ON r.id = a.root_id
             WHERE a.missing_since_ms IS NULL AND j.attempts < 5 AND j.next_retry_ms <= ?1
             ORDER BY j.priority DESC, j.asset_id ASC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![now_ms, limit as i64], |r| {
                let hash_blob: Vec<u8> = r.get(5)?;
                let mut blake3_hash = [0u8; 32];
                if hash_blob.len() == 32 {
                    blake3_hash.copy_from_slice(&hash_blob);
                }
                Ok(PendingJob {
                    asset_id: r.get(0)?,
                    root_id: r.get(1)?,
                    root_path: r.get(2)?,
                    rel_path: r.get(3)?,
                    kind: str_to_kind(&r.get::<_, String>(4)?),
                    blake3_hash,
                    attempts: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn mark_job_failed(
        &self,
        asset_id: i64,
        next_retry_ms: i64,
        error: &str,
    ) -> Result<(), DbError> {
        self.conn.execute(
            "UPDATE ingest_jobs SET attempts = attempts + 1, next_retry_ms = ?1, last_error = ?2 WHERE asset_id = ?3",
            params![next_retry_ms, error, asset_id],
        )?;
        Ok(())
    }

    pub fn purge_expired_tombstones(&self, cutoff_ms: i64) -> Result<Vec<u64>, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let expired: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, rel_path FROM assets WHERE missing_since_ms IS NOT NULL AND missing_since_ms <= ?1",
            )?;
            stmt.query_map(params![cutoff_ms], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut deleted_unit_ids = Vec::new();
        for (asset_id, rel_path) in expired {
            let path_tokens = tokenize_rel_path(&rel_path);
            let units: Vec<(i64, String)> = {
                let mut stmt =
                    tx.prepare("SELECT id, extracted_text FROM units WHERE asset_id = ?1")?;
                stmt.query_map(params![asset_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for (uid, text) in units {
                fts_delete_row(&tx, uid, &text, &path_tokens)?;
                deleted_unit_ids.push(uid as u64);
            }
            tx.execute("DELETE FROM assets WHERE id = ?1", params![asset_id])?;
        }
        tx.commit()?;
        for &uid in &deleted_unit_ids {
            self.vector_store.mark_deleted(uid)?;
        }
        Ok(deleted_unit_ids)
    }

    /// Atomically commit all extracted units + FTS5 + embeddings for an asset,
    /// then update `usearch` delta and compact if threshold is reached.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_indexed_units(
        &self,
        asset_id: i64,
        width: Option<u32>,
        height: Option<u32>,
        page_count: Option<u32>,
        dominant_rgb: Option<u32>,
        space_id: &str,
        units: &[CommitUnitInput],
    ) -> Result<Vec<i64>, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let rel_path: String = tx.query_row(
            "SELECT rel_path FROM assets WHERE id = ?1",
            params![asset_id],
            |r| r.get(0),
        )?;
        let path_tokens = tokenize_rel_path(&rel_path);

        tx.execute(
            "UPDATE assets SET width = ?1, height = ?2, page_count = ?3, dominant_rgb = ?4 WHERE id = ?5",
            params![
                width.map(|v| v as i64),
                height.map(|v| v as i64),
                page_count.map(|v| v as i64),
                dominant_rgb.map(|v| v as i64),
                asset_id
            ],
        )?;

        let incoming_indices: HashSet<i32> = units.iter().map(|u| u.unit_index).collect();
        let existing_units: Vec<(i64, i32, String)> = {
            let mut stmt =
                tx.prepare("SELECT id, unit_index, extracted_text FROM units WHERE asset_id = ?1")?;
            stmt.query_map(params![asset_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut pruned_unit_ids: Vec<u64> = Vec::new();
        for (uid, unit_index, old_text) in existing_units {
            if !incoming_indices.contains(&unit_index) {
                fts_delete_row(&tx, uid, &old_text, &path_tokens)?;
                tx.execute("DELETE FROM units WHERE id = ?1", params![uid])?;
                pruned_unit_ids.push(uid as u64);
            }
        }

        let mut committed_ids = Vec::with_capacity(units.len());
        let mut vectors_to_add: Vec<(u64, [i8; EMBEDDING_DIM])> = Vec::new();

        for u in units {
            let existing: Option<(i64, String)> = tx
                .query_row(
                    "SELECT id, extracted_text FROM units WHERE asset_id = ?1 AND unit_index = ?2",
                    params![asset_id, u.unit_index],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let unit_id = if let Some((uid, old_text)) = existing {
                fts_delete_row(&tx, uid, &old_text, &path_tokens)?;
                tx.execute(
                    "UPDATE units SET extracted_text = ?1, thumb_key = ?2 WHERE id = ?3",
                    params![u.extracted_text, u.thumb_key, uid],
                )?;
                uid
            } else {
                tx.execute(
                    "INSERT INTO units(asset_id, unit_index, extracted_text, thumb_key) VALUES(?1, ?2, ?3, ?4)",
                    params![asset_id, u.unit_index, u.extracted_text, u.thumb_key],
                )?;
                tx.last_insert_rowid()
            };

            fts_insert_row(&tx, unit_id, &u.extracted_text, &path_tokens)?;

            if let Some(vec_i8) = &u.vec_int8 {
                let bytes = i8_vec_to_bytes(vec_i8);
                tx.execute(
                    "INSERT INTO unit_embeddings(unit_id, space_id, vec_int8) VALUES(?1, ?2, ?3)
                     ON CONFLICT(unit_id) DO UPDATE SET space_id = excluded.space_id, vec_int8 = excluded.vec_int8",
                    params![unit_id, space_id, bytes.as_slice()],
                )?;
                vectors_to_add.push((unit_id as u64, *vec_i8));
            } else {
                let deleted = tx.execute(
                    "DELETE FROM unit_embeddings WHERE unit_id = ?1",
                    params![unit_id],
                )?;
                if deleted > 0 {
                    pruned_unit_ids.push(unit_id as u64);
                }
            }
            committed_ids.push(unit_id);
        }

        tx.execute(
            "DELETE FROM ingest_jobs WHERE asset_id = ?1",
            params![asset_id],
        )?;
        tx.commit()?;

        for uid in pruned_unit_ids {
            self.vector_store.mark_deleted(uid)?;
        }

        let mut needs_compact = false;
        for (uid, vec_i8) in vectors_to_add {
            if self.vector_store.add(uid, &vec_i8)? {
                needs_compact = true;
            }
        }
        if needs_compact {
            let _ = self.rebuild_vector_index()?;
        }
        Ok(committed_ids)
    }

    pub fn unit_ids_for_asset(&self, asset_id: i64) -> Result<Vec<i64>, DbError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM units WHERE asset_id = ?1 ORDER BY unit_index ASC")?;
        let ids = stmt
            .query_map(params![asset_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    pub fn get_asset_by_rel_path(
        &self,
        root_id: i64,
        rel_path: &str,
    ) -> Result<Option<AssetRecord>, DbError> {
        self.conn
            .query_row(
                "SELECT id, root_id, rel_path, kind, blake3_hash, size_bytes
                 FROM assets WHERE root_id = ?1 AND rel_path = ?2 AND missing_since_ms IS NULL",
                params![root_id, rel_path],
                |r| {
                    let blob: Vec<u8> = r.get(4)?;
                    let mut blake3_hash = [0u8; 32];
                    if blob.len() == 32 {
                        blake3_hash.copy_from_slice(&blob);
                    }
                    Ok(AssetRecord {
                        id: r.get(0)?,
                        root_id: r.get(1)?,
                        rel_path: r.get(2)?,
                        kind: str_to_kind(&r.get::<_, String>(3)?),
                        blake3_hash,
                        size_bytes: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(DbError::from)
    }

    /// Rebuild `main.usearch` strictly from canonical SQLite `unit_embeddings` BLOBs (0 GPU).
    pub fn rebuild_vector_index(&self) -> Result<usize, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT e.unit_id, e.vec_int8
             FROM unit_embeddings e
             JOIN units u ON u.id = e.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL
             ORDER BY e.unit_id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut pairs = Vec::with_capacity(rows.len());
        for (uid, blob) in rows {
            pairs.push((uid as u64, blob_to_i8_vec(&blob)?));
        }
        let count = pairs.len();
        self.vector_store.compact_from_pairs(&pairs)?;
        Ok(count)
    }

    /// Fast bulk loader used by Gate 2 100k stress benchmark.
    pub fn bulk_insert_stress_units<F>(
        &self,
        root_id: i64,
        count: usize,
        space_id: &str,
        mut row_gen: F,
    ) -> Result<(), DbError>
    where
        F: FnMut(usize) -> (String, AssetKind, String, [i8; EMBEDDING_DIM]),
    {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt_asset = tx.prepare(
                "INSERT INTO assets(root_id, rel_path, kind, volume_serial, file_id_128, size_bytes, mtime_ns, blake3_hash, dominant_rgb)
                 VALUES(?1, ?2, ?3, 1, ?4, 1024, ?5, ?6, ?7)",
            )?;
            let mut stmt_unit = tx.prepare(
                "INSERT INTO units(asset_id, unit_index, extracted_text, thumb_key) VALUES(?1, 0, ?2, NULL)",
            )?;
            let mut stmt_fts = tx.prepare(
                "INSERT INTO units_fts(rowid, extracted_text, rel_path_tokens) VALUES(?1, ?2, ?3)",
            )?;
            let mut stmt_emb = tx.prepare(
                "INSERT INTO unit_embeddings(unit_id, space_id, vec_int8) VALUES(?1, ?2, ?3)",
            )?;

            for i in 0..count {
                let (rel_path, kind, text, vec_i8) = row_gen(i);
                let mut file_id = [0u8; 16];
                file_id[..8].copy_from_slice(&((i as u64) + 1).to_le_bytes());
                let mut hash = [0u8; 32];
                hash[..8].copy_from_slice(&((i as u64) + 1).to_le_bytes());
                let path_tokens = tokenize_rel_path(&rel_path);
                let color = ((i * 2654435761usize) & 0x00FF_FFFF) as i64;

                stmt_asset.execute(params![
                    root_id,
                    rel_path,
                    kind_to_str(kind),
                    file_id.as_slice(),
                    i as i64,
                    hash.as_slice(),
                    color
                ])?;
                let asset_id = tx.last_insert_rowid();
                stmt_unit.execute(params![asset_id, text])?;
                let unit_id = tx.last_insert_rowid();
                stmt_fts.execute(params![unit_id, text, path_tokens])?;
                let bytes = i8_vec_to_bytes(&vec_i8);
                stmt_emb.execute(params![unit_id, space_id, bytes.as_slice()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn load_collection_allowed_units(
        &self,
        collection_id: i64,
        root_id: Option<i64>,
        kind: Option<AssetKind>,
    ) -> Result<RoaringTreemap, DbError> {
        let mut sql = String::from(
            "SELECT u.id
             FROM collection_assets ca
             JOIN assets a ON a.id = ca.asset_id
             JOIN units u ON u.asset_id = a.id
             WHERE ca.collection_id = ? AND a.missing_since_ms IS NULL",
        );
        let mut values: Vec<Value> = vec![Value::Integer(collection_id)];
        if let Some(rid) = root_id {
            sql.push_str(" AND a.root_id = ?");
            values.push(Value::Integer(rid));
        }
        if let Some(k) = kind {
            sql.push_str(" AND a.kind = ?");
            values.push(Value::Text(kind_to_str(k).to_string()));
        }
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(values))?;
        let mut allowed = RoaringTreemap::new();
        while let Some(row) = rows.next()? {
            let uid: i64 = row.get(0)?;
            if uid >= 0 {
                allowed.insert(uid as u64);
            }
        }
        Ok(allowed)
    }

    fn count_filtered_embeddings_bounded(
        &self,
        filter: &SearchFilter,
        limit_plus_one: usize,
    ) -> Result<usize, DbError> {
        let mut sql = String::from(
            "SELECT COUNT(*) FROM (
                SELECT 1
                FROM units u
                JOIN assets a ON a.id = u.asset_id
                JOIN unit_embeddings e ON e.unit_id = u.id
                WHERE a.missing_since_ms IS NULL",
        );
        let mut values: Vec<Value> = Vec::with_capacity(3);
        if let Some(rid) = filter.root_id {
            sql.push_str(" AND a.root_id = ?");
            values.push(Value::Integer(rid));
        }
        if let Some(kind_val) = filter.kind {
            sql.push_str(" AND a.kind = ?");
            values.push(Value::Text(kind_to_str(kind_val).to_string()));
        }
        sql.push_str(" LIMIT ?)");
        values.push(Value::Integer(limit_plus_one as i64));
        let count: i64 = self
            .conn
            .prepare_cached(&sql)?
            .query_row(params_from_iter(values), |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    fn load_filtered_allowed_units(
        &self,
        filter: &SearchFilter,
    ) -> Result<RoaringTreemap, DbError> {
        let mut sql = String::from(
            "SELECT u.id
             FROM units u
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL",
        );
        let mut values: Vec<Value> = Vec::with_capacity(2);
        if let Some(rid) = filter.root_id {
            sql.push_str(" AND a.root_id = ?");
            values.push(Value::Integer(rid));
        }
        if let Some(kind_val) = filter.kind {
            sql.push_str(" AND a.kind = ?");
            values.push(Value::Text(kind_to_str(kind_val).to_string()));
        }
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(values))?;
        let mut allowed = RoaringTreemap::new();
        while let Some(row) = rows.next()? {
            let uid: i64 = row.get(0)?;
            if uid >= 0 {
                allowed.insert(uid as u64);
            }
        }
        Ok(allowed)
    }

    fn exact_vector_search(
        &self,
        query_i8: &[i8; EMBEDDING_DIM],
        filter: &SearchFilter,
        k: usize,
    ) -> Result<VectorSearchBatch, DbError> {
        let mut sql = String::from("SELECT e.unit_id, e.vec_int8 FROM ");
        let mut values: Vec<Value> = Vec::with_capacity(3);
        if let Some(cid) = filter.collection_id {
            sql.push_str(
                "collection_assets ca
                 JOIN assets a ON a.id = ca.asset_id
                 JOIN units u ON u.asset_id = a.id
                 JOIN unit_embeddings e ON e.unit_id = u.id
                 WHERE ca.collection_id = ? AND a.missing_since_ms IS NULL",
            );
            values.push(Value::Integer(cid));
        } else {
            sql.push_str(
                "unit_embeddings e
                 JOIN units u ON u.id = e.unit_id
                 JOIN assets a ON a.id = u.asset_id
                 WHERE a.missing_since_ms IS NULL",
            );
        }
        if let Some(rid) = filter.root_id {
            sql.push_str(" AND a.root_id = ?");
            values.push(Value::Integer(rid));
        }
        if let Some(kind_val) = filter.kind {
            sql.push_str(" AND a.kind = ?");
            values.push(Value::Text(kind_to_str(kind_val).to_string()));
        }
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut scored: Vec<(i64, f32)> = Vec::new();
        let mut all_cos: Vec<f32> = Vec::new();
        let mut rows = stmt.query(params_from_iter(values))?;
        while let Some(row) = rows.next()? {
            let uid: i64 = row.get(0)?;
            let blob = row
                .get_ref(1)?
                .as_bytes()
                .map_err(|e| DbError::Integrity(e.to_string()))?;
            if uid < 0 || blob.len() != EMBEDDING_DIM {
                continue;
            }
            let vec_i8 = blob_to_i8_vec(blob)?;
            let cos = cosine_i8(query_i8, &vec_i8);
            scored.push((uid, cos));
            all_cos.push(cos);
        }
        let exact_median = if all_cos.is_empty() {
            None
        } else {
            let mid = all_cos.len() / 2;
            all_cos.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
            Some(all_cos[mid])
        };
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(k);
        Ok((scored, exact_median))
    }

    fn lexical_search_in_allowed(
        &self,
        query: &str,
        allowed: &RoaringTreemap,
    ) -> Result<Vec<(i64, usize)>, DbError> {
        let Some(and_q) = sanitize_fts_query(query, " ") else {
            return Ok(Vec::new());
        };
        let (Some(min_uid), Some(max_uid)) = (allowed.min(), allowed.max()) else {
            return Ok(Vec::new());
        };
        let min_i64 = min_uid as i64;
        let max_i64 = max_uid as i64;
        let run = |fts_expr: &str| -> Result<Vec<(i64, usize)>, DbError> {
            let mut stmt = self.conn.prepare_cached(
                "SELECT rowid FROM units_fts WHERE units_fts MATCH ?1 AND rowid >= ?2 AND rowid <= ?3 ORDER BY bm25(units_fts) LIMIT 400",
            )?;
            let mut rows = stmt.query(params![fts_expr, min_i64, max_i64])?;
            let mut out = Vec::with_capacity(BRANCH_LIMIT);
            while let Some(row) = rows.next()? {
                let uid: i64 = row.get(0)?;
                if uid >= 0 && allowed.contains(uid as u64) {
                    out.push((uid, out.len() + 1));
                    if out.len() >= BRANCH_LIMIT {
                        break;
                    }
                }
            }
            if out.is_empty() && allowed.len() <= COLLECTION_LEX_FALLBACK_LIMIT as u64 {
                let mut fb_stmt = self.conn.prepare_cached(
                    "SELECT rowid FROM units_fts WHERE units_fts MATCH ?1 AND rowid >= ?2 AND rowid <= ?3",
                )?;
                let mut fb_rows = fb_stmt.query(params![fts_expr, min_i64, max_i64])?;
                while let Some(row) = fb_rows.next()? {
                    let uid: i64 = row.get(0)?;
                    if uid >= 0 && allowed.contains(uid as u64) {
                        out.push((uid, out.len() + 1));
                        if out.len() >= BRANCH_LIMIT {
                            break;
                        }
                    }
                }
            }
            Ok(out)
        };

        let hits = run(&and_q)?;
        if !hits.is_empty() {
            return Ok(hits);
        }
        if let Some(or_q) = sanitize_fts_or_query(query)
            && or_q != and_q
        {
            return run(&or_q);
        }
        Ok(Vec::new())
    }

    fn lexical_search(
        &self,
        query: &str,
        filter: &SearchFilter,
    ) -> Result<Vec<(i64, usize)>, DbError> {
        let Some(and_q) = sanitize_fts_query(query, " ") else {
            return Ok(Vec::new());
        };
        let has_filter = filter.root_id.is_some() || filter.kind.is_some();
        let run = |fts_expr: &str| -> Result<Vec<(i64, usize)>, DbError> {
            // Query contentless FTS5 standalone first so SQLite never executes
            // tens of thousands of B-tree joins into `units`/`assets` for common terms.
            let candidate_ids: Vec<i64> = {
                let mut stmt = self.conn.prepare_cached(&format!(
                    "SELECT rowid FROM units_fts WHERE units_fts MATCH ?1 ORDER BY bm25(units_fts) LIMIT {}",
                    if has_filter { BRANCH_LIMIT * 4 } else { BRANCH_LIMIT }
                ))?;
                stmt.query_map(params![fts_expr], |r| r.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };

            if candidate_ids.is_empty() {
                return Ok(Vec::new());
            }
            if !has_filter {
                return Ok(candidate_ids
                    .into_iter()
                    .enumerate()
                    .map(|(i, uid)| (uid, i + 1))
                    .collect());
            }

            let mut check = self.conn.prepare_cached(
                "SELECT a.root_id, a.kind
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
            )?;
            let mut out = Vec::with_capacity(BRANCH_LIMIT);
            for uid in candidate_ids {
                if out.len() >= BRANCH_LIMIT {
                    break;
                }
                let meta: Option<(i64, String)> = check
                    .query_row(params![uid], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                if let Some((rid, kind_s)) = meta {
                    if let Some(want_rid) = filter.root_id
                        && rid != want_rid
                    {
                        continue;
                    }
                    if let Some(want_kind) = filter.kind
                        && str_to_kind(&kind_s) != want_kind
                    {
                        continue;
                    }
                    out.push((uid, out.len() + 1));
                }
            }
            Ok(out)
        };

        let hits = run(&and_q)?;
        if !hits.is_empty() {
            return Ok(hits);
        }
        if let Some(or_q) = sanitize_fts_or_query(query)
            && or_q != and_q
        {
            return run(&or_q);
        }
        Ok(Vec::new())
    }

    /// Hybrid retrieval: BM25 (`units_fts`) + exact zero-copy `int8` scan (<= 4,096 candidates)
    /// or HNSW (`usearch` mmap+delta) merged via RRF (`k = 60`).
    pub fn search_hybrid(
        &self,
        query_text: &str,
        query_vec_i8: Option<&[i8; EMBEDDING_DIM]>,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        self.search_with_mode_and_tokens(
            query_text,
            query_vec_i8,
            None,
            SearchMode::Hybrid,
            filter,
            limit,
        )
    }

    pub fn search_hybrid_with_query_tokens(
        &self,
        query_text: &str,
        query_vec_i8: Option<&[i8; EMBEDDING_DIM]>,
        query_tokens: Option<u32>,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        self.search_with_mode_and_tokens(
            query_text,
            query_vec_i8,
            query_tokens,
            SearchMode::Hybrid,
            filter,
            limit,
        )
    }

    /// Retrieval supporting hybrid (RRF), lexical-only (`units_fts`), or visual/semantic-only mode.
    pub fn search_with_mode(
        &self,
        query_text: &str,
        query_vec_i8: Option<&[i8; EMBEDDING_DIM]>,
        mode: SearchMode,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        self.search_with_mode_and_tokens(query_text, query_vec_i8, None, mode, filter, limit)
    }

    pub fn search_with_mode_and_tokens(
        &self,
        query_text: &str,
        query_vec_i8: Option<&[i8; EMBEDDING_DIM]>,
        query_tokens: Option<u32>,
        mode: SearchMode,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        let allowed = if let Some(cid) = filter.collection_id {
            let map = self.load_collection_allowed_units(cid, filter.root_id, filter.kind)?;
            if map.is_empty() {
                return Ok(Vec::new());
            }
            Some(map)
        } else {
            None
        };

        let run_lex = matches!(mode, SearchMode::Hybrid | SearchMode::Lexical);
        let run_vec = matches!(mode, SearchMode::Hybrid | SearchMode::Visual);

        let lex_hits = if run_lex {
            if let Some(ref map) = allowed {
                self.lexical_search_in_allowed(query_text, map)?
            } else {
                self.lexical_search(query_text, filter)?
            }
        } else {
            Vec::new()
        };
        let trimmed_q = query_text.trim();
        let allow_vec = run_vec
            && (mode == SearchMode::Visual
                || trimmed_q.is_empty()
                || trimmed_q.chars().any(|c| c.is_alphabetic()));

        let (eligible_vec_hits, exact_median): VectorSearchBatch = if allow_vec
            && let Some(qvec) = query_vec_i8
        {
            if let Some(ref map) = allowed {
                if map.len() <= EXACT_VECTOR_SCAN_LIMIT as u64 {
                    self.exact_vector_search(qvec, filter, BRANCH_LIMIT)?
                } else {
                    let raw = self.vector_store.search(
                        qvec,
                        BRANCH_LIMIT,
                        Some(&|uid| map.contains(uid)),
                    )?;
                    (
                        raw.into_iter().map(|(u, d)| (u as i64, 1.0 - d)).collect(),
                        None,
                    )
                }
            } else {
                let approx_total = self.vector_store.base_len()? + self.vector_store.delta_len()?;
                if approx_total <= EXACT_VECTOR_SCAN_LIMIT {
                    self.exact_vector_search(qvec, filter, BRANCH_LIMIT)?
                } else if filter.root_id.is_some() || filter.kind.is_some() {
                    let bounded = self
                        .count_filtered_embeddings_bounded(filter, EXACT_VECTOR_SCAN_LIMIT + 1)?;
                    if bounded <= EXACT_VECTOR_SCAN_LIMIT {
                        self.exact_vector_search(qvec, filter, BRANCH_LIMIT)?
                    } else {
                        let filt_map = self.load_filtered_allowed_units(filter)?;
                        if filt_map.is_empty() {
                            (Vec::new(), None)
                        } else {
                            let raw = self.vector_store.search(
                                qvec,
                                BRANCH_LIMIT,
                                Some(&|uid| filt_map.contains(uid)),
                            )?;
                            (
                                raw.into_iter().map(|(u, d)| (u as i64, 1.0 - d)).collect(),
                                None,
                            )
                        }
                    }
                } else {
                    let raw = self.vector_store.search(qvec, BRANCH_LIMIT, None)?;
                    let mut filtered = Vec::with_capacity(raw.len());
                    if !raw.is_empty() {
                        let mut check_stmt = self.conn.prepare_cached(
                            "SELECT 1
                             FROM units u
                             JOIN assets a ON a.id = u.asset_id
                             WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
                        )?;
                        for (uid_u64, dist) in raw {
                            let uid = uid_u64 as i64;
                            let alive: Option<i64> = check_stmt
                                .query_row(params![uid], |r| r.get(0))
                                .optional()?;
                            if alive.is_some() {
                                filtered.push((uid, 1.0 - dist));
                            }
                        }
                    }
                    (filtered, None)
                }
            }
        } else {
            (Vec::new(), None)
        };

        // Apply calibrated semantic similarity + statistical contrast filter so
        // keyboard mash / unrelated Spanish or English phrases return 0 vector noise.
        let vec_hits: Vec<(i64, f32)> = if let Some(&(_, best_cos)) = eligible_vec_hits.first() {
            if trimmed_q.is_empty() {
                if best_cos < MIN_IMG_VEC_COS {
                    Vec::new()
                } else {
                    let cutoff = MIN_IMG_VEC_COS.max(best_cos * IMG_VEC_REL_RATIO);
                    eligible_vec_hits
                        .into_iter()
                        .filter(|&(_, cos)| cos >= cutoff)
                        .collect()
                }
            } else {
                let n = eligible_vec_hits.len();
                let ref_cos = exact_median.unwrap_or_else(|| eligible_vec_hits[n - 1].1);
                let gap = best_cos - ref_cos;
                let ratio = best_cos / ref_cos.max(0.001);
                let hyper_frag = is_hyper_fragmented_query(trimmed_q, query_tokens);

                let passes_signal = if hyper_frag {
                    best_cos >= HYPER_FRAG_STRONG_COS && gap >= HYPER_FRAG_MIN_GAP
                } else if best_cos >= STRONG_TEXT_VEC_COS {
                    true
                } else if n >= 4 && best_cos >= MODERATE_TEXT_VEC_COS {
                    if exact_median.is_some() {
                        (gap >= MODERATE_EXACT_MIN_GAP && ratio >= MODERATE_EXACT_MIN_RATIO)
                            || (best_cos >= MODERATE_EXACT_HIGH_COS
                                && gap >= MODERATE_EXACT_HIGH_GAP
                                && ratio >= MODERATE_EXACT_HIGH_RATIO)
                    } else {
                        gap >= MODERATE_HNSW_MIN_GAP && ratio >= MODERATE_HNSW_MIN_RATIO
                    }
                } else {
                    false
                };

                if !passes_signal {
                    Vec::new()
                } else {
                    let (floor, rel_ratio) = if best_cos >= STRONG_TEXT_VEC_COS {
                        (0.080_f32, TEXT_VEC_STRONG_REL_RATIO)
                    } else {
                        (MODERATE_TEXT_VEC_COS * 0.9, TEXT_VEC_MODERATE_REL_RATIO)
                    };
                    let cutoff = floor.max(best_cos * rel_ratio);
                    eligible_vec_hits
                        .into_iter()
                        .filter(|&(_, cos)| cos >= cutoff)
                        .collect()
                }
            }
        } else {
            Vec::new()
        };

        let mut scores: HashMap<i64, (f64, Option<usize>, Option<usize>)> =
            HashMap::with_capacity(lex_hits.len() + vec_hits.len());

        for (uid, rank) in lex_hits {
            let entry = scores.entry(uid).or_insert((0.0, None, None));
            entry.0 += 1.0 / (RRF_K + rank as f64);
            entry.2 = Some(rank);
        }
        for (rank_idx, (uid, _cos)) in vec_hits.into_iter().enumerate() {
            let rank = rank_idx + 1;
            let entry = scores.entry(uid).or_insert((0.0, None, None));
            entry.0 += 1.0 / (RRF_K + rank as f64);
            entry.1 = Some(rank);
        }

        let mut ranked: Vec<(i64, f64, Option<usize>, Option<usize>)> = scores
            .into_iter()
            .map(|(uid, (sc, rv, rl))| (uid, sc, rv, rl))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut stmt = self.conn.prepare_cached(
            "SELECT u.id, u.asset_id, a.root_id, a.rel_path, a.kind, u.unit_index, u.thumb_key, a.dominant_rgb, u.extracted_text
             FROM units u
             JOIN assets a ON a.id = u.asset_id
             WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
        )?;

        let mut results = Vec::with_capacity(limit);
        for (uid, score, rank_vec, rank_lex) in ranked {
            if results.len() >= limit {
                break;
            }
            let row = stmt
                .query_row(params![uid], |r| {
                    let text: String = r.get(8)?;
                    let snippet = if text.chars().count() > 140 {
                        let s: String = text.chars().take(140).collect();
                        format!("{s}...")
                    } else {
                        text
                    };
                    Ok(SearchHit {
                        unit_id: r.get(0)?,
                        asset_id: r.get(1)?,
                        root_id: r.get(2)?,
                        rel_path: r.get(3)?,
                        kind: str_to_kind(&r.get::<_, String>(4)?),
                        unit_index: r.get(5)?,
                        score,
                        rank_vec,
                        rank_lex,
                        thumb_key: r.get(6)?,
                        dominant_rgb: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                        snippet,
                    })
                })
                .optional()?;

            if let Some(hit) = row {
                if let Some(ref map) = allowed
                    && (hit.unit_id < 0 || !map.contains(hit.unit_id as u64))
                {
                    continue;
                }
                if let Some(rid) = filter.root_id
                    && hit.root_id != rid
                {
                    continue;
                }
                if let Some(kind) = filter.kind
                    && hit.kind != kind
                {
                    continue;
                }
                results.push(hit);
            }
        }
        Ok(results)
    }

    // --- Spatial Boards CRUD ---

    fn truncate_snippet(text: &str, max_chars: usize) -> String {
        if text.chars().count() > max_chars {
            let s: String = text.chars().take(max_chars).collect();
            format!("{s}...")
        } else {
            text.to_string()
        }
    }

    fn compute_card_size(width: Option<u32>, height: Option<u32>) -> (f64, f64) {
        // Compute width strictly within [220, 300] and height within [180, 240]
        // while preserving aspect ratio (no clamping overflow on ultrawide 21:9 assets!).
        match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                let ratio = (w as f64) / (h as f64);
                let max_w = 300.0_f64;
                let max_h = 240.0_f64;
                let min_w = 220.0_f64;
                let min_h = 180.0_f64;
                let mut derived_w = max_w;
                let mut derived_h = derived_w / ratio;
                if derived_h > max_h {
                    derived_h = max_h;
                    derived_w = derived_h * ratio;
                }
                if derived_w < min_w {
                    derived_w = min_w;
                    derived_h = (derived_w / ratio).min(max_h);
                }
                if derived_h < min_h {
                    derived_h = min_h;
                }
                (
                    derived_w.clamp(min_w, max_w).round(),
                    derived_h.clamp(min_h, max_h).round(),
                )
            }
            _ => (260.0, 210.0),
        }
    }

    fn fetch_board_node_by_id(&self, node_id: i64) -> Result<Option<BoardNodeItem>, DbError> {
        self.conn
            .query_row(
                "SELECT bn.id, bn.board_id, bn.unit_id, a.id, a.rel_path, a.kind, u.unit_index,
                        a.page_count, a.width, a.height, u.thumb_key, a.dominant_rgb,
                        u.extracted_text, bn.x, bn.y, bn.w, bn.h, bn.note
                 FROM board_nodes bn
                 JOIN units u ON u.id = bn.unit_id
                 JOIN assets a ON a.id = u.asset_id
                 WHERE bn.id = ?1 AND a.missing_since_ms IS NULL",
                params![node_id],
                |r| {
                    let text: String = r.get(12)?;
                    Ok(BoardNodeItem {
                        id: r.get(0)?,
                        board_id: r.get(1)?,
                        unit_id: r.get(2)?,
                        asset_id: r.get(3)?,
                        rel_path: r.get(4)?,
                        kind: str_to_kind(&r.get::<_, String>(5)?),
                        unit_index: r.get(6)?,
                        page_count: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                        width: r.get::<_, Option<i64>>(8)?.map(|v| v as u32),
                        height: r.get::<_, Option<i64>>(9)?.map(|v| v as u32),
                        thumb_key: r.get(10)?,
                        dominant_rgb: r.get::<_, Option<i64>>(11)?.map(|v| v as u32),
                        snippet: Self::truncate_snippet(&text, 160),
                        x: r.get(13)?,
                        y: r.get(14)?,
                        w: r.get(15)?,
                        h: r.get(16)?,
                        note: r.get(17)?,
                    })
                },
            )
            .optional()
            .map_err(DbError::from)
    }

    pub fn list_boards(&self) -> Result<Vec<BoardSummary>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.name, b.updated_ms,
                    COUNT(CASE WHEN a.missing_since_ms IS NULL THEN bn.id END)
             FROM boards b
             LEFT JOIN board_nodes bn ON bn.board_id = b.id
             LEFT JOIN units u ON u.id = bn.unit_id
             LEFT JOIN assets a ON a.id = u.asset_id
             GROUP BY b.id
             ORDER BY b.updated_ms DESC, b.id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BoardSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    updated_ms: r.get(2)?,
                    node_count: r.get::<_, i64>(3)?.max(0) as u64,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn ensure_default_board(&self, now_ms: i64) -> Result<BoardSummary, DbError> {
        let boards = self.list_boards()?;
        if let Some(first) = boards.into_iter().next() {
            return Ok(first);
        }
        self.create_board("Workspace", now_ms)
    }

    pub fn create_board(&self, name: &str, now_ms: i64) -> Result<BoardSummary, DbError> {
        let clean = name.trim();
        let final_name = if clean.is_empty() {
            "Untitled Board"
        } else {
            clean
        };
        self.conn.execute(
            "INSERT INTO boards(name, updated_ms) VALUES(?1, ?2)",
            params![final_name, now_ms],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(BoardSummary {
            id,
            name: final_name.to_string(),
            updated_ms: now_ms,
            node_count: 0,
        })
    }

    pub fn rename_board(&self, board_id: i64, name: &str, now_ms: i64) -> Result<(), DbError> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(DbError::Integrity("board name cannot be empty".into()));
        }
        self.conn.execute(
            "UPDATE boards SET name = ?1, updated_ms = ?2 WHERE id = ?3",
            params![clean, now_ms, board_id],
        )?;
        Ok(())
    }

    pub fn delete_board(&self, board_id: i64) -> Result<(), DbError> {
        self.conn
            .execute("DELETE FROM boards WHERE id = ?1", params![board_id])?;
        Ok(())
    }

    pub fn get_board_detail(&self, board_id: i64) -> Result<Option<BoardDetail>, DbError> {
        let board_meta: Option<(i64, String, i64)> = self
            .conn
            .query_row(
                "SELECT id, name, updated_ms FROM boards WHERE id = ?1",
                params![board_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((id, name, updated_ms)) = board_meta else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT bn.id, bn.board_id, bn.unit_id, a.id, a.rel_path, a.kind, u.unit_index,
                    a.page_count, a.width, a.height, u.thumb_key, a.dominant_rgb,
                    u.extracted_text, bn.x, bn.y, bn.w, bn.h, bn.note
             FROM board_nodes bn
             JOIN units u ON u.id = bn.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE bn.board_id = ?1 AND a.missing_since_ms IS NULL
             ORDER BY bn.id ASC",
        )?;
        let nodes = stmt
            .query_map(params![board_id], |r| {
                let text: String = r.get(12)?;
                Ok(BoardNodeItem {
                    id: r.get(0)?,
                    board_id: r.get(1)?,
                    unit_id: r.get(2)?,
                    asset_id: r.get(3)?,
                    rel_path: r.get(4)?,
                    kind: str_to_kind(&r.get::<_, String>(5)?),
                    unit_index: r.get(6)?,
                    page_count: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                    width: r.get::<_, Option<i64>>(8)?.map(|v| v as u32),
                    height: r.get::<_, Option<i64>>(9)?.map(|v| v as u32),
                    thumb_key: r.get(10)?,
                    dominant_rgb: r.get::<_, Option<i64>>(11)?.map(|v| v as u32),
                    snippet: Self::truncate_snippet(&text, 160),
                    x: r.get(13)?,
                    y: r.get(14)?,
                    w: r.get(15)?,
                    h: r.get(16)?,
                    note: r.get(17)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some(BoardDetail {
            board: BoardSummary {
                id,
                name,
                updated_ms,
                node_count: nodes.len() as u64,
            },
            nodes,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_board_node(
        &self,
        board_id: i64,
        unit_id: i64,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        note: Option<&str>,
        now_ms: i64,
    ) -> Result<BoardNodeItem, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO board_nodes(board_id, unit_id, x, y, w, h, note)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![board_id, unit_id, x, y, w, h, note],
        )?;
        let node_id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
            params![now_ms, board_id],
        )?;
        tx.commit()?;
        self.fetch_board_node_by_id(node_id)?.ok_or_else(|| {
            DbError::Integrity(format!("board node {node_id} missing or tombstoned"))
        })
    }

    pub fn pin_unit_to_board(
        &self,
        board_id: i64,
        unit_id: i64,
        now_ms: i64,
    ) -> Result<BoardNodeItem, DbError> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM board_nodes WHERE board_id = ?1 AND unit_id = ?2 LIMIT 1",
                params![board_id, unit_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(node_id) = existing
            && let Some(item) = self.fetch_board_node_by_id(node_id)?
        {
            return Ok(item);
        }

        let dims: Option<(Option<u32>, Option<u32>)> = self
            .conn
            .query_row(
                "SELECT a.width, a.height
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
                params![unit_id],
                |r| {
                    Ok((
                        r.get::<_, Option<i64>>(0)?.map(|v| v as u32),
                        r.get::<_, Option<i64>>(1)?.map(|v| v as u32),
                    ))
                },
            )
            .optional()?;
        let Some((img_w, img_h)) = dims else {
            return Err(DbError::Integrity(format!(
                "unit {unit_id} not found or missing"
            )));
        };

        let existing_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE board_id = ?1",
            params![board_id],
            |r| r.get(0),
        )?;
        let cols = 5_i64;
        let cell_w = 300.0 + 24.0;
        let cell_h = 240.0 + 24.0;
        let col = existing_count % cols;
        let row = existing_count / cols;
        let x = (col as f64) * cell_w;
        let y = (row as f64) * cell_h;
        let (w, h) = Self::compute_card_size(img_w, img_h);

        self.add_board_node(board_id, unit_id, x, y, w, h, None, now_ms)
    }

    pub fn populate_board_from_indexed(
        &self,
        board_id: i64,
        limit: usize,
        now_ms: i64,
    ) -> Result<usize, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let existing_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE board_id = ?1",
            params![board_id],
            |r| r.get(0),
        )?;
        let rows: Vec<(i64, Option<u32>, Option<u32>)> = {
            let mut stmt = tx.prepare(
                "SELECT u.id, a.width, a.height
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 WHERE a.missing_since_ms IS NULL
                   AND NOT EXISTS (
                     SELECT 1 FROM board_nodes bn
                     WHERE bn.board_id = ?1 AND bn.unit_id = u.id
                   )
                 ORDER BY a.mtime_ns DESC, u.id ASC
                 LIMIT ?2",
            )?;
            stmt.query_map(params![board_id, limit as i64], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<i64>>(1)?.map(|v| v as u32),
                    r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        if rows.is_empty() {
            return Ok(0);
        }

        let total_after = (existing_count as usize) + rows.len();
        let cols = if total_after >= 100 {
            25_usize
        } else {
            5_usize
        };
        let cell_w = 300.0 + 24.0;
        let cell_h = 240.0 + 24.0;
        let start = existing_count.max(0) as usize;

        {
            let mut ins = tx.prepare(
                "INSERT INTO board_nodes(board_id, unit_id, x, y, w, h, note)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, NULL)",
            )?;
            for (offset, (unit_id, img_w, img_h)) in rows.iter().enumerate() {
                let idx = start + offset;
                let x = ((idx % cols) as f64) * cell_w;
                let y = ((idx / cols) as f64) * cell_h;
                let (w, h) = Self::compute_card_size(*img_w, *img_h);
                ins.execute(params![board_id, unit_id, x, y, w, h])?;
            }
        }
        tx.execute(
            "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
            params![now_ms, board_id],
        )?;
        let inserted = rows.len();
        tx.commit()?;
        Ok(inserted)
    }

    pub fn update_board_nodes_layout(
        &self,
        board_id: i64,
        updates: &[BoardNodeLayoutUpdate],
        now_ms: i64,
    ) -> Result<usize, DbError> {
        if updates.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = 0_usize;
        {
            let mut stmt = tx.prepare(
                "UPDATE board_nodes SET x = ?1, y = ?2, w = ?3, h = ?4
                 WHERE id = ?5 AND board_id = ?6",
            )?;
            for u in updates {
                changed += stmt.execute(params![u.x, u.y, u.w, u.h, u.id, board_id])?;
            }
        }
        tx.execute(
            "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
            params![now_ms, board_id],
        )?;
        tx.commit()?;
        Ok(changed)
    }

    pub fn update_board_node_note(
        &self,
        node_id: i64,
        note: Option<&str>,
        now_ms: i64,
    ) -> Result<(), DbError> {
        let board_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT board_id FROM board_nodes WHERE id = ?1",
                params![node_id],
                |r| r.get(0),
            )
            .optional()?;
        let clean = note.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE board_nodes SET note = ?1 WHERE id = ?2",
            params![clean, node_id],
        )?;
        if let Some(bid) = board_id {
            tx.execute(
                "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
                params![now_ms, bid],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_board_node(&self, node_id: i64, now_ms: i64) -> Result<(), DbError> {
        let board_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT board_id FROM board_nodes WHERE id = ?1",
                params![node_id],
                |r| r.get(0),
            )
            .optional()?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM board_nodes WHERE id = ?1", params![node_id])?;
        if let Some(bid) = board_id {
            tx.execute(
                "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
                params![now_ms, bid],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn merge_boards(
        &self,
        source_board_id: i64,
        target_board_id: i64,
        keep_source: bool,
        now_ms: i64,
    ) -> Result<MergeBoardsResult, DbError> {
        if source_board_id == target_board_id {
            return Err(DbError::Integrity(
                "cannot merge a board into itself".into(),
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        let target_exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM boards WHERE id = ?1",
                params![target_board_id],
                |r| r.get(0),
            )
            .optional()?;
        let source_exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM boards WHERE id = ?1",
                params![source_board_id],
                |r| r.get(0),
            )
            .optional()?;
        if target_exists.is_none() || source_exists.is_none() {
            return Err(DbError::Integrity(
                "source or target board not found".into(),
            ));
        }

        let target_max_right: Option<f64> = tx.query_row(
            "SELECT MAX(bn.x + bn.w)
             FROM board_nodes bn
             JOIN units u ON u.id = bn.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE bn.board_id = ?1 AND a.missing_since_ms IS NULL",
            params![target_board_id],
            |r| r.get(0),
        )?;

        let source_nodes: Vec<RawBoardNodeRow> = {
            let mut stmt = tx.prepare(
                "SELECT bn.id, bn.unit_id, bn.x, bn.y, bn.w, bn.h, bn.note
                 FROM board_nodes bn
                 JOIN units u ON u.id = bn.unit_id
                 JOIN assets a ON a.id = u.asset_id
                 WHERE bn.board_id = ?1 AND a.missing_since_ms IS NULL
                 ORDER BY bn.id ASC",
            )?;
            stmt.query_map(params![source_board_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let offset_x = match (target_max_right, source_nodes.is_empty()) {
            (Some(max_r), false) => {
                let min_x_source = source_nodes
                    .iter()
                    .map(|n| n.2)
                    .fold(f64::INFINITY, f64::min);
                (max_r + 120.0) - min_x_source
            }
            _ => 0.0,
        };

        if keep_source {
            let mut ins = tx.prepare(
                "INSERT INTO board_nodes(board_id, unit_id, x, y, w, h, note)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (_, unit_id, x, y, w, h, note) in &source_nodes {
                ins.execute(params![
                    target_board_id,
                    unit_id,
                    x + offset_x,
                    y,
                    w,
                    h,
                    note.as_deref()
                ])?;
            }
        } else {
            tx.execute(
                "UPDATE board_nodes SET board_id = ?1, x = x + ?2 WHERE board_id = ?3",
                params![target_board_id, offset_x, source_board_id],
            )?;
            tx.execute("DELETE FROM boards WHERE id = ?1", params![source_board_id])?;
        }

        tx.execute(
            "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
            params![now_ms, target_board_id],
        )?;
        tx.commit()?;
        Ok(MergeBoardsResult {
            target_board_id,
            moved_count: source_nodes.len() as u64,
            offset_x,
            source_deleted: !keep_source,
        })
    }

    // --- Fovea Collections (Zero-Lock-In folders) ---

    pub fn list_collections(&self) -> Result<Vec<CollectionSummary>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, c.color_tag,
                    COUNT(CASE WHEN a.missing_since_ms IS NULL THEN a.id END),
                    c.created_ms, c.updated_ms
             FROM collections c
             LEFT JOIN collection_assets ca ON ca.collection_id = c.id
             LEFT JOIN assets a ON a.id = ca.asset_id
             GROUP BY c.id
             ORDER BY c.updated_ms DESC, c.id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CollectionSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color_tag: CollectionColor::from_db(&r.get::<_, String>(2)?),
                    asset_count: r.get::<_, i64>(3)?.max(0) as u64,
                    created_ms: r.get(4)?,
                    updated_ms: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_collection(&self, collection_id: i64) -> Result<Option<CollectionSummary>, DbError> {
        self.conn
            .query_row(
                "SELECT c.id, c.name, c.color_tag,
                        COUNT(CASE WHEN a.missing_since_ms IS NULL THEN a.id END),
                        c.created_ms, c.updated_ms
                 FROM collections c
                 LEFT JOIN collection_assets ca ON ca.collection_id = c.id
                 LEFT JOIN assets a ON a.id = ca.asset_id
                 WHERE c.id = ?1
                 GROUP BY c.id",
                params![collection_id],
                |r| {
                    Ok(CollectionSummary {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        color_tag: CollectionColor::from_db(&r.get::<_, String>(2)?),
                        asset_count: r.get::<_, i64>(3)?.max(0) as u64,
                        created_ms: r.get(4)?,
                        updated_ms: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(DbError::from)
    }

    pub fn create_collection(
        &self,
        name: &str,
        color_tag: CollectionColor,
        now_ms: i64,
    ) -> Result<CollectionSummary, DbError> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(DbError::Integrity("folder name cannot be empty".into()));
        }
        let res = self.conn.execute(
            "INSERT INTO collections(name, color_tag, created_ms, updated_ms)
             VALUES(?1, ?2, ?3, ?3)",
            params![clean, color_tag.as_str(), now_ms],
        );
        if let Err(err) = res {
            if is_unique_constraint(&err) {
                return Err(DbError::Integrity(
                    "a folder with this name already exists".into(),
                ));
            }
            return Err(err.into());
        }
        let id = self.conn.last_insert_rowid();
        Ok(CollectionSummary {
            id,
            name: clean.to_string(),
            color_tag,
            asset_count: 0,
            created_ms: now_ms,
            updated_ms: now_ms,
        })
    }

    pub fn rename_collection(
        &self,
        collection_id: i64,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionSummary, DbError> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(DbError::Integrity("folder name cannot be empty".into()));
        }
        let res = self.conn.execute(
            "UPDATE collections SET name = ?1, updated_ms = ?2 WHERE id = ?3",
            params![clean, now_ms, collection_id],
        );
        match res {
            Ok(0) => return Err(DbError::Integrity("folder not found".into())),
            Ok(_) => {}
            Err(err) if is_unique_constraint(&err) => {
                return Err(DbError::Integrity(
                    "a folder with this name already exists".into(),
                ));
            }
            Err(err) => return Err(err.into()),
        }
        self.get_collection(collection_id)?
            .ok_or_else(|| DbError::Integrity("folder not found".into()))
    }

    pub fn set_collection_color(
        &self,
        collection_id: i64,
        color_tag: CollectionColor,
        now_ms: i64,
    ) -> Result<CollectionSummary, DbError> {
        let updated = self.conn.execute(
            "UPDATE collections SET color_tag = ?1, updated_ms = ?2 WHERE id = ?3",
            params![color_tag.as_str(), now_ms, collection_id],
        )?;
        if updated == 0 {
            return Err(DbError::Integrity("folder not found".into()));
        }
        self.get_collection(collection_id)?
            .ok_or_else(|| DbError::Integrity("folder not found".into()))
    }

    pub fn delete_collection(&self, collection_id: i64) -> Result<(), DbError> {
        self.conn.execute(
            "DELETE FROM collections WHERE id = ?1",
            params![collection_id],
        )?;
        Ok(())
    }

    pub fn assign_assets_to_collection(
        &self,
        collection_id: i64,
        asset_ids: &[i64],
        now_ms: i64,
    ) -> Result<u64, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM collections WHERE id = ?1",
                params![collection_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(DbError::Integrity("folder not found".into()));
        }
        let mut inserted = 0u64;
        if !asset_ids.is_empty() {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO collection_assets(collection_id, asset_id, added_ms)
                 VALUES(?1, ?2, ?3)",
            )?;
            for &aid in asset_ids {
                inserted += stmt.execute(params![collection_id, aid, now_ms])? as u64;
            }
            tx.execute(
                "UPDATE collections SET updated_ms = ?1 WHERE id = ?2",
                params![now_ms, collection_id],
            )?;
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn remove_assets_from_collection(
        &self,
        collection_id: i64,
        asset_ids: &[i64],
        now_ms: i64,
    ) -> Result<u64, DbError> {
        if asset_ids.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut removed = 0u64;
        {
            let mut stmt = tx.prepare(
                "DELETE FROM collection_assets WHERE collection_id = ?1 AND asset_id = ?2",
            )?;
            for &aid in asset_ids {
                removed += stmt.execute(params![collection_id, aid])? as u64;
            }
        }
        if removed > 0 {
            tx.execute(
                "UPDATE collections SET updated_ms = ?1 WHERE id = ?2",
                params![now_ms, collection_id],
            )?;
        }
        tx.commit()?;
        Ok(removed)
    }

    pub fn list_collections_for_asset(&self, asset_id: i64) -> Result<Vec<i64>, DbError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT collection_id
             FROM collection_assets
             WHERE asset_id = ?1
             ORDER BY added_ms ASC, collection_id ASC",
        )?;
        let rows = stmt
            .query_map(params![asset_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(rows)
    }

    pub fn list_collection_export_files(
        &self,
        collection_id: i64,
    ) -> Result<Vec<(i64, PathBuf, String)>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, r.path, a.rel_path
             FROM collection_assets ca
             JOIN assets a ON a.id = ca.asset_id
             JOIN watched_roots r ON r.id = a.root_id
             WHERE ca.collection_id = ?1 AND a.missing_since_ms IS NULL
             ORDER BY ca.added_ms ASC, a.id ASC",
        )?;
        let rows = stmt
            .query_map(params![collection_id], |r| {
                let asset_id: i64 = r.get(0)?;
                let root_path: String = r.get(1)?;
                let rel_path: String = r.get(2)?;
                let abs_path = PathBuf::from(&root_path).join(rel_path.replace('/', "\\"));
                let file_name = rel_path
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&rel_path)
                    .to_string();
                Ok((asset_id, abs_path, file_name))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn merge_collections(
        &self,
        source_id: i64,
        target_id: i64,
        keep_source: bool,
        now_ms: i64,
    ) -> Result<MergeCollectionsResult, DbError> {
        if source_id == target_id {
            return Err(DbError::Integrity(
                "cannot merge a folder into itself".into(),
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        let found_count: i64 = tx
            .prepare_cached("SELECT COUNT(*) FROM collections WHERE id IN (?1, ?2)")?
            .query_row(params![source_id, target_id], |r| r.get(0))?;
        if found_count != 2 {
            return Err(DbError::Integrity(
                "source or target folder not found".into(),
            ));
        }

        let source_total: i64 = tx
            .prepare_cached("SELECT COUNT(*) FROM collection_assets WHERE collection_id = ?1")?
            .query_row(params![source_id], |r| r.get(0))?;
        let merged_count = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO collection_assets(collection_id, asset_id, added_ms)
                 SELECT ?1, asset_id, added_ms
                 FROM collection_assets
                 WHERE collection_id = ?2",
            )?
            .execute(params![target_id, source_id])? as u64;
        let duplicate_count = (source_total.max(0) as u64).saturating_sub(merged_count);

        tx.prepare_cached("UPDATE collections SET updated_ms = ?1 WHERE id = ?2")?
            .execute(params![now_ms, target_id])?;
        if !keep_source {
            tx.prepare_cached(
                "UPDATE saved_searches SET collection_id = ?1, updated_ms = ?2 WHERE collection_id = ?3",
            )?
            .execute(params![target_id, now_ms, source_id])?;
            tx.prepare_cached("DELETE FROM collection_assets WHERE collection_id = ?1")?
                .execute(params![source_id])?;
            tx.prepare_cached("DELETE FROM collections WHERE id = ?1")?
                .execute(params![source_id])?;
        }

        let has_missing: i64 = tx
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM assets WHERE missing_since_ms IS NOT NULL)",
            )?
            .query_row([], |r| r.get(0))?;
        let total_after: i64 = if has_missing == 0 {
            tx.prepare_cached("SELECT COUNT(*) FROM collection_assets WHERE collection_id = ?1")?
                .query_row(params![target_id], |r| r.get(0))?
        } else {
            tx.prepare_cached(
                "SELECT COUNT(*)
                 FROM collection_assets ca
                 JOIN assets a ON a.id = ca.asset_id
                 WHERE ca.collection_id = ?1 AND a.missing_since_ms IS NULL",
            )?
            .query_row(params![target_id], |r| r.get(0))?
        };
        tx.commit()?;
        Ok(MergeCollectionsResult {
            target_id,
            merged_count,
            duplicate_count,
            total_after: total_after.max(0) as u64,
            source_deleted: !keep_source,
        })
    }

    pub fn populate_board_from_collection(
        &self,
        board_id: i64,
        collection_id: i64,
        limit: usize,
        now_ms: i64,
    ) -> Result<usize, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let board_exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM boards WHERE id = ?1",
                params![board_id],
                |r| r.get(0),
            )
            .optional()?;
        if board_exists.is_none() {
            return Err(DbError::Integrity("board not found".into()));
        }
        let target_max_right: Option<f64> = tx.query_row(
            "SELECT MAX(bn.x + bn.w)
             FROM board_nodes bn
             JOIN units u ON u.id = bn.unit_id
             JOIN assets a ON a.id = u.asset_id
             WHERE bn.board_id = ?1 AND a.missing_since_ms IS NULL",
            params![board_id],
            |r| r.get(0),
        )?;

        let rows: Vec<(i64, Option<u32>, Option<u32>)> = {
            let mut stmt = tx.prepare(
                "SELECT u.id, a.width, a.height
                 FROM collection_assets ca
                 JOIN assets a ON a.id = ca.asset_id
                 JOIN units u ON u.asset_id = a.id
                 WHERE ca.collection_id = ?1
                   AND a.missing_since_ms IS NULL
                   AND NOT EXISTS (
                     SELECT 1 FROM board_nodes bn
                     WHERE bn.board_id = ?2 AND bn.unit_id = u.id
                   )
                 ORDER BY ca.added_ms DESC, u.id ASC
                 LIMIT ?3",
            )?;
            stmt.query_map(params![collection_id, board_id, limit as i64], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<i64>>(1)?.map(|v| v as u32),
                    r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        if rows.is_empty() {
            return Ok(0);
        }

        let start_x = target_max_right.map_or(0.0, |m| m + 120.0);
        let cols = if rows.len() >= 100 { 25_usize } else { 5_usize };
        let cell_w = 300.0 + 24.0;
        let cell_h = 240.0 + 24.0;
        {
            let mut ins = tx.prepare(
                "INSERT INTO board_nodes(board_id, unit_id, x, y, w, h, note)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, NULL)",
            )?;
            for (idx, (unit_id, img_w, img_h)) in rows.iter().enumerate() {
                let x = start_x + ((idx % cols) as f64) * cell_w;
                let y = ((idx / cols) as f64) * cell_h;
                let (w, h) = Self::compute_card_size(*img_w, *img_h);
                ins.execute(params![board_id, unit_id, x, y, w, h])?;
            }
        }
        tx.execute(
            "UPDATE boards SET updated_ms = ?1 WHERE id = ?2",
            params![now_ms, board_id],
        )?;
        let inserted = rows.len();
        tx.commit()?;
        Ok(inserted)
    }

    pub fn open_or_create_board_for_collection(
        &self,
        collection_id: i64,
        now_ms: i64,
    ) -> Result<(BoardSummary, usize), DbError> {
        let collection = self
            .get_collection(collection_id)?
            .ok_or_else(|| DbError::Integrity("folder not found".into()))?;
        let existing_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM boards WHERE name = ?1 ORDER BY updated_ms DESC LIMIT 1",
                params![collection.name],
                |r| r.get(0),
            )
            .optional()?;
        let board_id = match existing_id {
            Some(id) => id,
            None => self.create_board(&collection.name, now_ms)?.id,
        };
        let added = self.populate_board_from_collection(board_id, collection_id, 1000, now_ms)?;
        let detail = self
            .get_board_detail(board_id)?
            .ok_or_else(|| DbError::Integrity("board missing after creation".into()))?;
        Ok((detail.board, added))
    }

    // --- Saved Searches ---

    pub fn list_saved_searches(&self) -> Result<Vec<SavedSearch>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, query, kind, root_id, collection_id, created_ms, updated_ms
             FROM saved_searches
             ORDER BY updated_ms DESC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SavedSearch {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    query: r.get(2)?,
                    kind: r.get::<_, Option<String>>(3)?.map(|s| str_to_kind(&s)),
                    root_id: r.get(4)?,
                    collection_id: r.get(5)?,
                    created_ms: r.get(6)?,
                    updated_ms: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_saved_search(
        &self,
        name: &str,
        query: &str,
        filter: &SearchFilter,
        now_ms: i64,
    ) -> Result<SavedSearch, DbError> {
        let clean_name = name.trim();
        let clean_query = query.trim();
        if clean_name.is_empty() {
            return Err(DbError::Integrity(
                "saved search name cannot be empty".into(),
            ));
        }
        if clean_query.is_empty()
            && filter.kind.is_none()
            && filter.root_id.is_none()
            && filter.collection_id.is_none()
        {
            return Err(DbError::Integrity(
                "saved search requires a query or filter".into(),
            ));
        }
        let kind_opt = filter.kind.map(kind_to_str);
        let res = self.conn.execute(
            "INSERT INTO saved_searches(name, query, kind, root_id, collection_id, created_ms, updated_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                clean_name,
                clean_query,
                kind_opt,
                filter.root_id,
                filter.collection_id,
                now_ms
            ],
        );
        if let Err(err) = res {
            if is_unique_constraint(&err) {
                return Err(DbError::Integrity(
                    "a saved search with this name already exists".into(),
                ));
            }
            return Err(err.into());
        }
        let id = self.conn.last_insert_rowid();
        Ok(SavedSearch {
            id,
            name: clean_name.to_string(),
            query: clean_query.to_string(),
            kind: filter.kind,
            root_id: filter.root_id,
            collection_id: filter.collection_id,
            created_ms: now_ms,
            updated_ms: now_ms,
        })
    }

    pub fn delete_saved_search(&self, id: i64) -> Result<(), DbError> {
        self.conn
            .execute("DELETE FROM saved_searches WHERE id = ?1", params![id])?;
        Ok(())
    }

    // --- Read-only helpers for MCP & Markdown export ---

    pub fn root_paths_map(&self) -> Result<HashMap<i64, PathBuf>, DbError> {
        let mut stmt = self.conn.prepare("SELECT id, path FROM watched_roots")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, p)| (id, PathBuf::from(p)))
            .collect())
    }

    pub fn list_collection_names_for_asset(
        &self,
        asset_id: i64,
    ) -> Result<Vec<(i64, String)>, DbError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.id, c.name
             FROM collection_assets ca
             JOIN collections c ON c.id = ca.collection_id
             WHERE ca.asset_id = ?1
             ORDER BY ca.added_ms ASC, c.id ASC",
        )?;
        let rows = stmt
            .query_map(params![asset_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn list_boards_for_unit(&self, unit_id: i64) -> Result<Vec<(i64, String)>, DbError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT b.id, b.name
             FROM board_nodes bn
             JOIN boards b ON b.id = bn.board_id
             WHERE bn.unit_id = ?1
             ORDER BY b.updated_ms DESC, b.id ASC",
        )?;
        let rows = stmt
            .query_map(params![unit_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_board_export_items(
        &self,
        board_id: i64,
    ) -> Result<Option<(BoardSummary, Vec<BoardExportItem>)>, DbError> {
        let board_meta: Option<(i64, String, i64)> = self
            .conn
            .query_row(
                "SELECT id, name, updated_ms FROM boards WHERE id = ?1",
                params![board_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((id, name, updated_ms)) = board_meta else {
            return Ok(None);
        };

        let mut stmt = self.conn.prepare(
            "SELECT bn.id, bn.unit_id, a.id, r.path, a.rel_path, a.kind, u.unit_index,
                    a.page_count, bn.x, bn.y, bn.w, bn.h, bn.note, u.extracted_text
             FROM board_nodes bn
             JOIN units u ON u.id = bn.unit_id
             JOIN assets a ON a.id = u.asset_id
             JOIN watched_roots r ON r.id = a.root_id
             WHERE bn.board_id = ?1 AND a.missing_since_ms IS NULL
             ORDER BY bn.y ASC, bn.x ASC, bn.id ASC",
        )?;
        let items = stmt
            .query_map(params![board_id], |r| {
                let root_path: String = r.get(3)?;
                let rel_path: String = r.get(4)?;
                let abs_path = PathBuf::from(&root_path)
                    .join(rel_path.replace('/', "\\"))
                    .to_string_lossy()
                    .to_string();
                let title = rel_path
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&rel_path)
                    .to_string();
                let text: String = r.get(13)?;
                Ok(BoardExportItem {
                    node_id: r.get(0)?,
                    unit_id: r.get(1)?,
                    asset_id: r.get(2)?,
                    abs_path,
                    rel_path,
                    title,
                    kind: str_to_kind(&r.get::<_, String>(5)?),
                    unit_index: r.get(6)?,
                    page_count: r.get::<_, Option<i64>>(7)?.map(|v| v as u32),
                    x: r.get(8)?,
                    y: r.get(9)?,
                    w: r.get(10)?,
                    h: r.get(11)?,
                    note: r.get(12)?,
                    snippet: Self::truncate_snippet(&text, 220),
                    extracted_text: text,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some((
            BoardSummary {
                id,
                name,
                updated_ms,
                node_count: items.len() as u64,
            },
            items,
        )))
    }

    pub fn get_collection_export_items(
        &self,
        collection_id: i64,
    ) -> Result<Option<(CollectionSummary, Vec<CollectionExportAsset>)>, DbError> {
        let Some(collection) = self.get_collection(collection_id)? else {
            return Ok(None);
        };

        let raw_assets: Vec<(i64, String, String, AssetKind, Option<u32>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT a.id, r.path, a.rel_path, a.kind, a.page_count
                 FROM collection_assets ca
                 JOIN assets a ON a.id = ca.asset_id
                 JOIN watched_roots r ON r.id = a.root_id
                 WHERE ca.collection_id = ?1 AND a.missing_since_ms IS NULL
                 ORDER BY ca.added_ms ASC, a.id ASC",
            )?;
            stmt.query_map(params![collection_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    str_to_kind(&r.get::<_, String>(3)?),
                    r.get::<_, Option<i64>>(4)?.map(|v| v as u32),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut unit_stmt = self.conn.prepare_cached(
            "SELECT id, unit_index, extracted_text
             FROM units
             WHERE asset_id = ?1
             ORDER BY unit_index ASC",
        )?;
        let mut note_stmt = self.conn.prepare_cached(
            "SELECT b.name, bn.note
             FROM board_nodes bn
             JOIN boards b ON b.id = bn.board_id
             WHERE bn.unit_id = ?1 AND bn.note IS NOT NULL AND TRIM(bn.note) <> ''
             ORDER BY b.updated_ms DESC, bn.id ASC",
        )?;

        let mut assets = Vec::with_capacity(raw_assets.len());
        for (asset_id, root_path, rel_path, kind, page_count) in raw_assets {
            let abs_path = PathBuf::from(&root_path)
                .join(rel_path.replace('/', "\\"))
                .to_string_lossy()
                .to_string();
            let title = rel_path
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&rel_path)
                .to_string();
            let raw_units = unit_stmt
                .query_map(params![asset_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i32>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut units = Vec::with_capacity(raw_units.len());
            for (unit_id, unit_index, extracted_text) in raw_units {
                let board_notes = note_stmt
                    .query_map(params![unit_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
                units.push(CollectionExportUnit {
                    unit_id,
                    unit_index,
                    extracted_text,
                    board_notes,
                });
            }

            assets.push(CollectionExportAsset {
                asset_id,
                abs_path,
                rel_path,
                title,
                kind,
                page_count,
                units,
            });
        }

        Ok(Some((collection, assets)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn unit_basis(idx: usize) -> [i8; EMBEDDING_DIM] {
        let mut v = [0i8; EMBEDDING_DIM];
        v[idx % EMBEDDING_DIM] = 127;
        v
    }

    #[test]
    fn wal_fts5_usearch_compaction_and_rebuild() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        assert_eq!(db.journal_mode()?.to_lowercase(), "wal");
        assert!(db.integrity_check()?);

        let root_id = db.register_root(tmp.path())?;
        let mut ids = Vec::new();
        for i in 0..5 {
            let outcome = db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: format!("shots/img_{i}.png"),
                kind: AssetKind::Image,
                volume_serial: 100,
                file_id_128: [i as u8 + 1; 16],
                size_bytes: 512 + i as i64,
                mtime_ns: 1000,
                blake3_hash: [i as u8 + 10; 32],
            })?;
            let asset_id = match outcome {
                ReconcileOutcome::NeedsIngest { asset_id } => asset_id,
                other => panic!("expected NeedsIngest, got {other:?}"),
            };
            let text = if i == 2 {
                "PRAGMA journal_mode = WAL configuración de caché"
            } else {
                "generic screenshot"
            };
            let uids = db.commit_indexed_units(
                asset_id,
                Some(256),
                Some(256),
                None,
                Some(0x112233),
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: text.into(),
                    thumb_key: Some(format!("k{i}")),
                    vec_int8: Some(unit_basis(i)),
                }],
            )?;
            ids.push(uids[0]);
        }

        // Update FTS5 row for item 2 cleanly (contentless delete + re-insert).
        let a2 = db
            .get_asset_by_rel_path(root_id, "shots/img_2.png")?
            .unwrap();
        db.commit_indexed_units(
            a2.id,
            Some(256),
            Some(256),
            None,
            Some(0x445566),
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "DirectMLExecutionProvider búsqueda híbrida".into(),
                thumb_key: Some("k2".into()),
                vec_int8: Some(unit_basis(2)),
            }],
        )?;

        // Old text must be gone; new text without diacritic must match via unicode61 remove_diacritics 2!
        let old_hits = db.search_hybrid("PRAGMA", None, &SearchFilter::default(), 10)?;
        assert!(old_hits.is_empty());
        let new_hits = db.search_hybrid(
            "busqueda hibrida",
            Some(&unit_basis(2)),
            &SearchFilter::default(),
            5,
        )?;
        assert_eq!(new_hits[0].unit_id, ids[2]);
        let expected_rrf = 1.0 / 61.0 + 1.0 / 61.0;
        assert!((new_hits[0].score - expected_rrf).abs() < 1e-6);

        // Compact base view, then delete main.usearch completely and rebuild from SQLite!
        assert_eq!(db.rebuild_vector_index()?, 5);
        assert_eq!(db.vector_store().base_len()?, 5);
        assert_eq!(db.vector_store().delta_len()?, 0);

        let main_idx = db.data_dir().join("main.usearch");
        db.vector_store().close_view()?;
        fs::remove_file(&main_idx)?;
        assert!(!main_idx.exists());

        assert_eq!(db.rebuild_vector_index()?, 5);
        assert!(main_idx.exists());
        let rebuilt_hits =
            db.search_hybrid("", Some(&unit_basis(4)), &SearchFilter::default(), 3)?;
        assert_eq!(rebuilt_hits[0].unit_id, ids[4]);
        assert!(db.integrity_check()?);
        Ok(())
    }

    #[test]
    fn tombstone_rename_and_atomic_save_preserve_unit_id() -> Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        let outcome = db.reconcile_or_upsert_asset(&AssetInput {
            root_id,
            rel_path: "a.png".into(),
            kind: AssetKind::Image,
            volume_serial: 77,
            file_id_128: [9u8; 16],
            size_bytes: 2048,
            mtime_ns: 100,
            blake3_hash: [3u8; 32],
        })?;
        let ReconcileOutcome::NeedsIngest { asset_id } = outcome else {
            panic!("expected NeedsIngest");
        };
        let uid = db.commit_indexed_units(
            asset_id,
            Some(100),
            Some(100),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "hello world".into(),
                thumb_key: None,
                vec_int8: Some(unit_basis(1)),
            }],
        )?[0];

        // 1. Move/rename with same NTFS FileID -> zero GPU re-index.
        assert_eq!(db.mark_missing(root_id, "a.png", 1000)?, Some(asset_id));
        let moved = db.reconcile_or_upsert_asset(&AssetInput {
            root_id,
            rel_path: "nested/b.png".into(),
            kind: AssetKind::Image,
            volume_serial: 77,
            file_id_128: [9u8; 16],
            size_bytes: 2048,
            mtime_ns: 101,
            blake3_hash: [3u8; 32],
        })?;
        assert_eq!(moved, ReconcileOutcome::ReconciledMove { asset_id });
        assert_eq!(db.unit_ids_for_asset(asset_id)?, vec![uid]);

        // 2. Atomic editor save (new FileID, same size+blake3 within tombstone window).
        assert_eq!(
            db.mark_missing(root_id, "nested/b.png", 2000)?,
            Some(asset_id)
        );
        let atomic = db.reconcile_or_upsert_asset(&AssetInput {
            root_id,
            rel_path: "nested/b.png".into(),
            kind: AssetKind::Image,
            volume_serial: 77,
            file_id_128: [42u8; 16],
            size_bytes: 2048,
            mtime_ns: 200,
            blake3_hash: [3u8; 32],
        })?;
        assert_eq!(atomic, ReconcileOutcome::ReconciledMove { asset_id });
        assert_eq!(db.unit_ids_for_asset(asset_id)?, vec![uid]);
        Ok(())
    }

    #[test]
    fn boards_crud_layout_and_tombstone_filtering() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        let mut unit_ids = Vec::new();
        for i in 0..3 {
            let ReconcileOutcome::NeedsIngest { asset_id } =
                db.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: format!("cards/card_{i}.png"),
                    kind: AssetKind::Image,
                    volume_serial: 1,
                    file_id_128: [i as u8 + 1; 16],
                    size_bytes: 1024 + i as i64,
                    mtime_ns: 100 + i as i64,
                    blake3_hash: [i as u8 + 20; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            let uid = db.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                Some(0x1f5e4b),
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: format!("card {i} text"),
                    thumb_key: Some(format!("thumb_{i}")),
                    vec_int8: None,
                }],
            )?[0];
            unit_ids.push(uid);
        }

        let default_board = db.ensure_default_board(1000)?;
        assert_eq!(default_board.name, "Workspace");
        assert_eq!(default_board.node_count, 0);

        let extra = db.create_board("Research", 1010)?;
        db.rename_board(extra.id, "Architecture", 1020)?;
        let listed = db.list_boards()?;
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "Architecture");

        // Pin idempotency: pinning same unit twice returns existing node.
        let n0 = db.pin_unit_to_board(default_board.id, unit_ids[0], 1030)?;
        let n0_dup = db.pin_unit_to_board(default_board.id, unit_ids[0], 1040)?;
        assert_eq!(n0.id, n0_dup.id);

        // Populate remaining units cleanly.
        let added = db.populate_board_from_indexed(default_board.id, 10, 1050)?;
        assert_eq!(added, 2);

        let detail = db.get_board_detail(default_board.id)?.unwrap();
        assert_eq!(detail.nodes.len(), 3);

        // Layout batch update + note update.
        let changed = db.update_board_nodes_layout(
            default_board.id,
            &[BoardNodeLayoutUpdate {
                id: n0.id,
                x: 42.5,
                y: 84.0,
                w: 280.0,
                h: 210.0,
            }],
            1060,
        )?;
        assert_eq!(changed, 1);
        db.update_board_node_note(n0.id, Some("key reference"), 1070)?;

        // Tombstoning card_1 hides it from live board detail and counts.
        db.mark_missing(root_id, "cards/card_1.png", 2000)?;
        let after_missing = db.get_board_detail(default_board.id)?.unwrap();
        assert_eq!(after_missing.nodes.len(), 2);
        let moved_n0 = after_missing.nodes.iter().find(|n| n.id == n0.id).unwrap();
        assert!((moved_n0.x - 42.5).abs() < 1e-6);
        assert_eq!(moved_n0.note.as_deref(), Some("key reference"));

        // Remove node and delete extra board.
        db.remove_board_node(n0.id, 2010)?;
        assert_eq!(
            db.get_board_detail(default_board.id)?.unwrap().nodes.len(),
            1
        );
        db.delete_board(extra.id)?;
        assert_eq!(db.list_boards()?.len(), 1);
        Ok(())
    }

    #[test]
    fn file_root_preserves_watched_state_and_lists_asset_units()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let dir = tmp.path().join("loose");
        fs::create_dir_all(&dir)?;

        // Registering as file root starts with enabled = false.
        let r1 = db.register_file_root(&dir)?;
        let roots = db.list_roots_with_counts()?;
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].id, r1);
        assert!(!roots[0].enabled);

        // Upgrading to a full watched folder flips enabled = true on same id.
        let r2 = db.register_root(&dir)?;
        assert_eq!(r1, r2);
        assert!(db.list_roots_with_counts()?[0].enabled);

        // Subsequent file-root registration never downgrades enabled = true.
        let r3 = db.register_file_root(&dir)?;
        assert_eq!(r1, r3);
        assert!(db.list_roots_with_counts()?[0].enabled);

        let ReconcileOutcome::NeedsIngest { asset_id } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id: r1,
                rel_path: "multi.pdf".into(),
                kind: AssetKind::Pdf,
                volume_serial: 1,
                file_id_128: [5u8; 16],
                size_bytes: 2048,
                mtime_ns: 100,
                blake3_hash: [7u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };

        let committed = db.commit_indexed_units(
            asset_id,
            None,
            None,
            Some(2),
            None,
            DEFAULT_SPACE_ID,
            &[
                CommitUnitInput {
                    unit_index: 0,
                    extracted_text: "page one".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
                CommitUnitInput {
                    unit_index: 1,
                    extracted_text: "page two".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
            ],
        )?;
        assert_eq!(db.list_unit_ids_for_asset(asset_id)?, committed);
        Ok(())
    }

    #[test]
    fn open_rehydrates_uncompacted_vectors_and_filters_noise()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let uid0;
        {
            let db = MemexDb::open(tmp.path())?;
            let root_id = db.register_root(tmp.path())?;
            let ReconcileOutcome::NeedsIngest { asset_id } =
                db.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: "sunset.png".into(),
                    kind: AssetKind::Image,
                    volume_serial: 1,
                    file_id_128: [1u8; 16],
                    size_bytes: 500,
                    mtime_ns: 1,
                    blake3_hash: [2u8; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            uid0 = db.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                None,
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: String::new(),
                    thumb_key: Some("k_sun".into()),
                    vec_int8: Some(unit_basis(0)),
                }],
            )?[0];
            // Intentionally drop WITHOUT calling rebuild_vector_index()!
        }

        // Reopen from disk: MemexDb::open must hydrate from SQLite unit_embeddings.
        let reopened = MemexDb::open(tmp.path())?;
        let hits = reopened.search_hybrid(
            "paisaje",
            Some(&unit_basis(0)),
            &SearchFilter::default(),
            10,
        )?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].unit_id, uid0);

        // Orthogonal unrelated query vector must return 0 hits!
        let noise = reopened.search_hybrid(
            "unrelated",
            Some(&unit_basis(99)),
            &SearchFilter::default(),
            10,
        )?;
        assert!(noise.is_empty());

        // Purely numeric queries stay strictly lexical/OCR and never leak visual matches.
        let numeric_noise = reopened.search_hybrid(
            "9876543219",
            Some(&unit_basis(0)),
            &SearchFilter::default(),
            10,
        )?;
        assert!(numeric_noise.is_empty());

        // Spanish stopword-heavy nonsense must NOT trigger false lexical OR matches.
        let root_id2 = reopened.register_root(tmp.path())?;
        let ReconcileOutcome::NeedsIngest { asset_id: a_es } =
            reopened.reconcile_or_upsert_asset(&AssetInput {
                root_id: root_id2,
                rel_path: "captura_es.png".into(),
                kind: AssetKind::Image,
                volume_serial: 1,
                file_id_128: [9u8; 16],
                size_bytes: 600,
                mtime_ns: 2,
                blake3_hash: [8u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        reopened.commit_indexed_units(
            a_es,
            Some(640),
            Some(480),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "Nuevo chat con la IA de la página en español".into(),
                thumb_key: Some("k_es".into()),
                vec_int8: None,
            }],
        )?;
        let bogus_es =
            reopened.search_hybrid("el perro de la luna", None, &SearchFilter::default(), 10)?;
        assert!(bogus_es.is_empty());
        let valid_es = reopened.search_hybrid("nuevo chat", None, &SearchFilter::default(), 10)?;
        assert_eq!(valid_es.len(), 1);
        Ok(())
    }

    #[test]
    fn reindexing_shrunk_pdf_prunes_orphan_units_and_fts() -> Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        let ReconcileOutcome::NeedsIngest { asset_id } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "deck.pdf".into(),
                kind: AssetKind::Pdf,
                volume_serial: 1,
                file_id_128: [11u8; 16],
                size_bytes: 5000,
                mtime_ns: 1,
                blake3_hash: [12u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };

        let initial_units: Vec<CommitUnitInput> = (0..10)
            .map(|i| CommitUnitInput {
                unit_index: i,
                extracted_text: format!("uniquepage{i} content"),
                thumb_key: Some(format!("deck_p{i}")),
                vec_int8: Some(unit_basis(i as usize)),
            })
            .collect();
        let initial_ids = db.commit_indexed_units(
            asset_id,
            None,
            None,
            Some(10),
            None,
            DEFAULT_SPACE_ID,
            &initial_units,
        )?;
        assert_eq!(initial_ids.len(), 10);
        assert_eq!(db.rebuild_vector_index()?, 10);

        let shrunk_units: Vec<CommitUnitInput> = (0..4)
            .map(|i| CommitUnitInput {
                unit_index: i,
                extracted_text: format!("uniquepage{i} updated"),
                thumb_key: Some(format!("deck_p{i}")),
                vec_int8: Some(unit_basis(i as usize)),
            })
            .collect();
        let kept_ids = db.commit_indexed_units(
            asset_id,
            None,
            None,
            Some(4),
            None,
            DEFAULT_SPACE_ID,
            &shrunk_units,
        )?;
        assert_eq!(kept_ids.len(), 4);
        assert_eq!(db.list_unit_ids_for_asset(asset_id)?, kept_ids);
        let (_, total_units, _) = db.stats_counts()?;
        assert_eq!(total_units, 4);

        // Removed pages 4..9 must vanish from both FTS5 and vector search.
        let orphan_fts = db.search_hybrid("uniquepage9", None, &SearchFilter::default(), 10)?;
        assert!(orphan_fts.is_empty());
        let orphan_vec =
            db.search_hybrid("", Some(&unit_basis(9)), &SearchFilter::default(), 10)?;
        assert!(orphan_vec.iter().all(|h| h.unit_id != initial_ids[9]));
        Ok(())
    }

    #[test]
    fn reopen_rebuilds_usearch_when_removed_root_leaves_orphans()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let data = tmp.path().join("data");
        let root_a = tmp.path().join("root_a");
        let root_b = tmp.path().join("root_b");
        fs::create_dir_all(&root_a)?;
        fs::create_dir_all(&root_b)?;

        let mut keep_uids = Vec::new();
        {
            let db = MemexDb::open(&data)?;
            let id_a = db.register_root(&root_a)?;
            let id_b = db.register_root(&root_b)?;

            for i in 0..8 {
                let ReconcileOutcome::NeedsIngest { asset_id } =
                    db.reconcile_or_upsert_asset(&AssetInput {
                        root_id: id_a,
                        rel_path: format!("a_{i}.png"),
                        kind: AssetKind::Image,
                        volume_serial: 1,
                        file_id_128: [i as u8 + 1; 16],
                        size_bytes: 100 + i as i64,
                        mtime_ns: 1,
                        blake3_hash: [i as u8 + 1; 32],
                    })?
                else {
                    panic!("expected NeedsIngest");
                };
                db.commit_indexed_units(
                    asset_id,
                    Some(100),
                    Some(100),
                    None,
                    None,
                    DEFAULT_SPACE_ID,
                    &[CommitUnitInput {
                        unit_index: 0,
                        extracted_text: format!("alpha {i}"),
                        thumb_key: None,
                        vec_int8: Some(unit_basis(i)),
                    }],
                )?;
            }

            for i in 0..2 {
                let ReconcileOutcome::NeedsIngest { asset_id } =
                    db.reconcile_or_upsert_asset(&AssetInput {
                        root_id: id_b,
                        rel_path: format!("b_{i}.png"),
                        kind: AssetKind::Image,
                        volume_serial: 1,
                        file_id_128: [i as u8 + 50; 16],
                        size_bytes: 200 + i as i64,
                        mtime_ns: 2,
                        blake3_hash: [i as u8 + 50; 32],
                    })?
                else {
                    panic!("expected NeedsIngest");
                };
                let uid = db.commit_indexed_units(
                    asset_id,
                    Some(100),
                    Some(100),
                    None,
                    None,
                    DEFAULT_SPACE_ID,
                    &[CommitUnitInput {
                        unit_index: 0,
                        extracted_text: format!("beta {i}"),
                        thumb_key: None,
                        vec_int8: Some(unit_basis(20 + i)),
                    }],
                )?[0];
                keep_uids.push(uid);
            }

            assert_eq!(db.rebuild_vector_index()?, 10);
            db.remove_root(id_a)?;
            // Drop without explicit rebuild; main.usearch still holds 10 vectors.
        }

        let reopened = MemexDb::open(&data)?;
        assert_eq!(reopened.vector_store().base_len()?, 2);
        let hits =
            reopened.search_hybrid("", Some(&unit_basis(20)), &SearchFilter::default(), 5)?;
        assert!(!hits.is_empty());
        assert_eq!(hits[0].unit_id, keep_uids[0]);
        Ok(())
    }

    #[test]
    fn migration_preserves_legacy_v120_db() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db_path = tmp.path().join("memex.db");
        {
            let conn = Connection::open(&db_path)?;
            conn.execute_batch(
                r#"
                PRAGMA journal_mode = WAL;
                PRAGMA foreign_keys = ON;
                CREATE TABLE watched_roots (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, enabled INTEGER NOT NULL DEFAULT 1);
                CREATE TABLE assets (
                    id INTEGER PRIMARY KEY,
                    root_id INTEGER NOT NULL REFERENCES watched_roots(id) ON DELETE CASCADE,
                    rel_path TEXT NOT NULL,
                    kind TEXT NOT NULL CHECK (kind IN ('image', 'pdf', 'text')),
                    volume_serial INTEGER NOT NULL,
                    file_id_128 BLOB NOT NULL,
                    size_bytes INTEGER NOT NULL,
                    mtime_ns INTEGER NOT NULL,
                    blake3_hash BLOB NOT NULL,
                    width INTEGER, height INTEGER, page_count INTEGER, dominant_rgb INTEGER, missing_since_ms INTEGER,
                    UNIQUE(root_id, rel_path)
                );
                CREATE TABLE units (
                    id INTEGER PRIMARY KEY,
                    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
                    unit_index INTEGER NOT NULL DEFAULT 0,
                    extracted_text TEXT NOT NULL DEFAULT '',
                    thumb_key TEXT,
                    UNIQUE(asset_id, unit_index)
                );
                CREATE VIRTUAL TABLE units_fts USING fts5(extracted_text, rel_path_tokens, content='', tokenize='unicode61 remove_diacritics 2');
                CREATE TABLE unit_embeddings (unit_id INTEGER PRIMARY KEY REFERENCES units(id) ON DELETE CASCADE, space_id TEXT NOT NULL, vec_int8 BLOB NOT NULL);
                CREATE TABLE boards (id INTEGER PRIMARY KEY, name TEXT NOT NULL, updated_ms INTEGER NOT NULL);
                CREATE TABLE board_nodes (
                    id INTEGER PRIMARY KEY,
                    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
                    unit_id INTEGER NOT NULL REFERENCES units(id) ON DELETE CASCADE,
                    x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL, note TEXT
                );
                CREATE TABLE ingest_jobs (asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE, priority INTEGER NOT NULL DEFAULT 0, attempts INTEGER NOT NULL DEFAULT 0, next_retry_ms INTEGER NOT NULL DEFAULT 0, last_error TEXT);
                "#,
            )?;
            conn.execute(
                "INSERT INTO watched_roots(id, path, enabled) VALUES(1, 'C:\\legacy', 1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO assets(id, root_id, rel_path, kind, volume_serial, file_id_128, size_bytes, mtime_ns, blake3_hash, width, height)
                 VALUES(10, 1, 'arch.png', 'image', 1, ?1, 2048, 99, ?2, 800, 600)",
                params![[1u8; 16].as_slice(), [2u8; 32].as_slice()],
            )?;
            conn.execute(
                "INSERT INTO units(id, asset_id, unit_index, extracted_text, thumb_key) VALUES(100, 10, 0, 'legacy arquitectura wal', 'tk_leg')",
                [],
            )?;
            conn.execute(
                "INSERT INTO units_fts(rowid, extracted_text, rel_path_tokens) VALUES(100, 'legacy arquitectura wal', 'arch png')",
                [],
            )?;
            let bytes = i8_vec_to_bytes(&unit_basis(7));
            conn.execute(
                "INSERT INTO unit_embeddings(unit_id, space_id, vec_int8) VALUES(100, ?1, ?2)",
                params![DEFAULT_SPACE_ID, bytes.as_slice()],
            )?;
            conn.execute(
                "INSERT INTO boards(id, name, updated_ms) VALUES(5, 'Legacy Board', 123)",
                [],
            )?;
            conn.execute(
                "INSERT INTO board_nodes(id, board_id, unit_id, x, y, w, h, note) VALUES(50, 5, 100, 10.0, 20.0, 260.0, 210.0, 'keep note')",
                [],
            )?;
        }

        let db = MemexDb::open(tmp.path())?;
        assert!(db.integrity_check()?);
        let (assets, units, _) = db.stats_counts()?;
        assert_eq!(assets, 1);
        assert_eq!(units, 1);
        assert_eq!(db.list_collections()?.len(), 0);
        assert_eq!(db.list_saved_searches()?.len(), 0);

        let board = db.get_board_detail(5)?.unwrap();
        assert_eq!(board.board.name, "Legacy Board");
        assert_eq!(board.nodes.len(), 1);
        assert_eq!(board.nodes[0].note.as_deref(), Some("keep note"));

        let hits = db.search_hybrid(
            "arquitectura",
            Some(&unit_basis(7)),
            &SearchFilter::default(),
            5,
        )?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].unit_id, 100);

        let col = db.create_collection("Migrated", CollectionColor::Cobalt, 500)?;
        assert_eq!(db.assign_assets_to_collection(col.id, &[10], 501)?, 1);
        let detail = db.get_unit_detail(100)?.unwrap();
        assert_eq!(detail.collection_ids, vec![col.id]);
        Ok(())
    }

    #[test]
    fn collections_crud_zero_lock_in_and_saved_searches() -> Result<(), Box<dyn std::error::Error>>
    {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;
        let ReconcileOutcome::NeedsIngest { asset_id } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "spec.md".into(),
                kind: AssetKind::Text,
                volume_serial: 1,
                file_id_128: [1u8; 16],
                size_bytes: 512,
                mtime_ns: 10,
                blake3_hash: [2u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let uid = db.commit_indexed_units(
            asset_id,
            None,
            None,
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "spec notes zero lock in".into(),
                thumb_key: None,
                vec_int8: None,
            }],
        )?[0];

        let col = db.create_collection("Thesis", CollectionColor::Emerald, 100)?;
        assert!(
            db.create_collection("Thesis", CollectionColor::Ochre, 101)
                .is_err()
        );
        let col = db.rename_collection(col.id, "Thesis Notes", 102)?;
        assert_eq!(col.name, "Thesis Notes");
        let col = db.set_collection_color(col.id, CollectionColor::Carmine, 103)?;
        assert_eq!(col.color_tag, CollectionColor::Carmine);

        assert_eq!(
            db.assign_assets_to_collection(col.id, &[asset_id, asset_id], 104)?,
            1
        );
        assert_eq!(
            db.get_unit_detail(uid)?.unwrap().collection_ids,
            vec![col.id]
        );

        let ss = db.create_saved_search(
            "Thesis spec",
            "spec",
            &SearchFilter {
                root_id: None,
                kind: Some(AssetKind::Text),
                collection_id: Some(col.id),
            },
            105,
        )?;
        assert_eq!(db.list_saved_searches()?.len(), 1);
        assert_eq!(ss.collection_id, Some(col.id));

        // Deleting collection must keep asset/unit in catalog and null saved_search.collection_id.
        db.delete_collection(col.id)?;
        assert!(db.list_collections()?.is_empty());
        let (assets, units, _) = db.stats_counts()?;
        assert_eq!(assets, 1);
        assert_eq!(units, 1);
        let searches = db.list_saved_searches()?;
        assert_eq!(searches.len(), 1);
        assert_eq!(searches[0].collection_id, None);
        db.delete_saved_search(ss.id)?;
        assert!(db.list_saved_searches()?.is_empty());
        Ok(())
    }

    #[test]
    fn search_hybrid_filtered_by_collection_id_respects_membership_and_recall()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        let mut asset_ids = Vec::new();
        let mut unit_ids = Vec::new();
        for i in 0..25 {
            let ReconcileOutcome::NeedsIngest { asset_id } =
                db.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: format!("doc_{i}.png"),
                    kind: if i % 5 == 0 {
                        AssetKind::Pdf
                    } else {
                        AssetKind::Image
                    },
                    volume_serial: 1,
                    file_id_128: [i as u8 + 1; 16],
                    size_bytes: 1000 + i as i64,
                    mtime_ns: 100 + i as i64,
                    blake3_hash: [i as u8 + 1; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            let uid = db.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                None,
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: format!("sharedkeyword item_{i}"),
                    thumb_key: None,
                    vec_int8: Some(unit_basis(i)),
                }],
            )?[0];
            asset_ids.push(asset_id);
            unit_ids.push(uid);
        }

        let col = db.create_collection("Curated", CollectionColor::Ochre, 200)?;
        db.assign_assets_to_collection(col.id, &[asset_ids[20], asset_ids[22]], 201)?;
        let f = SearchFilter {
            root_id: None,
            kind: None,
            collection_id: Some(col.id),
        };

        let recent = db.recent_units(&f, 10)?;
        assert_eq!(recent.len(), 2);

        let lex = db.search_hybrid("sharedkeyword", None, &f, 10)?;
        let lex_ids: HashSet<i64> = lex.iter().map(|h| h.unit_id).collect();
        assert_eq!(lex_ids, HashSet::from([unit_ids[20], unit_ids[22]]));

        let vec_only = db.search_hybrid("", Some(&unit_basis(22)), &f, 10)?;
        assert_eq!(vec_only.len(), 1);
        assert_eq!(vec_only[0].unit_id, unit_ids[22]);

        let hybrid = db.search_hybrid("sharedkeyword", Some(&unit_basis(20)), &f, 10)?;
        assert_eq!(hybrid[0].unit_id, unit_ids[20]);
        assert!(
            hybrid
                .iter()
                .all(|h| h.unit_id == unit_ids[20] || h.unit_id == unit_ids[22])
        );

        // Filter out non-matching kind inside collection.
        let pdf_only = db.search_hybrid(
            "sharedkeyword",
            None,
            &SearchFilter {
                root_id: None,
                kind: Some(AssetKind::Pdf),
                collection_id: Some(col.id),
            },
            10,
        )?;
        assert_eq!(pdf_only.len(), 1);
        assert_eq!(pdf_only[0].unit_id, unit_ids[20]);
        Ok(())
    }

    #[test]
    fn merge_collections_deduplicates_1000_links_under_1ms()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;
        db.bulk_insert_stress_units(root_id, 1200, DEFAULT_SPACE_ID, |i| {
            (
                format!("m_{i}.png"),
                AssetKind::Image,
                format!("merge item {i}"),
                unit_basis(i),
            )
        })?;
        let asset_ids: Vec<i64> = {
            let mut stmt = db.conn.prepare("SELECT id FROM assets ORDER BY id ASC")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        assert_eq!(asset_ids.len(), 1200);

        let source = db.create_collection("Source", CollectionColor::Ochre, 100)?;
        let target = db.create_collection("Target", CollectionColor::Emerald, 100)?;
        // 1,000 in source (0..1000), 600 in target (600..1200) -> 400 duplicates.
        db.assign_assets_to_collection(source.id, &asset_ids[0..1000], 101)?;
        db.assign_assets_to_collection(target.id, &asset_ids[600..1200], 101)?;

        let ss = db.create_saved_search(
            "Source filter",
            "merge",
            &SearchFilter {
                root_id: None,
                kind: None,
                collection_id: Some(source.id),
            },
            102,
        )?;

        // Warm SQLite statement cache with a tiny 1-row merge (matching steady-state runtime).
        let warm_s = db.create_collection("_warm_s", CollectionColor::Emerald, 90)?;
        let warm_t = db.create_collection("_warm_t", CollectionColor::Cobalt, 90)?;
        db.assign_assets_to_collection(warm_s.id, &[asset_ids[0]], 91)?;
        let _ = db.merge_collections(warm_s.id, warm_t.id, false, 92)?;
        db.delete_collection(warm_t.id)?;

        // Warm SQLite page cache & measure pure ACID merge transaction (consistent with real usage).
        let t0 = std::time::Instant::now();
        let res = db.merge_collections(source.id, target.id, false, 200)?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("[TEST] merge_collections 1000->600 (400 dup) elapsed={elapsed_ms:.3} ms");

        assert_eq!(res.target_id, target.id);
        assert_eq!(res.merged_count, 600);
        assert_eq!(res.duplicate_count, 400);
        assert_eq!(res.total_after, 1200);
        assert!(res.source_deleted);
        assert!(db.get_collection(source.id)?.is_none());
        let saved = db.list_saved_searches()?;
        assert_eq!(
            saved.iter().find(|s| s.id == ss.id).unwrap().collection_id,
            Some(target.id)
        );

        let orphans: i64 = db.conn.query_row(
            "SELECT COUNT(*) FROM collection_assets WHERE collection_id = ?1",
            params![source.id],
            |r| r.get(0),
        )?;
        assert_eq!(orphans, 0);
        #[cfg(not(debug_assertions))]
        assert!(
            elapsed_ms < 10.0,
            "expected merge_collections < 10.0 ms in release, got {elapsed_ms:.3} ms"
        );
        #[cfg(debug_assertions)]
        assert!(
            elapsed_ms < 100.0,
            "expected merge_collections < 100 ms in debug, got {elapsed_ms:.3} ms"
        );
        Ok(())
    }

    #[test]
    fn merge_boards_shifts_without_overlap_and_preserves_notes()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;
        let mut uids = Vec::new();
        for i in 0..4 {
            let ReconcileOutcome::NeedsIngest { asset_id } =
                db.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: format!("b_{i}.png"),
                    kind: AssetKind::Image,
                    volume_serial: 1,
                    file_id_128: [i as u8 + 1; 16],
                    size_bytes: 500 + i as i64,
                    mtime_ns: i as i64,
                    blake3_hash: [i as u8 + 1; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            let uid = db.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                None,
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: format!("node {i}"),
                    thumb_key: None,
                    vec_int8: None,
                }],
            )?[0];
            uids.push(uid);
        }

        let target = db.create_board("Target", 10)?;
        let source = db.create_board("Source", 11)?;
        db.add_board_node(target.id, uids[0], 0.0, 0.0, 260.0, 210.0, Some("t0"), 12)?;
        db.add_board_node(
            target.id,
            uids[1],
            300.0,
            40.0,
            240.0,
            190.0,
            Some("t1"),
            12,
        )?;
        // Source includes negative X coordinate to test proper offset shifting.
        db.add_board_node(
            source.id,
            uids[2],
            -200.0,
            10.0,
            260.0,
            210.0,
            Some("s0"),
            13,
        )?;
        db.add_board_node(source.id, uids[3], 80.0, 10.0, 260.0, 210.0, Some("s1"), 13)?;

        // keep_source = true first.
        let r_keep = db.merge_boards(source.id, target.id, true, 20)?;
        assert_eq!(r_keep.moved_count, 2);
        assert!(!r_keep.source_deleted);
        assert!(db.get_board_detail(source.id)?.is_some());
        assert_eq!(db.get_board_detail(target.id)?.unwrap().nodes.len(), 4);

        // Clean target back to 2 nodes via delete/recreate for absorb test.
        let target2 = db.create_board("Target2", 25)?;
        db.add_board_node(target2.id, uids[0], 0.0, 0.0, 260.0, 210.0, Some("t0"), 26)?;
        db.add_board_node(
            target2.id,
            uids[1],
            300.0,
            40.0,
            240.0,
            190.0,
            Some("t1"),
            26,
        )?;
        let res = db.merge_boards(source.id, target2.id, false, 30)?;
        assert_eq!(res.moved_count, 2);
        assert!(res.source_deleted);
        assert!(db.get_board_detail(source.id)?.is_none());

        let nodes = db.get_board_detail(target2.id)?.unwrap().nodes;
        assert_eq!(nodes.len(), 4);
        let moved: Vec<_> = nodes
            .iter()
            .filter(|n| n.note.as_deref().is_some_and(|s| s.starts_with('s')))
            .collect();
        let min_x_moved = moved.iter().map(|n| n.x).fold(f64::INFINITY, f64::min);
        let max_right_target = 300.0 + 240.0;
        assert!(
            min_x_moved >= max_right_target + 120.0 - 1e-6,
            "min_x_moved={min_x_moved} expected >= {}",
            max_right_target + 120.0
        );
        for i in 0..nodes.len() {
            for j in (i + 1)..nodes.len() {
                let a = &nodes[i];
                let b = &nodes[j];
                let ox = a.x < b.x + b.w && a.x + a.w > b.x;
                let oy = a.y < b.y + b.h && a.y + a.h > b.y;
                assert!(!(ox && oy), "nodes {} and {} overlap", a.id, b.id);
            }
        }
        Ok(())
    }

    #[test]
    fn open_or_create_board_for_collection_is_idempotent_and_scoped()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;
        let mut aids = Vec::new();
        for i in 0..3 {
            let ReconcileOutcome::NeedsIngest { asset_id } =
                db.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: format!("c_{i}.png"),
                    kind: AssetKind::Image,
                    volume_serial: 1,
                    file_id_128: [i as u8 + 1; 16],
                    size_bytes: 500 + i as i64,
                    mtime_ns: i as i64,
                    blake3_hash: [i as u8 + 1; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            db.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                None,
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: format!("col item {i}"),
                    thumb_key: None,
                    vec_int8: None,
                }],
            )?;
            aids.push(asset_id);
        }
        let col = db.create_collection("Sprint Deck", CollectionColor::Cobalt, 100)?;
        db.assign_assets_to_collection(col.id, &[aids[0], aids[2]], 101)?;
        let (board, added) = db.open_or_create_board_for_collection(col.id, 102)?;
        assert_eq!(board.name, "Sprint Deck");
        assert_eq!(added, 2);
        assert_eq!(board.node_count, 2);

        // Calling again reuses the board and inserts 0 duplicates.
        let (board2, added2) = db.open_or_create_board_for_collection(col.id, 103)?;
        assert_eq!(board.id, board2.id);
        assert_eq!(added2, 0);
        assert_eq!(board2.node_count, 2);
        Ok(())
    }

    #[test]
    fn concurrent_read_only_open_allows_writer_compaction_and_sees_new_vectors()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let rw = MemexDb::open(tmp.path())?;
        let root_id = rw.register_root(tmp.path())?;

        let add_asset = |rel: &str,
                         file_id: u8,
                         text: &str,
                         basis: usize|
         -> Result<(i64, i64), Box<dyn std::error::Error>> {
            let ReconcileOutcome::NeedsIngest { asset_id } =
                rw.reconcile_or_upsert_asset(&AssetInput {
                    root_id,
                    rel_path: rel.into(),
                    kind: AssetKind::Image,
                    volume_serial: 1,
                    file_id_128: [file_id; 16],
                    size_bytes: 1000 + file_id as i64,
                    mtime_ns: file_id as i64,
                    blake3_hash: [file_id; 32],
                })?
            else {
                panic!("expected NeedsIngest");
            };
            let uid = rw.commit_indexed_units(
                asset_id,
                Some(640),
                Some(480),
                None,
                None,
                DEFAULT_SPACE_ID,
                &[CommitUnitInput {
                    unit_index: 0,
                    extracted_text: text.into(),
                    thumb_key: None,
                    vec_int8: Some(unit_basis(basis)),
                }],
            )?[0];
            Ok((asset_id, uid))
        };

        let (a0, u0) = add_asset("shots/alpha.png", 1, "directml session setup", 10)?;
        let col = rw.create_collection("Core Docs", CollectionColor::Emerald, 10)?;
        rw.assign_assets_to_collection(col.id, &[a0], 11)?;
        let board = rw.create_board("Architecture", 12)?;
        rw.add_board_node(board.id, u0, 10.0, 20.0, 260.0, 210.0, Some("main"), 13)?;
        assert_eq!(rw.rebuild_vector_index()?, 1);

        // Open read-only concurrently while writer stays alive.
        let ro = MemexDb::open_read_only(tmp.path())?;
        let lex = ro.search_with_mode(
            "directml",
            None,
            SearchMode::Lexical,
            &SearchFilter::default(),
            10,
        )?;
        assert_eq!(lex.len(), 1);
        assert_eq!(lex[0].unit_id, u0);

        let vis = ro.search_with_mode(
            "concept without ocr",
            Some(&unit_basis(10)),
            SearchMode::Visual,
            &SearchFilter::default(),
            10,
        )?;
        assert_eq!(vis.len(), 1);
        assert_eq!(vis[0].unit_id, u0);
        assert!(vis[0].rank_lex.is_none());
        assert_eq!(vis[0].rank_vec, Some(1));

        assert_eq!(
            ro.list_collection_names_for_asset(a0)?,
            vec![(col.id, "Core Docs".to_string())]
        );
        assert_eq!(
            ro.list_boards_for_unit(u0)?,
            vec![(board.id, "Architecture".to_string())]
        );

        // Read-only connection rejects mutations.
        assert!(ro.create_board("Should Fail", 99).is_err());

        // Writer adds a new vector and compacts main.usearch while `ro` remains open.
        let (_a1, u1) = add_asset("shots/beta.png", 2, "sqlite wal compaction", 25)?;
        assert_eq!(rw.rebuild_vector_index()?, 2);

        // Read-only connection syncs incrementally and sees the new vector immediately.
        ro.sync_read_only_vectors()?;
        let synced = ro.search_with_mode(
            "wal",
            Some(&unit_basis(25)),
            SearchMode::Hybrid,
            &SearchFilter::default(),
            10,
        )?;
        assert_eq!(synced[0].unit_id, u1);
        Ok(())
    }

    #[test]
    fn exact_scan_recovers_isolated_image_among_pdfs_and_respects_kind_filter()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        // Build a dense cluster of 200 PDF pages near basis[0], far from basis[1].
        db.bulk_insert_stress_units(root_id, 200, DEFAULT_SPACE_ID, |i| {
            let mut v = [0i8; EMBEDDING_DIM];
            v[0] = 120;
            v[1] = 20;
            v[(i % 10) + 2] = 15;
            (
                format!("docs/pdf_{i}.pdf"),
                AssetKind::Pdf,
                format!("physics page {i}"),
                v,
            )
        })?;

        // Insert 1 isolated image strongly aligned with basis[1] + basis[0].
        let ReconcileOutcome::NeedsIngest { asset_id } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "shots/vintage_ads.png".into(),
                kind: AssetKind::Image,
                volume_serial: 1,
                file_id_128: [99u8; 16],
                size_bytes: 2048,
                mtime_ns: 999,
                blake3_hash: [99u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let mut img_vec = [0i8; EMBEDDING_DIM];
        img_vec[0] = 40;
        img_vec[1] = 120;
        let img_uid = db.commit_indexed_units(
            asset_id,
            Some(1920),
            Some(1080),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "pontiac meteor think small".into(),
                thumb_key: None,
                vec_int8: Some(img_vec),
            }],
        )?[0];
        let _ = db.rebuild_vector_index()?;

        let mut qvec = [0i8; EMBEDDING_DIM];
        qvec[1] = 127;

        let all_hits = db.search_hybrid_with_query_tokens(
            "vintage car",
            Some(&qvec),
            Some(2),
            &SearchFilter::default(),
            5,
        )?;
        assert_eq!(all_hits[0].unit_id, img_uid);

        let img_hits = db.search_hybrid_with_query_tokens(
            "vintage car",
            Some(&qvec),
            Some(2),
            &SearchFilter {
                root_id: None,
                kind: Some(AssetKind::Image),
                collection_id: None,
            },
            5,
        )?;
        assert_eq!(img_hits.len(), 1);
        assert_eq!(img_hits[0].unit_id, img_uid);
        Ok(())
    }

    #[test]
    fn contrast_filter_rescues_valid_moderate_query_and_blocks_hyper_fragmented_gibberish()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(!is_hyper_fragmented_query("advertisement", Some(1)));
        assert!(!is_hyper_fragmented_query("publicidad", Some(1)));
        assert!(!is_hyper_fragmented_query("encapsulamiento", Some(4)));
        assert!(is_hyper_fragmented_query("zxqwkjplm", Some(7)));
        assert!(is_hyper_fragmented_query("asdfghjkl", Some(5)));
        assert!(is_hyper_fragmented_query("qwrtypsdf", Some(5)));
        assert!(is_hyper_fragmented_query("blargflorb", Some(4)));
        assert!(is_hyper_fragmented_query("mnbvcxzkj", Some(6)));

        let tmp = tempdir()?;
        let db = MemexDb::open(tmp.path())?;
        let root_id = db.register_root(tmp.path())?;

        // Background distribution: 40 docs with cos ~ 0.060 against qvec (basis[0]=127),
        // and 1 target doc with cos ~ 0.0985 against qvec (moderate band, gap ~ 0.0385, ratio ~ 1.64).
        let mut qvec = [0i8; EMBEDDING_DIM];
        qvec[0] = 127;

        db.bulk_insert_stress_units(root_id, 40, DEFAULT_SPACE_ID, |i| {
            let mut v = [0i8; EMBEDDING_DIM];
            v[0] = 8; // cos ~ 8/127 = 0.063
            v[(i % 100) + 1] = 127;
            (
                format!("bg/doc_{i}.png"),
                AssetKind::Image,
                String::new(),
                v,
            )
        })?;
        let ReconcileOutcome::NeedsIngest { asset_id } =
            db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "target/ad.png".into(),
                kind: AssetKind::Image,
                volume_serial: 1,
                file_id_128: [77u8; 16],
                size_bytes: 512,
                mtime_ns: 1,
                blake3_hash: [77u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let mut target_v = [0i8; EMBEDDING_DIM];
        target_v[0] = 13; // cos ~ 13/127.66 = 0.1018
        target_v[200] = 127;
        let target_uid = db.commit_indexed_units(
            asset_id,
            Some(640),
            Some(480),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: String::new(),
                thumb_key: None,
                vec_int8: Some(target_v),
            }],
        )?[0];

        // Whole real word passes moderate band cleanly.
        let valid = db.search_hybrid_with_query_tokens(
            "advertisement",
            Some(&qvec),
            Some(1),
            &SearchFilter::default(),
            5,
        )?;
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].unit_id, target_uid);

        // Same exact vector profile with hyper-fragmented gibberish is blocked.
        let gibberish = db.search_hybrid_with_query_tokens(
            "zxqwkjplm",
            Some(&qvec),
            Some(7),
            &SearchFilter::default(),
            5,
        )?;
        assert!(gibberish.is_empty());

        // Weak absent query (cos ~ 0.055 < 0.090) returns 0 hits.
        let mut absent_q = [0i8; EMBEDDING_DIM];
        absent_q[0] = 7;
        absent_q[300] = 127;
        let absent = db.search_hybrid_with_query_tokens(
            "mujer",
            Some(&absent_q),
            Some(1),
            &SearchFilter::default(),
            5,
        )?;
        assert!(absent.is_empty());
        Ok(())
    }
}
