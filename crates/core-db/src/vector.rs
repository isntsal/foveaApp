use crate::DbError;
use memex_types::EMBEDDING_DIM;
use roaring::RoaringTreemap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use usearch::{Index, IndexOptions, MetricKind, ScalarKind};

pub const DELTA_COMPACT_THRESHOLD: usize = 2000;
const INITIAL_DELTA_CAPACITY: usize = 2048;

fn default_options() -> IndexOptions {
    IndexOptions {
        dimensions: EMBEDDING_DIM,
        metric: MetricKind::Cos,
        quantization: ScalarKind::I8,
        connectivity: 16,
        expansion_add: 128,
        expansion_search: 64,
        multi: false,
    }
}

fn new_index(capacity: usize) -> Result<Index, DbError> {
    let idx = Index::new(&default_options()).map_err(|e| DbError::Usearch(e.to_string()))?;
    idx.reserve(capacity.max(16))
        .map_err(|e| DbError::Usearch(e.to_string()))?;
    Ok(idx)
}

struct VectorInner {
    base_view: Option<Index>,
    delta: Index,
    delta_keys: RoaringTreemap,
    deleted_keys: RoaringTreemap,
    delta_capacity: usize,
}

/// Read-only `mmap` (`Index::view`) base + mutable RAM delta (<= 2,000 items)
/// + roaring deleted-key bitset.
///
/// Compaction drops the Windows `MapViewOfFile` handle under the write lock
/// before atomically renaming `main.usearch.next`.
pub struct VectorStore {
    main_path: PathBuf,
    inner: RwLock<VectorInner>,
}

impl VectorStore {
    pub fn open(main_path: impl Into<PathBuf>) -> Result<Self, DbError> {
        let main_path = main_path.into();
        let base_view = if main_path.exists() {
            let idx =
                Index::new(&default_options()).map_err(|e| DbError::Usearch(e.to_string()))?;
            let path_str = main_path.to_str().ok_or_else(|| {
                DbError::Integrity(format!("non-UTF8 index path: {}", main_path.display()))
            })?;
            idx.view(path_str)
                .map_err(|e| DbError::Usearch(e.to_string()))?;
            Some(idx)
        } else {
            None
        };

        let delta = new_index(INITIAL_DELTA_CAPACITY)?;
        Ok(Self {
            main_path,
            inner: RwLock::new(VectorInner {
                base_view,
                delta,
                delta_keys: RoaringTreemap::new(),
                deleted_keys: RoaringTreemap::new(),
                delta_capacity: INITIAL_DELTA_CAPACITY,
            }),
        })
    }

    pub fn main_path(&self) -> &Path {
        &self.main_path
    }

    /// Add or overwrite a vector in the in-memory delta index.
    /// Returns `true` when delta reaches the compaction threshold (`>= 2,000`).
    pub fn add(&self, unit_id: u64, vec_i8: &[i8; EMBEDDING_DIM]) -> Result<bool, DbError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;

