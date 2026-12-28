use crate::IndexerError;
use memex_types::{
    ModelDownloadProgress, ModelFileStatus, ModelManifest, ModelManifestArtifact, ModelSetupStatus,
};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const DEFAULT_MANIFEST_URL: &str = "https://models.usefovea.app/models.json";
const CHUNK_SIZE: usize = 64 * 1024;

pub fn sha256_file(path: &Path) -> Result<String, IndexerError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn default_expected_artifacts() -> Vec<ModelManifestArtifact> {
    vec![
        ModelManifestArtifact {
            id: "text_model".into(),
            filename: "text_model_pruned_int8.onnx".into(),
            relative_url: "text_model_pruned_int8.onnx".into(),
            size_bytes: 178_806_343,
            sha256: "9c1e608ad62a090820b34c0e10cb5a5aabe5851e56de57c52b8b52a58e5a9f7e".into(),
            required: true,
            role: "Distilled EN/ES text encoder (Phase 5A INT8 selective, 64.5k)".into(),
        },
        ModelManifestArtifact {
            id: "tokenizer".into(),
            filename: "tokenizer_pruned.json".into(),
            relative_url: "tokenizer_pruned.json".into(),
            size_bytes: 4_244_562,
            sha256: "25e8dc9c183adbe81fc79a8961a00e893d258ef72056152fa59861fe0caf565a".into(),
            required: true,
            role: "Spanish-preserving BPE tokenizer (64,454 tokens)".into(),
        },
        ModelManifestArtifact {
            id: "vision_model".into(),
            filename: "vision_model_fp16.onnx".into(),
            relative_url: "vision_model_fp16.onnx".into(),
            size_bytes: 186_131_676,
            sha256: "fe9ad8020a6d3d98d394c9be8f07064066135fc2f87ec11692de0b677c0ac4db".into(),
            required: true,
            role: "Visual encoder FP16 (frozen v1 space, 0 re-indexing)".into(),
        },
        ModelManifestArtifact {
            id: "ocr_det".into(),
            filename: "pp-ocrv6_small_det.onnx".into(),
            relative_url: "pp-ocrv6_small_det.onnx".into(),
            size_bytes: 9_880_512,
            sha256: "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e".into(),
            required: true,
            role: "OCR detector (PP-OCRv6 Small)".into(),
        },
        ModelManifestArtifact {
            id: "ocr_rec".into(),
            filename: "pp-ocrv6_small_rec.onnx".into(),
            relative_url: "pp-ocrv6_small_rec.onnx".into(),
            size_bytes: 21_159_378,
            sha256: "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634".into(),
            required: true,
            role: "OCR recognizer (PP-OCRv6 Small, 50 langs)".into(),
        },
        ModelManifestArtifact {
            id: "ocr_dict".into(),
            filename: "ppocrv6_dict.txt".into(),
            relative_url: "ppocrv6_dict.txt".into(),
            size_bytes: 74_947,
            sha256: "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d".into(),
            required: true,
            role: "OCR unified dictionary (18,708 entries)".into(),
        },
    ]
}

