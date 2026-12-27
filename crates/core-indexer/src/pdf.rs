use crate::IndexerError;
use crate::ntfs::open_shared_readonly_with_retry;
use image::DynamicImage;
use pdfium_render::prelude::*;
use std::path::Path;

pub struct ExtractedPdfPage {
    pub page_index: usize,
    pub text: String,
    pub needs_visual_index: bool,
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

        let needs_visual_index = has_vector_or_image || text.trim().len() < 120;
        let rendered = if needs_visual_index {
            let cfg = PdfRenderConfig::new().set_target_width(640);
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
            rendered,
        })?;
    }
    Ok(page_count)
}