        if guard.delta.contains(unit_id) {
            let _ = guard.delta.remove(unit_id);
        }
        if guard.delta.size() >= guard.delta_capacity {
            let new_cap = guard.delta_capacity * 2;
            guard
                .delta
                .reserve(new_cap)
                .map_err(|e| DbError::Usearch(e.to_string()))?;
            guard.delta_capacity = new_cap;
        }
        guard
            .delta
            .add(unit_id, vec_i8)
            .map_err(|e| DbError::Usearch(e.to_string()))?;
        guard.delta_keys.insert(unit_id);
        guard.deleted_keys.remove(unit_id);
        Ok(guard.delta_keys.len() >= DELTA_COMPACT_THRESHOLD as u64)
    }

    pub fn mark_deleted(&self, unit_id: u64) -> Result<(), DbError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        guard.deleted_keys.insert(unit_id);
        Ok(())
    }

    pub fn unmark_deleted(&self, unit_id: u64) -> Result<(), DbError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        guard.deleted_keys.remove(unit_id);
        Ok(())
    }

    pub fn delta_len(&self) -> Result<usize, DbError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        Ok(guard.delta_keys.len() as usize)
    }

    pub fn base_len(&self) -> Result<usize, DbError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        Ok(guard.base_view.as_ref().map_or(0, Index::size))
    }

    pub fn contains_in_base(&self, unit_id: u64) -> Result<bool, DbError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        Ok(guard
            .base_view
            .as_ref()
            .is_some_and(|base| base.contains(unit_id)))
    }

    pub fn search(
        &self,
        query_i8: &[i8; EMBEDDING_DIM],
        k: usize,
        filter: Option<&dyn Fn(u64) -> bool>,
    ) -> Result<Vec<(u64, f32)>, DbError> {
        if k == 0 {
            return Ok(Vec::new());
        }
        let guard = self
            .inner
            .read()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;

        let mut merged: Vec<(u64, f32)> = Vec::with_capacity(k * 2);

        if let Some(base) = &guard.base_view
            && base.size() > 0
        {
            let matches = if guard.deleted_keys.is_empty()
                && guard.delta_keys.is_empty()
                && filter.is_none()
            {
                base.search(query_i8, k)
            } else {
                base.filtered_search(query_i8, k, |key| {
                    if guard.deleted_keys.contains(key) || guard.delta_keys.contains(key) {
                        return false;
                    }
                    filter.is_none_or(|f| f(key))
                })
            }
            .map_err(|e| DbError::Usearch(e.to_string()))?;
            for (key, dist) in matches.keys.into_iter().zip(matches.distances) {
                merged.push((key, dist));
            }
        }

        if guard.delta.size() > 0 {
            let matches = if guard.deleted_keys.is_empty() && filter.is_none() {
                guard.delta.search(query_i8, k)
            } else {
                guard.delta.filtered_search(query_i8, k, |key| {
                    if guard.deleted_keys.contains(key) {
                        return false;
                    }
                    filter.is_none_or(|f| f(key))
                })
            }
            .map_err(|e| DbError::Usearch(e.to_string()))?;
            for (key, dist) in matches.keys.into_iter().zip(matches.distances) {
                merged.push((key, dist));
            }
        }

        merged.sort_by(|a, b| a.1.total_cmp(&b.1));
        merged.truncate(k);
        Ok(merged)
    }

    /// Build `main.usearch.next` offline without blocking readers, then briefly
    /// drop the Windows `MapViewOfFile` handle, rename atomically, and reopen `view()`.
    pub fn compact_from_pairs(&self, pairs: &[(u64, [i8; EMBEDDING_DIM])]) -> Result<(), DbError> {
        if let Some(parent) = self.main_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let next_path = self.main_path.with_extension("usearch.next");
        if next_path.exists() {
            let _ = fs::remove_file(&next_path);
        }

        if !pairs.is_empty() {
            let next_idx = new_index(pairs.len())?;
            for (key, vec_i8) in pairs {
                next_idx
                    .add(*key, vec_i8)
                    .map_err(|e| DbError::Usearch(e.to_string()))?;
            }
            let next_str = next_path.to_str().ok_or_else(|| {
                DbError::Integrity(format!("non-UTF8 temp index path: {}", next_path.display()))
            })?;
            next_idx
                .save(next_str)
                .map_err(|e| DbError::Usearch(e.to_string()))?;
            drop(next_idx);
        }

        let mut guard = self
            .inner
            .write()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        // Release Windows MapViewOfFile handle before replacing the file.
        guard.base_view = None;

        if pairs.is_empty() {
            if self.main_path.exists() {
                fs::remove_file(&self.main_path)?;
            }
        } else {
            fs::rename(&next_path, &self.main_path)?;
            let idx =
                Index::new(&default_options()).map_err(|e| DbError::Usearch(e.to_string()))?;
            let path_str = self.main_path.to_str().ok_or_else(|| {
                DbError::Integrity(format!("non-UTF8 index path: {}", self.main_path.display()))
            })?;
            idx.view(path_str)
                .map_err(|e| DbError::Usearch(e.to_string()))?;
            guard.base_view = Some(idx);
        }

        guard.delta = new_index(INITIAL_DELTA_CAPACITY)?;
        guard.delta_keys.clear();
        guard.deleted_keys.clear();
        guard.delta_capacity = INITIAL_DELTA_CAPACITY;
        Ok(())
    }

    pub fn close_view(&self) -> Result<(), DbError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| DbError::Integrity("vector store lock poisoned".into()))?;
        guard.base_view = None;
        Ok(())
    }
}
