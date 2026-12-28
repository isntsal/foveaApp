pub mod markdown;
pub mod schema;
pub mod store;
pub mod vector;

pub use store::{
    AssetInput, AssetRecord, BoardExportItem, CollectionExportAsset, CollectionExportUnit,
    CommitUnitInput, MemexDb, PendingJob, ReconcileOutcome, SearchMode,
};
pub use vector::{DELTA_COMPACT_THRESHOLD, VectorStore};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("USearch error: {0}")]
    Usearch(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Data integrity error: {0}")]
    Integrity(String),
}
