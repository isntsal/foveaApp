mod mcp;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use core_db::store::DEFAULT_SPACE_ID;
use core_db::{AssetInput, CommitUnitInput, MemexDb, ReconcileOutcome};
use core_indexer::{
    OcrDevice, WorkerClient, WorkerConfig, download_manifest_resumable, drain_pending_jobs,
    for_each_pdf_page, read_file_identity_with_retry, reconcile_directory_diff, sha256_file,
};
use core_inference::{
    OcrEngine, OcrPipelineProfile, OcrVariant, SiglipTextEncoder, SiglipVisionEncoder,
    compact_process_heaps, cosine_similarity, dequantize_i8_unit, is_directml_available,
    preprocess_siglip_image, quantize_i8, read_process_memory_mb, resolve_ocr_models,
};
use memex_types::{
    AssetKind, BenchmarkReport, CollectionColor, CosineFidelityStats, EMBEDDING_DIM, Gate1Decision,
    Gate2Report, LatencyStatsMs, MemorySnapshotMb, ModelManifest, ModelManifestArtifact,
    OcrMetrics, OcrProbeSummary, RetrievalMetrics, SearchFilter,
};
use pdfium_render::prelude::Pdfium;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(name = "memex-cli", about = "Memex Phase 0 Golden Benchmark CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

fn default_dev_path(sub: &str) -> PathBuf {
    let base = std::env::var("FOVEA_DEV_DIR")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("LOCALAPPDATA").map(|p| PathBuf::from(p).join("memex-dev")))
        .unwrap_or_else(|_| std::env::temp_dir().join("memex-dev"));
    base.join(sub)
}

#[derive(Subcommand)]
enum Commands {
    /// Run Gate 1 memory, latency, cosine fidelity, retrieval, and OCR benchmark
    Benchmark {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("gate1_report.json"))]
        json_out: PathBuf,
        #[arg(long, default_value_t = 35)]
        ocr_limit: usize,
    },
    /// Probe PP-OCRv5/v6 on CPU AVX2 and/or DirectML with CER/WER and Token Hit Rate
    OcrProbe {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long, default_value_t = 4)]
        threads: usize,
        #[arg(long, default_value = "cpu")]
        device: String,
        #[arg(long, default_value = "auto")]
        variant: String,
        #[arg(long, default_value_t = false)]
        legacy: bool,
    },
    /// Download official Apache-2.0 PP-OCRv6 models locally (never touches R2 or baseline models/)
    DownloadOcrV6 {
        #[arg(long, default_value_os_t = default_dev_path("models_v6"))]
        out_dir: PathBuf,
    },
    /// Run empirical duel: PP-OCRv5 Legacy vs PP-OCRv5 Tiled vs PP-OCRv6 Tiny/Small/Medium
    OcrDuel {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        v5_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("models_v6"))]
        v6_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("bin/pdfium.dll"))]
        pdfium_dll: PathBuf,
        #[arg(long, default_value = "cpu")]
        device: String,
        #[arg(long, default_value_t = 4)]
        threads: usize,
        #[arg(long, default_value_t = 0)]
        limit: usize,
        #[arg(long, default_value = "all")]
        variant: String,
        #[arg(long, default_value_os_t = default_dev_path("ocr_duel_report.json"))]
        json_out: PathBuf,
    },
    /// Evaluate multiple SigLIP 2 text encoders against a frozen vision encoder on golden_semantic_v2
    EvalSemantic {
        #[arg(long, default_value_os_t = default_dev_path("golden_semantic_v2"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("models/vision_model_fp16.onnx"))]
        vision_model: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("bin/pdfium.dll"))]
        pdfium_dll: PathBuf,
        /// Repeatable LABEL=TEXT_ONNX=TOKENIZER_JSON specification
        #[arg(long = "spec", required = true)]
        specs: Vec<String>,
        #[arg(long, default_value_os_t = default_dev_path("semantic_eval_v2.json"))]
        json_out: PathBuf,
    },
    /// Run automated E2E CPU fallback verification (requires FOVEA_FORCE_CPU=1)
    CpuFallbackE2e {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus_v2"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("bin/pdfium.dll"))]
        pdfium_dll: PathBuf,
        #[arg(long)]
        worker_exe: Option<PathBuf>,
        #[arg(long, default_value_os_t = default_dev_path("cpu_fallback_e2e_report.json"))]
        json_out: PathBuf,
    },
    /// Run Gate 2 stress benchmark (100k vectors, rebuild, rename/move, crash, PDF, idle RAM)
    Gate2Bench {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("bin/pdfium.dll"))]
        pdfium_dll: PathBuf,
        #[arg(long)]
        worker_exe: Option<PathBuf>,
        #[arg(long, default_value = "cpu")]
        ocr_device: String,
        #[arg(long, default_value_t = 100_000)]
        vector_count: usize,
        #[arg(long, default_value_os_t = default_dev_path("gate2_report.json"))]
        json_out: PathBuf,
        #[arg(long)]
        colab_stress_dir: Option<PathBuf>,
    },
    /// Verify Colab-pruned text encoder vs unpruned baseline on golden corpus
    VerifyPruned {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("colab/phase0"))]
        pruned_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
    },
    /// Compare Phase 2 baseline vs Phase 4 Colab LoRA FP16 & Calibrated INT8 on local Intel Arc
    VerifyPhase4 {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        baseline_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("colab/phase4"))]
        candidate_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("phase4_local_eval.json"))]
        json_out: PathBuf,
    },
    /// Build SHA-256 models.json manifest ready for Cloudflare R2 (models.usefovea.app)
    BuildManifest {
        #[arg(long)]
        models_dir: PathBuf,
        #[arg(long, default_value = "https://models.usefovea.app")]
        base_url: String,
        #[arg(long, default_value = "fovea-v1.0")]
        release_id: String,
        #[arg(long, default_value = "vision_model_fp16.onnx")]
        vision_file: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Seed real indexed data into app_data for Phase 2 Spotlight testing
    SeedApp {
        #[arg(long, default_value_os_t = default_dev_path("app_data"))]
        data_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("bin/pdfium.dll"))]
        pdfium_dll: PathBuf,
        #[arg(long)]
        worker_exe: Option<PathBuf>,
    },
    /// Serve read-only local MCP (JSON-RPC 2.0) over stdin/stdout
    McpServe {
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        models_dir: Option<PathBuf>,
        #[arg(long)]
        pdfium_dll: Option<PathBuf>,
        #[arg(long)]
        worker_exe: Option<PathBuf>,
        #[arg(long, default_value_t = 60)]
        idle_timeout_secs: u64,
    },
}

#[derive(Debug, Deserialize)]
struct CorpusManifest {
    assets: Vec<CorpusAsset>,
    #[serde(default)]
    queries: Vec<CorpusQuery>,
}

#[derive(Debug, Deserialize)]
struct CorpusAsset {
    filename: String,
    category: String,
    #[serde(default)]
    expected_ocr_tokens: Vec<String>,
    #[serde(default)]
    expected_text: Option<String>,
    #[serde(default)]
    stratum: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CorpusQuery {
    query: String,
    lang: String,
    relevant_categories: Vec<String>,
    #[serde(default)]
    is_short: Option<bool>,
    #[serde(default)]
    is_unaccented_es: Option<bool>,
    #[serde(default)]
    is_bilingual_jargon: Option<bool>,
}

fn percentile_f64(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn latency_stats(samples: &[f64]) -> LatencyStatsMs {
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let sum: f64 = s.iter().sum();
    let count = s.len();
    LatencyStatsMs {
        count,
        mean_ms: if count == 0 { 0.0 } else { sum / count as f64 },
        p50_ms: percentile_f64(&s, 0.50),
        p95_ms: percentile_f64(&s, 0.95),
        min_ms: s.first().copied().unwrap_or(0.0),
        max_ms: s.last().copied().unwrap_or(0.0),
    }
}

fn cosine_stats(samples: &[f32]) -> CosineFidelityStats {
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let count = s.len();
    let sum: f64 = s.iter().map(|&v| v as f64).sum();
    let p5 = if count == 0 {
        0.0
    } else {
        let idx = ((count - 1) as f64 * 0.05).round() as usize;
        s[idx.min(count - 1)]
    };
    CosineFidelityStats {
        count,
        mean: if count == 0 {
            0.0
        } else {
            (sum / count as f64) as f32
        },
        p5,
        min: s.first().copied().unwrap_or(0.0),
        max: s.last().copied().unwrap_or(0.0),
    }
}

fn evaluate_retrieval(
    queries: &[CorpusQuery],
    query_vecs: &[[f32; EMBEDDING_DIM]],
    assets: &[CorpusAsset],
    doc_vecs: &[[f32; EMBEDDING_DIM]],
    lang_filter: Option<&str>,
) -> RetrievalMetrics {
    let mut q_count = 0usize;
    let mut r1 = 0usize;
    let mut r5 = 0usize;
    let mut rr_sum = 0.0f64;

    for (q, qv) in queries.iter().zip(query_vecs.iter()) {
        if let Some(lang) = lang_filter
            && q.lang != lang
        {
            continue;
        }
        let mut scores: Vec<(usize, f32)> = doc_vecs
            .iter()
            .enumerate()
            .map(|(i, dv)| (i, cosine_similarity(qv, dv)))
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));

        let mut first_rel_rank: Option<usize> = None;
        for (rank_idx, (doc_idx, _)) in scores.iter().enumerate() {
            if q.relevant_categories.contains(&assets[*doc_idx].category) {
                first_rel_rank = Some(rank_idx + 1);
                break;
            }
        }
        if let Some(rank) = first_rel_rank {
            if rank == 1 {
                r1 += 1;
            }
            if rank <= 5 {
                r5 += 1;
            }
            rr_sum += 1.0 / rank as f64;
        }
        q_count += 1;
    }

    if q_count == 0 {
        return RetrievalMetrics {
            query_count: 0,
            recall_at_1: 0.0,
            recall_at_5: 0.0,
            mrr: 0.0,
        };
    }

    RetrievalMetrics {
        query_count: q_count,
        recall_at_1: r1 as f32 / q_count as f32,
        recall_at_5: r5 as f32 / q_count as f32,
        mrr: (rr_sum / q_count as f64) as f32,
    }
}

fn log_mem(label: &str, m: MemorySnapshotMb) {
    println!(
        "[MEM] {label:<28} private={:7.2} MB  working_set={:7.2} MB",
        m.private_mb, m.working_set_mb
    );
}

