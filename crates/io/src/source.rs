//! A model's source file: what tells that it changed since the model was read from it.

use sha2::{Digest, Sha256};

/// The lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `s` is shaped like [`sha256_hex`]'s answer.
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A file's length and when it last changed: read without reading the file, so a change is
/// noticed cheaply; only then is it hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
}

/// `path`'s stamp; `None` when it is not a file that can be read.
#[cfg(not(target_arch = "wasm32"))]
pub fn file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(FileStamp { len: meta.len(), modified: meta.modified().ok() })
}

/// The SHA-256 of the file at `path`, read in pieces: as [`sha256_hex`] of its bytes. Refused past
/// the largest model file read at all.
#[cfg(not(target_arch = "wasm32"))]
pub fn file_sha256(path: &std::path::Path) -> Result<String, crate::IoError> {
    use std::io::Read;
    let len = std::fs::metadata(path)?.len();
    if len > crate::stl::MAX_FILE_BYTES {
        return Err(crate::IoError::TooLarge(format!("{len} bytes, the limit is {}", crate::stl::MAX_FILE_BYTES)));
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(buf.get(..n).unwrap_or(&[]));
    }
    Ok(hex(&hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_hashes_as_its_bytes_do() {
        let dir = std::env::temp_dir().join(format!("resin-io-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("part.stl");
        // Past one read's buffer, so the pieces are joined.
        let bytes: Vec<u8> = (0..(3 << 20) + 17).map(|i: u32| (i % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let hash = file_sha256(&path).unwrap();
        assert_eq!(hash, sha256_hex(&bytes));
        assert!(is_sha256_hex(&hash));
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(file_stamp(&path).map(|s| s.len), Some(bytes.len() as u64));
        assert!(file_stamp(&dir).is_none(), "a folder is no source");
        assert!(file_sha256(&dir.join("gone.stl")).is_err());
        for junk in ["", "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855", "xyz"] {
            assert!(!is_sha256_hex(junk), "{junk}");
        }
    }
}
