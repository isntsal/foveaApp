use anyhow::{Context, Result};
use core_db::{MemexDb, SearchMode};
use core_indexer::{OcrDevice, WorkerClient, WorkerConfig, resolve_vision_model_path};
use memex_types::{AssetKind, EMBEDDING_DIM, SearchFilter, WorkerRequest, WorkerResponse};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_QUERY_CACHE: usize = 64;
const DEFAULT_SEARCH_LIMIT: usize = 10;
const MAX_SEARCH_LIMIT: usize = 30;
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INVALID_REQUEST: i64 = -32600;
const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
const JSONRPC_INVALID_PARAMS: i64 = -32602;
const JSONRPC_INTERNAL_ERROR: i64 = -32603;

fn is_dev_target_binary() -> bool {
    std::env::current_exe().ok().is_some_and(|p| {
        p.to_string_lossy()
            .to_ascii_lowercase()
            .contains(r"\target\")
    })
}

fn env_path_pair(primary: &str, legacy: &str) -> Option<PathBuf> {
    std::env::var(primary)
        .or_else(|_| std::env::var(legacy))
        .ok()
        .map(PathBuf::from)
}

fn local_dev_root() -> PathBuf {
    if let Ok(custom) = std::env::var("FOVEA_DEV_DIR") {
        return PathBuf::from(custom);
    }
    std::env::var("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("memex-dev"))
        .unwrap_or_else(|_| std::env::temp_dir().join("memex-dev"))
}

fn local_appdata_fovea(sub: &str) -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("Fovea").join(sub))
        .unwrap_or_else(|_| std::env::temp_dir().join("Fovea").join(sub))
}

fn resolve_bundled_path(exe_dir: &Path, filename: &str) -> Option<PathBuf> {
    let sibling = exe_dir.join(filename);
    if sibling.is_file() {
        return Some(sibling);
    }
    let res = exe_dir.join("resources").join(filename);
    if res.is_file() {
        return Some(res);
    }
    None
}

pub fn resolve_data_dir(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(p) = env_path_pair("FOVEA_DATA_DIR", "MEMEX_DATA_DIR") {
        return p;
    }
    let dev_dir = local_dev_root().join("app_data");
    let installed_dir = local_appdata_fovea("data");
    if is_dev_target_binary() && dev_dir.join("memex.db").is_file() {
        return dev_dir;
    }
    if installed_dir.join("memex.db").is_file() {
        return installed_dir;
    }
    if dev_dir.join("memex.db").is_file() {
        return dev_dir;
    }
    installed_dir
}

pub fn resolve_models_dir(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(p) = env_path_pair("FOVEA_MODELS_DIR", "MEMEX_MODELS_DIR") {
        return p;
    }
    let dev_models = local_dev_root().join("models");
    let installed_models = local_appdata_fovea("models");
    if is_dev_target_binary() && dev_models.is_dir() {
        return dev_models;
    }
    if installed_models.is_dir() {
        return installed_models;
    }
    if dev_models.is_dir() {
        return dev_models;
    }
    installed_models
}