fn run_benchmark(
    models_dir: &Path,
    corpus_dir: &Path,
    json_out: &Path,
    ocr_limit: usize,
) -> Result<()> {
    let manifest_path = corpus_dir.join("manifest.json");
    let manifest_raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;
    let manifest: CorpusManifest = serde_json::from_str(&manifest_raw)?;

    let text_model_path = models_dir.join("text_model_int8.onnx");
    let tokenizer_path = models_dir.join("tokenizer.json");
    let vision_int8_path = models_dir.join("vision_model_int8.onnx");
    let vision_fp16_path = models_dir.join("vision_model_fp16.onnx");
    let ocr_det_path = models_dir.join("pp-ocrv5_mobile_det.onnx");
    let ocr_rec_path = models_dir.join("latin_pp-ocrv5_mobile_rec.onnx");
    let ocr_dict_path = models_dir.join("ppocrv5_latin_dict.txt");

    for p in [
        &text_model_path,
        &tokenizer_path,
        &vision_int8_path,
        &vision_fp16_path,
        &ocr_det_path,
        &ocr_rec_path,
        &ocr_dict_path,
    ] {
        anyhow::ensure!(p.exists(), "missing required model file: {}", p.display());
    }

    // 1. Baseline RAM BEFORE touching ORT or loading any model.
    let baseline_mb = read_process_memory_mb();
    log_mem("baseline (pre-ORT)", baseline_mb);

    let dml_available = is_directml_available();
    println!("[INFO] DirectML available: {dml_available}");
    println!(
        "[INFO] Corpus: {} images, {} queries",
        manifest.assets.len(),
        manifest.queries.len()
    );

    // 2. SigLIP 2 Text (CPU AVX2).
    let mut text_enc = SiglipTextEncoder::load(&text_model_path, &tokenizer_path, 4)
        .context("failed to load SigLIP 2 text encoder")?;
    let text_meta = text_enc.meta();
    println!("[META] text: {text_meta:?}");

    for q in manifest.queries.iter().take(3) {
        let _ = text_enc.encode(&q.query)?;
    }
    let mut text_lat_ms = Vec::with_capacity(manifest.queries.len() * 3);
    let mut query_vecs = Vec::with_capacity(manifest.queries.len());
    for iter in 0..3 {
        for q in &manifest.queries {
            let t0 = Instant::now();
            let emb = text_enc.encode(&q.query)?;
            text_lat_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            if iter == 0 {
                query_vecs.push(emb);
            }
        }
    }
    let after_text_load_mb = read_process_memory_mb();
    log_mem("after_text_load (CPU)", after_text_load_mb);

    drop(text_enc);
    compact_process_heaps();
    std::thread::sleep(Duration::from_secs(2));
    let after_text_drop_mb = read_process_memory_mb();
    log_mem("after_text_drop (2s)", after_text_drop_mb);

    // 3. SigLIP 2 Vision INT8 (DirectML -> CPU fallback).
    let mut vis_int8 = SiglipVisionEncoder::load(&vision_int8_path)
        .context("failed to load SigLIP 2 vision INT8")?;
    let vision_int8_meta = vis_int8.meta();
    println!("[META] vision_int8: {vision_int8_meta:?}");

    for a in manifest.assets.iter().take(2) {
        let _ = vis_int8.encode_path(&corpus_dir.join(&a.filename))?;
    }

    let mut vis_int8_infer_ms = Vec::with_capacity(manifest.assets.len());
    let mut vis_int8_e2e_ms = Vec::with_capacity(manifest.assets.len());
    let mut int8_vecs = Vec::with_capacity(manifest.assets.len());
    let mut peak_vision_int8_mb = read_process_memory_mb();

    for a in &manifest.assets {
        let p = corpus_dir.join(&a.filename);
        let t_e2e = Instant::now();
        let img = image::open(&p)?;
        let pixels = preprocess_siglip_image(&img);
        let t_inf = Instant::now();
        let emb = vis_int8.encode_preprocessed(pixels)?;
        vis_int8_infer_ms.push(t_inf.elapsed().as_secs_f64() * 1000.0);
        vis_int8_e2e_ms.push(t_e2e.elapsed().as_secs_f64() * 1000.0);
        int8_vecs.push(emb);

        let cur = read_process_memory_mb();
        if cur.private_mb > peak_vision_int8_mb.private_mb {
            peak_vision_int8_mb = cur;
        }
    }
    log_mem("peak_vision_int8", peak_vision_int8_mb);

    drop(vis_int8);
    compact_process_heaps();
    std::thread::sleep(Duration::from_secs(5));
    let post_drop_vision_int8_5s_mb = read_process_memory_mb();
    log_mem("post_drop_vis_int8 (5s)", post_drop_vision_int8_5s_mb);

    // 4. SigLIP 2 Vision FP16 (DirectML -> CPU fallback).
    let mut vis_fp16 = SiglipVisionEncoder::load(&vision_fp16_path)
        .context("failed to load SigLIP 2 vision FP16")?;
    let vision_fp16_meta = vis_fp16.meta();
    println!("[META] vision_fp16: {vision_fp16_meta:?}");

    for a in manifest.assets.iter().take(2) {
        let _ = vis_fp16.encode_path(&corpus_dir.join(&a.filename))?;
    }

    let mut vis_fp16_infer_ms = Vec::with_capacity(manifest.assets.len());
    let mut vis_fp16_e2e_ms = Vec::with_capacity(manifest.assets.len());
    let mut fp16_vecs = Vec::with_capacity(manifest.assets.len());
    let mut peak_vision_fp16_mb = read_process_memory_mb();

    for a in &manifest.assets {
        let p = corpus_dir.join(&a.filename);
        let t_e2e = Instant::now();
        let img = image::open(&p)?;
        let pixels = preprocess_siglip_image(&img);
        let t_inf = Instant::now();
        let emb = vis_fp16.encode_preprocessed(pixels)?;
        vis_fp16_infer_ms.push(t_inf.elapsed().as_secs_f64() * 1000.0);
        vis_fp16_e2e_ms.push(t_e2e.elapsed().as_secs_f64() * 1000.0);
        fp16_vecs.push(emb);

        let cur = read_process_memory_mb();
        if cur.private_mb > peak_vision_fp16_mb.private_mb {
            peak_vision_fp16_mb = cur;
        }
    }
    log_mem("peak_vision_fp16", peak_vision_fp16_mb);

    // Compute cosine fidelities.
    let mut cos_int8_fp16 = Vec::with_capacity(manifest.assets.len());
    let mut cos_i8q_fp16 = Vec::with_capacity(manifest.assets.len());
    let mut cos_i8q_int8 = Vec::with_capacity(manifest.assets.len());
    for (v8, v16) in int8_vecs.iter().zip(fp16_vecs.iter()) {
        let q8 = quantize_i8(v8);
        let dq8 = dequantize_i8_unit(&q8);
        cos_int8_fp16.push(cosine_similarity(v8, v16));
        cos_i8q_fp16.push(cosine_similarity(&dq8, v16));
        cos_i8q_int8.push(cosine_similarity(&dq8, v8));
    }

    // 5. PP-OCRv5 Mobile concurrently with Vision FP16 resident to measure real indexing peak RAM.
    let ocr = OcrEngine::load(&ocr_det_path, &ocr_rec_path, &ocr_dict_path)
        .context("failed to load PP-OCRv5 Mobile via oar-ocr")?;

    let mut ocr_candidates: Vec<&CorpusAsset> = manifest
        .assets
        .iter()
        .filter(|a| !a.expected_ocr_tokens.is_empty())
        .collect();
    if ocr_limit > 0 && ocr_candidates.len() > ocr_limit {
        ocr_candidates.truncate(ocr_limit);
    }

    if let Some(first) = ocr_candidates.first() {
        let warm_img = image::open(corpus_dir.join(&first.filename))?.to_rgb8();
        let _ = ocr.recognize_image(&warm_img)?;
    }

    let mut ocr_lat_ms = Vec::with_capacity(ocr_candidates.len());
    let mut tokens_expected = 0usize;
    let mut tokens_found = 0usize;
    let mut peak_indexing_mb = read_process_memory_mb();
    if peak_vision_fp16_mb.private_mb > peak_indexing_mb.private_mb {
        peak_indexing_mb = peak_vision_fp16_mb;
    }

    for a in &ocr_candidates {
        let rgb = image::open(corpus_dir.join(&a.filename))?.to_rgb8();
        let t0 = Instant::now();
        let text = ocr.recognize_image(&rgb)?;
        ocr_lat_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

        let hay = text.to_lowercase();
        for tok in &a.expected_ocr_tokens {
            tokens_expected += 1;
            if hay.contains(&tok.to_lowercase()) {
                tokens_found += 1;
            }
        }

        let cur = read_process_memory_mb();
        if cur.private_mb > peak_indexing_mb.private_mb {
            peak_indexing_mb = cur;
        }
    }
    log_mem("peak_indexing (Vis+OCR)", peak_indexing_mb);

    // 6. Final deterministic unload + HeapCompact + 5s retention gate.
    drop(ocr);
    drop(vis_fp16);
    let heaps_compacted = compact_process_heaps();
    std::thread::sleep(Duration::from_secs(5));
    let post_unload_5s_mb = read_process_memory_mb();
    log_mem("post_unload_5s (drop+HC)", post_unload_5s_mb);

    let residual_retained_mb = post_unload_5s_mb.private_mb - baseline_mb.private_mb;
    let gate1_decision = Gate1Decision::from_residual_mb(residual_retained_mb);

    let ocr_metrics = OcrMetrics {
        image_count: ocr_candidates.len(),
        latency: latency_stats(&ocr_lat_ms),
        token_hit_rate: if tokens_expected == 0 {
            0.0
        } else {
            tokens_found as f32 / tokens_expected as f32
        },
        tokens_found,
        tokens_expected,
    };

    let report = BenchmarkReport {
        hardware_label: "Intel Core Ultra 7 155H + Intel Arc (driver 32.0.101.8801)".into(),
        directml_available: dml_available,
        corpus_image_count: manifest.assets.len(),
        query_count: manifest.queries.len(),
        text_meta,
        vision_int8_meta,
        vision_fp16_meta,
        baseline_mb,
        after_text_load_mb,
        after_text_drop_mb,
        peak_vision_int8_mb,
        post_drop_vision_int8_5s_mb,
        peak_vision_fp16_mb,
        peak_indexing_mb,
        post_unload_5s_mb,
        residual_retained_mb,
        heaps_compacted,
        text_latency_ms: latency_stats(&text_lat_ms),
        vision_int8_infer_ms: latency_stats(&vis_int8_infer_ms),
        vision_int8_e2e_ms: latency_stats(&vis_int8_e2e_ms),
        vision_fp16_infer_ms: latency_stats(&vis_fp16_infer_ms),
        vision_fp16_e2e_ms: latency_stats(&vis_fp16_e2e_ms),
        fidelity_int8_vs_fp16: cosine_stats(&cos_int8_fp16),
        fidelity_i8quant_vs_fp16_f32: cosine_stats(&cos_i8q_fp16),
        fidelity_i8quant_vs_int8_f32: cosine_stats(&cos_i8q_int8),
        retrieval_int8_en: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &int8_vecs,
            Some("en"),
        ),
        retrieval_int8_es: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &int8_vecs,
            Some("es"),
        ),
        retrieval_int8_all: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &int8_vecs,
            None,
        ),
        retrieval_fp16_en: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &fp16_vecs,
            Some("en"),
        ),
        retrieval_fp16_es: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &fp16_vecs,
            Some("es"),
        ),
        retrieval_fp16_all: evaluate_retrieval(
            &manifest.queries,
            &query_vecs,
            &manifest.assets,
            &fp16_vecs,
            None,
        ),
        ocr_metrics,
        gate1_decision,
    };

    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(json_out, serde_json::to_string_pretty(&report)?)?;

    println!("\n=== GATE 1 SUMMARY ===");
    println!(
        "Baseline Private RAM: {:.2} MB | Peak Indexing (Vis+OCR): {:.2} MB | Post-Unload 5s: {:.2} MB",
        report.baseline_mb.private_mb,
        report.peak_indexing_mb.private_mb,
        report.post_unload_5s_mb.private_mb
    );
    println!(
        "Residual Retained RAM: {:.2} MB (heaps compacted: {}) => {:?}",
        report.residual_retained_mb, report.heaps_compacted, report.gate1_decision
    );
    println!(
        "Text CPU AVX2:       mean={:.2} ms  p50={:.2} ms  p95={:.2} ms",
        report.text_latency_ms.mean_ms,
        report.text_latency_ms.p50_ms,
        report.text_latency_ms.p95_ms
    );
    println!(
        "Vision INT8 DML:     infer mean={:.2} ms  p50={:.2} ms  p95={:.2} ms  (e2e mean={:.2} ms)",
        report.vision_int8_infer_ms.mean_ms,
        report.vision_int8_infer_ms.p50_ms,
        report.vision_int8_infer_ms.p95_ms,
        report.vision_int8_e2e_ms.mean_ms
    );
    println!(
        "Vision FP16 DML:     infer mean={:.2} ms  p50={:.2} ms  p95={:.2} ms  (e2e mean={:.2} ms)",
        report.vision_fp16_infer_ms.mean_ms,
        report.vision_fp16_infer_ms.p50_ms,
        report.vision_fp16_infer_ms.p95_ms,
        report.vision_fp16_e2e_ms.mean_ms
    );
    println!(
        "Cosine INT8 vs FP16: mean={:.5}  p5={:.5}  min={:.5}",
        report.fidelity_int8_vs_fp16.mean,
        report.fidelity_int8_vs_fp16.p5,
        report.fidelity_int8_vs_fp16.min
    );
    println!(
        "Cosine i8q vs FP16:  mean={:.5}  p5={:.5}  min={:.5}",
        report.fidelity_i8quant_vs_fp16_f32.mean,
        report.fidelity_i8quant_vs_fp16_f32.p5,
        report.fidelity_i8quant_vs_fp16_f32.min
    );
    println!(
        "Retrieval INT8 ALL:  R@1={:.1}%  R@5={:.1}%  MRR={:.3} (EN R@1={:.1}%, ES R@1={:.1}%)",
        report.retrieval_int8_all.recall_at_1 * 100.0,
        report.retrieval_int8_all.recall_at_5 * 100.0,
        report.retrieval_int8_all.mrr,
        report.retrieval_int8_en.recall_at_1 * 100.0,
        report.retrieval_int8_es.recall_at_1 * 100.0
    );
    println!(
        "Retrieval FP16 ALL:  R@1={:.1}%  R@5={:.1}%  MRR={:.3} (EN R@1={:.1}%, ES R@1={:.1}%)",
        report.retrieval_fp16_all.recall_at_1 * 100.0,
        report.retrieval_fp16_all.recall_at_5 * 100.0,
        report.retrieval_fp16_all.mrr,
        report.retrieval_fp16_en.recall_at_1 * 100.0,
        report.retrieval_fp16_es.recall_at_1 * 100.0
    );
    println!(
        "PP-OCRv5 Mobile:     {} imgs  mean={:.2} ms  p50={:.2} ms  p95={:.2} ms  token_hit={}/{} ({:.1}%)",
        report.ocr_metrics.image_count,
        report.ocr_metrics.latency.mean_ms,
        report.ocr_metrics.latency.p50_ms,
        report.ocr_metrics.latency.p95_ms,
        report.ocr_metrics.tokens_found,
        report.ocr_metrics.tokens_expected,
        report.ocr_metrics.token_hit_rate * 100.0
    );
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

