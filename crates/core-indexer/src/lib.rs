pub mod model_manager;
pub mod ntfs;
pub mod pdf;
pub mod pipeline;
pub mod thumbs;
pub mod watcher;
pub mod worker_client;

pub use model_manager::{
    DEFAULT_MANIFEST_URL, check_local_models, download_manifest_resumable, fetch_manifest,
    resolve_vision_model_path, sha256_file,
};
pub use ntfs::{
    FileIdentity, classify_kind, open_shared_readonly, open_shared_readonly_with_retry,
    read_file_identity_with_retry,
};
pub use pdf::{
    ExtractedPdfPage, PDF_MAX_RENDER_HEIGHT, PDF_SCANNED_OCR_TEXT_THRESHOLD,
    PDF_SCANNED_RENDER_WIDTH, PDF_VISUAL_RENDER_WIDTH, for_each_pdf_page,
};
pub use pipeline::{
    BOUNDED_BATCH_CAPACITY, DrainStats, ProcessedJob, commit_processed_job, drain_pending_jobs,
    execute_job,
};
pub use thumbs::{compute_dominant_rgb, generate_thumbnails, prune_orphan_thumbnails};
pub use watcher::{
    TOMBSTONE_WINDOW_MS, collect_supported_files_in_dir, reconcile_directory_diff,
    reconcile_single_file, start_watcher,
};
pub use worker_client::{OcrDevice, WorkerClient, WorkerConfig};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum IndexerError {
    #[error("DB error: {0}")]
    Db(#[from] core_db::DbError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("WebP encode error: {0}")]
    Webp(String),
    #[error("PDFium error: {0}")]
    Pdf(String),
    #[error("Watcher error: {0}")]
    Watch(String),
    #[error("Worker error: {0}")]
    Worker(String),
}
