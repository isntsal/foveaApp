use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::UriSchemeResponder;
use tauri::http::{Method, Request, Response, StatusCode};
use tokio::sync::Semaphore;

pub const MAX_CONCURRENT_THUMBS: usize = 16;

/// Parse and strictly validate `/256/<key>.webp` or `/640/<key>.webp`.
/// Rejects path traversal, unexpected sizes, extensions, or characters.
pub fn parse_thumb_path(raw_path: &str) -> Option<(&'static str, &str)> {
    let trimmed = raw_path.trim_start_matches('/');
    let (size_str, file_name) = trimmed.split_once('/')?;
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return None;
    }
    let size = match size_str {
        "256" => "256",
        "640" => "640",
        _ => return None,
    };
    let key = file_name.strip_suffix(".webp")?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    Some((size, key))
}

pub fn resolve_thumb_file(cache_dir: &Path, raw_path: &str) -> Option<PathBuf> {
    let (size, key) = parse_thumb_path(raw_path)?;
    Some(
        cache_dir
            .join("thumbs")
            .join(size)
            .join(format!("{key}.webp")),
    )
}

pub fn build_response(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", "public, max-age=31536000, immutable")
        .header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Allow-Methods", "GET, OPTIONS")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

pub fn handle_thumb_request(
    cache_dir: PathBuf,
    semaphore: Arc<Semaphore>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if request.method() == Method::OPTIONS {
        responder.respond(build_response(
            StatusCode::NO_CONTENT,
            "text/plain",
            Vec::new(),
        ));
        return;
    }

    let path = request.uri().path().to_string();
    let Some(file_path) = resolve_thumb_file(&cache_dir, &path) else {
        responder.respond(build_response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid thumb path".to_vec(),
        ));
        return;
    };

    tauri::async_runtime::spawn(async move {
        let Ok(_permit) = semaphore.acquire_owned().await else {
            responder.respond(build_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "text/plain",
                b"semaphore closed".to_vec(),
            ));
            return;
        };

        match tokio::fs::read(&file_path).await {
            Ok(bytes) => {
                responder.respond(build_response(StatusCode::OK, "image/webp", bytes));
            }
            Err(_) => {
                responder.respond(build_response(
                    StatusCode::NOT_FOUND,
                    "text/plain",
                    b"thumbnail not found".to_vec(),
                ));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_thumb_paths_and_blocks_traversal() {
        assert_eq!(
            parse_thumb_path("/256/abc_123-p0.webp"),
            Some(("256", "abc_123-p0"))
        );
        assert_eq!(
            parse_thumb_path("640/deadbeef.webp"),
            Some(("640", "deadbeef"))
        );
        assert_eq!(parse_thumb_path("/128/abc.webp"), None);
        assert_eq!(parse_thumb_path("/256/../secret.webp"), None);
        assert_eq!(parse_thumb_path("/256/sub/abc.webp"), None);
        assert_eq!(parse_thumb_path("/256/abc.png"), None);
        assert_eq!(parse_thumb_path("/256/.webp"), None);
        assert_eq!(parse_thumb_path("/256/a%2fb.webp"), None);
    }

    #[test]
    fn builds_immutable_cors_webp_response() {
        let resp = build_response(StatusCode::OK, "image/webp", vec![1, 2, 3]);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("Cache-Control")
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        assert_eq!(
            resp.headers()
                .get("Access-Control-Allow-Origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        assert_eq!(MAX_CONCURRENT_THUMBS, 16);
    }
}
