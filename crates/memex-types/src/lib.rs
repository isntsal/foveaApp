use serde::{Deserialize, Serialize};
use specta::Type;

pub const EMBEDDING_DIM: usize = 768;
pub const WORKER_FRAME_PREFIX: &str = "\x1eFOVEA_JSON:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Pdf,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VisionPrecision {
    Int8,
    Fp16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub struct MemorySnapshotMb {
    pub private_mb: f64,
    pub working_set_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct LatencyStatsMs {
    pub count: usize,
    pub mean_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct CosineFidelityStats {
    pub count: usize,
    pub mean: f32,
    pub p5: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct RetrievalMetrics {
    pub query_count: usize,
    pub recall_at_1: f32,
    pub recall_at_5: f32,
    pub mrr: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct OcrMetrics {
    pub image_count: usize,
    pub latency: LatencyStatsMs,
    pub token_hit_rate: f32,
    pub tokens_found: usize,
    pub tokens_expected: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelSessionMeta {
    pub input_name: String,
    pub input_dtype: String,
    pub output_name: String,
    pub output_dtype: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Gate1Decision {
    InProcess,
    BorderlineRecommendWorker,
    SubprocessWorker,
}

impl Gate1Decision {
    pub fn from_residual_mb(residual_mb: f64) -> Self {
        if residual_mb <= 20.0 {
            Self::InProcess
        } else if residual_mb > 25.0 {
            Self::SubprocessWorker
        } else {
            Self::BorderlineRecommendWorker
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BenchmarkReport {
    pub hardware_label: String,
    pub directml_available: bool,
    pub corpus_image_count: usize,
    pub query_count: usize,

    pub text_meta: ModelSessionMeta,
    pub vision_int8_meta: ModelSessionMeta,
    pub vision_fp16_meta: ModelSessionMeta,

    pub baseline_mb: MemorySnapshotMb,
    pub after_text_load_mb: MemorySnapshotMb,
    pub after_text_drop_mb: MemorySnapshotMb,
    pub peak_vision_int8_mb: MemorySnapshotMb,
    pub post_drop_vision_int8_5s_mb: MemorySnapshotMb,
    pub peak_vision_fp16_mb: MemorySnapshotMb,
    pub peak_indexing_mb: MemorySnapshotMb,
    pub post_unload_5s_mb: MemorySnapshotMb,
    pub residual_retained_mb: f64,
    pub heaps_compacted: usize,

    pub text_latency_ms: LatencyStatsMs,
    pub vision_int8_infer_ms: LatencyStatsMs,
    pub vision_int8_e2e_ms: LatencyStatsMs,
    pub vision_fp16_infer_ms: LatencyStatsMs,
    pub vision_fp16_e2e_ms: LatencyStatsMs,

    pub fidelity_int8_vs_fp16: CosineFidelityStats,
    pub fidelity_i8quant_vs_fp16_f32: CosineFidelityStats,
    pub fidelity_i8quant_vs_int8_f32: CosineFidelityStats,

    pub retrieval_int8_en: RetrievalMetrics,
    pub retrieval_int8_es: RetrievalMetrics,
    pub retrieval_int8_all: RetrievalMetrics,
    pub retrieval_fp16_en: RetrievalMetrics,
    pub retrieval_fp16_es: RetrievalMetrics,
    pub retrieval_fp16_all: RetrievalMetrics,

    pub ocr_metrics: OcrMetrics,
    pub gate1_decision: Gate1Decision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CollectionColor {
    #[default]
    Emerald,
    Cobalt,
    Ochre,
    Carmine,
}

impl CollectionColor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Emerald => "emerald",
            Self::Cobalt => "cobalt",
            Self::Ochre => "ochre",
            Self::Carmine => "carmine",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "cobalt" => Self::Cobalt,
            "ochre" => Self::Ochre,
            "carmine" => Self::Carmine,
            _ => Self::Emerald,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
pub struct SearchFilter {
    pub root_id: Option<i64>,
    pub kind: Option<AssetKind>,
    #[serde(default)]
    pub collection_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SearchHit {
    pub unit_id: i64,
    pub asset_id: i64,
    pub root_id: i64,
    pub rel_path: String,
    pub kind: AssetKind,
    pub unit_index: i32,
    pub score: f64,
    pub rank_vec: Option<usize>,
    pub rank_lex: Option<usize>,
    pub thumb_key: Option<String>,
    pub dominant_rgb: Option<u32>,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    EmbedText {
        query: String,
    },
    EmbedImage {
        path: String,
    },
    IndexImage {
        path: String,
        cache_dir: String,
        thumb_key: String,
    },
    IndexPdf {
        path: String,
        cache_dir: String,
        blake3_hex: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedUnitData {
    pub unit_index: i32,
    pub extracted_text: String,
    pub thumb_key: Option<String>,
    pub vec_int8: Option<Vec<i8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerRequestEnvelope {
    pub req_id: u64,
    pub payload: WorkerRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerResponseEnvelope {
    pub req_id: u64,
    pub payload: WorkerResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WorkerResponse {
    TextEmbedding {
        vec_int8: Vec<i8>,
        #[serde(default)]
        query_tokens: Option<u32>,
    },
    ImageEmbedding {
        vec_int8: Vec<i8>,
    },
    ImageIndexed {
        width: u32,
        height: u32,
        dominant_rgb: u32,
        extracted_text: String,
        vec_int8: Vec<i8>,
    },
    PdfIndexed {
        page_count: u32,
        dominant_rgb: Option<u32>,
        units: Vec<IndexedUnitData>,
    },
    Ack,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct WatchedRootInfo {
    pub id: i64,
    pub path: String,
    pub enabled: bool,
    pub asset_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ClipboardInspection {
    pub file_paths: Vec<String>,
    pub has_bitmap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ImportPathsResult {
    pub folders_added: u32,
    pub files_queued: u32,
    pub files_already_indexed: u32,
    pub unsupported_skipped: u32,
    pub pinned_immediately: u32,
    pub pending_pin_assets: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    pub elapsed_ms: f64,
    pub used_semantic: bool,
    pub total_indexed_units: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct IndexingProgress {
    pub active: bool,
    pub queued: u64,
    pub indexed_session: u64,
    pub current_file: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct AppStatus {
    pub shortcut: String,
    pub watched_roots: Vec<WatchedRootInfo>,
    pub total_assets: u64,
    pub total_units: u64,
    pub pending_jobs: u64,
    pub worker_active: bool,
    pub using_pruned_text: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UnitDetail {
    pub unit_id: i64,
    pub asset_id: i64,
    pub abs_path: String,
    pub rel_path: String,
    pub kind: AssetKind,
    pub unit_index: i32,
    pub page_count: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumb_key: Option<String>,
    pub dominant_rgb: Option<u32>,
    pub extracted_text: String,
    #[serde(default)]
    pub collection_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BoardSummary {
    pub id: i64,
    pub name: String,
    pub updated_ms: i64,
    pub node_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BoardNodeItem {
    pub id: i64,
    pub board_id: i64,
    pub unit_id: i64,
    pub asset_id: i64,
    pub rel_path: String,
    pub kind: AssetKind,
    pub unit_index: i32,
    pub page_count: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumb_key: Option<String>,
    pub dominant_rgb: Option<u32>,
    pub snippet: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BoardDetail {
    pub board: BoardSummary,
    pub nodes: Vec<BoardNodeItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BoardNodeLayoutUpdate {
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct BoardUpdatedPayload {
    pub board_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct CollectionSummary {
    pub id: i64,
    pub name: String,
    pub color_tag: CollectionColor,
    pub asset_count: u64,
    pub created_ms: i64,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MergeCollectionsResult {
    pub target_id: i64,
    pub merged_count: u64,
    pub duplicate_count: u64,
    pub total_after: u64,
    pub source_deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MergeBoardsResult {
    pub target_board_id: i64,
    pub moved_count: u64,
    pub offset_x: f64,
    pub source_deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ExportCollectionResult {
    pub destination_dir: String,
    pub copied_count: u32,
    pub skipped_missing: u32,
    pub renamed_collisions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ExportMarkdownResult {
    pub target_path: String,
    pub item_count: u32,
    pub bytes_written: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct TransferToCollectionResult {
    pub collection_id: i64,
    pub assigned_count: u32,
    pub files_queued: u32,
    pub files_already_indexed: u32,
    pub folders_added: u32,
    pub unsupported_skipped: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SavedSearch {
    pub id: i64,
    pub name: String,
    pub query: String,
    pub kind: Option<AssetKind>,
    pub root_id: Option<i64>,
    pub collection_id: Option<i64>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct CollectionsUpdatedPayload {
    pub collection_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelManifestArtifact {
    pub id: String,
    pub filename: String,
    pub relative_url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub required: bool,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelManifest {
    pub schema_version: u32,
    pub release_id: String,
    pub base_url: String,
    pub artifacts: Vec<ModelManifestArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelFileStatus {
    pub id: String,
    pub filename: String,
    pub role: String,
    pub size_bytes: u64,
    pub downloaded_bytes: u64,
    pub present: bool,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelSetupStatus {
    pub ready: bool,
    pub manifest_url: String,
    pub models_dir: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub files: Vec<ModelFileStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelDownloadProgress {
    pub active: bool,
    pub paused: bool,
    pub completed: bool,
    pub current_file: Option<String>,
    pub current_stage: String,
    pub file_bytes_done: u64,
    pub file_bytes_total: u64,
    pub total_bytes_done: u64,
    pub total_bytes: u64,
    pub verified_count: u32,
    pub total_count: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct OcrProbeSummary {
    pub backend: String,
    pub image_count: usize,
    pub latency_ms: LatencyStatsMs,
    pub peak_private_mb: f64,
    pub post_drop_private_mb: f64,
    pub tokens_found: usize,
    pub tokens_expected: usize,
    pub token_hit_rate: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Gate2Report {
    pub vector_count: usize,
    pub delta_count: usize,
    pub query_count: usize,
    pub hybrid_latency_ms: LatencyStatsMs,
    pub usearch_rebuild_ms: f64,
    pub sqlite_integrity_ok: bool,
    pub rename_move_preserved_unit: bool,
    pub rename_move_gpu_calls: usize,
    pub crash_recovery_ok: bool,
    pub pdf_multimodal_ok: bool,
    pub ocr_device_selected: String,
    pub ocr_probe_cpu: Option<OcrProbeSummary>,
    pub worker_peak_private_mb: f64,
    pub cli_idle_private_mb: f64,
    pub cli_idle_working_set_mb: f64,
    #[serde(default)]
    pub collection_hybrid_latency_ms: Option<LatencyStatsMs>,
    #[serde(default)]
    pub collection_merge_1k_ms: Option<f64>,
}