fn normalize_eval_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn levenshtein_distance<T: Eq>(a: &[T], b: &[T]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    if b.len() > a.len() {
        return levenshtein_distance(b, a);
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

fn char_error_rate(reference: &str, hypothesis: &str) -> (usize, usize, f32) {
    let ref_norm = normalize_eval_text(reference);
    let hyp_norm = normalize_eval_text(hypothesis);
    let ref_chars: Vec<char> = ref_norm.chars().collect();
    let hyp_chars: Vec<char> = hyp_norm.chars().collect();
    let dist = levenshtein_distance(&ref_chars, &hyp_chars);
    let denom = ref_chars.len();
    let rate = if denom == 0 {
        0.0
    } else {
        dist as f32 / denom as f32
    };
    (dist, denom, rate)
}

fn word_error_rate(reference: &str, hypothesis: &str) -> (usize, usize, f32) {
    let ref_words: Vec<&str> = reference.split_whitespace().collect();
    let hyp_words: Vec<&str> = hypothesis.split_whitespace().collect();
    let dist = levenshtein_distance(&ref_words, &hyp_words);
    let denom = ref_words.len();
    let rate = if denom == 0 {
        0.0
    } else {
        dist as f32 / denom as f32
    };
    (dist, denom, rate)
}

#[derive(Debug, Default, Serialize)]
struct StratumOcrStats {
    asset_count: usize,
    tokens_found: usize,
    tokens_expected: usize,
    token_hit_rate: f32,
    char_edits: usize,
    char_ref_total: usize,
    cer: Option<f32>,
    word_edits: usize,
    word_ref_total: usize,
    wer: Option<f32>,
}

#[derive(Debug, Serialize)]
struct OcrDuelEntry {
    label: String,
    variant: String,
    profile: String,
    backend: String,
    asset_count: usize,
    latency_ms: LatencyStatsMs,
    peak_private_mb: f64,
    post_drop_private_mb: f64,
    tokens_found: usize,
    tokens_expected: usize,
    token_hit_rate: f32,
    cer: Option<f32>,
    wer: Option<f32>,
    by_stratum: BTreeMap<String, StratumOcrStats>,
}

fn parse_device_modes(raw: &str) -> Result<Vec<bool>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cpu" => Ok(vec![false]),
        "dml" | "directml" => Ok(vec![true]),
        "both" => Ok(vec![false, true]),
        other => anyhow::bail!("invalid --device '{other}' (expected cpu, dml, or both)"),
    }
}

fn parse_variant_opt(raw: &str) -> Result<Option<OcrVariant>> {
    if raw.trim().eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    OcrVariant::from_str_opt(raw)
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!("invalid --variant '{raw}'"))
}

