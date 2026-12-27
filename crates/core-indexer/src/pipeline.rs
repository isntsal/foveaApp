use crate::IndexerError;
use crate::ntfs::{blake3_hex, open_shared_readonly_with_retry};
use crate::worker_client::WorkerClient;
use core_db::store::DEFAULT_SPACE_ID;
use core_db::{CommitUnitInput, MemexDb, PendingJob};
use memex_types::{AssetKind, EMBEDDING_DIM, WorkerRequest, WorkerResponse};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const BOUNDED_BATCH_CAPACITY: usize = 4;
pub const MAX_TEXT_INDEX_BYTES: u64 = 256 * 1024;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

fn utf8_seq_len(lead: u8) -> Option<usize> {
    if lead < 0x80 {
        Some(1)
    } else if (0xC0..0xE0).contains(&lead) {
        Some(2)
    } else if (0xE0..0xF0).contains(&lead) {
        Some(3)
    } else if (0xF0..0xF8).contains(&lead) {
        Some(4)
    } else {
        None
    }
}

fn truncate_incomplete_utf8_tail(bytes: &mut Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    let mut cont = 0usize;
    while cont < 3 && cont < bytes.len() && (bytes[bytes.len() - 1 - cont] & 0xC0) == 0x80 {
        cont += 1;
    }
    let Some(lead_idx) = bytes.len().checked_sub(cont + 1) else {
        return;
    };
    if let Some(expected) = utf8_seq_len(bytes[lead_idx])
        && expected > cont + 1
    {
        bytes.truncate(lead_idx);
    }
}

/// Read up to `MAX_TEXT_INDEX_BYTES` of a text/code asset without loading huge dumps
/// into `tauri-app.exe`. Returns an empty string for disguised binaries containing NUL.
pub fn read_bounded_utf8_text(path: &Path) -> Result<String, IndexerError> {
    let f = open_shared_readonly_with_retry(path)?;
    let mut bytes = Vec::new();
    f.take(MAX_TEXT_INDEX_BYTES + 1).read_to_end(&mut bytes)?;
    let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
    if bytes[..sniff_len].contains(&0) {
        return Ok(String::new());
    }
    if (bytes.len() as u64) > MAX_TEXT_INDEX_BYTES {
        bytes.truncate(MAX_TEXT_INDEX_BYTES as usize);
        truncate_incomplete_utf8_tail(&mut bytes);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Debug, Default, Clone)]
pub struct DrainStats {
    pub text_indexed: usize,
    pub images_indexed: usize,
    pub pdfs_indexed: usize,
    pub failed: usize,
}

#[derive(Debug, Clone)]
pub enum ProcessedJob {
    Text {
        text: String,
    },
    Image {
        width: u32,
        height: u32,
        dominant_rgb: u32,
        extracted_text: String,
        thumb_key: String,
        vec_int8: [i8; EMBEDDING_DIM],
    },
    Pdf {
        page_count: u32,
        dominant_rgb: Option<u32>,
        units: Vec<CommitUnitInput>,
    },
}

fn vec_i8_from_slice(v: &[i8]) -> Result<[i8; EMBEDDING_DIM], IndexerError> {
    if v.len() != EMBEDDING_DIM {
        return Err(IndexerError::Worker(format!(
            "expected {EMBEDDING_DIM} i8 values, got {}",
            v.len()
        )));
    }
    let mut out = [0i8; EMBEDDING_DIM];
    out.copy_from_slice(v);
    Ok(out)
}

/// Run the CPU/GPU extraction for a single job WITHOUT holding any SQLite lock.
pub fn execute_job(
    job: &PendingJob,
    cache_dir: &Path,
    worker: &mut WorkerClient,
) -> Result<ProcessedJob, IndexerError> {
    let full_path = PathBuf::from(&job.root_path).join(job.rel_path.replace('/', "\\"));
    let thumb_key = blake3_hex(&job.blake3_hash);
    let cache_str = cache_dir.to_string_lossy().to_string();

    match job.kind {
        AssetKind::Text => {
            let text = read_bounded_utf8_text(&full_path)?;
            Ok(ProcessedJob::Text { text })
        }
        AssetKind::Image => {
            let resp = worker.send(&WorkerRequest::IndexImage {
                path: full_path.to_string_lossy().to_string(),
                cache_dir: cache_str,
                thumb_key: thumb_key.clone(),
            })?;
            match resp {
                WorkerResponse::ImageIndexed {
                    width,
                    height,
                    dominant_rgb,
                    extracted_text,
                    vec_int8,
                } => Ok(ProcessedJob::Image {
                    width,
                    height,
                    dominant_rgb,
                    extracted_text,
                    thumb_key,
                    vec_int8: vec_i8_from_slice(&vec_int8)?,
                }),
                other => Err(IndexerError::Worker(format!(
                    "unexpected worker response for image job: {other:?}"
                ))),
            }
        }
        AssetKind::Pdf => {
            let resp = worker.send(&WorkerRequest::IndexPdf {
                path: full_path.to_string_lossy().to_string(),
                cache_dir: cache_str,
                blake3_hex: thumb_key,
            })?;
            match resp {
                WorkerResponse::PdfIndexed {
                    page_count,
                    dominant_rgb,
                    units,
                } => {
                    let mut commit_units = Vec::with_capacity(units.len());
                    for u in units {
                        let vec_arr = match u.vec_int8 {
                            Some(v) => Some(vec_i8_from_slice(&v)?),
                            None => None,
                        };
                        commit_units.push(CommitUnitInput {
                            unit_index: u.unit_index,
                            extracted_text: u.extracted_text,
                            thumb_key: u.thumb_key,
                            vec_int8: vec_arr,
                        });
                    }
                    Ok(ProcessedJob::Pdf {
                        page_count,
                        dominant_rgb,
                        units: commit_units,
                    })
                }
                other => Err(IndexerError::Worker(format!(
                    "unexpected worker response for pdf job: {other:?}"
                ))),
            }
        }
    }
}

