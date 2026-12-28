use crate::InferenceError;
use crate::env::shared_ort_env;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use oar_ocr::core::config::{OrtExecutionProvider, OrtGraphOptimizationLevel, OrtSessionConfig};
use oar_ocr::oarocr::{DbGeometry, DetectionTiling, OAROCR, OAROCRBuilder, ReadingOrder};
use oar_ocr::predictors::{TextDetectionConfig, TextRecognitionConfig};
use oar_ocr::processors::LimitType;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

pub const OCR_TILE_WINDOW: u32 = 960;
pub const OCR_TILE_OVERLAP: u32 = 192;
pub const OCR_MAX_SIDE: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrVariant {
    V5Mobile,
    V6Tiny,
    V6Small,
    V6Medium,
}

impl OcrVariant {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V5Mobile => "v5-mobile",
            Self::V6Tiny => "v6-tiny",
            Self::V6Small => "v6-small",
            Self::V6Medium => "v6-medium",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "v5-mobile" | "v5_mobile" | "v5" => Some(Self::V5Mobile),
            "v6-tiny" | "v6_tiny" | "tiny" => Some(Self::V6Tiny),
            "v6-small" | "v6_small" | "small" => Some(Self::V6Small),
            "v6-medium" | "v6_medium" | "medium" => Some(Self::V6Medium),
            _ => None,
        }
    }

    pub fn filenames(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::V6Small => (
                "pp-ocrv6_small_det.onnx",
                "pp-ocrv6_small_rec.onnx",
                "ppocrv6_dict.txt",
            ),
            Self::V6Medium => (
                "pp-ocrv6_medium_det.onnx",
                "pp-ocrv6_medium_rec.onnx",
                "ppocrv6_dict.txt",
            ),
            Self::V6Tiny => (
                "pp-ocrv6_tiny_det.onnx",
                "pp-ocrv6_tiny_rec.onnx",
                "ppocrv6_tiny_dict.txt",
            ),
            Self::V5Mobile => (
                "pp-ocrv5_mobile_det.onnx",
                "latin_pp-ocrv5_mobile_rec.onnx",
                "ppocrv5_latin_dict.txt",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrPipelineProfile {
    HighResTiled,
    Legacy960,
}

#[derive(Debug, Clone)]
pub struct OcrModelFiles {
    pub variant: OcrVariant,
    pub det_path: PathBuf,
    pub rec_path: PathBuf,
    pub dict_path: PathBuf,
}

/// Resolves OCR model files in `models_dir`.
/// When `preferred` is `None`, auto-detects in order `V6Small -> V6Medium -> V6Tiny -> V5Mobile`,
/// keeping full backward compatibility with existing `PP-OCRv5 Mobile` installations.
pub fn resolve_ocr_models(
    models_dir: &Path,
    preferred: Option<OcrVariant>,
) -> Option<OcrModelFiles> {
    let single;
    let candidates: &[OcrVariant] = match preferred {
        Some(v) => {
            single = [v];
            &single
        }
        None => &[
            OcrVariant::V6Small,
            OcrVariant::V6Medium,
            OcrVariant::V6Tiny,
            OcrVariant::V5Mobile,
        ],
    };

    for &variant in candidates {
        let (det, rec, dict) = variant.filenames();
        let det_path = models_dir.join(det);
        let rec_path = models_dir.join(rec);
        let dict_path = models_dir.join(dict);
        if det_path.is_file() && rec_path.is_file() && dict_path.is_file() {
            return Some(OcrModelFiles {
                variant,
                det_path,
                rec_path,
                dict_path,
            });
        }
    }
    None
}

fn sample_border_rgb(img: &RgbImage) -> Rgb<u8> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Rgb([255, 255, 255]);
    }
    let mut rs = Vec::with_capacity(32);
    let mut gs = Vec::with_capacity(32);
    let mut bs = Vec::with_capacity(32);

    let y_steps = h.min(16);
    for i in 0..y_steps {
        let y = if y_steps <= 1 {
            0
        } else {
            (i * (h - 1)) / (y_steps - 1)
        };
        let p = img.get_pixel(w - 1, y);
        rs.push(p[0]);
        gs.push(p[1]);
        bs.push(p[2]);
    }

    let x_steps = w.min(16);
    for i in 0..x_steps {
        let x = if x_steps <= 1 {
            0
        } else {
            (i * (w - 1)) / (x_steps - 1)
        };
        let p = img.get_pixel(x, h - 1);
        rs.push(p[0]);
        gs.push(p[1]);
        bs.push(p[2]);
    }

    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    Rgb([rs[mid], gs[mid], bs[mid]])
}

