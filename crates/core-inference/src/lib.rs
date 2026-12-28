pub mod env;
pub mod memory;
pub mod ocr;
pub mod preprocess;
pub mod siglip;

pub use env::{
    build_cpu_session, build_directml_session, is_directml_available, is_force_cpu,
    parse_force_cpu_value, set_force_cpu, shared_ort_env,
};
pub use memory::{compact_process_heaps, read_process_memory_mb};
pub use ocr::{
    OCR_MAX_SIDE, OCR_TILE_OVERLAP, OCR_TILE_WINDOW, OcrEngine, OcrModelFiles, OcrPipelineProfile,
    OcrVariant, resolve_ocr_models,
};
pub use preprocess::{
    LETTERBOX_RATIO_THRESHOLD, SIGLIP_IMAGE_SIZE, cosine_similarity, dequantize_i8_unit,
    l2_normalize, preprocess_siglip_image, quantize_i8,
};
pub use siglip::{SiglipTextEncoder, SiglipVisionEncoder};

use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InferenceError {
    #[error("ONNX Runtime error: {0}")]
    Ort(#[from] ort::Error),
    #[error("OCR error: {0}")]
    Ocr(#[from] oar_ocr::core::OCRError),
    #[error("Tokenizer error: {0}")]
    Tokenizer(String),
    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("Model I/O contract error: {0}")]
    Contract(String),
}

impl From<ort::Error<ort::session::builder::SessionBuilder>> for InferenceError {
    fn from(err: ort::Error<ort::session::builder::SessionBuilder>) -> Self {
        Self::Ort(err.into())
    }
}

pub struct InferenceRuntime {
    pub text: Option<SiglipTextEncoder>,
    pub vision: Option<SiglipVisionEncoder>,
    pub ocr: Option<OcrEngine>,
}

impl Default for InferenceRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl InferenceRuntime {
    pub fn new() -> Self {
        Self {
            text: None,
            vision: None,
            ocr: None,
        }
    }

    pub fn load_text(
        &mut self,
        model_path: &Path,
        tokenizer_path: &Path,
        intra_threads: usize,
    ) -> Result<(), InferenceError> {
        self.text = Some(SiglipTextEncoder::load(
            model_path,
            tokenizer_path,
            intra_threads,
        )?);
        Ok(())
    }

    pub fn load_vision(&mut self, model_path: &Path) -> Result<(), InferenceError> {
        self.vision = Some(SiglipVisionEncoder::load(model_path)?);
        Ok(())
    }

    pub fn load_ocr(
        &mut self,
        det_path: &Path,
        rec_path: &Path,
        dict_path: &Path,
    ) -> Result<(), InferenceError> {
        self.ocr = Some(OcrEngine::load(det_path, rec_path, dict_path)?);
        Ok(())
    }

    /// Deterministically drop all ONNX sessions and compact Windows process heaps.
    pub fn unload_all(&mut self) -> usize {
        self.text = None;
        self.vision = None;
        self.ocr = None;
        compact_process_heaps()
    }
}