/// Commit a previously executed job into SQLite + usearch in one short transaction.
pub fn commit_processed_job(
    db: &MemexDb,
    job: &PendingJob,
    processed: ProcessedJob,
) -> Result<Vec<i64>, IndexerError> {
    let unit_ids = match processed {
        ProcessedJob::Text { text } => db.commit_indexed_units(
            job.asset_id,
            None,
            None,
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: text,
                thumb_key: None,
                vec_int8: None,
            }],
        )?,
        ProcessedJob::Image {
            width,
            height,
            dominant_rgb,
            extracted_text,
            thumb_key,
            vec_int8,
        } => db.commit_indexed_units(
            job.asset_id,
            Some(width),
            Some(height),
            None,
            Some(dominant_rgb),
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text,
                thumb_key: Some(thumb_key),
                vec_int8: Some(vec_int8),
            }],
        )?,
        ProcessedJob::Pdf {
            page_count,
            dominant_rgb,
            units,
        } => db.commit_indexed_units(
            job.asset_id,
            None,
            None,
            Some(page_count),
            dominant_rgb,
            DEFAULT_SPACE_ID,
            &units,
        )?,
    };
    Ok(unit_ids)
}

/// Drain SQLite `ingest_jobs` in bounded batches (`<= 4`). Text files run directly
/// in Rust (0 GPU); images and PDFs go through disposable `memex-worker.exe`.
pub fn drain_pending_jobs(
    db: &MemexDb,
    cache_dir: &Path,
    worker: &mut WorkerClient,
    now_ms: i64,
) -> Result<DrainStats, IndexerError> {
    let mut stats = DrainStats::default();
    loop {
        let jobs = db.pending_jobs(BOUNDED_BATCH_CAPACITY, now_ms)?;
        if jobs.is_empty() {
            break;
        }

        for job in jobs {
            let kind = job.kind;
            match execute_job(&job, cache_dir, worker)
                .and_then(|processed| commit_processed_job(db, &job, processed))
            {
                Ok(_) => match kind {
                    AssetKind::Text => stats.text_indexed += 1,
                    AssetKind::Image => stats.images_indexed += 1,
                    AssetKind::Pdf => stats.pdfs_indexed += 1,
                },
                Err(err) => {
                    stats.failed += 1;
                    let _ = db.mark_job_failed(job.asset_id, now_ms + 2_000, &err.to_string());
                }
            }
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn bounded_text_truncates_on_utf8_boundary_and_skips_binary()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let utf8_path = tmp.path().join("huge.sql");
        // Prefix 256 KiB - 1 ASCII byte + 2-byte 'á' + trailing text so the cap splits 'á'.
        let mut payload = vec![b'a'; (MAX_TEXT_INDEX_BYTES as usize) - 1];
        payload.extend_from_slice("áñ trailing dump bytes".as_bytes());
        payload.extend(std::iter::repeat_n(b'z', 64 * 1024));
        fs::write(&utf8_path, &payload)?;

        let out = read_bounded_utf8_text(&utf8_path)?;
        assert!(out.len() <= MAX_TEXT_INDEX_BYTES as usize);
        assert_eq!(out.len(), (MAX_TEXT_INDEX_BYTES as usize) - 1);
        assert!(!out.contains('\u{FFFD}'));

        let bin_path = tmp.path().join("fake.txt");
        let mut bin = vec![b'x'; 128];
        bin[42] = 0;
        fs::write(&bin_path, &bin)?;
        assert!(read_bounded_utf8_text(&bin_path)?.is_empty());
        Ok(())
    }
}