/// Ensures detector input stays within `OCR_MAX_SIDE` and guarantees both axes are
/// `>= OCR_TILE_WINDOW` (960px) via border-median padding on the right/bottom so every
/// DirectML tile uses the exact static shape `[1, 3, 960, 960]`.
/// Returns `(prepared_image, effective_orig_w, effective_orig_h)`.
pub(crate) fn prepare_static_tile_input(img: &RgbImage) -> (Cow<'_, RgbImage>, u32, u32) {
    let w = img.width();
    let h = img.height();
    let work: Cow<'_, RgbImage> = if w > OCR_MAX_SIDE || h > OCR_MAX_SIDE {
        let scale = (OCR_MAX_SIDE as f64) / (w.max(h) as f64);
        let new_w = ((w as f64 * scale).round() as u32).clamp(1, OCR_MAX_SIDE);
        let new_h = ((h as f64 * scale).round() as u32).clamp(1, OCR_MAX_SIDE);
        Cow::Owned(imageops::resize(img, new_w, new_h, FilterType::Triangle))
    } else {
        Cow::Borrowed(img)
    };

    let eff_w = work.width();
    let eff_h = work.height();
    if eff_w >= OCR_TILE_WINDOW && eff_h >= OCR_TILE_WINDOW {
        return (work, eff_w, eff_h);
    }

    let pad_w = eff_w.max(OCR_TILE_WINDOW);
    let pad_h = eff_h.max(OCR_TILE_WINDOW);
    let bg = sample_border_rgb(&work);
    let mut padded = RgbImage::from_pixel(pad_w, pad_h, bg);
    let row_bytes = (eff_w as usize) * 3;
    let src_raw = work.as_raw();
    let dst_raw = padded.as_mut();
    for y in 0..eff_h as usize {
        let src_off = y * row_bytes;
        let dst_off = y * (pad_w as usize) * 3;
        dst_raw[dst_off..dst_off + row_bytes]
            .copy_from_slice(&src_raw[src_off..src_off + row_bytes]);
    }
    (Cow::Owned(padded), eff_w, eff_h)
}

pub struct OcrEngine {
    ocr: OAROCR,
    profile: OcrPipelineProfile,
}

impl OcrEngine {
    /// Load PP-OCRv5/v6 strictly from disk using DirectML with silent CPU fallback
    /// and the high-resolution tiled reading-order pipeline.
    /// Avoids `OrtSessionConfig::auto()` because its internal probe calls `.error_on_failure()`.
    pub fn load(
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
    ) -> Result<Self, InferenceError> {
        Self::load_with_profile(
            det_path,
            rec_path,
            dict_path,
            true,
            4,
            OcrPipelineProfile::HighResTiled,
        )
    }

    /// Load PP-OCRv5/v6 strictly from disk on CPU AVX2 with the high-resolution tiled pipeline.
    pub fn load_cpu(
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
        intra_threads: usize,
    ) -> Result<Self, InferenceError> {
        Self::load_with_profile(
            det_path,
            rec_path,
            dict_path,
            false,
            intra_threads,
            OcrPipelineProfile::HighResTiled,
        )
    }

    pub fn load_with_profile(
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
        use_directml: bool,
        intra_threads: usize,
        profile: OcrPipelineProfile,
    ) -> Result<Self, InferenceError> {
        // Ensure the shared single ort::Environment exists before building OAROCR sessions.
        let _ = shared_ort_env()?;

        let effective_dml = use_directml && !crate::env::is_force_cpu();
        let eps = if effective_dml {
            vec![
                #[cfg(target_os = "windows")]
                OrtExecutionProvider::DirectML { device_id: Some(0) },
                OrtExecutionProvider::CPU,
            ]
        } else {
            vec![OrtExecutionProvider::CPU]
        };

        let cfg = OrtSessionConfig::new()
            .with_memory_pattern(false)
            .with_parallel_execution(false)
            .with_optimization_level(OrtGraphOptimizationLevel::Level3)
            .with_intra_threads(intra_threads)
            .with_inter_threads(1)
            .with_log_severity_level(3)
            .with_execution_providers(eps);

        let mut builder = OAROCRBuilder::new(det_path, rec_path, dict_path).ort_session(cfg);

        if profile == OcrPipelineProfile::HighResTiled {
            builder = builder
                .text_detection_config(TextDetectionConfig {
                    score_threshold: 0.25,
                    box_threshold: 0.50,
                    unclip_ratio: 1.65,
                    max_candidates: 3000,
                    limit_side_len: Some(64),
                    limit_type: Some(LimitType::Min),
                    max_side_len: Some(OCR_MAX_SIDE),
                })
                .detection_tiling(
                    DetectionTiling::default()
                        .with_window(OCR_TILE_WINDOW)
                        .with_overlap(OCR_TILE_OVERLAP),
                )
                .db_geometry(DbGeometry::DenseLines)
                .split_column_gutters(true)
                .split_line_gaps(true)
                .reading_order(ReadingOrder::TextColumns)
                .text_recognition_config(TextRecognitionConfig {
                    score_threshold: 0.50,
                })
                .with_recognition_width_bucketing(true)
                .region_batch_size(16);
        }

        let ocr = builder.build()?;
        Ok(Self { ocr, profile })
    }

    pub fn profile(&self) -> OcrPipelineProfile {
        self.profile
    }

