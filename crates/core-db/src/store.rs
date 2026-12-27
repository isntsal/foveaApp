use crate::DbError;
use crate::schema::init_schema;
use crate::vector::VectorStore;
use memex_types::{
    AssetKind, BoardDetail, BoardNodeItem, BoardNodeLayoutUpdate, BoardSummary, EMBEDDING_DIM,
    SearchFilter, SearchHit, UnitDetail, WatchedRootInfo,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_SPACE_ID: &str = "siglip2-b-p16-256-fp16-v1";
const RRF_K: f64 = 60.0;
const BRANCH_LIMIT: usize = 100;
const STRONG_TEXT_VEC_COS: f32 = 0.110;
const MODERATE_TEXT_VEC_COS: f32 = 0.080;
const MIN_TEXT_VEC_TAIL_RATIO: f32 = 1.35;
const TEXT_VEC_REL_RATIO: f32 = 0.80;
const MIN_IMG_VEC_COS: f32 = 0.30;
const IMG_VEC_REL_RATIO: f32 = 0.72;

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

pub struct MemexDb {
    data_dir: PathBuf,
    conn: Connection,
    vector_store: VectorStore,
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
        };
        db.hydrate_missing_vectors()?;
        Ok(db)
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
             JOIN assets a ON a.id = u.asset_id
             WHERE a.missing_since_ms IS NULL",
        );
        if filter.root_id.is_some() {
            sql.push_str(" AND a.root_id = ?1");
        }
        if filter.kind.is_some() {
            let idx = if filter.root_id.is_some() { 2 } else { 1 };
            sql.push_str(&format!(" AND a.kind = ?{idx}"));
        }
        sql.push_str(&format!(
            " ORDER BY a.mtime_ns DESC, u.id DESC LIMIT {limit}"
        ));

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

        let hits = match (filter.root_id, filter.kind) {
            (None, None) => stmt
                .query_map([], map_hit)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            (Some(rid), None) => stmt
                .query_map(params![rid], map_hit)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            (None, Some(k)) => stmt
                .query_map(params![kind_to_str(k)], map_hit)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            (Some(rid), Some(k)) => stmt
                .query_map(params![rid, kind_to_str(k)], map_hit)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(hits)
    }

    pub fn get_unit_detail(&self, unit_id: i64) -> Result<Option<UnitDetail>, DbError> {
        self.conn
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
                    })
                },
            )
            .optional()
            .map_err(DbError::from)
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

    /// Hybrid retrieval: BM25 (`units_fts`) + HNSW (`usearch` mmap+delta) merged via RRF (`k = 60`).
    pub fn search_hybrid(
        &self,
        query_text: &str,
        query_vec_i8: Option<&[i8; EMBEDDING_DIM]>,
        filter: &SearchFilter,
        limit: usize,
    ) -> Result<Vec<SearchHit>, DbError> {
        let lex_hits = self.lexical_search(query_text, filter)?;
        let trimmed_q = query_text.trim();
        let allow_vec = trimmed_q.is_empty() || trimmed_q.chars().any(|c| c.is_alphabetic());
        let raw_vec_hits = if allow_vec {
            if let Some(qvec) = query_vec_i8 {
                self.vector_store.search(qvec, BRANCH_LIMIT, None)?
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // Pre-filter vector candidates by active root/kind filter so similarity
        // cutoffs are computed relative to the user's selected tab.
        let mut eligible_vec_hits: Vec<(i64, f32)> = Vec::with_capacity(raw_vec_hits.len());
        if !raw_vec_hits.is_empty() {
            let mut check_stmt = self.conn.prepare_cached(
                "SELECT a.root_id, a.kind
                 FROM units u
                 JOIN assets a ON a.id = u.asset_id
                 WHERE u.id = ?1 AND a.missing_since_ms IS NULL",
            )?;
            for (uid_u64, dist) in raw_vec_hits {
                let uid = uid_u64 as i64;
                let meta: Option<(i64, String)> = check_stmt
                    .query_row(params![uid], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                let Some((rid, kind_s)) = meta else {
                    continue;
                };
                if let Some(want_root) = filter.root_id
                    && rid != want_root
                {
                    continue;
                }
                if let Some(want_kind) = filter.kind
                    && str_to_kind(&kind_s) != want_kind
                {
                    continue;
                }
                let cos_sim = 1.0 - dist;
                eligible_vec_hits.push((uid, cos_sim));
            }
        }

        // Apply calibrated semantic similarity + statistical contrast filter so
        // keyboard mash / unrelated Spanish or English phrases return 0 vector noise.
        let vec_hits: Vec<(i64, f32)> = if let Some(&(_, best_cos)) = eligible_vec_hits.first() {
            if query_text.trim().is_empty() {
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
                let passes_signal = if best_cos >= STRONG_TEXT_VEC_COS {
                    true
                } else if n >= 4 && best_cos >= MODERATE_TEXT_VEC_COS {
                    // Scale-invariant contrast: compare top score against the median of the
                    // top-K branch (index n/2, capped at 49). Works identically at 14 or 100k items.
                    let tail_idx = (n / 2).min(49);
                    let tail_cos = eligible_vec_hits[tail_idx].1.max(0.001);
                    (best_cos / tail_cos) >= MIN_TEXT_VEC_TAIL_RATIO
                } else {
                    false
                };

                if !passes_signal {
                    Vec::new()
                } else {
                    let floor = if best_cos >= STRONG_TEXT_VEC_COS {
                        MODERATE_TEXT_VEC_COS
                    } else {
                        MODERATE_TEXT_VEC_COS * 0.9
                    };
                    let cutoff = floor.max(best_cos * TEXT_VEC_REL_RATIO);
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
}
