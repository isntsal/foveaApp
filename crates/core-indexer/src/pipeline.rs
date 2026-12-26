use crate::IndexerError;
use crate::ntfs::{blake3_hex, open_shared_readonly};
use crate::worker_client::WorkerClient;
use core_db::store::DEFAULT_SPACE_ID;
use core_db::{CommitUnitInput, MemexDb};
use memex_types::{AssetKind, EMBEDDING_DIM, WorkerRequest, WorkerResponse};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const BOUNDED_BATCH_CAPACITY: usize = 4;

#[derive(Debug, Default, Clone)]
pub struct DrainStats {
    pub text_indexed: usize,
    pub images_indexed: usize,
    pub pdfs_indexed: usize,
    pub failed: usize,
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
        let cache_str = cache_dir.to_string_lossy().to_string();

        for job in jobs {
            let full_path = PathBuf::from(&job.root_path).join(job.rel_path.replace('/', "\\"));
            let thumb_key = blake3_hex(&job.blake3_hash);

            let res: Result<(), IndexerError> = match job.kind {
                AssetKind::Text => {
                    let mut f = open_shared_readonly(&full_path)?;
                    let mut bytes = Vec::new();
                    f.read_to_end(&mut bytes)?;
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    db.commit_indexed_units(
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
                    )?;
                    stats.text_indexed += 1;
                    Ok(())
                }
                AssetKind::Image => {
                    let resp = worker.send(&WorkerRequest::IndexImage {
                        path: full_path.to_string_lossy().to_string(),
                        cache_dir: cache_str.clone(),
                        thumb_key: thumb_key.clone(),
                    })?;
                    if let WorkerResponse::ImageIndexed {
                        width,
                        height,
                        dominant_rgb,
                        extracted_text,
                        vec_int8,
                    } = resp
                    {
                        let vec_arr = vec_i8_from_slice(&vec_int8)?;
                        db.commit_indexed_units(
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
                                vec_int8: Some(vec_arr),
                            }],
                        )?;
                        stats.images_indexed += 1;
                    }
                    Ok(())
                }
                AssetKind::Pdf => {
                    let resp = worker.send(&WorkerRequest::IndexPdf {
                        path: full_path.to_string_lossy().to_string(),
                        cache_dir: cache_str.clone(),
                        blake3_hex: thumb_key,
                    })?;
                    if let WorkerResponse::PdfIndexed {
                        page_count,
                        dominant_rgb,
                        units,
                    } = resp
                    {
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
                        db.commit_indexed_units(
                            job.asset_id,
                            None,
                            None,
                            Some(page_count),
                            dominant_rgb,
                            DEFAULT_SPACE_ID,
                            &commit_units,
                        )?;
                        stats.pdfs_indexed += 1;
                    }
                    Ok(())
                }
            };

            if let Err(err) = res {
                stats.failed += 1;
                let _ = db.mark_job_failed(job.asset_id, now_ms + 2_000, &err.to_string());
            }
        }
    }
    Ok(stats)
}