    pub fn recognize_image(&self, img: &RgbImage) -> Result<String, InferenceError> {
        if self.profile == OcrPipelineProfile::Legacy960 {
            let results = self.ocr.predict(std::slice::from_ref(img))?;
            let mut lines = Vec::new();
            for page in results {
                for region in page.text_regions {
                    if let Some((text, _conf)) = region.text_with_confidence()
                        && !text.trim().is_empty()
                    {
                        lines.push(text.to_string());
                    }
                }
            }
            return Ok(lines.join("\n"));
        }

        let (prepared, eff_w, eff_h) = prepare_static_tile_input(img);
        let pages = self
            .ocr
            .predict_with_rows(std::slice::from_ref(prepared.as_ref()))?;

        let max_x = eff_w as f32;
        let max_y = eff_h as f32;
        let mut out = String::new();
        let mut last_row: Option<usize> = None;

        for page_with_rows in pages {
            for (region, &row_id) in page_with_rows
                .page
                .text_regions
                .iter()
                .zip(page_with_rows.row_ids.iter())
            {
                let center = region.bounding_box.center();
                if center.x < 0.0 || center.y < 0.0 || center.x > max_x || center.y > max_y {
                    continue;
                }
                if let Some((text, _conf)) = region.text_with_confidence() {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(prev_row) = last_row {
                        out.push(if row_id == prev_row { ' ' } else { '\n' });
                    }
                    out.push_str(trimmed);
                    last_row = Some(row_id);
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn static_tile_padding_and_max_side_scaling() {
        // Small snip: 712x438 -> padded to 960x960 preserving original effective bounds.
        let snip = RgbImage::from_pixel(712, 438, Rgb([28, 30, 34]));
        let (out, ew, eh) = prepare_static_tile_input(&snip);
        assert_eq!((out.width(), out.height()), (960, 960));
        assert_eq!((ew, eh), (712, 438));
        assert_eq!(out.get_pixel(900, 900), &Rgb([28, 30, 34]));

        // Wide strip: 1600x500 -> padded height to 960 only.
        let strip = RgbImage::from_pixel(1600, 500, Rgb([250, 249, 246]));
        let (out, ew, eh) = prepare_static_tile_input(&strip);
        assert_eq!((out.width(), out.height()), (1600, 960));
        assert_eq!((ew, eh), (1600, 500));
        assert_eq!(out.get_pixel(1500, 900), &Rgb([250, 249, 246]));

        // Large 1440p screen: untouched, borrowed zero-copy.
        let qhd = RgbImage::from_pixel(2560, 1440, Rgb([20, 20, 20]));
        let (out, ew, eh) = prepare_static_tile_input(&qhd);
        assert!(matches!(out, Cow::Borrowed(_)));
        assert_eq!((out.width(), out.height()), (2560, 1440));
        assert_eq!((ew, eh), (2560, 1440));

        // Ultra-wide > 4000px: scaled to 4000x800, then height padded to 960.
        let huge = RgbImage::from_pixel(5000, 1000, Rgb([15, 20, 25]));
        let (out, ew, eh) = prepare_static_tile_input(&huge);
        assert_eq!((ew, eh), (4000, 800));
        assert_eq!((out.width(), out.height()), (4000, 960));
    }

    #[test]
    fn resolve_ocr_models_prefers_v6_small_and_falls_back_to_v5() {
        let tmp = tempdir().unwrap();
        let dir = tmp.path();

        // Empty directory -> None.
        assert!(resolve_ocr_models(dir, None).is_none());

        // Only v5 installed -> selects V5Mobile.
        for f in [
            "pp-ocrv5_mobile_det.onnx",
            "latin_pp-ocrv5_mobile_rec.onnx",
            "ppocrv5_latin_dict.txt",
        ] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(
            resolve_ocr_models(dir, None).unwrap().variant,
            OcrVariant::V5Mobile
        );

        // Adding v6 tiny -> auto-detects V6Tiny over V5Mobile.
        for f in [
            "pp-ocrv6_tiny_det.onnx",
            "pp-ocrv6_tiny_rec.onnx",
            "ppocrv6_tiny_dict.txt",
        ] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(
            resolve_ocr_models(dir, None).unwrap().variant,
            OcrVariant::V6Tiny
        );

        // Adding v6 small + shared dict -> auto-detects V6Small.
        for f in [
            "pp-ocrv6_small_det.onnx",
            "pp-ocrv6_small_rec.onnx",
            "ppocrv6_dict.txt",
        ] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(
            resolve_ocr_models(dir, None).unwrap().variant,
            OcrVariant::V6Small
        );

        // Explicit preferred still overrides auto-detection.
        assert_eq!(
            resolve_ocr_models(dir, Some(OcrVariant::V5Mobile))
                .unwrap()
                .variant,
            OcrVariant::V5Mobile
        );
        assert!(resolve_ocr_models(dir, Some(OcrVariant::V6Medium)).is_none());
    }
}