fn run_download_ocr_v6(out_dir: &Path) -> Result<()> {
    const MS_BASE: &str =
        "https://www.modelscope.cn/api/v1/models/greatv/oar-ocr/repo?Revision=master&FilePath=";
    // Exact sizes and SHA-256 digests from oar-ocr-core 0.12.0 registry (Apache-2.0).
    let entries: &[(&str, &str, u64, &str, &str)] = &[
        (
            "v6_tiny_det",
            "pp-ocrv6_tiny_det.onnx",
            1_780_590,
            "193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8",
            "PP-OCRv6 Tiny detector",
        ),
        (
            "v6_tiny_rec",
            "pp-ocrv6_tiny_rec.onnx",
            4_462_639,
            "9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6",
            "PP-OCRv6 Tiny recognizer",
        ),
        (
            "v6_tiny_dict",
            "ppocrv6_tiny_dict.txt",
            27_156,
            "c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd",
            "PP-OCRv6 Tiny dictionary (6,904 entries)",
        ),
        (
            "v6_small_det",
            "pp-ocrv6_small_det.onnx",
            9_880_512,
            "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
            "PP-OCRv6 Small detector",
        ),
        (
            "v6_small_rec",
            "pp-ocrv6_small_rec.onnx",
            21_159_378,
            "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
            "PP-OCRv6 Small recognizer",
        ),
        (
            "v6_medium_det",
            "pp-ocrv6_medium_det.onnx",
            62_032_837,
            "eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1",
            "PP-OCRv6 Medium detector",
        ),
        (
            "v6_medium_rec",
            "pp-ocrv6_medium_rec.onnx",
            76_554_979,
            "9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba",
            "PP-OCRv6 Medium recognizer",
        ),
        (
            "v6_dict",
            "ppocrv6_dict.txt",
            74_947,
            "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d",
            "PP-OCRv6 unified dictionary (18,708 entries, 50 langs)",
        ),
    ];

    let artifacts = entries
        .iter()
        .map(
            |&(id, filename, size_bytes, sha256, role)| ModelManifestArtifact {
                id: id.into(),
                filename: filename.into(),
                relative_url: format!("{MS_BASE}{filename}"),
                size_bytes,
                sha256: sha256.into(),
                required: true,
                role: role.into(),
            },
        )
        .collect();

    let manifest = ModelManifest {
        schema_version: 1,
        release_id: "pp-ocrv6-eval-local".into(),
        base_url: "https://www.modelscope.cn".into(),
        artifacts,
    };

    let cancel = AtomicBool::new(false);
    let mut last_file = String::new();
    let status = download_manifest_resumable(&manifest, out_dir, &cancel, |p| {
        if let Some(ref f) = p.current_file
            && (f != &last_file || p.current_stage != "Downloading")
        {
            println!(
                "[DL] {:<28} {:<18} {:.2}/{:.2} MiB",
                f,
                p.current_stage,
                p.file_bytes_done as f64 / 1_048_576.0,
                p.file_bytes_total as f64 / 1_048_576.0
            );
            last_file = f.clone();
        }
    })?;
    println!(
        "[PP-OCRv6] ready={} dir={} total={:.2} MiB",
        status.ready,
        out_dir.display(),
        status.total_bytes as f64 / 1_048_576.0
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn eval_single_ocr_config(
    label: &str,
    models_dir: &Path,
    variant: OcrVariant,
    profile: OcrPipelineProfile,
    use_directml: bool,
    threads: usize,
    corpus_dir: &Path,
    candidates: &[&CorpusAsset],
    pdfium: Option<&Pdfium>,
) -> Result<OcrDuelEntry> {
    let files = resolve_ocr_models(models_dir, Some(variant)).with_context(|| {
        format!(
            "missing OCR files for {:?} in {}",
            variant,
            models_dir.display()
        )
    })?;
    let ocr = OcrEngine::load_with_profile(
        &files.det_path,
        &files.rec_path,
        &files.dict_path,
        use_directml,
        threads,
        profile,
    )?;

    if let Some(first_img) = candidates
        .iter()
        .find(|a| !a.filename.to_ascii_lowercase().ends_with(".pdf"))
    {
        let warm = image::open(corpus_dir.join(&first_img.filename))?.to_rgb8();
        let _ = ocr.recognize_image(&warm)?;
    }

    let mut lats = Vec::with_capacity(candidates.len());
    let mut peak_private_mb = read_process_memory_mb().private_mb;
    let mut found = 0usize;
    let mut expected = 0usize;
    let mut total_char_edits = 0usize;
    let mut total_char_ref = 0usize;
    let mut total_word_edits = 0usize;
    let mut total_word_ref = 0usize;
    let mut by_stratum: BTreeMap<String, StratumOcrStats> = BTreeMap::new();

    for a in candidates {
        let full = corpus_dir.join(&a.filename);
        let is_pdf = a.filename.to_ascii_lowercase().ends_with(".pdf");
        let t0 = Instant::now();
        let text = if is_pdf {
            if profile == OcrPipelineProfile::Legacy960 {
                // Reflects v1.0.1/v1.0.2 behavior where scanned PDFs received 0% OCR.
                String::new()
            } else {
                let pdf = pdfium.context("PDF asset present but Pdfium DLL unavailable")?;
                let mut page_texts = Vec::new();
                for_each_pdf_page(pdf, &full, |page| {
                    if page.needs_ocr
                        && let Some(img) = page.rendered
                    {
                        let rgb = img.to_rgb8();
                        let t = ocr
                            .recognize_image(&rgb)
                            .map_err(|e| core_indexer::IndexerError::Worker(e.to_string()))?;
                        if !t.trim().is_empty() {
                            page_texts.push(t);
                        }
                    } else if !page.text.trim().is_empty() {
                        page_texts.push(page.text);
                    }
                    Ok(())
                })?;
                page_texts.join("\n")
            }
        } else {
            let img = image::open(&full)?.to_rgb8();
            ocr.recognize_image(&img)?
        };
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if !(is_pdf && profile == OcrPipelineProfile::Legacy960) {
            lats.push(elapsed_ms);
        }

        let hay = text.to_lowercase();
        let stratum_key = a.stratum.clone().unwrap_or_else(|| a.category.clone());
        let st = by_stratum.entry(stratum_key).or_default();
        st.asset_count += 1;

        for tok in &a.expected_ocr_tokens {
            expected += 1;
            st.tokens_expected += 1;
            if hay.contains(&tok.to_lowercase()) {
                found += 1;
                st.tokens_found += 1;
            }
        }
        if let Some(ref ref_text) = a.expected_text
            && !ref_text.trim().is_empty()
        {
            let (ce, cr, _) = char_error_rate(ref_text, &text);
            let (we, wr, _) = word_error_rate(ref_text, &text);
            total_char_edits += ce;
            total_char_ref += cr;
            total_word_edits += we;
            total_word_ref += wr;
            st.char_edits += ce;
            st.char_ref_total += cr;
            st.word_edits += we;
            st.word_ref_total += wr;
        }
        peak_private_mb = peak_private_mb.max(read_process_memory_mb().private_mb);
    }

    drop(ocr);
    compact_process_heaps();
    std::thread::sleep(Duration::from_secs(2));
    let post_drop_private_mb = read_process_memory_mb().private_mb;

    for st in by_stratum.values_mut() {
        st.token_hit_rate = if st.tokens_expected == 0 {
            0.0
        } else {
            st.tokens_found as f32 / st.tokens_expected as f32
        };
        st.cer = (st.char_ref_total > 0).then_some(st.char_edits as f32 / st.char_ref_total as f32);
        st.wer = (st.word_ref_total > 0).then_some(st.word_edits as f32 / st.word_ref_total as f32);
    }

    let backend = if use_directml {
        "directml".to_string()
    } else {
        format!("cpu_avx2_{threads}t")
    };
    let profile_s = match profile {
        OcrPipelineProfile::HighResTiled => "high_res_tiled",
        OcrPipelineProfile::Legacy960 => "legacy_960",
    };
    let entry = OcrDuelEntry {
        label: label.to_string(),
        variant: variant.as_str().to_string(),
        profile: profile_s.to_string(),
        backend,
        asset_count: candidates.len(),
        latency_ms: latency_stats(&lats),
        peak_private_mb,
        post_drop_private_mb,
        tokens_found: found,
        tokens_expected: expected,
        token_hit_rate: if expected == 0 {
            0.0
        } else {
            found as f32 / expected as f32
        },
        cer: (total_char_ref > 0).then_some(total_char_edits as f32 / total_char_ref as f32),
        wer: (total_word_ref > 0).then_some(total_word_edits as f32 / total_word_ref as f32),
        by_stratum,
    };

    let cer_s = entry
        .cer
        .map_or_else(|| "n/a".into(), |v| format!("{:.2}%", v * 100.0));
    let wer_s = entry
        .wer
        .map_or_else(|| "n/a".into(), |v| format!("{:.2}%", v * 100.0));
    println!(
        "[OCR-DUEL {:<26}] hit={}/{} ({:.2}%) | CER={} WER={} | p50={:.1}ms p95={:.1}ms mean={:.1}ms | peak={:.1}MB drop={:.1}MB",
        entry.label,
        entry.tokens_found,
        entry.tokens_expected,
        entry.token_hit_rate * 100.0,
        cer_s,
        wer_s,
        entry.latency_ms.p50_ms,
        entry.latency_ms.p95_ms,
        entry.latency_ms.mean_ms,
        entry.peak_private_mb,
        entry.post_drop_private_mb
    );
    Ok(entry)
}

#[allow(clippy::too_many_arguments)]
fn run_ocr_duel(
    v5_dir: &Path,
    v6_dir: &Path,
    corpus_dir: &Path,
    pdfium_dll: &Path,
    device: &str,
    threads: usize,
    limit: usize,
    variant_arg: &str,
    json_out: &Path,
) -> Result<()> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    let mut candidates: Vec<&CorpusAsset> = manifest
        .assets
        .iter()
        .filter(|a| !a.expected_ocr_tokens.is_empty() || a.expected_text.is_some())
        .collect();
    if limit > 0 && candidates.len() > limit {
        candidates.truncate(limit);
    }

    let only_variant = if variant_arg.trim().eq_ignore_ascii_case("all") {
        None
    } else {
        Some(
            OcrVariant::from_str_opt(variant_arg)
                .ok_or_else(|| anyhow::anyhow!("invalid --variant '{variant_arg}'"))?,
        )
    };

    let needs_pdfium = candidates
        .iter()
        .any(|a| a.filename.to_ascii_lowercase().ends_with(".pdf"));
    let pdfium = if needs_pdfium && pdfium_dll.is_file() {
        let bindings = Pdfium::bind_to_library(pdfium_dll)?;
        Some(Pdfium::new(bindings))
    } else {
        None
    };

    let modes = parse_device_modes(device)?;
    let mut results = Vec::new();
    for &use_dml in &modes {
        let tag = if use_dml { "dml" } else { "cpu" };
        if (only_variant.is_none() || only_variant == Some(OcrVariant::V5Mobile))
            && resolve_ocr_models(v5_dir, Some(OcrVariant::V5Mobile)).is_some()
        {
            results.push(eval_single_ocr_config(
                &format!("v5_mobile_legacy_{tag}"),
                v5_dir,
                OcrVariant::V5Mobile,
                OcrPipelineProfile::Legacy960,
                use_dml,
                threads,
                corpus_dir,
                &candidates,
                pdfium.as_ref(),
            )?);
            results.push(eval_single_ocr_config(
                &format!("v5_mobile_tiled_{tag}"),
                v5_dir,
                OcrVariant::V5Mobile,
                OcrPipelineProfile::HighResTiled,
                use_dml,
                threads,
                corpus_dir,
                &candidates,
                pdfium.as_ref(),
            )?);
        }
        for variant in [
            OcrVariant::V6Tiny,
            OcrVariant::V6Small,
            OcrVariant::V6Medium,
        ] {
            if (only_variant.is_none() || only_variant == Some(variant))
                && resolve_ocr_models(v6_dir, Some(variant)).is_some()
            {
                results.push(eval_single_ocr_config(
                    &format!("{}_tiled_{tag}", variant.as_str().replace('-', "_")),
                    v6_dir,
                    variant,
                    OcrPipelineProfile::HighResTiled,
                    use_dml,
                    threads,
                    corpus_dir,
                    &candidates,
                    pdfium.as_ref(),
                )?);
            }
        }
    }

    anyhow::ensure!(
        !results.is_empty(),
        "no matching OCR variant found for --variant '{variant_arg}'"
    );

    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = serde_json::json!({
        "corpus_dir": corpus_dir.to_string_lossy(),
        "asset_count": candidates.len(),
        "results": results,
    });
    fs::write(json_out, serde_json::to_string_pretty(&payload)?)?;
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn run_ocr_probe(
    models_dir: &Path,
    corpus_dir: &Path,
    limit: usize,
    threads: usize,
    device: &str,
    variant_arg: &str,
    legacy: bool,
) -> Result<OcrProbeSummary> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    let preferred = parse_variant_opt(variant_arg)?;
    let files = resolve_ocr_models(models_dir, preferred)
        .with_context(|| format!("no OCR models found in {}", models_dir.display()))?;
    let profile = if legacy {
        OcrPipelineProfile::Legacy960
    } else {
        OcrPipelineProfile::HighResTiled
    };
    let candidates: Vec<&CorpusAsset> = manifest
        .assets
        .iter()
        .filter(|a| {
            (!a.expected_ocr_tokens.is_empty() || a.expected_text.is_some())
                && !a.filename.to_ascii_lowercase().ends_with(".pdf")
        })
        .take(limit)
        .collect();

    let mut last_summary = None;
    for use_dml in parse_device_modes(device)? {
        let entry = eval_single_ocr_config(
            &format!(
                "{}_{}_{}",
                files.variant.as_str(),
                if legacy { "legacy" } else { "tiled" },
                if use_dml { "dml" } else { "cpu" }
            ),
            models_dir,
            files.variant,
            profile,
            use_dml,
            threads,
            corpus_dir,
            &candidates,
            None,
        )?;
        last_summary = Some(OcrProbeSummary {
            backend: entry.backend,
            image_count: entry.asset_count,
            latency_ms: entry.latency_ms,
            peak_private_mb: entry.peak_private_mb,
            post_drop_private_mb: entry.post_drop_private_mb,
            tokens_found: entry.tokens_found,
            tokens_expected: entry.tokens_expected,
            token_hit_rate: entry.token_hit_rate,
        });
    }
    last_summary.context("no OCR probe executed")
}

fn synthetic_clustered_i8(seed: usize, anchors: &[[f32; EMBEDDING_DIM]]) -> [i8; EMBEDDING_DIM] {
    let base = &anchors[seed % anchors.len()];
    let mut state = (seed as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut v = [0.0f32; EMBEDDING_DIM];
    let mut norm_sq = 0.0f64;
    for (dst, &b) in v.iter_mut().zip(base.iter()) {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let u = ((state >> 40) as f32 / ((1u32 << 24) as f32)) - 0.5;
        let val = b + u * 0.06;
        *dst = val;
        norm_sq += (val as f64) * (val as f64);
    }
    let norm = norm_sq.sqrt().max(1e-8) as f32;
    let mut q = [0i8; EMBEDDING_DIM];
    for (dst, &val) in q.iter_mut().zip(v.iter()) {
        *dst = ((val / norm) * 127.0).round().clamp(-127.0, 127.0) as i8;
    }
    q
}

fn build_anchors(n: usize) -> Vec<[f32; EMBEDDING_DIM]> {
    let mut out = Vec::with_capacity(n);
    for a in 0..n {
        let mut state = (a as u64 + 7).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut v = [0.0f32; EMBEDDING_DIM];
        let mut ns = 0.0f64;
        for slot in &mut v {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let val = ((state >> 40) as f32 / ((1u32 << 24) as f32)) - 0.5;
            *slot = val;
            ns += (val as f64) * (val as f64);
        }
        let norm = ns.sqrt().max(1e-8) as f32;
        for slot in &mut v {
            *slot /= norm;
        }
        out.push(v);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn run_gate2_bench(
    models_dir: &Path,
    corpus_dir: &Path,
    pdfium_dll: &Path,
    worker_exe_opt: Option<PathBuf>,
    ocr_device_arg: &str,
    vector_count: usize,
    json_out: &Path,
    colab_stress_dir: Option<&Path>,
) -> Result<()> {
    let worker_exe = worker_exe_opt.unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("memex-worker.exe")))
            .unwrap_or_else(|| PathBuf::from("memex-worker.exe"))
    });
    let ocr_device = if ocr_device_arg.eq_ignore_ascii_case("dml") {
        OcrDevice::DirectMl
    } else {
        OcrDevice::Cpu
    };

    println!(
        "[GATE2] worker={} ocr_device={}",
        worker_exe.display(),
        ocr_device.as_arg()
    );

    let anchors = build_anchors(64);
    let domains = [
        (
            "dark_code",
            AssetKind::Image,
            "png",
            "dark mode rust code screenshot DirectMLExecutionProvider captura código",
        ),
        (
            "diagram",
            AssetKind::Image,
            "png",
            "software architecture diagram NTFS watcher SQLite WAL diagrama bloques",
        ),
        (
            "pdf_page",
            AssetKind::Pdf,
            "pdf",
            "technical specification PDF page vector diagram trazado vectorial",
        ),
        (
            "note",
            AssetKind::Text,
            "md",
            "markdown engineering note benchmark latency optimización memoria",
        ),
    ];

    // 1. 100k hybrid search & rebuild benchmark.
    let stress_dir = tempfile::tempdir()?;
    let db = MemexDb::open(stress_dir.path())?;
    let root_id = db.register_root(stress_dir.path())?;
    let delta_count = 500usize.min(vector_count / 10);
    let base_count = vector_count.saturating_sub(delta_count);

    let mut real_vecs: Vec<[i8; EMBEDDING_DIM]> = Vec::new();
    let mut real_meta: Vec<(String, AssetKind, String)> = Vec::new();
    if let Some(cdir) = colab_stress_dir {
        use std::io::{BufRead, BufReader, Read};
        let bin_path = cdir.join("stress_100k.bin");
        let meta_path = cdir.join("stress_100k_meta.jsonl");
        let mut fbin =
            fs::File::open(&bin_path).with_context(|| format!("missing {}", bin_path.display()))?;
        let mut raw = Vec::new();
        fbin.read_to_end(&mut raw)?;
        let available = raw.len() / EMBEDDING_DIM;
        let take = available.min(vector_count);
        real_vecs.reserve(take);
        for chunk in raw[..take * EMBEDDING_DIM].as_chunks::<EMBEDDING_DIM>().0 {
            let mut v = [0i8; EMBEDDING_DIM];
            for (dst, &b) in v.iter_mut().zip(chunk.iter()) {
                *dst = b as i8;
            }
            real_vecs.push(v);
        }
        #[derive(Deserialize)]
        struct MetaRow {
            rel_path: String,
            kind: String,
            extracted_text: String,
        }
        let fmeta = BufReader::new(fs::File::open(&meta_path)?);
        real_meta.reserve(take);
        for line in fmeta.lines().take(take) {
            let row: MetaRow = serde_json::from_str(&line?)?;
            let k = match row.kind.as_str() {
                "image" => AssetKind::Image,
                "pdf" => AssetKind::Pdf,
                _ => AssetKind::Text,
            };
            real_meta.push((row.rel_path, k, row.extracted_text));
        }
        println!(
            "[GATE2] loaded {} REAL Colab SigLIP 2 vectors from {}",
            real_vecs.len(),
            cdir.display()
        );
    }

    println!("[GATE2] bulk inserting {vector_count} rows into SQLite WAL + FTS5...");
    let t_ins = Instant::now();
    db.bulk_insert_stress_units(root_id, base_count, DEFAULT_SPACE_ID, |i| {
        if i < real_vecs.len() && i < real_meta.len() {
            let (rel, kind, txt) = &real_meta[i];
            (rel.clone(), *kind, txt.clone(), real_vecs[i])
        } else {
            let (cat, kind, ext, text) = domains[i % domains.len()];
            let rel = format!("{cat}/b{:02}/item_{i:06}.{ext}", i % 100);
            let snippet = format!("{text} token_{} mod_{}", i % 256, i % 16);
            (rel, kind, snippet, synthetic_clustered_i8(i, &anchors))
        }
    })?;
    println!(
        "[GATE2] SQLite bulk insert ({base_count}) took {:.2}s",
        t_ins.elapsed().as_secs_f64()
    );

    let t_build = Instant::now();
    let built = db.rebuild_vector_index()?;
    let first_build_ms = t_build.elapsed().as_secs_f64() * 1000.0;
    println!("[GATE2] initial main.usearch build ({built} vecs) took {first_build_ms:.1} ms");

    // Add live delta vectors (<= 2,000) to test base_view mmap + delta merge!
    for i in base_count..vector_count {
        let (rel, kind, snippet, vec_i8) = if i < real_vecs.len() && i < real_meta.len() {
            let (r, k, t) = &real_meta[i];
            (r.clone(), *k, t.clone(), real_vecs[i])
        } else {
            let (cat, kind, ext, text) = domains[i % domains.len()];
            (
                format!("{cat}/delta/item_{i:06}.{ext}"),
                kind,
                format!("{text} token_{} mod_{}", i % 256, i % 16),
                synthetic_clustered_i8(i, &anchors),
            )
        };
        let mut fid = [0u8; 16];
        fid[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
        let mut hash = [0u8; 32];
        hash[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
        let outcome = db.reconcile_or_upsert_asset(&AssetInput {
            root_id,
            rel_path: rel,
            kind,
            volume_serial: 99,
            file_id_128: fid,
            size_bytes: 1024,
            mtime_ns: i as i64,
            blake3_hash: hash,
        })?;
        let ReconcileOutcome::NeedsIngest { asset_id } = outcome else {
            continue;
        };
        db.commit_indexed_units(
            asset_id,
            None,
            None,
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: snippet,
                thumb_key: None,
                vec_int8: Some(vec_i8),
            }],
        )?;
    }

    let queries = [
        "dark mode rust code",
        "diagrama de bloques",
        "vector diagram PDF",
        "optimizacion memoria",
        "SQLite WAL DirectML",
        "token_42 mod_5",
        "captura codigo",
        "architecture watcher",
        "trazado vectorial",
        "benchmark latency",
    ];

    // Warmup 5 queries.
    for i in 0..5 {
        let qv = synthetic_clustered_i8(i, &anchors);
        let _ = db.search_hybrid(
            queries[i % queries.len()],
            Some(&qv),
            &SearchFilter::default(),
            20,
        )?;
    }
    let mut query_lats = Vec::with_capacity(50);
    let mut lex_lats = Vec::with_capacity(50);
    let mut vec_lats = Vec::with_capacity(50);
    for i in 0..50 {
        let qv = if !real_vecs.is_empty() {
            real_vecs[(i * 1973) % real_vecs.len()]
        } else {
            synthetic_clustered_i8(i * 13, &anchors)
        };
        let qtxt = queries[i % queries.len()];
        let t_l = Instant::now();
        let _ = db.search_hybrid(qtxt, None, &SearchFilter::default(), 20)?;
        lex_lats.push(t_l.elapsed().as_secs_f64() * 1000.0);
        let t_v = Instant::now();
        let _ = db.search_hybrid("", Some(&qv), &SearchFilter::default(), 20)?;
        vec_lats.push(t_v.elapsed().as_secs_f64() * 1000.0);
        let t0 = Instant::now();
        let hits = db.search_hybrid(qtxt, Some(&qv), &SearchFilter::default(), 20)?;
        query_lats.push(t0.elapsed().as_secs_f64() * 1000.0);
        anyhow::ensure!(!hits.is_empty(), "hybrid search returned empty results");
    }
    let lex_s = latency_stats(&lex_lats);
    let vec_s = latency_stats(&vec_lats);
    println!(
        "[PROFILE] lex_only mean={:.2} ms (p50={:.2}) | vec_only mean={:.2} ms (p50={:.2})",
        lex_s.mean_ms, lex_s.p50_ms, vec_s.mean_ms, vec_s.p50_ms
    );
    let hybrid_latency_ms = latency_stats(&query_lats);
    println!(
        "[GATE2] Hybrid query (50 EN/ES): mean={:.2} ms  p50={:.2} ms  p95={:.2} ms",
        hybrid_latency_ms.mean_ms, hybrid_latency_ms.p50_ms, hybrid_latency_ms.p95_ms
    );

    // Phase 4: collection_id-filtered hybrid search (100k) + merge_collections (1,200 -> 800, 400 dup).
    let (collection_hybrid_latency_ms, collection_merge_1k_ms) = if vector_count >= 2_000 {
        let now = now_ms();
        // Warm cached SQLite statements for steady-state merge measurement.
        let ws = db.create_collection("_warm_s", CollectionColor::Emerald, now)?;
        let wt = db.create_collection("_warm_t", CollectionColor::Cobalt, now)?;
        db.assign_assets_to_collection(ws.id, &[1], now)?;
        let _ = db.merge_collections(ws.id, wt.id, false, now)?;
        db.delete_collection(wt.id)?;

        let src_col = db.create_collection("Gate2 Source", CollectionColor::Ochre, now)?;
        let dst_col = db.create_collection("Gate2 Target", CollectionColor::Emerald, now)?;
        let src_ids: Vec<i64> = (1..=1_200i64).collect();
        let dst_ids: Vec<i64> = (801..=1_600i64).collect();
        db.assign_assets_to_collection(src_col.id, &src_ids, now)?;
        db.assign_assets_to_collection(dst_col.id, &dst_ids, now)?;

        let t_merge = Instant::now();
        let merge_res = db.merge_collections(src_col.id, dst_col.id, false, now + 1)?;
        let merge_ms = t_merge.elapsed().as_secs_f64() * 1000.0;
        anyhow::ensure!(
            merge_res.merged_count == 800
                && merge_res.duplicate_count == 400
                && merge_res.total_after == 1_600,
            "unexpected merge_collections counts: {merge_res:?}"
        );
        println!(
            "[GATE2] merge_collections (1,200 -> 800, 400 dup): {merge_ms:.3} ms (target < 1.0 ms)"
        );

        let col_filter = SearchFilter {
            root_id: None,
            kind: None,
            collection_id: Some(dst_col.id),
        };
        for i in 0..5 {
            let qv = if !real_vecs.is_empty() {
                real_vecs[(i * 1973) % real_vecs.len()]
            } else {
                synthetic_clustered_i8(i, &anchors)
            };
            let _ = db.search_hybrid(queries[i % queries.len()], Some(&qv), &col_filter, 20)?;
        }
        let mut col_lats = Vec::with_capacity(50);
        for i in 0..50 {
            let qv = if !real_vecs.is_empty() {
                real_vecs[(i * 1973) % real_vecs.len()]
            } else {
                synthetic_clustered_i8(i * 13, &anchors)
            };
            let t0 = Instant::now();
            let hits = db.search_hybrid(queries[i % queries.len()], Some(&qv), &col_filter, 20)?;
            col_lats.push(t0.elapsed().as_secs_f64() * 1000.0);
            anyhow::ensure!(
                !hits.is_empty(),
                "collection-filtered hybrid search returned empty results"
            );
        }
        let col_stats = latency_stats(&col_lats);
        println!(
            "[GATE2] Hybrid search filtered by collection_id (100k, 1,600 in folder): mean={:.2} ms  p50={:.2} ms  p95={:.2} ms",
            col_stats.mean_ms, col_stats.p50_ms, col_stats.p95_ms
        );
        anyhow::ensure!(
            col_stats.mean_ms < 35.0 && col_stats.p95_ms < 35.0,
            "collection_id filtered search exceeded 35 ms budget: mean={:.2} p95={:.2}",
            col_stats.mean_ms,
            col_stats.p95_ms
        );
        (Some(col_stats), Some(merge_ms))
    } else {
        (None, None)
    };

    // Delete main.usearch and verify full rebuild from SQLite BLOBs.
    let main_idx = db.data_dir().join("main.usearch");
    db.vector_store().close_view()?;
    fs::remove_file(&main_idx)?;
    let t_reb = Instant::now();
    let rebuilt_count = db.rebuild_vector_index()?;
    let usearch_rebuild_ms = t_reb.elapsed().as_secs_f64() * 1000.0;
    anyhow::ensure!(
        rebuilt_count == vector_count,
        "expected {vector_count} rebuilt, got {rebuilt_count}"
    );
    println!(
        "[GATE2] rebuilt main.usearch ({rebuilt_count} vecs) from SQLite in {usearch_rebuild_ms:.1} ms"
    );
    let sqlite_integrity_ok = db.integrity_check()?;
    drop(db);
    drop(stress_dir);

    // 2. Real end-to-end rename/move + crash recovery + PDF multimodal via disposable memex-worker.exe.
    let e2e_tmp = tempfile::tempdir()?;
    let watch_dir = e2e_tmp.path().join("watched");
    let db_dir = e2e_tmp.path().join("db");
    let cache_dir = e2e_tmp.path().join("cache");
    fs::create_dir_all(&watch_dir)?;

    let img_src = corpus_dir.join("code_01_rust_directml.png");
    let img_dst = watch_dir.join("sample_code.png");
    fs::copy(&img_src, &img_dst)?;
    let pdf_src = corpus_dir.join("pdfs").join("architecture_diagrams.pdf");
    let pdf_dst = watch_dir.join("architecture_diagrams.pdf");
    fs::copy(&pdf_src, &pdf_dst)?;
    let scanned_src = corpus_dir.join("pdfs").join("scanned_diagram_lowtext.pdf");
    let has_scanned_pdf = scanned_src.is_file();
    if has_scanned_pdf {
        fs::copy(&scanned_src, watch_dir.join("scanned_diagram_lowtext.pdf"))?;
    }
    fs::write(
        watch_dir.join("notes.md"),
        "Memex notas técnicas búsqueda híbrida en Windows",
    )?;

    let mut worker = WorkerClient::new(WorkerConfig {
        worker_exe,
        models_dir: models_dir.to_path_buf(),
        pdfium_dll: pdfium_dll.to_path_buf(),
        idle_timeout_secs: 60,
        ocr_device,
        text_model: None,
        tokenizer: None,
        vision_model: None,
    });

    let e2e_db = MemexDb::open(&db_dir)?;
    let e2e_root = e2e_db.register_root(&watch_dir)?;
    let _ = reconcile_directory_diff(&e2e_db, e2e_root, &watch_dir, now_ms())?;
    let drain = drain_pending_jobs(&e2e_db, &cache_dir, &mut worker, now_ms())?;
    println!("[GATE2] E2E initial drain: {drain:?}");
    let expected_pdfs = if has_scanned_pdf { 2 } else { 1 };
    anyhow::ensure!(
        drain.failed == 0
            && drain.images_indexed == 1
            && drain.pdfs_indexed == expected_pdfs
            && drain.text_indexed == 1
    );

    if has_scanned_pdf {
        let sc_asset = e2e_db
            .get_asset_by_rel_path(e2e_root, "scanned_diagram_lowtext.pdf")?
            .context("missing scanned_diagram_lowtext.pdf")?;
        let sc_units = e2e_db.unit_ids_for_asset(sc_asset.id)?;
        let mut sc_chars = 0usize;
        for uid in sc_units {
            if let Some(detail) = e2e_db.get_unit_detail(uid)? {
                sc_chars += detail.extracted_text.trim().chars().count();
            }
        }
        println!("[GATE2] scanned PDF OCR chars extracted via worker: {sc_chars}");
        anyhow::ensure!(sc_chars > 0, "scanned PDF OCR produced empty text");
    }

    let orig_asset = e2e_db
        .get_asset_by_rel_path(e2e_root, "sample_code.png")?
        .context("missing sample_code.png")?;
    let orig_units = e2e_db.unit_ids_for_asset(orig_asset.id)?;
    let pdf_asset = e2e_db
        .get_asset_by_rel_path(e2e_root, "architecture_diagrams.pdf")?
        .context("missing pdf")?;
    let pdf_units = e2e_db.unit_ids_for_asset(pdf_asset.id)?;
    let pdf_multimodal_ok = pdf_units.len() == 3;

    // Rename & move sample_code.png -> moved/renamed_code.png and verify 0 worker/GPU calls.
    let calls_before_move = worker.calls_count;
    let moved_dir = watch_dir.join("moved");
    fs::create_dir_all(&moved_dir)?;
    let moved_path = moved_dir.join("renamed_code.png");
    fs::rename(&img_dst, &moved_path)?;
    let t_move = now_ms();
    let _ = e2e_db.mark_missing(e2e_root, "sample_code.png", t_move)?;
    let id = read_file_identity_with_retry(&moved_path)?;
    let outcome = e2e_db.reconcile_or_upsert_asset(&AssetInput {
        root_id: e2e_root,
        rel_path: "moved/renamed_code.png".into(),
        kind: AssetKind::Image,
        volume_serial: id.volume_serial,
        file_id_128: id.file_id_128,
        size_bytes: id.size_bytes,
        mtime_ns: id.mtime_ns,
        blake3_hash: id.blake3_hash,
    })?;
    let _ = drain_pending_jobs(&e2e_db, &cache_dir, &mut worker, t_move + 10)?;
    let moved_asset = e2e_db
        .get_asset_by_rel_path(e2e_root, "moved/renamed_code.png")?
        .context("missing moved asset")?;
    let moved_units = e2e_db.unit_ids_for_asset(moved_asset.id)?;
    let rename_move_gpu_calls = worker.calls_count - calls_before_move;
    let rename_move_preserved_unit = matches!(outcome, ReconcileOutcome::ReconciledMove { .. })
        && moved_asset.id == orig_asset.id
        && moved_units == orig_units
        && rename_move_gpu_calls == 0;

    // Crash recovery check: enqueue pending job, drop DB abruptly, reopen and confirm integrity + resumability.
    let crash_note = watch_dir.join("crash_recovery.md");
    fs::write(&crash_note, "crash recovery test note")?;
    let cid = read_file_identity_with_retry(&crash_note)?;
    let _ = e2e_db.reconcile_or_upsert_asset(&AssetInput {
        root_id: e2e_root,
        rel_path: "crash_recovery.md".into(),
        kind: AssetKind::Text,
        volume_serial: cid.volume_serial,
        file_id_128: cid.file_id_128,
        size_bytes: cid.size_bytes,
        mtime_ns: cid.mtime_ns,
        blake3_hash: cid.blake3_hash,
    })?;
    drop(e2e_db);

    let reopened = MemexDb::open(&db_dir)?;
    let integrity_after_crash = reopened.integrity_check()?;
    let pending_after_crash = reopened.pending_jobs(10, now_ms())?;
    let crash_drain = drain_pending_jobs(&reopened, &cache_dir, &mut worker, now_ms())?;
    let crash_recovery_ok =
        integrity_after_crash && pending_after_crash.len() == 1 && crash_drain.text_indexed == 1;
    drop(reopened);

    // Shutdown worker cleanly and verify idle CLI RAM < 25 MB.
    let worker_peak_private_mb = worker.peak_private_mb();
    worker.shutdown();
    compact_process_heaps();
    std::thread::sleep(Duration::from_secs(5));
    let idle = read_process_memory_mb();

    let report = Gate2Report {
        vector_count,
        delta_count,
        query_count: query_lats.len(),
        hybrid_latency_ms,
        usearch_rebuild_ms,
        sqlite_integrity_ok,
        rename_move_preserved_unit,
        rename_move_gpu_calls,
        crash_recovery_ok,
        pdf_multimodal_ok,
        ocr_device_selected: ocr_device.as_arg().into(),
        ocr_probe_cpu: None,
        worker_peak_private_mb,
        cli_idle_private_mb: idle.private_mb,
        cli_idle_working_set_mb: idle.working_set_mb,
        collection_hybrid_latency_ms,
        collection_merge_1k_ms,
    };

    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(json_out, serde_json::to_string_pretty(&report)?)?;

    println!("\n=== GATE 2 SUMMARY ===");
    println!(
        "Vectors: {} ({base_count} mmap + {delta_count} delta)",
        report.vector_count
    );
    println!(
        "Hybrid query (50 EN/ES): mean={:.2} ms  p50={:.2} ms  p95={:.2} ms  (target < 15 ms)",
        report.hybrid_latency_ms.mean_ms,
        report.hybrid_latency_ms.p50_ms,
        report.hybrid_latency_ms.p95_ms
    );
    println!(
        "Rebuild main.usearch:    {:.1} ms (0 GPU)",
        report.usearch_rebuild_ms
    );
    println!("SQLite integrity_check:  {}", report.sqlite_integrity_ok);
    println!(
        "Rename/Move preserved:   {} (gpu_calls={})",
        report.rename_move_preserved_unit, report.rename_move_gpu_calls
    );
    println!("Crash recovery OK:       {}", report.crash_recovery_ok);
    println!(
        "PDF multimodal OK:       {} (3/3 pages)",
        report.pdf_multimodal_ok
    );
    println!(
        "Worker peak RAM:         {:.2} MB (target < 1200 MB)",
        report.worker_peak_private_mb
    );
    println!(
        "CLI idle RAM (5s):       private={:.2} MB  working_set={:.2} MB (target < 25 MB)",
        report.cli_idle_private_mb, report.cli_idle_working_set_mb
    );
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn run_verify_pruned(models_dir: &Path, pruned_dir: &Path, corpus_dir: &Path) -> Result<()> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    let mut vis = SiglipVisionEncoder::load(&models_dir.join("vision_model_fp16.onnx"))?;
    let mut img_vecs = Vec::with_capacity(manifest.assets.len());
    for a in &manifest.assets {
        img_vecs.push(vis.encode_path(&corpus_dir.join(&a.filename))?);
    }
    drop(vis);
    compact_process_heaps();

    let eval_one = |label: &str, model_p: &Path, tok_p: &Path| -> Result<()> {
        let mut tenc = SiglipTextEncoder::load(model_p, tok_p, 4)?;
        let load_mb = read_process_memory_mb().private_mb;
        for q in manifest.queries.iter().take(3) {
            let _ = tenc.encode(&q.query)?;
        }
        let mut lats = Vec::with_capacity(manifest.queries.len() * 3);
        let mut qvecs = Vec::with_capacity(manifest.queries.len());
        for iter in 0..3 {
            for q in &manifest.queries {
                let t0 = Instant::now();
                let v = tenc.encode(&q.query)?;
                lats.push(t0.elapsed().as_secs_f64() * 1000.0);
                if iter == 0 {
                    qvecs.push(v);
                }
            }
        }
        let ls = latency_stats(&lats);
        let en = evaluate_retrieval(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            Some("en"),
        );
        let es = evaluate_retrieval(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            Some("es"),
        );
        let all = evaluate_retrieval(&manifest.queries, &qvecs, &manifest.assets, &img_vecs, None);
        println!(
            "[VERIFY {label}] mean={:.2} ms p50={:.2} ms p95={:.2} ms | RAM={:.2} MB | EN R@1={:.1}% ES R@1={:.1}% ALL R@1={:.1}% R@5={:.1}% MRR={:.3}",
            ls.mean_ms,
            ls.p50_ms,
            ls.p95_ms,
            load_mb,
            en.recall_at_1 * 100.0,
            es.recall_at_1 * 100.0,
            all.recall_at_1 * 100.0,
            all.recall_at_5 * 100.0,
            all.mrr
        );
        drop(tenc);
        compact_process_heaps();
        std::thread::sleep(Duration::from_secs(1));
        Ok(())
    };

    eval_one(
        "BASELINE_256K",
        &models_dir.join("text_model_int8.onnx"),
        &models_dir.join("tokenizer.json"),
    )?;
    eval_one(
        "PRUNED_50K",
        &pruned_dir.join("text_model_pruned_int8.onnx"),
        &pruned_dir.join("tokenizer_pruned.json"),
    )?;
    Ok(())
}