fn load_local_manifest(models_dir: &Path) -> Option<ModelManifest> {
    let p = models_dir.join("models.json");
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Resolve the active vision encoder path from local `models.json`, preferring
/// a calibrated INT8 model only when explicitly marked required/active in the manifest.
pub fn resolve_vision_model_path(models_dir: &Path) -> Option<PathBuf> {
    if let Some(manifest) = load_local_manifest(models_dir) {
        for art in manifest.artifacts {
            if art.required
                && (art.role.to_ascii_lowercase().contains("vision")
                    || art.filename.starts_with("vision_model"))
            {
                let p = models_dir.join(&art.filename);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let fp16 = models_dir.join("vision_model_fp16.onnx");
    if fp16.is_file() {
        return Some(fp16);
    }
    let cal_i8 = models_dir.join("vision_model_calibrated_int8.onnx");
    if cal_i8.is_file() {
        return Some(cal_i8);
    }
    None
}

fn file_part_path(models_dir: &Path, filename: &str) -> PathBuf {
    models_dir.join(format!("{filename}.part"))
}

pub fn check_local_models(models_dir: &Path, manifest_url: &str) -> ModelSetupStatus {
    let local_manifest = load_local_manifest(models_dir);
    let artifacts = local_manifest
        .as_ref()
        .map(|m| m.artifacts.clone())
        .unwrap_or_else(default_expected_artifacts);
    let has_manifest = local_manifest.is_some();

    let mut total_bytes = 0u64;
    let mut downloaded_bytes = 0u64;
    let mut all_ready = true;
    let mut files = Vec::with_capacity(artifacts.len());

    for art in &artifacts {
        if !art.required {
            continue;
        }
        total_bytes += art.size_bytes;
        let final_path = models_dir.join(&art.filename);
        let part_path = file_part_path(models_dir, &art.filename);

        let present_meta = fs::metadata(&final_path).ok().filter(|m| m.is_file());
        // If no local manifest exists, accept either calibrated INT8 or FP16 vision encoder.
        let alt_vision_ok = !has_manifest
            && art.id == "vision_model"
            && present_meta.is_none()
            && fs::metadata(models_dir.join("vision_model_calibrated_int8.onnx"))
                .ok()
                .is_some_and(|m| m.len() > 0);

        let (present, verified, done_bytes) = if let Some(meta) = present_meta {
            let len = meta.len();
            let size_ok = if has_manifest {
                len == art.size_bytes
            } else {
                len > 0
            };
            (
                true,
                size_ok,
                if has_manifest {
                    len.min(art.size_bytes)
                } else {
                    art.size_bytes
                },
            )
        } else if alt_vision_ok {
            (true, true, art.size_bytes)
        } else {
            let partial = fs::metadata(&part_path)
                .ok()
                .map_or(0, |m| m.len().min(art.size_bytes));
            (false, false, partial)
        };

        if !verified {
            all_ready = false;
        }
        downloaded_bytes += done_bytes;
        files.push(ModelFileStatus {
            id: art.id.clone(),
            filename: art.filename.clone(),
            role: art.role.clone(),
            size_bytes: art.size_bytes,
            downloaded_bytes: done_bytes,
            present,
            verified,
        });
    }

    ModelSetupStatus {
        ready: all_ready,
        manifest_url: manifest_url.to_string(),
        models_dir: models_dir.to_string_lossy().to_string(),
        total_bytes,
        downloaded_bytes,
        files,
    }
}

fn artifact_url(manifest: &ModelManifest, art: &ModelManifestArtifact) -> String {
    if art.relative_url.starts_with("http://")
        || art.relative_url.starts_with("https://")
        || art.relative_url.starts_with("file://")
    {
        return art.relative_url.clone();
    }
    let base = manifest.base_url.trim_end_matches('/');
    let rel = art.relative_url.trim_start_matches('/');
    format!("{base}/{rel}")
}

fn file_url_to_path(url: &str) -> Result<PathBuf, IndexerError> {
    let stripped = url
        .strip_prefix("file:///")
        .or_else(|| url.strip_prefix("file://"))
        .ok_or_else(|| IndexerError::Worker(format!("invalid file URL: {url}")))?;
    let normalized = stripped.replace("%20", " ").replace('/', "\\");
    Ok(PathBuf::from(normalized))
}

pub fn fetch_manifest(manifest_url: &str) -> Result<ModelManifest, IndexerError> {
    let body = if manifest_url.starts_with("file://") {
        let p = file_url_to_path(manifest_url)?;
        fs::read_to_string(p)?
    } else {
        let resp = ureq::get(manifest_url)
            .call()
            .map_err(|e| IndexerError::Worker(format!("manifest fetch failed: {e}")))?;
        resp.into_body()
            .read_to_string()
            .map_err(|e| IndexerError::Worker(format!("manifest read failed: {e}")))?
    };
    serde_json::from_str(&body)
        .map_err(|e| IndexerError::Worker(format!("invalid manifest JSON: {e}")))
}

/// Download all required artifacts from `manifest` with HTTP `Range` resume support
/// and streaming `SHA-256` integrity verification before atomic rename into `models_dir`.
pub fn download_manifest_resumable<F>(
    manifest: &ModelManifest,
    models_dir: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<ModelSetupStatus, IndexerError>
where
    F: FnMut(ModelDownloadProgress),
{
    fs::create_dir_all(models_dir)?;
    let required: Vec<&ModelManifestArtifact> =
        manifest.artifacts.iter().filter(|a| a.required).collect();
    let total_bytes: u64 = required.iter().map(|a| a.size_bytes).sum();
    let total_count = required.len() as u32;
    let mut completed_bytes = 0u64;
    let mut verified_count = 0u32;

    for art in &required {
        if cancel.load(Ordering::Relaxed) {
            on_progress(ModelDownloadProgress {
                active: false,
                paused: true,
                completed: false,
                current_file: Some(art.filename.clone()),
                current_stage: "Paused".into(),
                file_bytes_done: 0,
                file_bytes_total: art.size_bytes,
                total_bytes_done: completed_bytes,
                total_bytes,
                verified_count,
                total_count,
                error: None,
            });
            return Ok(check_local_models(models_dir, &manifest.base_url));
        }

        let final_path = models_dir.join(&art.filename);
        let part_path = file_part_path(models_dir, &art.filename);

        if final_path.is_file()
            && fs::metadata(&final_path).ok().map(|m| m.len()) == Some(art.size_bytes)
        {
            let got = sha256_file(&final_path)?;
            if art.sha256.is_empty() || got.eq_ignore_ascii_case(&art.sha256) {
                completed_bytes += art.size_bytes;
                verified_count += 1;
                on_progress(ModelDownloadProgress {
                    active: true,
                    paused: false,
                    completed: false,
                    current_file: Some(art.filename.clone()),
                    current_stage: "Verified".into(),
                    file_bytes_done: art.size_bytes,
                    file_bytes_total: art.size_bytes,
                    total_bytes_done: completed_bytes,
                    total_bytes,
                    verified_count,
                    total_count,
                    error: None,
                });
                continue;
            }
        }

        let url = artifact_url(manifest, art);
        if url.starts_with("file://") {
            let src = file_url_to_path(&url)?;
            fs::copy(&src, &part_path)?;
        } else {
            let existing_len = fs::metadata(&part_path).ok().map_or(0, |m| m.len());
            let mut offset = if existing_len < art.size_bytes {
                existing_len
            } else {
                0
            };

            if offset < art.size_bytes {
                let mut req = ureq::get(&url);
                if offset > 0 {
                    req = req.header("Range", format!("bytes={offset}-"));
                }
                let resp = req.call().map_err(|e| {
                    IndexerError::Worker(format!("download failed for {}: {e}", art.filename))
                })?;
                let status = resp.status().as_u16();
                let append = offset > 0 && status == 206;
                if !append {
                    offset = 0;
                }

                let mut out = if append {
                    OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&part_path)?
                } else {
                    File::create(&part_path)?
                };

                let mut reader = resp.into_body().into_reader();
                let mut buf = vec![0u8; CHUNK_SIZE];
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        out.flush()?;
                        on_progress(ModelDownloadProgress {
                            active: false,
                            paused: true,
                            completed: false,
                            current_file: Some(art.filename.clone()),
                            current_stage: "Paused".into(),
                            file_bytes_done: offset,
                            file_bytes_total: art.size_bytes,
                            total_bytes_done: completed_bytes + offset,
                            total_bytes,
                            verified_count,
                            total_count,
                            error: None,
                        });
                        return Ok(check_local_models(models_dir, &manifest.base_url));
                    }
                    let n = reader.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                    offset += n as u64;
                    on_progress(ModelDownloadProgress {
                        active: true,
                        paused: false,
                        completed: false,
                        current_file: Some(art.filename.clone()),
                        current_stage: "Downloading".into(),
                        file_bytes_done: offset,
                        file_bytes_total: art.size_bytes,
                        total_bytes_done: completed_bytes + offset,
                        total_bytes,
                        verified_count,
                        total_count,
                        error: None,
                    });
                }
                out.flush()?;
            }
        }

        // Strict SHA-256 verification before atomic promotion to final filename.
        on_progress(ModelDownloadProgress {
            active: true,
            paused: false,
            completed: false,
            current_file: Some(art.filename.clone()),
            current_stage: "Verifying SHA-256".into(),
            file_bytes_done: art.size_bytes,
            file_bytes_total: art.size_bytes,
            total_bytes_done: completed_bytes + art.size_bytes,
            total_bytes,
            verified_count,
            total_count,
            error: None,
        });

        let digest = sha256_file(&part_path)?;
        if !art.sha256.is_empty() && !digest.eq_ignore_ascii_case(&art.sha256) {
            let _ = fs::remove_file(&part_path);
            return Err(IndexerError::Worker(format!(
                "SHA-256 mismatch for {}: expected {}, got {digest}",
                art.filename, art.sha256
            )));
        }

        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&part_path, &final_path)?;
        completed_bytes += art.size_bytes;
        verified_count += 1;
    }

    let manifest_json = serde_json::to_string_pretty(manifest)
        .map_err(|e| IndexerError::Worker(format!("serialize manifest failed: {e}")))?;
    fs::write(models_dir.join("models.json"), manifest_json)?;

    on_progress(ModelDownloadProgress {
        active: false,
        paused: false,
        completed: true,
        current_file: None,
        current_stage: "Ready".into(),
        file_bytes_done: 0,
        file_bytes_total: 0,
        total_bytes_done: total_bytes,
        total_bytes,
        verified_count,
        total_count,
        error: None,
    });

    Ok(check_local_models(models_dir, &manifest.base_url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;
    use tempfile::tempdir;

    fn spawn_range_server(payload: Vec<u8>) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range_start: usize = 0;
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).unwrap();
                if n == 0 || line == "\r\n" {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("range: bytes=")
                    && let Some(start_s) = rest.split('-').next()
                {
                    range_start = start_s.trim().parse().unwrap_or(0);
                }
            }
            if range_start > 0 && range_start < payload.len() {
                let slice = &payload[range_start..];
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                    slice.len(),
                    range_start,
                    payload.len() - 1,
                    payload.len()
                );
                stream.write_all(hdr.as_bytes()).unwrap();
                stream.write_all(slice).unwrap();
            } else {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                stream.write_all(hdr.as_bytes()).unwrap();
                stream.write_all(&payload).unwrap();
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), handle)
    }

    #[test]
    fn resumable_range_download_and_sha256_verify() {
        let tmp = tempdir().unwrap();
        let payload: Vec<u8> = (0u32..8192).map(|i| (i % 251) as u8).collect();
        let expected_sha = hex::encode(Sha256::digest(&payload));

        // Pre-seed half-downloaded .part file so server MUST reply 206 Partial Content.
        let part = tmp.path().join("dummy.bin.part");
        fs::write(&part, &payload[..4096]).unwrap();

        let (base_url, handle) = spawn_range_server(payload.clone());
        let manifest = ModelManifest {
            schema_version: 1,
            release_id: "test-v1".into(),
            base_url,
            artifacts: vec![ModelManifestArtifact {
                id: "dummy".into(),
                filename: "dummy.bin".into(),
                relative_url: "dummy.bin".into(),
                size_bytes: payload.len() as u64,
                sha256: expected_sha.clone(),
                required: true,
                role: "Test artifact".into(),
            }],
        };

        let cancel = AtomicBool::new(false);
        let status = download_manifest_resumable(&manifest, tmp.path(), &cancel, |_| {}).unwrap();
        handle.join().unwrap();
        assert!(status.ready);
        assert_eq!(
            sha256_file(&tmp.path().join("dummy.bin")).unwrap(),
            expected_sha
        );
        assert!(!part.exists());
    }

    #[test]
    fn corrupted_sha256_is_rejected_and_part_deleted() {
        let tmp = tempdir().unwrap();
        let payload = b"corrupted payload bytes".to_vec();
        let (base_url, handle) = spawn_range_server(payload.clone());
        let manifest = ModelManifest {
            schema_version: 1,
            release_id: "test-bad".into(),
            base_url,
            artifacts: vec![ModelManifestArtifact {
                id: "bad".into(),
                filename: "bad.bin".into(),
                relative_url: "bad.bin".into(),
                size_bytes: payload.len() as u64,
                sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
                required: true,
                role: "Bad artifact".into(),
            }],
        };
        let cancel = AtomicBool::new(false);
        let err = download_manifest_resumable(&manifest, tmp.path(), &cancel, |_| {});
        handle.join().unwrap();
        assert!(err.is_err());
        assert!(!tmp.path().join("bad.bin").exists());
        assert!(!tmp.path().join("bad.bin.part").exists());
    }
}
