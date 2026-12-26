use crate::InferenceError;
use crate::env::shared_ort_env;
use image::RgbImage;
use oar_ocr::core::config::{OrtExecutionProvider, OrtGraphOptimizationLevel, OrtSessionConfig};
use oar_ocr::oarocr::{OAROCR, OAROCRBuilder};
use std::path::Path;

pub struct OcrEngine {
    ocr: OAROCR,
}

impl OcrEngine {
    /// Load PP-OCRv5 Mobile strictly from disk using DirectML with silent CPU fallback.
    /// Avoids `OrtSessionConfig::auto()` because its internal probe calls `.error_on_failure()`.
    pub fn load(
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
    ) -> Result<Self, InferenceError> {
        // Ensure the shared single ort::Environment exists before building OAROCR sessions.
        let _ = shared_ort_env()?;

        let eps = vec![
            #[cfg(target_os = "windows")]
            OrtExecutionProvider::DirectML { device_id: Some(0) },
            OrtExecutionProvider::CPU,
        ];

        let cfg = OrtSessionConfig::new()
            .with_memory_pattern(false)
            .with_parallel_execution(false)
            .with_optimization_level(OrtGraphOptimizationLevel::Level3)
            .with_intra_threads(4)
            .with_inter_threads(1)
            .with_log_severity_level(3)
            .with_execution_providers(eps);

        let ocr = OAROCRBuilder::new(det_path, rec_path, dict_path)
            .ort_session(cfg)
            .build()?;

        Ok(Self { ocr })
    }

    /// Load PP-OCRv5 Mobile strictly from disk on CPU AVX2 (arena disabled via ort defaults).
    pub fn load_cpu(
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
        intra_threads: usize,
    ) -> Result<Self, InferenceError> {
        let _ = shared_ort_env()?;

        let cfg = OrtSessionConfig::new()
            .with_memory_pattern(false)
            .with_parallel_execution(false)
            .with_optimization_level(OrtGraphOptimizationLevel::Level3)
            .with_intra_threads(intra_threads)
            .with_inter_threads(1)
            .with_log_severity_level(3)
            .with_execution_providers(vec![OrtExecutionProvider::CPU]);

        let ocr = OAROCRBuilder::new(det_path, rec_path, dict_path)
            .ort_session(cfg)
            .build()?;

        Ok(Self { ocr })
    }

    pub fn recognize_image(&self, img: &RgbImage) -> Result<String, InferenceError> {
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
        Ok(lines.join("\n"))
    }
}