fn run_verify_phase4(
    baseline_dir: &Path,
    candidate_dir: &Path,
    corpus_dir: &Path,
    json_out: &Path,
) -> Result<()> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    let ocr_bytes: u64 = [
        "pp-ocrv5_mobile_det.onnx",
        "latin_pp-ocrv5_mobile_rec.onnx",
        "ppocrv5_latin_dict.txt",
    ]
    .iter()
    .map(|f| fs::metadata(baseline_dir.join(f)).map_or(0, |m| m.len()))
    .sum();

    let eval_pair = |label: &str, text_p: &Path, tok_p: &Path, vis_p: &Path| -> serde_json::Value {
        let bundle_bytes = fs::metadata(text_p).map_or(0, |m| m.len())
            + fs::metadata(tok_p).map_or(0, |m| m.len())
            + fs::metadata(vis_p).map_or(0, |m| m.len())
            + ocr_bytes;
        let run_res = (|| -> Result<serde_json::Value> {
            let mut vis = SiglipVisionEncoder::load(vis_p)?;
            let mut img_vecs = Vec::with_capacity(manifest.assets.len());
            let mut vis_lats = Vec::with_capacity(manifest.assets.len());
            for (i, a) in manifest.assets.iter().enumerate() {
                let p = corpus_dir.join(&a.filename);
                if i == 0 {
                    let _ = vis.encode_path(&p)?;
                }
                let t0 = Instant::now();
                let v = vis.encode_path(&p)?;
                vis_lats.push(t0.elapsed().as_secs_f64() * 1000.0);
                img_vecs.push(v);
            }
            drop(vis);
            compact_process_heaps();

            let mut tenc = SiglipTextEncoder::load(text_p, tok_p, 4)?;
            for q in manifest.queries.iter().take(2) {
                let _ = tenc.encode(&q.query)?;
            }
            let mut txt_lats = Vec::with_capacity(manifest.queries.len());
            let mut qvecs = Vec::with_capacity(manifest.queries.len());
            for q in &manifest.queries {
                let t0 = Instant::now();
                let v = tenc.encode(&q.query)?;
                txt_lats.push(t0.elapsed().as_secs_f64() * 1000.0);
                qvecs.push(v);
            }
            drop(tenc);
            compact_process_heaps();

            let en = evaluate_retrieval(
                &manifest.queries,
                &qvecs,
                &manifest.assets,
                &img_vecs,
                Some("en"),
            );
            let es = evaluate_retrieval(
                &manifest.queries,
                &qvecs,
                &manifest.assets,
                &img_vecs,
                Some("es"),
            );
            let all =
                evaluate_retrieval(&manifest.queries, &qvecs, &manifest.assets, &img_vecs, None);
            let vl = latency_stats(&vis_lats);
            let tl = latency_stats(&txt_lats);
            println!(
                "[PHASE4 {label}] size={:.1}MiB | vis={:.1}ms (p95 {:.1}) | txt={:.1}ms | EN R@1={:.1}% ES R@1={:.1}% ALL R@1={:.1}% R@5={:.1}% MRR={:.3}",
                bundle_bytes as f64 / 1_048_576.0,
                vl.mean_ms,
                vl.p95_ms,
                tl.mean_ms,
                en.recall_at_1 * 100.0,
                es.recall_at_1 * 100.0,
                all.recall_at_1 * 100.0,
                all.recall_at_5 * 100.0,
                all.mrr
            );
            Ok(serde_json::json!({
                "label": label,
                "ok": true,
                "vision_file": vis_p.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                "bundle_mb_with_ocr": (bundle_bytes as f64 / 1_048_576.0 * 100.0).round() / 100.0,
                "vision_latency_ms": vl,
                "text_latency_ms": tl,
                "en": en,
                "es": es,
                "all": all,
            }))
        })();
        match run_res {
            Ok(val) => val,
            Err(err) => {
                println!("[PHASE4 {label}] ERROR: {err}");
                serde_json::json!({
                    "label": label,
                    "ok": false,
                    "error": err.to_string(),
                    "bundle_mb_with_ocr": (bundle_bytes as f64 / 1_048_576.0 * 100.0).round() / 100.0,
                })
            }
        }
    };

    let results = vec![
        eval_pair(
            "BASELINE_P2_FP16",
            &baseline_dir.join("text_model_pruned_int8.onnx"),
            &baseline_dir.join("tokenizer_pruned.json"),
            &baseline_dir.join("vision_model_fp16.onnx"),
        ),
        eval_pair(
            "LORA_P4_FP16",
            &candidate_dir.join("text_model_pruned_int8.onnx"),
            &candidate_dir.join("tokenizer_pruned.json"),
            &candidate_dir.join("vision_model_fp16.onnx"),
        ),
        eval_pair(
            "LORA_P4_INT8_CAL",
            &candidate_dir.join("text_model_pruned_int8.onnx"),
            &candidate_dir.join("tokenizer_pruned.json"),
            &candidate_dir.join("vision_model_calibrated_int8.onnx"),
        ),
    ];

    let payload = serde_json::json!({
        "corpus_assets": manifest.assets.len(),
        "corpus_queries": manifest.queries.len(),
        "results": results,
    });
    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(json_out, serde_json::to_string_pretty(&payload)?)?;
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn run_seed_app(
    data_dir: &Path,
    models_dir: &Path,
    corpus_dir: &Path,
    pdfium_dll: &Path,
    worker_exe_opt: Option<PathBuf>,
) -> Result<()> {
    let worker_exe = worker_exe_opt.unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("memex-worker.exe")))
            .unwrap_or_else(|| PathBuf::from("memex-worker.exe"))
    });
    let sample_dir = data_dir.join("sample_watched");
    let cache_dir = data_dir.join("cache");
    fs::create_dir_all(&sample_dir)?;

    let picks = [
        "code_01_rust_directml.png",
        "code_04_sql_schema.png",
        "code_05_terminal_err32.png",
        "diag_01_ingestion_pipeline.png",
        "diag_02_hybrid_search.png",
        "chart_02_ram_curve.png",
        "ultrawide_01_pipeline.png",
        "scene_sunset_01.png",
        "ui_kanban_01.png",
        "ui_kpi_01.png",
    ];
    for name in picks {
        let src = corpus_dir.join(name);
        if src.exists() {
            fs::copy(&src, sample_dir.join(name))?;
        }
    }
    let pdf_src = corpus_dir.join("pdfs").join("architecture_diagrams.pdf");
    if pdf_src.exists() {
        fs::copy(&pdf_src, sample_dir.join("architecture_diagrams.pdf"))?;
    }
    fs::write(
        sample_dir.join("release_notes.md"),
        "# Memex Architecture Notes\nLocal-first multimodal retrieval under 15 ms using SQLite WAL, FTS5 BM25, usearch HNSW mmap, and disposable DirectML workers.\nResumen: búsqueda bilingüe EN/ES sin bloquear archivos del usuario.\n",
    )?;

    let db = MemexDb::open(data_dir)?;
    let root_id = db.register_root(&sample_dir)?;
    let _ = reconcile_directory_diff(&db, root_id, &sample_dir, now_ms())?;
    let mut worker = WorkerClient::new(WorkerConfig {
        worker_exe,
        models_dir: models_dir.to_path_buf(),
        pdfium_dll: pdfium_dll.to_path_buf(),
        idle_timeout_secs: 60,
        ocr_device: OcrDevice::Cpu,
        text_model: None,
        tokenizer: None,
        vision_model: None,
    });
    let stats = drain_pending_jobs(&db, &cache_dir, &mut worker, now_ms())?;
    worker.shutdown();
    println!("[SEED] app_data={} stats={stats:?}", data_dir.display());
    Ok(())
}

