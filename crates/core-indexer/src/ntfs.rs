use crate::IndexerError;
use memex_types::AssetKind;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const SHARING_VIOLATION_BACKOFF_MS: [u64; 3] = [250, 750, 2000];
const FILE_SHARE_ALL: u32 = 0x0000_0007; // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE

#[derive(Debug, Clone)]
pub struct FileIdentity {
    pub volume_serial: i64,
    pub file_id_128: [u8; 16],
    pub size_bytes: i64,
    pub mtime_ns: i64,
    pub blake3_hash: [u8; 32],
}

pub fn classify_kind(path: &Path) -> Option<AssetKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => Some(AssetKind::Image),
        "pdf" => Some(AssetKind::Pdf),
        "md" | "txt" | "rs" | "py" | "ts" | "js" | "json" | "toml" | "sql" | "yaml" | "yml"
        | "html" | "css" | "svelte" => Some(AssetKind::Text),
        _ => None,
    }
}

/// Zero-Lock-In read handle allowing external apps to read, write, or delete simultaneously.
pub fn open_shared_readonly(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_ALL)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        OpenOptions::new().read(true).open(path)
    }
}

/// Opens a file with Zero-Lock-In sharing flags and retries briefly on Windows
/// sharing violations (`os error 32`).
pub fn open_shared_readonly_with_retry(path: &Path) -> io::Result<File> {
    let mut attempt = 0usize;
    loop {
        match open_shared_readonly(path) {
            Ok(f) => return Ok(f),
            Err(err)
                if err.raw_os_error() == Some(32)
                    && attempt < SHARING_VIOLATION_BACKOFF_MS.len() =>
            {
                std::thread::sleep(Duration::from_millis(SHARING_VIOLATION_BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(windows)]
fn read_ntfs_file_id(file: &File) -> io::Result<(i64, [u8; 16])> {
    use core::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };

    let mut info = FILE_ID_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((info.VolumeSerialNumber as i64, info.FileId.Identifier))
}

#[cfg(not(windows))]
fn read_ntfs_file_id(_file: &File) -> io::Result<(i64, [u8; 16])> {
    Ok((0, [0u8; 16]))
}

pub fn read_file_identity_with_retry(path: &Path) -> Result<FileIdentity, IndexerError> {
    let file = open_shared_readonly_with_retry(path)?;

    let meta = fs::metadata(path)?;
    let size_bytes = meta.len() as i64;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64);

    let (volume_serial, file_id_128) = read_ntfs_file_id(&file).unwrap_or((0, [0u8; 16]));

    let mut reader = file;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let blake3_hash = *hasher.finalize().as_bytes();

    Ok(FileIdentity {
        volume_serial,
        file_id_128,
        size_bytes,
        mtime_ns,
        blake3_hash,
    })
}

pub fn blake3_hex(hash: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in hash {
        use core::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn shared_readonly_never_locks_out_writer() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("note.md");
        fs::write(&path, b"initial content")?;

        let _ro = open_shared_readonly(&path)?;
        let mut rw = OpenOptions::new().append(true).open(&path)?;
        rw.write_all(b"\nmore")?;
        drop(rw);

        let id = read_file_identity_with_retry(&path)?;
        assert!(id.size_bytes > 15);
        #[cfg(windows)]
        assert_ne!(id.file_id_128, [0u8; 16]);
        Ok(())
    }
}
