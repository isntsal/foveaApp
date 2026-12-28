use anyhow::Result;
use clap::Parser;
use core_indexer::{for_each_pdf_page, generate_thumbnails};
use core_inference::{
    OcrEngine, OcrVariant, SiglipTextEncoder, SiglipVisionEncoder, quantize_i8, resolve_ocr_models,
};
use memex_types::{
    IndexedUnitData, WORKER_FRAME_PREFIX, WorkerRequest, WorkerRequestEnvelope, WorkerResponse,
    WorkerResponseEnvelope,
};
use pdfium_render::prelude::Pdfium;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(
    name = "memex-worker",
    about = "Disposable Memex inference & PDFium worker"
)]
struct Args {
    #[arg(long)]
    models_dir: PathBuf,
    #[arg(long)]
    pdfium_dll: PathBuf,
    #[arg(long, default_value_t = 60)]
    idle_timeout_secs: u64,
    #[arg(long, default_value = "cpu")]
    ocr_device: String,
    #[arg(long)]
    ocr_variant: Option<String>,
    #[arg(long)]
    text_model: Option<PathBuf>,
    #[arg(long)]
    tokenizer: Option<PathBuf>,
    #[arg(long)]
    vision_model: Option<PathBuf>,
    #[arg(long, default_value_t = false)]
    force_cpu: bool,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

struct WorkerState {
    args: Args,
    text: Option<SiglipTextEncoder>,
    vision: Option<SiglipVisionEncoder>,
    ocr: Option<OcrEngine>,
    pdfium: Option<Pdfium>,
}

fn load_ocr_engine(
    models_dir: &Path,
    ocr_device: &str,
    variant: Option<OcrVariant>,
) -> Result<OcrEngine> {
    let files = resolve_ocr_models(models_dir, variant).ok_or_else(|| {
        anyhow::anyhow!(
            "no compatible PP-OCRv6/v5 model files found in {}",
            models_dir.display()
        )
    })?;
    if ocr_device.eq_ignore_ascii_case("dml") && !core_inference::is_force_cpu() {
        Ok(OcrEngine::load(
            &files.det_path,
            &files.rec_path,
            &files.dict_path,
        )?)
    } else {
        Ok(OcrEngine::load_cpu(
            &files.det_path,
            &files.rec_path,
            &files.dict_path,
            4,
        )?)
    }
}

fn merge_pdf_page_text(digital_text: String, ocr_text: &str) -> String {
    let ocr_trimmed = ocr_text.trim();
    if ocr_trimmed.is_empty() {
        return digital_text;
    }
    let dig_trimmed = digital_text.trim();
    if dig_trimmed.is_empty() {
        return ocr_trimmed.to_string();
    }
    if ocr_trimmed
        .to_lowercase()
        .contains(&dig_trimmed.to_lowercase())
    {
        ocr_trimmed.to_string()
    } else {
        format!("{dig_trimmed}\n{ocr_trimmed}")
    }
}

fn parse_ocr_variant(raw: Option<&str>) -> Result<Option<OcrVariant>> {
    match raw {
        None => Ok(None),
        Some(s) if s.eq_ignore_ascii_case("auto") => Ok(None),
        Some(s) => OcrVariant::from_str_opt(s)
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("unknown --ocr-variant '{s}'")),
    }
}

fn open_image_any_format(path: &Path) -> Result<image::DynamicImage> {
    let file = core_indexer::open_shared_readonly_with_retry(path)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    let mut reader = image::ImageReader::new(io::BufReader::new(file)).with_guessed_format()?;
    reader.limits(limits);
    Ok(reader.decode()?)
}

impl WorkerState {
    fn new(args: Args) -> Self {
        Self {
            args,
            text: None,
            vision: None,
            ocr: None,
            pdfium: None,
        }
    }