fn run_build_manifest(
    models_dir: &Path,
    base_url: &str,
    release_id: &str,
    vision_file: &str,
    out: &Path,
) -> Result<()> {
    let entries = [
        (
            "text_model",
            "text_model_pruned_int8.onnx",
            "Text encoder (EN/ES/Code INT8)",
        ),
        ("tokenizer", "tokenizer_pruned.json", "Pruned 50k tokenizer"),
        ("vision_model", vision_file, "Visual encoder (DirectML)"),
        (
            "ocr_det",
            "pp-ocrv5_mobile_det.onnx",
            "OCR detector (PP-OCRv5)",
        ),
        (
            "ocr_rec",
            "latin_pp-ocrv5_mobile_rec.onnx",
            "OCR recognizer (Latin EN/ES)",
        ),
        ("ocr_dict", "ppocrv5_latin_dict.txt", "OCR character table"),
    ];
    let mut artifacts = Vec::new();
    let mut total_bytes = 0u64;
    for (id, filename, role) in entries {
        let p = models_dir.join(filename);
        if !p.is_file() {
            anyhow::bail!("missing required artifact: {}", p.display());
        }
        let size_bytes = fs::metadata(&p)?.len();
        let sha256 = sha256_file(&p)?;
        total_bytes += size_bytes;
        artifacts.push(memex_types::ModelManifestArtifact {
            id: id.into(),
            filename: filename.into(),
            relative_url: filename.into(),
            size_bytes,
            sha256,
            required: true,
            role: role.into(),
        });
    }
    let manifest = memex_types::ModelManifest {
        schema_version: 1,
        release_id: release_id.into(),
        base_url: base_url.trim_end_matches('/').into(),
        artifacts,
    };
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, serde_json::to_string_pretty(&manifest)?)?;
    println!(
        "[MANIFEST] wrote {} ({} files, {:.2} MiB)",
        out.display(),
        manifest.artifacts.len(),
        total_bytes as f64 / 1_048_576.0
    );
    Ok(())
}