pub fn resolve_worker_exe(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(p) = env_path_pair("FOVEA_WORKER_EXE", "MEMEX_WORKER_EXE")
        && p.is_file()
    {
        return p;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(found) = resolve_bundled_path(dir, "memex-worker.exe")
    {
        return found;
    }
    local_dev_root()
        .join("target")
        .join("release")
        .join("memex-worker.exe")
}

pub fn resolve_pdfium_dll(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(p) = env_path_pair("FOVEA_PDFIUM_DLL", "MEMEX_PDFIUM_DLL")
        && p.is_file()
    {
        return p;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(found) = resolve_bundled_path(dir, "pdfium.dll")
    {
        return found;
    }
    local_dev_root().join("bin").join("pdfium.dll")
}

fn build_worker_config(
    worker_exe: &Path,
    models_dir: &Path,
    pdfium_dll: &Path,
    idle_timeout_secs: u64,
) -> WorkerConfig {
    let pruned_model = models_dir.join("text_model_pruned_int8.onnx");
    let pruned_tok = models_dir.join("tokenizer_pruned.json");
    let using_pruned_text = pruned_model.is_file() && pruned_tok.is_file();
    let vision_model = resolve_vision_model_path(models_dir);

    WorkerConfig {
        worker_exe: worker_exe.to_path_buf(),
        models_dir: models_dir.to_path_buf(),
        pdfium_dll: pdfium_dll.to_path_buf(),
        idle_timeout_secs,
        ocr_device: OcrDevice::Cpu,
        text_model: using_pruned_text.then_some(pruned_model),
        tokenizer: using_pruned_text.then_some(pruned_tok),
        vision_model,
    }
}

struct QueryVecCache {
    map: HashMap<String, ([i8; EMBEDDING_DIM], Option<u32>)>,
    order: VecDeque<String>,
}

impl QueryVecCache {
    fn new() -> Self {
        Self {
            map: HashMap::with_capacity(MAX_QUERY_CACHE),
            order: VecDeque::with_capacity(MAX_QUERY_CACHE),
        }
    }

    fn get(&mut self, key: &str) -> Option<([i8; EMBEDDING_DIM], Option<u32>)> {
        let val = self.map.get(key).copied()?;
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.to_string());
        Some(val)
    }

    fn insert(&mut self, key: String, vec: [i8; EMBEDDING_DIM], query_tokens: Option<u32>) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.map.entry(key.clone()) {
            e.insert((vec, query_tokens));
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_back(key);
            return;
        }
        if self.order.len() >= MAX_QUERY_CACHE
            && let Some(old) = self.order.pop_front()
        {
            self.map.remove(&old);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, (vec, query_tokens));
    }
}

fn kind_to_str(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Image => "image",
        AssetKind::Pdf => "pdf",
        AssetKind::Text => "text",
    }
}

fn parse_kind(raw: &str) -> Option<AssetKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image" => Some(AssetKind::Image),
        "pdf" => Some(AssetKind::Pdf),
        "text" => Some(AssetKind::Text),
        _ => None,
    }
}

fn file_title(rel_path: &str) -> String {
    rel_path
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(rel_path)
        .to_string()
}

fn slice_to_i8_vec(v: &[i8]) -> Result<[i8; EMBEDDING_DIM], String> {
    if v.len() != EMBEDDING_DIM {
        return Err(format!(
            "expected {EMBEDDING_DIM} i8 embedding dimensions, got {}",
            v.len()
        ));
    }
    let mut out = [0i8; EMBEDDING_DIM];
    out.copy_from_slice(v);
    Ok(out)
}

fn read_only_annotations() -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "search_fovea",
            "description": "Search indexed screenshots, PDFs, and notes in Fovea (read-only). Returns original file paths, titles, asset kinds, PDF page numbers, scores, and OCR excerpts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query (text, OCR keywords, or visual concept)."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["hybrid", "lexical", "visual"],
                        "default": "hybrid",
                        "description": "Retrieval mode: 'hybrid' (RRF of OCR/FTS5 + SigLIP 2), 'lexical' (exact OCR/path FTS5), or 'visual' (semantic vector similarity)."
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["image", "pdf", "text"],
                        "description": "Optional asset kind filter."
                    },
                    "collection_id": {
                        "type": "integer",
                        "description": "Optional Fovea collection (folder) ID filter."
                    },
                    "limit": {
                        "type": "integer",
                        "default": DEFAULT_SEARCH_LIMIT,
                        "minimum": 1,
                        "maximum": MAX_SEARCH_LIMIT,
                        "description": "Maximum number of results to return (default 10, max 30)."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            },
            "annotations": read_only_annotations()
        },
        {
            "name": "get_unit_detail",
            "description": "Fetch full read-only metadata, complete OCR/extracted text, and associated collections and spatial boards for a single indexed unit.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "unit_id": {
                        "type": "integer",
                        "description": "Unique unit identifier returned by search_fovea or get_board_items."
                    }
                },
                "required": ["unit_id"],
                "additionalProperties": false
            },
            "annotations": read_only_annotations()
        },
        {
            "name": "list_collections_and_boards",
            "description": "List all Fovea collections (folders), saved searches, and spatial boards with their item counts (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": read_only_annotations()
        },
        {
            "name": "get_board_items",
            "description": "Return ordered cards from a Fovea spatial board with their original local path, attached note, and OCR summary (read-only).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "board_id": {
                        "type": "integer",
                        "description": "Spatial board identifier returned by list_collections_and_boards."
                    }
                },
                "required": ["board_id"],
                "additionalProperties": false
            },
            "annotations": read_only_annotations()
        }
    ])
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