    fn ensure_text(&mut self) -> Result<&mut SiglipTextEncoder> {
        if self.text.is_none() {
            let model = self.args.text_model.clone().unwrap_or_else(|| {
                let pruned = self.args.models_dir.join("text_model_pruned_int8.onnx");
                if pruned.is_file() {
                    pruned
                } else {
                    self.args.models_dir.join("text_model_int8.onnx")
                }
            });
            let tok = self.args.tokenizer.clone().unwrap_or_else(|| {
                let pruned = self.args.models_dir.join("tokenizer_pruned.json");
                if pruned.is_file() {
                    pruned
                } else {
                    self.args.models_dir.join("tokenizer.json")
                }
            });
            self.text = Some(SiglipTextEncoder::load(&model, &tok, 4)?);
        }
        Ok(self.text.as_mut().unwrap())
    }

    fn ensure_vision(&mut self) -> Result<&mut SiglipVisionEncoder> {
        if self.vision.is_none() {
            let model = self
                .args
                .vision_model
                .clone()
                .unwrap_or_else(|| self.args.models_dir.join("vision_model_fp16.onnx"));
            self.vision = Some(SiglipVisionEncoder::load(&model)?);
        }
        Ok(self.vision.as_mut().unwrap())
    }

    fn ensure_ocr(&mut self) -> Result<&OcrEngine> {
        if self.ocr.is_none() {
            let variant = parse_ocr_variant(self.args.ocr_variant.as_deref())?;
            let engine = load_ocr_engine(&self.args.models_dir, &self.args.ocr_device, variant)?;
            self.ocr = Some(engine);
        }
        Ok(self.ocr.as_ref().unwrap())
    }

    fn ensure_pdfium(&mut self) -> Result<&Pdfium> {
        if self.pdfium.is_none() {
            let bindings = Pdfium::bind_to_library(&self.args.pdfium_dll)?;
            self.pdfium = Some(Pdfium::new(bindings));
        }
        Ok(self.pdfium.as_ref().unwrap())
    }

