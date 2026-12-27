use crate::IndexerError;
use crate::ntfs::open_shared_readonly;
use image::DynamicImage;
use pdfium_render::prelude::*;
use std::io::Read;
use std::path::Path;

pub struct ExtractedPdfPage {
    pub page_index: usize,
    pub text: String,
    pub needs_visual_index: bool,
    pub rendered: Option<DynamicImage>,
}

/// Stream PDF pages one at a time so huge textbooks (500-1500 pages) never hold
/// hundreds of uncompressed RGBA bitmaps in RAM simultaneously.
pub fn for_each_pdf_page<F>(
    pdfium: &Pdfium,
    path: &Path,
    mut on_page: F,
) -> Result<u32, IndexerError>
where
    F: FnMut(ExtractedPdfPage) -> Result<(), IndexerError>,
{
    let mut file = open_shared_readonly(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;

    let doc = pdfium
        .load_pdf_from_byte_slice(&bytes, None)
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

/// Extract per-page UTF-8 text and rasterize to 640px width whenever a page
/// contains vector paths (`PdfPageObject::Path`), embedded images, or low text
/// density (< 120 chars). Reads bytes with `FILE_SHARE_READ|WRITE|DELETE`.
pub fn extract_pdf_pages(
    pdfium: &Pdfium,
    path: &Path,
) -> Result<Vec<ExtractedPdfPage>, IndexerError> {
    let mut out = Vec::new();
    for_each_pdf_page(pdfium, path, |page| {
        out.push(page);
        Ok(())
    })?;
    Ok(out)
}
