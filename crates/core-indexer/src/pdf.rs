use crate::IndexerError;
use crate::ntfs::open_shared_readonly_with_retry;
use image::DynamicImage;
use pdfium_render::prelude::*;
use std::path::Path;

pub const PDF_SCANNED_OCR_TEXT_THRESHOLD: usize = 40;
pub const PDF_SCANNED_RENDER_WIDTH: i32 = 1440;
pub const PDF_VISUAL_RENDER_WIDTH: i32 = 640;
pub const PDF_MAX_RENDER_HEIGHT: i32 = 2400;

pub struct ExtractedPdfPage {
    pub page_index: usize,
    pub text: String,
    pub needs_visual_index: bool,
    pub needs_ocr: bool,
    pub rendered: Option<DynamicImage>,
}

/// Stream PDF pages one at a time via `load_pdf_from_reader` so huge PDFs never
/// duplicate their entire file size or page bitmaps in heap RAM simultaneously.
pub fn for_each_pdf_page<F>(
    pdfium: &Pdfium,
    path: &Path,
    mut on_page: F,
) -> Result<u32, IndexerError>
where
    F: FnMut(ExtractedPdfPage) -> Result<(), IndexerError>,
{
    let file = open_shared_readonly_with_retry(path)?;
    let doc = pdfium
        .load_pdf_from_reader(file, None)
        .map_err(|e| IndexerError::Pdf(e.to_string()))?;

    let page_count = doc.pages().len() as u32;
    for (idx, page) in doc.pages().iter().enumerate() {
        let text = page
            .text()
            .map(|t| t.all())
            .unwrap_or_default()
            .replace("\r\n", "\n");

        let mut has_vector_or_image = false;
        for obj in page.objects().iter() {
            match obj {
                PdfPageObject::Path(_) | PdfPageObject::Image(_) => {
                    has_vector_or_image = true;
                    break;
                }
                _ => {}
            }
        }

        let trimmed_len = text.trim().len();
        let needs_ocr = trimmed_len < PDF_SCANNED_OCR_TEXT_THRESHOLD;
        let needs_visual_index = has_vector_or_image || trimmed_len < 120;
        let rendered = if needs_visual_index || needs_ocr {
            let target_width = if needs_ocr {
                PDF_SCANNED_RENDER_WIDTH
            } else {
                PDF_VISUAL_RENDER_WIDTH
            };
            let cfg = PdfRenderConfig::new()
                .set_target_width(target_width)
                .set_maximum_height(PDF_MAX_RENDER_HEIGHT);
            let bmp = page
                .render_with_config(&cfg)
                .map_err(|e| IndexerError::Pdf(e.to_string()))?;
            Some(
                bmp.as_image()
                    .map_err(|e| IndexerError::Pdf(e.to_string()))?,
            )
        } else {
            None
        };

        on_page(ExtractedPdfPage {
            page_index: idx,
            text,
            needs_visual_index,
            needs_ocr,
            rendered,
        })?;
    }
    Ok(page_count)
}