    fn handle(&mut self, req: WorkerRequest) -> Result<(WorkerResponse, bool)> {
        match req {
            WorkerRequest::EmbedText { query } => {
                let enc = self.ensure_text()?;
                let (f32_vec, query_tokens) = enc.encode_with_stats(&query)?;
                let i8_vec = quantize_i8(&f32_vec);
                Ok((
                    WorkerResponse::TextEmbedding {
                        vec_int8: i8_vec.to_vec(),
                        query_tokens: Some(query_tokens),
                    },
                    false,
                ))
            }
            WorkerRequest::EmbedImage { path } => {
                let img = open_image_any_format(Path::new(&path))?;
                let vec_f32 = self.ensure_vision()?.encode_image(&img)?;
                let vec_i8 = quantize_i8(&vec_f32).to_vec();
                Ok((WorkerResponse::ImageEmbedding { vec_int8: vec_i8 }, false))
            }
            WorkerRequest::IndexImage {
                path,
                cache_dir,
                thumb_key,
            } => {
                let img = open_image_any_format(Path::new(&path))?;
                let width = img.width();
                let height = img.height();
                let dominant_rgb = generate_thumbnails(&img, Path::new(&cache_dir), &thumb_key)?;
                let vec_f32 = self.ensure_vision()?.encode_image(&img)?;
                let vec_i8 = quantize_i8(&vec_f32).to_vec();
                let rgb = img.to_rgb8();
                let extracted_text = self.ensure_ocr()?.recognize_image(&rgb)?;
                Ok((
                    WorkerResponse::ImageIndexed {
                        width,
                        height,
                        dominant_rgb,
                        extracted_text,
                        vec_int8: vec_i8,
                    },
                    false,
                ))
            }
            WorkerRequest::IndexPdf {
                path,
                cache_dir,
                blake3_hex,
            } => {
                // Ensure PDFium and Vision are initialized before streaming pages so we
                // can hold disjoint mutable/immutable borrows cleanly and drop each page
                // bitmap immediately after optional OCR + thumbnailing + vision embedding.
                let ocr_variant = parse_ocr_variant(self.args.ocr_variant.as_deref())?;
                let _ = self.ensure_pdfium()?;
                let _ = self.ensure_vision()?;
                let pdfium = self.pdfium.as_ref().unwrap();
                let vision = self.vision.as_mut().unwrap();
                let ocr_slot = &mut self.ocr;
                let models_dir = &self.args.models_dir;
                let ocr_device = &self.args.ocr_device;

                let mut dominant_rgb: Option<u32> = None;
                let mut units = Vec::new();
                let cache_path = Path::new(&cache_dir);

                let page_count = for_each_pdf_page(pdfium, Path::new(&path), |page| {
                    let mut extracted_text = page.text;
                    let (thumb_key, vec_int8) = if let Some(img) = page.rendered {
                        if page.needs_ocr {
                            if ocr_slot.is_none() {
                                let engine = load_ocr_engine(models_dir, ocr_device, ocr_variant)
                                    .map_err(|e| {
                                    core_indexer::IndexerError::Worker(e.to_string())
                                })?;
                                *ocr_slot = Some(engine);
                            }
                            let rgb = img.to_rgb8();
                            let ocr_text = ocr_slot
                                .as_ref()
                                .unwrap()
                                .recognize_image(&rgb)
                                .map_err(|e| core_indexer::IndexerError::Worker(e.to_string()))?;
                            extracted_text = merge_pdf_page_text(extracted_text, &ocr_text);
                        }
                        let key = format!("{blake3_hex}_p{}", page.page_index);
                        let dom = generate_thumbnails(&img, cache_path, &key)?;
                        if dominant_rgb.is_none() {
                            dominant_rgb = Some(dom);
                        }
                        let vec_f32 = vision
                            .encode_image(&img)
                            .map_err(|e| core_indexer::IndexerError::Worker(e.to_string()))?;
                        (Some(key), Some(quantize_i8(&vec_f32).to_vec()))
                    } else {
                        (None, None)
                    };
                    units.push(IndexedUnitData {
                        unit_index: page.page_index as i32,
                        extracted_text,
                        thumb_key,
                        vec_int8,
                    });
                    Ok(())
                })?;

                Ok((
                    WorkerResponse::PdfIndexed {
                        page_count,
                        dominant_rgb,
                        units,
                    },
                    false,
                ))
            }
            WorkerRequest::Shutdown => Ok((WorkerResponse::Ack, true)),
        }
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.force_cpu {
        core_inference::set_force_cpu(true);
    }
    let timeout = args.idle_timeout_secs;
    let last_active = Arc::new(AtomicU64::new(now_secs()));
    let busy = Arc::new(AtomicBool::new(false));

    if timeout > 0 {
        let watcher_ts = Arc::clone(&last_active);
        let watcher_busy = Arc::clone(&busy);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if watcher_busy.load(Ordering::SeqCst) {
                    // Never terminate mid-request while indexing a large multi-page PDF.
                    continue;
                }
                let elapsed = now_secs().saturating_sub(watcher_ts.load(Ordering::Relaxed));
                if elapsed >= timeout {
                    // Process exit lets the Windows kernel reclaim 100% of DirectML & PDFium memory.
                    std::process::exit(0);
                }
            }
        });
    }

    let mut state = WorkerState::new(args);
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        busy.store(true, Ordering::SeqCst);
        last_active.store(now_secs(), Ordering::Relaxed);

        let (req_id, resp, should_exit) =
            match serde_json::from_str::<WorkerRequestEnvelope>(trimmed) {
                Ok(env) => match state.handle(env.payload) {
                    Ok((r, exit)) => (env.req_id, r, exit),
                    Err(e) => (
                        env.req_id,
                        WorkerResponse::Error {
                            message: e.to_string(),
                        },
                        false,
                    ),
                },
                Err(e) => (
                    0,
                    WorkerResponse::Error {
                        message: format!("invalid request JSON: {e}"),
                    },
                    false,
                ),
            };

        last_active.store(now_secs(), Ordering::Relaxed);
        busy.store(false, Ordering::SeqCst);
        let framed = WorkerResponseEnvelope {
            req_id,
            payload: resp,
        };
        writeln!(
            out,
            "{WORKER_FRAME_PREFIX}{}",
            serde_json::to_string(&framed)?
        )?;
        out.flush()?;

        if should_exit {
            break;
        }
    }
    Ok(())
}
