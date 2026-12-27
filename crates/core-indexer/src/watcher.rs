use crate::IndexerError;
use crate::ntfs::{classify_kind, read_file_identity_with_retry};
use core_db::{AssetInput, MemexDb, ReconcileOutcome};
use notify::{EventKind, RecursiveMode};
use notify_debouncer_full::{DebouncedEvent, Debouncer, RecommendedCache, new_debouncer};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub const TOMBSTONE_WINDOW_MS: i64 = 4_000;
pub const DEBOUNCE_DURATION_MS: u64 = 500;

fn normalize_rel(root: &Path, full: &Path) -> Option<String> {
    let rel = full.strip_prefix(root).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

fn should_skip_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git"
            | "node_modules"
            | "target"
            | ".venv"
            | "venv"
            | "__pycache__"
            | "$recycle.bin"
            | "system volume information"
            | ".hg"
            | ".svn"
    )
}

pub fn collect_supported_files_in_dir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_supported_files(dir, &mut out);
    out
}

fn collect_supported_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !should_skip_dir(&path) {
                collect_supported_files(&path, out);
            }
        } else if path.is_file() && classify_kind(&path).is_some() {
            out.push(path);
        }
    }
}

/// Reconcile a single supported file under `root_path` in-place (Zero-Lock-In).
/// Returns `Ok(None)` if the file extension is unsupported or outside `root_path`.
pub fn reconcile_single_file(
    db: &MemexDb,
    root_id: i64,
    root_path: &Path,
    full_path: &Path,
) -> Result<Option<ReconcileOutcome>, IndexerError> {
    if !full_path.is_file() {
        return Ok(None);
    }
    let Some(kind) = classify_kind(full_path) else {
        return Ok(None);
    };
    let Some(rel_path) = normalize_rel(root_path, full_path) else {
        return Ok(None);
    };
    let id = read_file_identity_with_retry(full_path)?;
    let outcome = db.reconcile_or_upsert_asset(&AssetInput {
        root_id,
        rel_path,
        kind,
        volume_serial: id.volume_serial,
        file_id_128: id.file_id_128,
        size_bytes: id.size_bytes,
        mtime_ns: id.mtime_ns,
        blake3_hash: id.blake3_hash,
    })?;
    Ok(Some(outcome))
}

/// Full differential scan used at initial root attach and whenever NTFS emits `need_rescan()`.
pub fn reconcile_directory_diff(
    db: &MemexDb,
    root_id: i64,
    root_path: &Path,
    now_ms: i64,
) -> Result<(usize, usize, usize), IndexerError> {
    let mut files = Vec::new();
    collect_supported_files(root_path, &mut files);

    let mut seen_rel = HashSet::with_capacity(files.len());
    let mut unchanged = 0usize;
    let mut reconciled = 0usize;
    let mut needs_ingest = 0usize;

    for full in files {
        let Some(kind) = classify_kind(&full) else {
            continue;
        };
        let Some(rel_path) = normalize_rel(root_path, &full) else {
            continue;
        };
        seen_rel.insert(rel_path.clone());

        let Ok(id) = read_file_identity_with_retry(&full) else {
            continue;
        };
        let outcome = db.reconcile_or_upsert_asset(&AssetInput {
            root_id,
            rel_path,
            kind,
            volume_serial: id.volume_serial,
            file_id_128: id.file_id_128,
            size_bytes: id.size_bytes,
            mtime_ns: id.mtime_ns,
            blake3_hash: id.blake3_hash,
        })?;
        match outcome {
            ReconcileOutcome::Unchanged { .. } => unchanged += 1,
            ReconcileOutcome::ReconciledMove { .. } => reconciled += 1,
            ReconcileOutcome::NeedsIngest { .. } => needs_ingest += 1,
        }
    }

    // Only run the missing-file differential when the root directory itself is reachable
    // so an unplugged external drive never wipes the user's index.
    if root_path.is_dir() {
        for db_rel in db.list_active_rel_paths_for_root(root_id)? {
            if !seen_rel.contains(&db_rel) {
                let _ = db.mark_missing(root_id, &db_rel, now_ms)?;
            }
        }
    }

    // Purge only tombstones strictly older than window.
    let _ = db.purge_expired_tombstones(now_ms - TOMBSTONE_WINDOW_MS)?;
    Ok((unchanged, reconciled, needs_ingest))
}

