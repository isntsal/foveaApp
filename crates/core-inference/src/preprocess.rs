use image::imageops::{self, FilterType};
use image::{DynamicImage, Rgb, RgbImage};
use memex_types::EMBEDDING_DIM;

pub const SIGLIP_IMAGE_SIZE: u32 = 256;
pub const LETTERBOX_RATIO_THRESHOLD: f32 = 2.2;

/// Resize to 256x256 (neutral gray letterbox for extreme aspect ratios > 2.2:1)
/// and convert to NCHW RGB normalized to [-1.0, 1.0].
pub fn preprocess_siglip_image(img: &DynamicImage) -> Vec<f32> {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let min_side = w.min(h).max(1) as f32;
    let max_side = w.max(h) as f32;
    let ratio = max_side / min_side;

    let prepared: RgbImage = if ratio > LETTERBOX_RATIO_THRESHOLD {
        let scale = SIGLIP_IMAGE_SIZE as f32 / max_side;
        let new_w = ((w as f32 * scale).round() as u32).clamp(1, SIGLIP_IMAGE_SIZE);
        let new_h = ((h as f32 * scale).round() as u32).clamp(1, SIGLIP_IMAGE_SIZE);
        let resized = imageops::resize(&rgb, new_w, new_h, FilterType::Triangle);
        let mut canvas =
            RgbImage::from_pixel(SIGLIP_IMAGE_SIZE, SIGLIP_IMAGE_SIZE, Rgb([128, 128, 128]));
        let offset_x = ((SIGLIP_IMAGE_SIZE - new_w) / 2) as i64;
        let offset_y = ((SIGLIP_IMAGE_SIZE - new_h) / 2) as i64;
        imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
        canvas
    } else {
        imageops::resize(
            &rgb,
            SIGLIP_IMAGE_SIZE,
            SIGLIP_IMAGE_SIZE,
            FilterType::Triangle,
        )
    };

    let plane = (SIGLIP_IMAGE_SIZE * SIGLIP_IMAGE_SIZE) as usize;
    let mut out = vec![0.0f32; 3 * plane];
    for (idx, px) in prepared.pixels().enumerate() {
        out[idx] = (px[0] as f32 / 127.5) - 1.0;
        out[plane + idx] = (px[1] as f32 / 127.5) - 1.0;
        out[2 * plane + idx] = (px[2] as f32 / 127.5) - 1.0;
    }
    out
}

pub fn l2_normalize(vec: &mut [f32]) {
    let norm_sq: f64 = vec.iter().map(|&v| (v as f64) * (v as f64)).sum();
    let norm = norm_sq.sqrt() as f32;
    if norm > 0.0 && norm.is_finite() {
        for v in vec.iter_mut() {
            *v /= norm;
        }
    }
}

pub fn quantize_i8(unit_vec: &[f32]) -> [i8; EMBEDDING_DIM] {
    let mut q = [0i8; EMBEDDING_DIM];
    for (dst, &src) in q.iter_mut().zip(unit_vec.iter()) {
        *dst = (src * 127.0).round().clamp(-127.0, 127.0) as i8;
    }
    q
}

pub fn dequantize_i8_unit(q: &[i8; EMBEDDING_DIM]) -> [f32; EMBEDDING_DIM] {
    let mut out = [0.0f32; EMBEDDING_DIM];
    for (dst, &src) in out.iter_mut().zip(q.iter()) {
        *dst = src as f32;
    }
    l2_normalize(&mut out);
    out
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xd = x as f64;
        let yd = y as f64;
        dot += xd * yd;
        na += xd * xd;
        nb += yd * yd;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 {
        0.0
    } else {
        (dot / denom) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_aspect_fills_frame_without_letterbox() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(800, 600, Rgb([255, 0, 0])));
        let tensor = preprocess_siglip_image(&img);
        assert_eq!(tensor.len(), 3 * 256 * 256);
        // Top row R channel should be +1.0, G and B should be -1.0.
        assert!((tensor[0] - 1.0).abs() < 1e-3);
        assert!((tensor[256 * 256] + 1.0).abs() < 1e-3);
        assert!((tensor[2 * 256 * 256] + 1.0).abs() < 1e-3);
    }

    #[test]
    fn ultrawide_applies_neutral_gray_letterbox() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(2100, 900, Rgb([255, 0, 0])));
        let tensor = preprocess_siglip_image(&img);
        assert_eq!(tensor.len(), 3 * 256 * 256);
        // Top and bottom padding bands must be neutral gray (128/127.5 - 1 ≈ 0.0039).
        let expected_gray = (128.0f32 / 127.5) - 1.0;
        let plane = 256 * 256;
        assert!((tensor[128] - expected_gray).abs() < 1e-3);
        assert!((tensor[plane + 128] - expected_gray).abs() < 1e-3);
        assert!((tensor[2 * plane + 128] - expected_gray).abs() < 1e-3);
        // Center pixel must remain pure red (+1, -1, -1).
        let center = 128 * 256 + 128;
        assert!((tensor[center] - 1.0).abs() < 1e-3);
        assert!((tensor[plane + center] + 1.0).abs() < 1e-3);
    }

    #[test]
    fn l2_and_i8_quantization_preserve_direction() {
        let mut vec = vec![0.0f32; EMBEDDING_DIM];
        for (i, v) in vec.iter_mut().enumerate() {
            *v = ((i as f32) * 0.13).sin();
        }
        l2_normalize(&mut vec);
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);

        let q = quantize_i8(&vec);
        let dq = dequantize_i8_unit(&q);
        let cos = cosine_similarity(&vec, &dq);
        // For unit 768d vectors with round(v * 127), component magnitude ~1/sqrt(768) gives theoretical cos ~0.998.
        assert!(cos >= 0.997, "expected cos >= 0.997, got {cos}");
    }
}