#[derive(Debug, Serialize)]
struct QueryEvalRow {
    index: usize,
    query: String,
    lang: String,
    is_short: bool,
    is_unaccented_es: bool,
    is_bilingual_jargon: bool,
    relevant_categories: Vec<String>,
    rank: Option<usize>,
    top1_file: String,
    top1_category: String,
    top1_score: f32,
    cosine_vs_ref: Option<f32>,
}

fn parse_semantic_spec(raw: &str) -> Result<(String, PathBuf, PathBuf)> {
    let mut parts = raw.splitn(3, '=');
    let label = parts
        .next()
        .filter(|s| !s.trim().is_empty())
        .context("spec missing LABEL")?;
    let model = parts
        .next()
        .filter(|s| !s.trim().is_empty())
        .context("spec missing TEXT_ONNX")?;
    let tok = parts
        .next()
        .filter(|s| !s.trim().is_empty())
        .context("spec missing TOKENIZER_JSON")?;
    Ok((
        label.trim().to_string(),
        PathBuf::from(model.trim()),
        PathBuf::from(tok.trim()),
    ))
}

fn evaluate_semantic_subset<F>(
    queries: &[CorpusQuery],
    query_vecs: &[[f32; EMBEDDING_DIM]],
    assets: &[CorpusAsset],
    doc_vecs: &[[f32; EMBEDDING_DIM]],
    predicate: F,
) -> RetrievalMetrics
where
    F: Fn(&CorpusQuery) -> bool,
{
    let mut q_count = 0usize;
    let mut r1 = 0usize;
    let mut r5 = 0usize;
    let mut rr_sum = 0.0f64;

    for (q, qv) in queries.iter().zip(query_vecs.iter()) {
        if !predicate(q) {
            continue;
        }
        let mut scores: Vec<(usize, f32)> = doc_vecs
            .iter()
            .enumerate()
            .map(|(i, dv)| (i, cosine_similarity(qv, dv)))
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));

        let mut first_rel_rank: Option<usize> = None;
        for (rank_idx, (doc_idx, _)) in scores.iter().enumerate() {
            if q.relevant_categories.contains(&assets[*doc_idx].category) {
                first_rel_rank = Some(rank_idx + 1);
                break;
            }
        }
        if let Some(rank) = first_rel_rank {
            if rank == 1 {
                r1 += 1;
            }
            if rank <= 5 {
                r5 += 1;
            }
            rr_sum += 1.0 / rank as f64;
        }
        q_count += 1;
    }

    if q_count == 0 {
        return RetrievalMetrics {
            query_count: 0,
            recall_at_1: 0.0,
            recall_at_5: 0.0,
            mrr: 0.0,
        };
    }

    RetrievalMetrics {
        query_count: q_count,
        recall_at_1: r1 as f32 / q_count as f32,
        recall_at_5: r5 as f32 / q_count as f32,
        mrr: (rr_sum / q_count as f64) as f32,
    }
}

fn has_spanish_diacritic(s: &str) -> bool {
    s.chars().any(|c| "áéíóúüñÁÉÍÓÚÜÑ¡¿".contains(c))
}