pub fn apply_debounced_events(
    db: &MemexDb,
    root_id: i64,
    root_path: &Path,
    events: &[DebouncedEvent],
    now_ms: i64,
) -> Result<(usize, usize, usize), IndexerError> {
    if events.iter().any(|ev| ev.event.need_rescan()) {
        return reconcile_directory_diff(db, root_id, root_path, now_ms);
    }

    let mut unchanged = 0usize;
    let mut reconciled = 0usize;
    let mut needs_ingest = 0usize;

    // Pass 1: mark removed / missing paths as tombstones BEFORE reconciling additions/renames.
    for ev in events {
        if matches!(ev.event.kind, EventKind::Remove(_) | EventKind::Modify(_)) {
            for p in &ev.event.paths {
                if !p.exists()
                    && let Some(rel) = normalize_rel(root_path, p)
                {
                    let _ = db.mark_missing(root_id, &rel, now_ms)?;
                }
            }
        }
    }

    // Pass 2: reconcile every existing path (moves/renames hit FileID or tombstoned BLAKE3).
    let mut processed = HashSet::new();
    for ev in events {
        for p in &ev.event.paths {
            if !p.is_file() || !processed.insert(p.clone()) {
                continue;
            }
            let Some(kind) = classify_kind(p) else {
                continue;
            };
            let Some(rel_path) = normalize_rel(root_path, p) else {
                continue;
            };
            let id = read_file_identity_with_retry(p)?;
            let outcome = db.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path,
                kind,
                volume_serial: id.volume_serial,
                file_id_128: id.file_id_128,
                size_bytes: id.size_bytes,
                mtime_ns: id.mtime_ns,
                blake3_hash: id.blake3_hash,
            })?;
            match outcome {
                ReconcileOutcome::Unchanged { .. } => unchanged += 1,
                ReconcileOutcome::ReconciledMove { .. } => reconciled += 1,
                ReconcileOutcome::NeedsIngest { .. } => needs_ingest += 1,
            }
        }
    }

    let _ = db.purge_expired_tombstones(now_ms - TOMBSTONE_WINDOW_MS)?;
    Ok((unchanged, reconciled, needs_ingest))
}

pub fn start_watcher(
    root_path: &Path,
) -> Result<
    (
        Debouncer<notify::RecommendedWatcher, RecommendedCache>,
        mpsc::Receiver<notify_debouncer_full::DebounceEventResult>,
    ),
    IndexerError,
> {
    let (tx, rx) = mpsc::channel();
    let mut debouncer = new_debouncer(
        Duration::from_millis(DEBOUNCE_DURATION_MS),
        None,
        move |res| {
            let _ = tx.send(res);
        },
    )
    .map_err(|e| IndexerError::Watch(e.to_string()))?;

    debouncer
        .watch(root_path, RecursiveMode::Recursive)
        .map_err(|e| IndexerError::Watch(e.to_string()))?;
    Ok((debouncer, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn collector_skips_noisy_dirs_and_single_file_reconcile_is_targeted()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let data = tmp.path().join("data");
        let docs = tmp.path().join("docs");
        fs::create_dir_all(docs.join("node_modules"))?;
        fs::create_dir_all(docs.join(".git"))?;
        fs::create_dir_all(docs.join("notes"))?;

        let keep_a = docs.join("notes").join("a.md");
        let keep_b = docs.join("notes").join("b.md");
        fs::write(&keep_a, b"alpha")?;
        fs::write(&keep_b, b"beta")?;
        fs::write(docs.join("node_modules").join("ignored.js"), b"x")?;
        fs::write(docs.join(".git").join("ignored.txt"), b"y")?;

        let collected = collect_supported_files_in_dir(&docs);
        assert_eq!(collected.len(), 2);

        let db = MemexDb::open(&data)?;
        let root_id = db.register_file_root(&docs.join("notes"))?;
        let out = reconcile_single_file(&db, root_id, &docs.join("notes"), &keep_a)?;
        assert!(matches!(out, Some(ReconcileOutcome::NeedsIngest { .. })));

        // Only `a.md` was registered; sibling `b.md` was NOT auto-ingested.
        let (total_assets, _, pending) = db.stats_counts()?;
        assert_eq!(total_assets, 1);
        assert_eq!(pending, 1);
        Ok(())
    }

    #[test]
    fn reconcile_directory_diff_marks_offline_deleted_files_missing()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let data = tmp.path().join("data");
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs)?;
        let f1 = docs.join("keep.md");
        let f2 = docs.join("gone.md");
        fs::write(&f1, b"keep")?;
        fs::write(&f2, b"gone")?;

        let db = MemexDb::open(&data)?;
        let root_id = db.register_root(&docs)?;
        let (_, _, queued) = reconcile_directory_diff(&db, root_id, &docs, 10_000)?;
        assert_eq!(queued, 2);

        fs::remove_file(&f2)?;
        let _ = reconcile_directory_diff(&db, root_id, &docs, 20_000)?;
        let active = db.list_active_rel_paths_for_root(root_id)?;
        assert_eq!(active, vec!["keep.md".to_string()]);
        let (total_assets, _, _) = db.stats_counts()?;
        assert_eq!(total_assets, 1);
        Ok(())
    }
}