fn mcp_tool_ok(payload: &Value) -> Value {
    let text = serde_json::to_string_pretty(payload).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn mcp_tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

enum ToolDispatchError {
    InvalidParams(String),
    Domain(String),
}

pub struct McpServer {
    db: MemexDb,
    worker: Option<WorkerClient>,
    idle_timeout: Duration,
    query_cache: QueryVecCache,
}

impl McpServer {
    pub fn open(
        data_dir: &Path,
        models_dir: &Path,
        worker_exe: &Path,
        pdfium_dll: &Path,
        idle_timeout_secs: u64,
    ) -> Result<Self> {
        let db = MemexDb::open_read_only(data_dir).with_context(|| {
            format!(
                "failed to open Fovea DB read-only at {}",
                data_dir.display()
            )
        })?;
        let worker = if worker_exe.is_file() && models_dir.is_dir() {
            let cfg = build_worker_config(worker_exe, models_dir, pdfium_dll, idle_timeout_secs);
            Some(WorkerClient::new(cfg))
        } else {
            eprintln!(
                "[fovea-mcp] semantic worker unavailable (worker={}, models={}); running lexical-only fallback",
                worker_exe.display(),
                models_dir.display()
            );
            None
        };
        Ok(Self {
            db,
            worker,
            idle_timeout: Duration::from_secs(idle_timeout_secs.max(1)),
            query_cache: QueryVecCache::new(),
        })
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(db: MemexDb) -> Self {
        Self {
            db,
            worker: None,
            idle_timeout: Duration::from_secs(60),
            query_cache: QueryVecCache::new(),
        }
    }

    fn embed_text_lazy(
        &mut self,
        query: &str,
    ) -> Result<([i8; EMBEDDING_DIM], Option<u32>), String> {
        if let Some(cached) = self.query_cache.get(query) {
            return Ok(cached);
        }
        let Some(worker) = self.worker.as_mut() else {
            return Err("semantic worker or local models are not available".to_string());
        };
        let resp = worker
            .send(&WorkerRequest::EmbedText {
                query: query.to_string(),
            })
            .map_err(|e| e.to_string())?;
        match resp {
            WorkerResponse::TextEmbedding {
                vec_int8,
                query_tokens,
            } => {
                let arr = slice_to_i8_vec(&vec_int8)?;
                self.query_cache
                    .insert(query.to_string(), arr, query_tokens);
                Ok((arr, query_tokens))
            }
            _ => Err("unexpected worker response for EmbedText".to_string()),
        }
    }

    fn call_search_fovea(&mut self, args: &Value) -> Result<Value, ToolDispatchError> {
        let obj = args.as_object().ok_or_else(|| {
            ToolDispatchError::InvalidParams("arguments must be an object".into())
        })?;
        let query = obj
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ToolDispatchError::InvalidParams("missing required string 'query'".into())
            })?
            .trim()
            .to_string();

        let mode_str = match obj.get("mode") {
            None | Some(Value::Null) => "hybrid",
            Some(v) => v.as_str().ok_or_else(|| {
                ToolDispatchError::InvalidParams("'mode' must be a string".into())
            })?,
        };
        let mode = match mode_str {
            "hybrid" => SearchMode::Hybrid,
            "lexical" => SearchMode::Lexical,
            "visual" => SearchMode::Visual,
            other => {
                return Err(ToolDispatchError::InvalidParams(format!(
                    "invalid mode '{other}'; expected hybrid, lexical, or visual"
                )));
            }
        };

        let kind = match obj.get("kind") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    ToolDispatchError::InvalidParams("'kind' must be a string".into())
                })?;
                Some(parse_kind(s).ok_or_else(|| {
                    ToolDispatchError::InvalidParams(format!(
                        "invalid kind '{s}'; expected image, pdf, or text"
                    ))
                })?)
            }
        };

        let collection_id = match obj.get("collection_id") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_i64().ok_or_else(|| {
                ToolDispatchError::InvalidParams("'collection_id' must be an integer".into())
            })?),
        };

        let raw_limit = match obj.get("limit") {
            None | Some(Value::Null) => DEFAULT_SEARCH_LIMIT as i64,
            Some(v) => v.as_i64().ok_or_else(|| {
                ToolDispatchError::InvalidParams("'limit' must be an integer".into())
            })?,
        };
        let limit = raw_limit.clamp(1, MAX_SEARCH_LIMIT as i64) as usize;

        let filter = SearchFilter {
            root_id: None,
            kind,
            collection_id,
        };

        if query.is_empty() {
            let hits = self
                .db
                .recent_units(&filter, limit)
                .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
            let roots = self
                .db
                .root_paths_map()
                .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
            let results: Vec<Value> = hits
                .into_iter()
                .map(|h| {
                    let abs_path = roots
                        .get(&h.root_id)
                        .map(|r| {
                            r.join(h.rel_path.replace('/', "\\"))
                                .to_string_lossy()
                                .to_string()
                        })
                        .unwrap_or_else(|| h.rel_path.clone());
                    let page = (h.kind == AssetKind::Pdf).then_some(h.unit_index + 1);
                    json!({
                        "unit_id": h.unit_id,
                        "asset_id": h.asset_id,
                        "path": abs_path,
                        "rel_path": h.rel_path,
                        "title": file_title(&h.rel_path),
                        "kind": kind_to_str(h.kind),
                        "page": page,
                        "score": h.score,
                        "rank_vec": h.rank_vec,
                        "rank_lex": h.rank_lex,
                        "ocr_excerpt": h.snippet
                    })
                })
                .collect();
            return Ok(json!({
                "query": query,
                "mode": mode_str,
                "used_semantic": false,
                "count": results.len(),
                "results": results
            }));
        }

        let mut semantic_warning: Option<String> = None;
        let (query_vec, query_tokens) = match mode {
            SearchMode::Lexical => (None, None),
            SearchMode::Hybrid => {
                if let Err(err) = self.db.sync_read_only_vectors() {
                    eprintln!("[fovea-mcp] vector sync skipped: {err}");
                }
                if query.chars().any(|c| c.is_alphabetic()) {
                    match self.embed_text_lazy(&query) {
                        Ok((v, toks)) => (Some(v), toks),
                        Err(err) => {
                            eprintln!(
                                "[fovea-mcp] semantic embedding unavailable, falling back to lexical: {err}"
                            );
                            semantic_warning = Some(err);
                            (None, None)
                        }
                    }
                } else {
                    (None, None)
                }
            }
            SearchMode::Visual => {
                if let Err(err) = self.db.sync_read_only_vectors() {
                    return Err(ToolDispatchError::Domain(format!(
                        "failed to sync vectors for visual search: {err}"
                    )));
                }
                match self.embed_text_lazy(&query) {
                    Ok((v, toks)) => (Some(v), toks),
                    Err(err) => {
                        return Err(ToolDispatchError::Domain(format!(
                            "visual mode requires memex-worker and local SigLIP 2 models: {err}"
                        )));
                    }
                }
            }
        };

        let hits = self
            .db
            .search_with_mode_and_tokens(
                &query,
                query_vec.as_ref(),
                query_tokens,
                mode,
                &filter,
                limit,
            )
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
        let roots = self
            .db
            .root_paths_map()
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;

        let results: Vec<Value> = hits
            .into_iter()
            .map(|h| {
                let abs_path = roots
                    .get(&h.root_id)
                    .map(|r| {
                        r.join(h.rel_path.replace('/', "\\"))
                            .to_string_lossy()
                            .to_string()
                    })
                    .unwrap_or_else(|| h.rel_path.clone());
                let page = (h.kind == AssetKind::Pdf).then_some(h.unit_index + 1);
                json!({
                    "unit_id": h.unit_id,
                    "asset_id": h.asset_id,
                    "path": abs_path,
                    "rel_path": h.rel_path,
                    "title": file_title(&h.rel_path),
                    "kind": kind_to_str(h.kind),
                    "page": page,
                    "score": h.score,
                    "rank_vec": h.rank_vec,
                    "rank_lex": h.rank_lex,
                    "ocr_excerpt": h.snippet
                })
            })
            .collect();

        let mut payload = json!({
            "query": query,
            "mode": mode_str,
            "used_semantic": query_vec.is_some(),
            "count": results.len(),
            "results": results
        });
        if let Some(warn) = semantic_warning {
            payload["note"] = json!(format!("Fell back to lexical search: {warn}"));
        }
        Ok(payload)
    }

    fn call_get_unit_detail(&self, args: &Value) -> Result<Value, ToolDispatchError> {
        let obj = args.as_object().ok_or_else(|| {
            ToolDispatchError::InvalidParams("arguments must be an object".into())
        })?;
        let unit_id = obj.get("unit_id").and_then(Value::as_i64).ok_or_else(|| {
            ToolDispatchError::InvalidParams("missing required integer 'unit_id'".into())
        })?;

        let detail = self
            .db
            .get_unit_detail(unit_id)
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?
            .ok_or_else(|| ToolDispatchError::Domain(format!("unit {unit_id} not found")))?;
        let collections: Vec<Value> = self
            .db
            .list_collection_names_for_asset(detail.asset_id)
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?
            .into_iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect();
        let boards: Vec<Value> = self
            .db
            .list_boards_for_unit(detail.unit_id)
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?
            .into_iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect();

        let page = (detail.kind == AssetKind::Pdf).then_some(detail.unit_index + 1);
        Ok(json!({
            "unit_id": detail.unit_id,
            "asset_id": detail.asset_id,
            "path": detail.abs_path,
            "rel_path": detail.rel_path,
            "title": file_title(&detail.rel_path),
            "kind": kind_to_str(detail.kind),
            "page": page,
            "page_count": detail.page_count,
            "width": detail.width,
            "height": detail.height,
            "extracted_text": detail.extracted_text,
            "collections": collections,
            "boards": boards
        }))
    }

    fn call_list_collections_and_boards(&self) -> Result<Value, ToolDispatchError> {
        let (total_assets, total_units, _pending) = self
            .db
            .stats_counts()
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
        let collections = self
            .db
            .list_collections()
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
        let saved_searches = self
            .db
            .list_saved_searches()
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;
        let boards = self
            .db
            .list_boards()
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?;

        let collections_json: Vec<Value> = collections
            .into_iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "name": c.name,
                    "color_tag": c.color_tag.as_str(),
                    "asset_count": c.asset_count,
                    "updated_ms": c.updated_ms
                })
            })
            .collect();
        let saved_json: Vec<Value> = saved_searches
            .into_iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "query": s.query,
                    "kind": s.kind.map(kind_to_str),
                    "collection_id": s.collection_id,
                    "updated_ms": s.updated_ms
                })
            })
            .collect();
        let boards_json: Vec<Value> = boards
            .into_iter()
            .map(|b| {
                json!({
                    "id": b.id,
                    "name": b.name,
                    "node_count": b.node_count,
                    "updated_ms": b.updated_ms
                })
            })
            .collect();

        Ok(json!({
            "summary": {
                "total_assets": total_assets,
                "total_units": total_units,
                "collections_count": collections_json.len(),
                "saved_searches_count": saved_json.len(),
                "boards_count": boards_json.len()
            },
            "collections": collections_json,
            "saved_searches": saved_json,
            "boards": boards_json
        }))
    }

    fn call_get_board_items(&self, args: &Value) -> Result<Value, ToolDispatchError> {
        let obj = args.as_object().ok_or_else(|| {
            ToolDispatchError::InvalidParams("arguments must be an object".into())
        })?;
        let board_id = obj.get("board_id").and_then(Value::as_i64).ok_or_else(|| {
            ToolDispatchError::InvalidParams("missing required integer 'board_id'".into())
        })?;

        let (board, items) = self
            .db
            .get_board_export_items(board_id)
            .map_err(|e| ToolDispatchError::Domain(e.to_string()))?
            .ok_or_else(|| ToolDispatchError::Domain(format!("board {board_id} not found")))?;

        let items_json: Vec<Value> = items
            .into_iter()
            .map(|item| {
                let page = (item.kind == AssetKind::Pdf).then_some(item.unit_index + 1);
                json!({
                    "node_id": item.node_id,
                    "unit_id": item.unit_id,
                    "asset_id": item.asset_id,
                    "path": item.abs_path,
                    "rel_path": item.rel_path,
                    "title": item.title,
                    "kind": kind_to_str(item.kind),
                    "page": page,
                    "x": item.x,
                    "y": item.y,
                    "note": item.note,
                    "summary": item.snippet
                })
            })
            .collect();

        Ok(json!({
            "board": {
                "id": board.id,
                "name": board.name,
                "node_count": board.node_count,
                "updated_ms": board.updated_ms
            },
            "items": items_json
        }))
    }

    fn handle_request(&mut self, id: Value, method: &str, params: &Value) -> Value {
        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);
                let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
                    requested
                } else {
                    DEFAULT_PROTOCOL_VERSION
                };
                jsonrpc_ok(
                    id,
                    json!({
                        "protocolVersion": negotiated,
                        "capabilities": {
                            "tools": { "listChanged": false }
                        },
                        "serverInfo": {
                            "name": "fovea-mcp",
                            "version": env!("CARGO_PKG_VERSION")
                        },
                        "instructions": "Read-only local MCP server for Fovea. Searches indexed screenshots, PDFs, notes, collections, and spatial boards without modifying user files."
                    }),
                )
            }
            "ping" => jsonrpc_ok(id, json!({})),
            "tools/list" => jsonrpc_ok(id, json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return jsonrpc_err(
                        id,
                        JSONRPC_INVALID_PARAMS,
                        "missing required string 'name' in tools/call",
                    );
                };
                let empty_obj = json!({});
                let args = params.get("arguments").unwrap_or(&empty_obj);
                let dispatched = match name {
                    "search_fovea" => self.call_search_fovea(args),
                    "get_unit_detail" => self.call_get_unit_detail(args),
                    "list_collections_and_boards" => self.call_list_collections_and_boards(),
                    "get_board_items" => self.call_get_board_items(args),
                    unknown => {
                        return jsonrpc_err(
                            id,
                            JSONRPC_INVALID_PARAMS,
                            format!("unknown tool: {unknown}"),
                        );
                    }
                };
                match dispatched {
                    Ok(payload) => jsonrpc_ok(id, mcp_tool_ok(&payload)),
                    Err(ToolDispatchError::InvalidParams(msg)) => {
                        jsonrpc_err(id, JSONRPC_INVALID_PARAMS, msg)
                    }
                    Err(ToolDispatchError::Domain(msg)) => jsonrpc_ok(id, mcp_tool_err(msg)),
                }
            }
            other => jsonrpc_err(
                id,
                JSONRPC_METHOD_NOT_FOUND,
                format!("method not found: {other}"),
            ),
        }
    }

    pub fn serve_io<R: BufRead, W: Write>(&mut self, reader: R, writer: &mut W) -> Result<()> {
        let mut empty_params = json!({});
        for line_res in reader.lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(worker) = self.worker.as_mut() {
                worker.shutdown_if_idle(self.idle_timeout);
            }

            let parsed: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(err) => {
                    let resp = jsonrpc_err(
                        Value::Null,
                        JSONRPC_PARSE_ERROR,
                        format!("parse error: {err}"),
                    );
                    write_json_line(writer, &resp)?;
                    continue;
                }
            };

            let Some(obj) = parsed.as_object() else {
                let resp = jsonrpc_err(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "request must be a JSON object",
                );
                write_json_line(writer, &resp)?;
                continue;
            };

            let jsonrpc_ok_ver = obj.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
            let method_opt = obj.get("method").and_then(Value::as_str);
            let id_opt = obj.get("id").cloned();

            if !jsonrpc_ok_ver || method_opt.is_none() {
                let resp = jsonrpc_err(
                    id_opt.unwrap_or(Value::Null),
                    JSONRPC_INVALID_REQUEST,
                    "invalid JSON-RPC 2.0 request",
                );
                write_json_line(writer, &resp)?;
                continue;
            }

            // JSON-RPC notifications omit `id` and must NOT produce a response.
            let Some(id) = id_opt else {
                continue;
            };

            let method = method_opt.unwrap_or_default();
            let params = obj.get("params").unwrap_or(&empty_params);
            let resp = self.handle_request(id, method, params);
            if let Err(err) = write_json_line(writer, &resp) {
                let fallback = jsonrpc_err(
                    Value::Null,
                    JSONRPC_INTERNAL_ERROR,
                    format!("failed to write response: {err}"),
                );
                let _ = write_json_line(writer, &fallback);
                return Err(err);
            }
            empty_params = json!({});
        }
        if let Some(worker) = self.worker.as_mut() {
            worker.shutdown();
        }
        Ok(())
    }
}

fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let encoded = serde_json::to_string(value)?;
    writer.write_all(encoded.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

pub fn run_mcp_serve(
    data_dir: Option<PathBuf>,
    models_dir: Option<PathBuf>,
    pdfium_dll: Option<PathBuf>,
    worker_exe: Option<PathBuf>,
    idle_timeout_secs: u64,
) -> Result<()> {
    let data = resolve_data_dir(data_dir);
    let models = resolve_models_dir(models_dir);
    let pdfium = resolve_pdfium_dll(pdfium_dll);
    let worker = resolve_worker_exe(worker_exe);

    eprintln!(
        "[fovea-mcp] serving read-only stdio from {}",
        data.display()
    );
    let mut server = McpServer::open(&data, &models, &worker, &pdfium, idle_timeout_secs)?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    server.serve_io(stdin.lock(), &mut out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_db::store::{AssetInput, CommitUnitInput, DEFAULT_SPACE_ID, ReconcileOutcome};
    use memex_types::CollectionColor;
    use std::io::Cursor;
    use tempfile::tempdir;

    #[test]
    fn mcp_stdio_handshake_tools_and_concurrent_reads() -> Result<()> {
        let tmp = tempdir()?;
        let rw = MemexDb::open(tmp.path())?;
        let root_id = rw.register_root(tmp.path())?;

        // Seed 1 image + 1 multi-page PDF + 1 note.
        let ReconcileOutcome::NeedsIngest { asset_id: a_img } =
            rw.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "shots/directml_err.png".into(),
                kind: AssetKind::Image,
                volume_serial: 1,
                file_id_128: [1u8; 16],
                size_bytes: 1024,
                mtime_ns: 10,
                blake3_hash: [1u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let u_img = rw.commit_indexed_units(
            a_img,
            Some(1280),
            Some(720),
            None,
            None,
            DEFAULT_SPACE_ID,
            &[CommitUnitInput {
                unit_index: 0,
                extracted_text: "DirectML fallback CPU AVX2 complete diagnostic output".into(),
                thumb_key: None,
                vec_int8: None,
            }],
        )?[0];

        let ReconcileOutcome::NeedsIngest { asset_id: a_pdf } =
            rw.reconcile_or_upsert_asset(&AssetInput {
                root_id,
                rel_path: "docs/spec.pdf".into(),
                kind: AssetKind::Pdf,
                volume_serial: 1,
                file_id_128: [2u8; 16],
                size_bytes: 4096,
                mtime_ns: 11,
                blake3_hash: [2u8; 32],
            })?
        else {
            panic!("expected NeedsIngest");
        };
        let u_pdf_p2 = rw.commit_indexed_units(
            a_pdf,
            None,
            None,
            Some(3),
            None,
            DEFAULT_SPACE_ID,
            &[
                CommitUnitInput {
                    unit_index: 0,
                    extracted_text: "Cover page overview".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
                CommitUnitInput {
                    unit_index: 1,
                    extracted_text: "DirectML vector diagram on page two".into(),
                    thumb_key: None,
                    vec_int8: None,
                },
            ],
        )?[1];

        let col = rw.create_collection("Core Architecture", CollectionColor::Emerald, 100)?;
        rw.assign_assets_to_collection(col.id, &[a_img, a_pdf], 101)?;
        let _saved = rw.create_saved_search(
            "DirectML Issues",
            "DirectML",
            &SearchFilter {
                root_id: None,
                kind: None,
                collection_id: Some(col.id),
            },
            102,
        )?;
        let board = rw.create_board("Debug Board", 103)?;
        rw.add_board_node(
            board.id,
            u_pdf_p2,
            0.0,
            200.0,
            260.0,
            210.0,
            Some("Check diagram"),
            104,
        )?;
        rw.add_board_node(
            board.id,
            u_img,
            0.0,
            0.0,
            260.0,
            210.0,
            Some("Primary screenshot"),
            105,
        )?;

        // Open MCP server read-only while `rw` stays open.
        let ro = MemexDb::open_read_only(tmp.path())?;
        let mut server = McpServer::new_for_test(ro);

        let input_lines = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}).to_string(),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_collections_and_boards","arguments":{}}}).to_string(),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"search_fovea","arguments":{"query":"DirectML","mode":"lexical","kind":"pdf","collection_id":col.id,"limit":99}}}).to_string(),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_fovea","arguments":{"query":"AVX2","mode":"hybrid","limit":5}}}).to_string(),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_unit_detail","arguments":{"unit_id":u_img}}}).to_string(),
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_board_items","arguments":{"board_id":board.id}}}).to_string(),
            "{not valid json".to_string(),
            json!({"jsonrpc":"2.0","id":8,"method":"unknown/method","params":{}}).to_string(),
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"write_something","arguments":{}}}).to_string(),
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"get_unit_detail","arguments":{"unit_id":99999}}}).to_string(),
        ]
        .join("\n");

        let mut output = Vec::new();
        server.serve_io(Cursor::new(input_lines.as_bytes()), &mut output)?;
        let out_str = String::from_utf8(output)?;
        let lines: Vec<&str> = out_str.lines().collect();
        // 12 inputs minus 1 notification = exactly 11 JSON-RPC lines.
        assert_eq!(lines.len(), 11, "unexpected output lines: {out_str}");

        let msgs: Vec<Value> = lines
            .iter()
            .map(|l| serde_json::from_str::<Value>(l))
            .collect::<std::result::Result<Vec<_>, _>>()?;

        // 1. initialize
        assert_eq!(msgs[0]["id"], 1);
        assert_eq!(msgs[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "fovea-mcp");

        // 2. tools/list (exactly 4 read-only tools)
        let tools = msgs[1]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            vec![
                "search_fovea",
                "get_unit_detail",
                "list_collections_and_boards",
                "get_board_items"
            ]
        );
        for t in tools {
            assert_eq!(t["annotations"]["readOnlyHint"], true);
        }

        // 3. list_collections_and_boards
        let list_payload: Value =
            serde_json::from_str(msgs[2]["result"]["content"][0]["text"].as_str().unwrap())?;
        assert_eq!(list_payload["summary"]["collections_count"], 1);
        assert_eq!(list_payload["summary"]["saved_searches_count"], 1);
        assert_eq!(list_payload["summary"]["boards_count"], 1);
        assert_eq!(list_payload["collections"][0]["asset_count"], 2);
        assert_eq!(list_payload["boards"][0]["node_count"], 2);

        // 4. search_fovea (lexical PDF filtered by collection_id)
        let search_pdf: Value =
            serde_json::from_str(msgs[3]["result"]["content"][0]["text"].as_str().unwrap())?;
        assert_eq!(search_pdf["count"], 1);
        assert_eq!(search_pdf["results"][0]["unit_id"], u_pdf_p2);
        assert_eq!(search_pdf["results"][0]["page"], 2);
        assert_eq!(search_pdf["results"][0]["kind"], "pdf");

        // 5. search_fovea (hybrid degrades cleanly to lexical without worker)
        let search_hyb: Value =
            serde_json::from_str(msgs[4]["result"]["content"][0]["text"].as_str().unwrap())?;
        assert_eq!(search_hyb["used_semantic"], false);
        assert_eq!(search_hyb["results"][0]["unit_id"], u_img);
        assert!(search_hyb["results"][0]["page"].is_null());

        // 6. get_unit_detail
        let detail: Value =
            serde_json::from_str(msgs[5]["result"]["content"][0]["text"].as_str().unwrap())?;
        assert_eq!(
            detail["extracted_text"],
            "DirectML fallback CPU AVX2 complete diagnostic output"
        );
        assert_eq!(detail["collections"][0]["name"], "Core Architecture");
        assert_eq!(detail["boards"][0]["name"], "Debug Board");

        // 7. get_board_items (ordered by y, then x)
        let board_items: Value =
            serde_json::from_str(msgs[6]["result"]["content"][0]["text"].as_str().unwrap())?;
        let items = board_items["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["unit_id"], u_img);
        assert_eq!(items[0]["note"], "Primary screenshot");
        assert_eq!(items[1]["unit_id"], u_pdf_p2);
        assert_eq!(items[1]["page"], 2);
        assert_eq!(items[1]["note"], "Check diagram");

        // 8. Error cases
        assert_eq!(msgs[7]["error"]["code"], JSONRPC_PARSE_ERROR);
        assert_eq!(msgs[8]["error"]["code"], JSONRPC_METHOD_NOT_FOUND);
        assert_eq!(msgs[9]["error"]["code"], JSONRPC_INVALID_PARAMS);
        assert_eq!(msgs[10]["result"]["isError"], true);
        Ok(())
    }
}
