use image::ImageReader;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(windows)]
struct ClipboardGuard;

#[cfg(windows)]
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::DataExchange::CloseClipboard();
        }
    }
}

/// Reads all file/folder paths placed on the Windows clipboard (`CF_HDROP`),
/// e.g. when the user selects multiple images in File Explorer and presses `Ctrl+C`.
#[cfg(windows)]
pub fn read_clipboard_files() -> Vec<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::DataExchange::{
        GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

    const CF_HDROP: u32 = 15;

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Vec::new();
        }
        let mut opened = false;
        for _ in 0..4 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        if !opened {
            return Vec::new();
        }
        let _guard = ClipboardGuard;

        let handle = GetClipboardData(CF_HDROP);
        if handle.is_null() {
            return Vec::new();
        }
        let hdrop = handle as HDROP;
        let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
        if count == 0 {
            return Vec::new();
        }

        let mut paths = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let needed = DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0);
            if needed == 0 {
                continue;
            }
            let mut buf = vec![0u16; (needed + 1) as usize];
            let written = DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), buf.len() as u32);
            if written > 0 {
                let os = OsString::from_wide(&buf[..written as usize]);
                paths.push(PathBuf::from(os));
            }
        }
        paths
    }
}

#[cfg(not(windows))]
pub fn read_clipboard_files() -> Vec<PathBuf> {
    Vec::new()
}

/// Checks whether the OS clipboard currently contains a raster bitmap image (e.g. `Win+Shift+S`).
pub fn has_clipboard_bitmap() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
        const CF_BITMAP: u32 = 2;
        const CF_DIB: u32 = 8;
        const CF_DIBV5: u32 = 17;
        unsafe {
            if IsClipboardFormatAvailable(CF_DIB) != 0
                || IsClipboardFormatAvailable(CF_DIBV5) != 0
                || IsClipboardFormatAvailable(CF_BITMAP) != 0
            {
                return true;
            }
        }
    }
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.get_image())
        .is_ok()
}

/// Saves either supplied raw encoded image bytes OR the current OS clipboard bitmap
/// into `dest` as a valid PNG image.
pub fn save_image_bytes_or_clipboard_png(
    raw_bytes: Option<&[u8]>,
    dest: &Path,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Some(bytes) = raw_bytes {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(256 * 1024 * 1024);
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| format!("could not detect image format: {e}"))?;
        reader.limits(limits);
        let img = reader
            .decode()
            .map_err(|e| format!("could not decode pasted image: {e}"))?;
        img.save_with_format(dest, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let img_data = clipboard.get_image().map_err(|e| e.to_string())?;
    let rgba = image::RgbaImage::from_raw(
        img_data.width as u32,
        img_data.height as u32,
        img_data.bytes.into_owned(),
    )
    .ok_or_else(|| "invalid clipboard image buffer".to_string())?;
    rgba.save_with_format(dest, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_saves_raw_jpeg_and_png_bytes() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            8,
            8,
            image::Rgb([31, 94, 75]),
        ));
        let mut jpg_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut jpg_bytes), image::ImageFormat::Jpeg)
            .unwrap();

        let dest = std::env::temp_dir().join(format!(
            "fovea_clip_test_{}.png",
            std::process::id()
        ));
        save_image_bytes_or_clipboard_png(Some(&jpg_bytes), &dest).unwrap();
        let decoded = ImageReader::open(&dest)
            .unwrap()
            .with_guessed_format()
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.width(), 8);
        assert_eq!(decoded.height(), 8);
        let _ = std::fs::remove_file(&dest);
    }
}
