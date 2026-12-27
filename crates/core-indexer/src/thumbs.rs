use crate::IndexerError;
use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbImage};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

pub fn compute_dominant_rgb(img: &DynamicImage) -> u32 {
    let small = imageops::resize(&img.to_rgb8(), 16, 16, FilterType::Triangle);
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let count = (small.width() * small.height()).max(1) as u64;
    for px in small.pixels() {
        r_sum += px[0] as u64;
        g_sum += px[1] as u64;
        b_sum += px[2] as u64;
    }
    let r = (r_sum / count) as u32;
    let g = (g_sum / count) as u32;
    let b = (b_sum / count) as u32;
    (r << 16) | (g << 8) | b
}

fn encode_webp_resized(
    rgb: &RgbImage,
    max_width: u32,
    out_path: &Path,
) -> Result<(), IndexerError> {
    if out_path.exists() {
        return Ok(());
    }
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let resized = if rgb.width() > max_width {
        let new_h = ((rgb.height() as f32 * max_width as f32) / rgb.width() as f32)
            .round()
            .max(1.0) as u32;
        imageops::resize(rgb, max_width, new_h, FilterType::Triangle)
    } else {
        rgb.clone()
    };

    let encoder = webp::Encoder::from_rgb(resized.as_raw(), resized.width(), resized.height());
    let webp_mem = encoder.encode(80.0);
    let tmp = out_path.with_extension("webp.tmp");
    fs::write(&tmp, &*webp_mem)?;
    fs::rename(&tmp, out_path)?;
    Ok(())
}

/// Generate disposable WebP 256px and 640px thumbnails keyed by `thumb_key`
/// and return the 24-bit dominant RGB color for distant canvas LOD.
pub fn generate_thumbnails(
    img: &DynamicImage,
    cache_dir: &Path,
    thumb_key: &str,
) -> Result<u32, IndexerError> {
    let rgb = img.to_rgb8();
    let dom = compute_dominant_rgb(img);
    let p256 = cache_dir
        .join("thumbs")
        .join("256")
        .join(format!("{thumb_key}.webp"));
    let p640 = cache_dir
        .join("thumbs")
        .join("640")
        .join(format!("{thumb_key}.webp"));
    encode_webp_resized(&rgb, 256, &p256)?;
    encode_webp_resized(&rgb, 640, &p640)?;
    Ok(dom)
}

/// Removes disposable `.webp` thumbnails under `cache_dir/thumbs/{256,640}` whose stem
/// is not present in `active_keys`. Skips `.tmp` files and respects optional `min_age`
/// so in-flight jobs cannot lose freshly written thumbnails.
pub fn prune_orphan_thumbnails(
    cache_dir: &Path,
    active_keys: &HashSet<String>,
    min_age: Option<Duration>,
) -> usize {
    let mut removed = 0usize;
    let now = SystemTime::now();
    for size in ["256", "640"] {
        let dir = cache_dir.join("thumbs").join(size);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("webp") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if active_keys.contains(stem) {
                continue;
            }
            if let Some(age_limit) = min_age
                && let Ok(meta) = entry.metadata()
                && let Ok(modified) = meta.modified()
                && now
                    .duration_since(modified)
                    .is_ok_and(|age| age < age_limit)
            {
                continue;
            }
            if fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn prune_orphan_thumbnails_removes_only_stale_unreferenced_webp() {
        let tmp = tempdir().unwrap();
        let d256 = tmp.path().join("thumbs").join("256");
        let d640 = tmp.path().join("thumbs").join("640");
        fs::create_dir_all(&d256).unwrap();
        fs::create_dir_all(&d640).unwrap();

        fs::write(d256.join("keep.webp"), b"ok").unwrap();
        fs::write(d640.join("keep.webp"), b"ok").unwrap();
        fs::write(d256.join("orphan.webp"), b"old").unwrap();
        fs::write(d640.join("orphan.webp"), b"old").unwrap();
        fs::write(d256.join("inflight.webp.tmp"), b"tmp").unwrap();

        let mut active = HashSet::new();
        active.insert("keep".to_string());

        let removed = prune_orphan_thumbnails(tmp.path(), &active, None);
        assert_eq!(removed, 2);
        assert!(d256.join("keep.webp").exists());
        assert!(d640.join("keep.webp").exists());
        assert!(!d256.join("orphan.webp").exists());
        assert!(!d640.join("orphan.webp").exists());
        assert!(d256.join("inflight.webp.tmp").exists());
    }
}