fn run_eval_semantic(
    corpus_dir: &Path,
    vision_model: &Path,
    pdfium_dll: &Path,
    specs: &[String],
    json_out: &Path,
) -> Result<()> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    anyhow::ensure!(!manifest.assets.is_empty(), "empty semantic corpus");
    anyhow::ensure!(!manifest.queries.is_empty(), "empty semantic queries");

    let parsed_specs: Vec<(String, PathBuf, PathBuf)> = specs
        .iter()
        .map(|s| parse_semantic_spec(s))
        .collect::<Result<Vec<_>>>()?;

    let needs_pdfium = manifest
        .assets
        .iter()
        .any(|a| a.filename.to_ascii_lowercase().ends_with(".pdf"));
    let pdfium = if needs_pdfium {
        let bindings = Pdfium::bind_to_library(pdfium_dll)
            .with_context(|| format!("failed to bind PDFium at {}", pdfium_dll.display()))?;
        Some(Pdfium::new(bindings))
    } else {
        None
    };

    println!(
        "[EVAL-SEM] Encoding {} assets with frozen vision encoder {}",
        manifest.assets.len(),
        vision_model.display()
    );
    let mut vis = SiglipVisionEncoder::load(vision_model)?;
    let mut img_vecs = Vec::with_capacity(manifest.assets.len());
    let mut vis_lats = Vec::with_capacity(manifest.assets.len());
    for (idx, a) in manifest.assets.iter().enumerate() {
        let full = corpus_dir.join(&a.filename);
        let is_pdf = a.filename.to_ascii_lowercase().ends_with(".pdf");
        let img = if is_pdf {
            use pdfium_render::prelude::PdfRenderConfig;
            let pdf = pdfium.as_ref().context("PDFium missing for PDF asset")?;
            let file = core_indexer::open_shared_readonly_with_retry(&full)?;
            let doc = pdf
                .load_pdf_from_reader(file, None)
                .map_err(|e| anyhow::anyhow!("PDF load failed for {}: {e}", full.display()))?;
            let page = doc
                .pages()
                .get(0)
                .map_err(|e| anyhow::anyhow!("PDF page 0 failed for {}: {e}", full.display()))?;
            let cfg = PdfRenderConfig::new()
                .set_target_width(640)
                .set_maximum_height(1200);
            let bmp = page
                .render_with_config(&cfg)
                .map_err(|e| anyhow::anyhow!("PDF render failed for {}: {e}", full.display()))?;
            bmp.as_image().map_err(|e| {
                anyhow::anyhow!("PDF image convert failed for {}: {e}", full.display())
            })?
        } else {
            image::open(&full).with_context(|| format!("failed to open {}", full.display()))?
        };
        if idx == 0 {
            let _ = vis.encode_image(&img)?;
        }
        let t0 = Instant::now();
        let vec = vis.encode_image(&img)?;
        vis_lats.push(t0.elapsed().as_secs_f64() * 1000.0);
        img_vecs.push(vec);
    }
    drop(vis);
    compact_process_heaps();

    let mut ref_qvecs: Option<Vec<[f32; EMBEDDING_DIM]>> = None;
    let mut ref_label = String::new();
    let mut model_reports = Vec::new();

    for (label, text_p, tok_p) in &parsed_specs {
        anyhow::ensure!(text_p.is_file(), "missing text model: {}", text_p.display());
        anyhow::ensure!(tok_p.is_file(), "missing tokenizer: {}", tok_p.display());
        let model_bytes = fs::metadata(text_p)?.len() + fs::metadata(tok_p)?.len();
        let mut tenc = SiglipTextEncoder::load(text_p, tok_p, 4)?;
        let meta = tenc.meta();
        let load_private_mb = read_process_memory_mb().private_mb;

        for q in manifest.queries.iter().take(3) {
            let _ = tenc.encode(&q.query)?;
        }
        let mut lats = Vec::with_capacity(manifest.queries.len());
        let mut qvecs = Vec::with_capacity(manifest.queries.len());
        for q in &manifest.queries {
            let t0 = Instant::now();
            let v = tenc.encode(&q.query)?;
            lats.push(t0.elapsed().as_secs_f64() * 1000.0);
            qvecs.push(v);
        }
        drop(tenc);
        compact_process_heaps();

        if ref_qvecs.is_none() {
            ref_qvecs = Some(qvecs.clone());
            ref_label = label.clone();
        }
        let ref_slice = ref_qvecs.as_ref().unwrap();
        let cos_vs_ref_samples: Vec<f32> = qvecs
            .iter()
            .zip(ref_slice.iter())
            .map(|(a, b)| cosine_similarity(a, b))
            .collect();
        let es_cos_samples: Vec<f32> = manifest
            .queries
            .iter()
            .zip(qvecs.iter().zip(ref_slice.iter()))
            .filter(|(q, _)| q.lang == "es")
            .map(|(_, (a, b))| cosine_similarity(a, b))
            .collect();

        let is_short_q = |q: &CorpusQuery| {
            q.is_short
                .unwrap_or_else(|| q.query.split_whitespace().count() <= 3)
        };
        let is_unacc_es = |q: &CorpusQuery| {
            q.lang == "es"
                && q.is_unaccented_es
                    .unwrap_or_else(|| !has_spanish_diacritic(&q.query))
        };
        let is_acc_es = |q: &CorpusQuery| q.lang == "es" && !is_unacc_es(q);
        let is_jargon = |q: &CorpusQuery| q.is_bilingual_jargon.unwrap_or(false);

        let m_all = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            |_| true,
        );
        let m_en = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            |q| q.lang == "en",
        );
        let m_es = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            |q| q.lang == "es",
        );
        let m_es_acc = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            is_acc_es,
        );
        let m_es_unacc = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            is_unacc_es,
        );
        let m_short = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            is_short_q,
        );
        let m_jargon = evaluate_semantic_subset(
            &manifest.queries,
            &qvecs,
            &manifest.assets,
            &img_vecs,
            is_jargon,
        );

        let mut per_query = Vec::with_capacity(manifest.queries.len());
        for (i, (q, qv)) in manifest.queries.iter().zip(qvecs.iter()).enumerate() {
            let mut scores: Vec<(usize, f32)> = img_vecs
                .iter()
                .enumerate()
                .map(|(di, dv)| (di, cosine_similarity(qv, dv)))
                .collect();
            scores.sort_by(|a, b| b.1.total_cmp(&a.1));
            let first_rel_rank = scores
                .iter()
                .position(|(di, _)| {
                    q.relevant_categories
                        .contains(&manifest.assets[*di].category)
                })
                .map(|p| p + 1);
            let (top1_idx, top1_score) = scores[0];
            per_query.push(QueryEvalRow {
                index: i,
                query: q.query.clone(),
                lang: q.lang.clone(),
                is_short: is_short_q(q),
                is_unaccented_es: is_unacc_es(q),
                is_bilingual_jargon: is_jargon(q),
                relevant_categories: q.relevant_categories.clone(),
                rank: first_rel_rank,
                top1_file: manifest.assets[top1_idx].filename.clone(),
                top1_category: manifest.assets[top1_idx].category.clone(),
                top1_score,
                cosine_vs_ref: Some(cos_vs_ref_samples[i]),
            });
        }

        let ls = latency_stats(&lats);
        let cos_all = cosine_stats(&cos_vs_ref_samples);
        let cos_es = cosine_stats(&es_cos_samples);
        println!(
            "[EVAL-SEM {:<22}] size={:6.1}MiB | txt p50={:5.1}ms p95={:5.1}ms | ALL R@1={:5.1}% R@5={:5.1}% MRR={:.3} | EN R@1={:5.1}% | ES R@1={:5.1}% (acc={:5.1}%, no-acc={:5.1}%) | short={:5.1}% | cos_ref={:.4} (ES={:.4})",
            label,
            model_bytes as f64 / 1_048_576.0,
            ls.p50_ms,
            ls.p95_ms,
            m_all.recall_at_1 * 100.0,
            m_all.recall_at_5 * 100.0,
            m_all.mrr,
            m_en.recall_at_1 * 100.0,
            m_es.recall_at_1 * 100.0,
            m_es_acc.recall_at_1 * 100.0,
            m_es_unacc.recall_at_1 * 100.0,
            m_short.recall_at_1 * 100.0,
            cos_all.mean,
            cos_es.mean
        );

        model_reports.push(serde_json::json!({
            "label": label,
            "text_model": text_p.to_string_lossy(),
            "tokenizer": tok_p.to_string_lossy(),
            "model_and_tok_mib": (model_bytes as f64 / 1_048_576.0 * 100.0).round() / 100.0,
            "meta": meta,
            "load_private_mb": load_private_mb,
            "text_latency_ms": ls,
            "cosine_vs_ref_all": cos_all,
            "cosine_vs_ref_es": cos_es,
            "all": m_all,
            "en": m_en,
            "es": m_es,
            "es_accented": m_es_acc,
            "es_unaccented": m_es_unacc,
            "short_1_3_words": m_short,
            "bilingual_jargon": m_jargon,
            "per_query": per_query,
        }));
    }

    let payload = serde_json::json!({
        "corpus_dir": corpus_dir.to_string_lossy(),
        "vision_model": vision_model.to_string_lossy(),
        "asset_count": manifest.assets.len(),
        "query_count": manifest.queries.len(),
        "reference_label": ref_label,
        "vision_latency_ms": latency_stats(&vis_lats),
        "models": model_reports,
    });
    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(json_out, serde_json::to_string_pretty(&payload)?)?;
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn run_cpu_fallback_e2e(
    models_dir: &Path,
    corpus_dir: &Path,
    pdfium_dll: &Path,
    worker_exe_opt: Option<PathBuf>,
    json_out: &Path,
) -> Result<()> {
    anyhow::ensure!(
        core_inference::is_force_cpu(),
        "cpu-fallback-e2e must be run with FOVEA_FORCE_CPU=1"
    );
    anyhow::ensure!(
        !is_directml_available(),
        "DirectML must report unavailable when FOVEA_FORCE_CPU=1 is active"
    );

    let worker_exe = worker_exe_opt.unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("memex-worker.exe")))
            .unwrap_or_else(|| PathBuf::from("memex-worker.exe"))
    });
    anyhow::ensure!(
        worker_exe.is_file(),
        "missing worker binary: {}",
        worker_exe.display()
    );
    anyhow::ensure!(
        pdfium_dll.is_file(),
        "missing pdfium.dll: {}",
        pdfium_dll.display()
    );

    let tmp = tempfile::tempdir()?;
    let watch_dir = tmp.path().join("Carpeta de Prueba Año 2026 — Señalización");
    let db_dir = tmp.path().join("db_cpu_fallback");
    let cache_dir = tmp.path().join("cache_cpu_fallback");
    fs::create_dir_all(&watch_dir)?;

    let img_src = corpus_dir.join("local_real").join("local_01.png");
    anyhow::ensure!(
        img_src.is_file(),
        "missing test image: {}",
        img_src.display()
    );

    // Prefer a Spanish scanned PDF from pdfs_scanned_es/, fallback to pdfs/scanned_diagram_lowtext.pdf.
    let scanned_es_dir = corpus_dir.join("pdfs_scanned_es");
    let pdf_src = fs::read_dir(&scanned_es_dir)
        .ok()
        .and_then(|it| {
            let mut paths: Vec<PathBuf> = it
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                })
                .collect();
            paths.sort();
            paths.into_iter().next()
        })
        .unwrap_or_else(|| corpus_dir.join("pdfs").join("scanned_diagram_lowtext.pdf"));
    anyhow::ensure!(
        pdf_src.is_file(),
        "missing scanned PDF: {}",
        pdf_src.display()
    );

    let img_name = "Captura código oscuro — diseño año 2026.png";
    let pdf_name = "Especificación técnica — señalización año 2026.pdf";
    let note_name = "Notas búsqueda rápida — ñandú.md";

    let img_dst = watch_dir.join(img_name);
    let pdf_dst = watch_dir.join(pdf_name);
    let note_dst = watch_dir.join(note_name);
    fs::copy(&img_src, &img_dst)?;
    fs::copy(&pdf_src, &pdf_dst)?;
    fs::write(
        &note_dst,
        "Diseño local-first con búsqueda híbrida en español, tildes áéíóú y letra ñandú.\nFallback CPU AVX2 verificado sin DirectML.\n",
    )?;

    let before_hashes = [
        (img_name, read_file_identity_with_retry(&img_dst)?),
        (pdf_name, read_file_identity_with_retry(&pdf_dst)?),
        (note_name, read_file_identity_with_retry(&note_dst)?),
    ];

    let mut worker = WorkerClient::new(WorkerConfig {
        worker_exe: worker_exe.clone(),
        models_dir: models_dir.to_path_buf(),
        pdfium_dll: pdfium_dll.to_path_buf(),
        idle_timeout_secs: 60,
        ocr_device: OcrDevice::Cpu,
        text_model: None,
        tokenizer: None,
        vision_model: None,
    });

    let t_total = Instant::now();
    let db = MemexDb::open(&db_dir)?;
    let root_id = db.register_root(&watch_dir)?;
    let _ = reconcile_directory_diff(&db, root_id, &watch_dir, now_ms())?;
    let drain = drain_pending_jobs(&db, &cache_dir, &mut worker, now_ms())?;
    anyhow::ensure!(
        drain.failed == 0
            && drain.images_indexed == 1
            && drain.pdfs_indexed == 1
            && drain.text_indexed == 1,
        "CPU fallback drain unexpected: {drain:?}"
    );

    let img_asset = db
        .get_asset_by_rel_path(root_id, img_name)?
        .context("missing indexed image")?;
    let pdf_asset = db
        .get_asset_by_rel_path(root_id, pdf_name)?
        .context("missing indexed PDF")?;
    let note_asset = db
        .get_asset_by_rel_path(root_id, note_name)?
        .context("missing indexed note")?;

    let img_text: String = db
        .unit_ids_for_asset(img_asset.id)?
        .into_iter()
        .filter_map(|uid| db.get_unit_detail(uid).ok().flatten())
        .map(|d| d.extracted_text)
        .collect::<Vec<_>>()
        .join("\n");
    let pdf_text: String = db
        .unit_ids_for_asset(pdf_asset.id)?
        .into_iter()
        .filter_map(|uid| db.get_unit_detail(uid).ok().flatten())
        .map(|d| d.extracted_text)
        .collect::<Vec<_>>()
        .join("\n");
    anyhow::ensure!(
        !img_text.trim().is_empty(),
        "CPU fallback image OCR produced empty text"
    );
    anyhow::ensure!(
        !pdf_text.trim().is_empty(),
        "CPU fallback scanned PDF OCR produced empty text"
    );

    let test_queries = [
        ("busqueda rapida nandu", "es_unaccented", note_asset.id),
        ("Clase Random pseudoaleatorios", "es_code_ocr", img_asset.id),
        ("technical document spanish", "en_semantic", pdf_asset.id),
    ];
    let mut query_results = Vec::new();
    for (q, kind, _expected_id) in test_queries {
        let resp = worker.send(&memex_types::WorkerRequest::EmbedText {
            query: q.to_string(),
        })?;
        let memex_types::WorkerResponse::TextEmbedding { vec_int8, .. } = resp else {
            anyhow::bail!("unexpected worker response for EmbedText");
        };
        anyhow::ensure!(
            vec_int8.len() == EMBEDDING_DIM,
            "expected {EMBEDDING_DIM} dims, got {}",
            vec_int8.len()
        );
        let qv: [i8; EMBEDDING_DIM] = vec_int8
            .try_into()
            .map_err(|_| anyhow::anyhow!("embedding conversion failed"))?;
        let nonzero = qv.iter().any(|&v| v != 0);
        anyhow::ensure!(nonzero, "query embedding is all zeros for '{q}'");
        let hits = db.search_hybrid(q, Some(&qv), &SearchFilter::default(), 10)?;
        anyhow::ensure!(!hits.is_empty(), "empty hybrid hits for '{q}'");
        query_results.push(serde_json::json!({
            "query": q,
            "kind": kind,
            "hit_count": hits.len(),
            "top1_rel_path": hits[0].rel_path,
            "top1_score": hits[0].score,
        }));
    }

    // Zero-Lock-In verification: source files unchanged in BLAKE3, size, and mtime.
    for (name, before) in &before_hashes {
        let after = read_file_identity_with_retry(&watch_dir.join(name))?;
        anyhow::ensure!(
            before.blake3_hash == after.blake3_hash
                && before.size_bytes == after.size_bytes
                && before.mtime_ns == after.mtime_ns,
            "Zero-Lock-In violated for {name}"
        );
    }

    let worker_peak_private_mb = worker.peak_private_mb();
    anyhow::ensure!(
        worker_peak_private_mb < 1200.0,
        "CPU fallback worker peak RAM {worker_peak_private_mb:.1} MB exceeded 1200 MB budget"
    );
    worker.shutdown();
    let elapsed_ms = t_total.elapsed().as_secs_f64() * 1000.0;

    let report = serde_json::json!({
        "force_cpu_active": true,
        "directml_available": is_directml_available(),
        "unicode_dir": watch_dir.to_string_lossy(),
        "pdf_source": pdf_src.to_string_lossy(),
        "elapsed_ms": elapsed_ms,
        "drain": {
            "images_indexed": drain.images_indexed,
            "pdfs_indexed": drain.pdfs_indexed,
            "text_indexed": drain.text_indexed,
            "failed": drain.failed,
        },
        "ocr_image_chars": img_text.chars().count(),
        "ocr_pdf_chars": pdf_text.chars().count(),
        "ocr_pdf_preview": pdf_text.chars().take(240).collect::<String>(),
        "queries": query_results,
        "zero_lock_in_verified": true,
        "worker_peak_private_mb": worker_peak_private_mb,
        "sqlite_integrity_ok": db.integrity_check()?,
    });
    if let Some(parent) = json_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(json_out, serde_json::to_string_pretty(&report)?)?;
    println!(
        "[CPU-FALLBACK-E2E] OK | img_ocr={} chars | pdf_ocr={} chars | peak={:.1} MB | elapsed={:.0} ms",
        img_text.chars().count(),
        pdf_text.chars().count(),
        worker_peak_private_mb,
        elapsed_ms
    );
    println!("[SAVED] {}", json_out.display());
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Benchmark {
            models_dir,
            corpus_dir,
            json_out,
            ocr_limit,
        } => run_benchmark(&models_dir, &corpus_dir, &json_out, ocr_limit),
        Commands::OcrProbe {
            models_dir,
            corpus_dir,
            limit,
            threads,
            device,
            variant,
            legacy,
        } => {
            let _ = run_ocr_probe(
                &models_dir,
                &corpus_dir,
                limit,
                threads,
                &device,
                &variant,
                legacy,
            )?;
            Ok(())
        }
        Commands::DownloadOcrV6 { out_dir } => run_download_ocr_v6(&out_dir),
        Commands::OcrDuel {
            v5_dir,
            v6_dir,
            corpus_dir,
            pdfium_dll,
            device,
            threads,
            limit,
            variant,
            json_out,
        } => run_ocr_duel(
            &v5_dir,
            &v6_dir,
            &corpus_dir,
            &pdfium_dll,
            &device,
            threads,
            limit,
            &variant,
            &json_out,
        ),
        Commands::EvalSemantic {
            corpus_dir,
            vision_model,
            pdfium_dll,
            specs,
            json_out,
        } => run_eval_semantic(&corpus_dir, &vision_model, &pdfium_dll, &specs, &json_out),
        Commands::CpuFallbackE2e {
            models_dir,
            corpus_dir,
            pdfium_dll,
            worker_exe,
            json_out,
        } => run_cpu_fallback_e2e(&models_dir, &corpus_dir, &pdfium_dll, worker_exe, &json_out),
        Commands::Gate2Bench {
            models_dir,
            corpus_dir,
            pdfium_dll,
            worker_exe,
            ocr_device,
            vector_count,
            json_out,
            colab_stress_dir,
        } => run_gate2_bench(
            &models_dir,
            &corpus_dir,
            &pdfium_dll,
            worker_exe,
            &ocr_device,
            vector_count,
            &json_out,
            colab_stress_dir.as_deref(),
        ),
        Commands::VerifyPruned {
            models_dir,
            pruned_dir,
            corpus_dir,
        } => run_verify_pruned(&models_dir, &pruned_dir, &corpus_dir),
        Commands::VerifyPhase4 {
            baseline_dir,
            candidate_dir,
            corpus_dir,
            json_out,
        } => run_verify_phase4(&baseline_dir, &candidate_dir, &corpus_dir, &json_out),
        Commands::BuildManifest {
            models_dir,
            base_url,
            release_id,
            vision_file,
            out,
        } => run_build_manifest(&models_dir, &base_url, &release_id, &vision_file, &out),
        Commands::SeedApp {
            data_dir,
            models_dir,
            corpus_dir,
            pdfium_dll,
            worker_exe,
        } => run_seed_app(&data_dir, &models_dir, &corpus_dir, &pdfium_dll, worker_exe),
        Commands::McpServe {
            data_dir,
            models_dir,
            pdfium_dll,
            worker_exe,
            idle_timeout_secs,
        } => mcp::run_mcp_serve(
            data_dir,
            models_dir,
            pdfium_dll,
            worker_exe,
            idle_timeout_secs,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cer_and_wer_levenshtein_metrics_are_exact() {
        let (ce0, cr0, cer0) = char_error_rate("hola  mundo\n", "hola mundo");
        assert_eq!((ce0, cr0), (0, 10));
        assert!((cer0 - 0.0).abs() < 1e-6);

        let (ce1, cr1, _) = char_error_rate("abcde", "abXde");
        assert_eq!((ce1, cr1), (1, 5));

        let (we, wr, wer) = word_error_rate("uno dos tres cuatro", "uno dos cinco cuatro");
        assert_eq!((we, wr), (1, 4));
        assert!((wer - 0.25).abs() < 1e-6);
    }
}
