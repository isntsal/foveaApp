use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use core_db::store::DEFAULT_SPACE_ID;
use core_db::{AssetInput, CommitUnitInput, MemexDb, ReconcileOutcome};
use core_indexer::{
    OcrDevice, WorkerClient, WorkerConfig, drain_pending_jobs, read_file_identity_with_retry,
    reconcile_directory_diff, sha256_file,
};
use core_inference::{
    OcrEngine, SiglipTextEncoder, SiglipVisionEncoder, compact_process_heaps, cosine_similarity,
    dequantize_i8_unit, is_directml_available, preprocess_siglip_image, quantize_i8,
    read_process_memory_mb,
};
use memex_types::{
    AssetKind, BenchmarkReport, CosineFidelityStats, EMBEDDING_DIM, Gate1Decision, Gate2Report,
    LatencyStatsMs, MemorySnapshotMb, OcrMetrics, OcrProbeSummary, RetrievalMetrics, SearchFilter,
};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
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
    /// Probe PP-OCRv5 Mobile on CPU AVX2 to compare against Gate 1 DirectML
    OcrProbe {
        #[arg(long, default_value_os_t = default_dev_path("models"))]
        models_dir: PathBuf,
        #[arg(long, default_value_os_t = default_dev_path("golden_corpus"))]
        corpus_dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long, default_value_t = 4)]
        threads: usize,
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
}

#[derive(Debug, Deserialize)]
struct CorpusManifest {
    assets: Vec<CorpusAsset>,
    queries: Vec<CorpusQuery>,
}

#[derive(Debug, Deserialize)]
struct CorpusAsset {
    filename: String,
    category: String,
    expected_ocr_tokens: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CorpusQuery {
    query: String,
    lang: String,
    relevant_categories: Vec<String>,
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

fn run_ocr_probe(
    models_dir: &Path,
    corpus_dir: &Path,
    limit: usize,
    threads: usize,
) -> Result<OcrProbeSummary> {
    let manifest: CorpusManifest =
        serde_json::from_str(&fs::read_to_string(corpus_dir.join("manifest.json"))?)?;
    let det = models_dir.join("pp-ocrv5_mobile_det.onnx");
    let rec = models_dir.join("latin_pp-ocrv5_mobile_rec.onnx");
    let dict = models_dir.join("ppocrv5_latin_dict.txt");

    let ocr = OcrEngine::load_cpu(&det, &rec, &dict, threads)?;
    let candidates: Vec<&CorpusAsset> = manifest
        .assets
        .iter()
        .filter(|a| !a.expected_ocr_tokens.is_empty())
        .take(limit)
        .collect();

    if let Some(first) = candidates.first() {
        let img = image::open(corpus_dir.join(&first.filename))?.to_rgb8();
        let _ = ocr.recognize_image(&img)?;
    }

    let mut lats = Vec::with_capacity(candidates.len());
    let mut peak_private_mb = read_process_memory_mb().private_mb;
    let mut found = 0usize;
    let mut expected = 0usize;
    for a in &candidates {
        let img = image::open(corpus_dir.join(&a.filename))?.to_rgb8();
        let t0 = Instant::now();
        let text = ocr.recognize_image(&img)?;
        lats.push(t0.elapsed().as_secs_f64() * 1000.0);
        let hay = text.to_lowercase();
        for tok in &a.expected_ocr_tokens {
            expected += 1;
            if hay.contains(&tok.to_lowercase()) {
                found += 1;
            }
        }
        peak_private_mb = peak_private_mb.max(read_process_memory_mb().private_mb);
    }

    drop(ocr);
    compact_process_heaps();
    std::thread::sleep(Duration::from_secs(2));
    let post_drop_private_mb = read_process_memory_mb().private_mb;

    let summary = OcrProbeSummary {
        backend: format!("cpu_avx2_{threads}t"),
        image_count: candidates.len(),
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
    };
    println!(
        "[OCR-PROBE CPU] {} imgs mean={:.2} ms p50={:.2} ms p95={:.2} ms | peak={:.2} MB | post_drop={:.2} MB | hit={}/{} ({:.1}%)",
        summary.image_count,
        summary.latency_ms.mean_ms,
        summary.latency_ms.p50_ms,
        summary.latency_ms.p95_ms,
        summary.peak_private_mb,
        summary.post_drop_private_mb,
        summary.tokens_found,
        summary.tokens_expected,
        summary.token_hit_rate * 100.0
    );
    Ok(summary)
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
        "[GATE2] Hybrid search (100k = {base_count} mmap + {delta_count} delta): mean={:.2} ms  p50={:.2} ms  p95={:.2} ms",
        hybrid_latency_ms.mean_ms, hybrid_latency_ms.p50_ms, hybrid_latency_ms.p95_ms
    );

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
    anyhow::ensure!(
        drain.failed == 0
            && drain.images_indexed == 1
            && drain.pdfs_indexed == 1
            && drain.text_indexed == 1
    );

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
        } => {
            let _ = run_ocr_probe(&models_dir, &corpus_dir, limit, threads)?;
            Ok(())
        }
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
    }
}
