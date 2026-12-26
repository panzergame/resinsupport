//! The files commands read and write by path. Natively, the disk. The browser has no file system to
//! call, so its files live in memory: the web front end puts there what the user picked or dropped
//! ([`insert`]) before a command reads it, and hands what a command wrote ([`take_written`]) to the
//! user as a download. A command takes the same paths either way.
//!
//! The idea is SolidCraft's (`crates/io/src/vfs.rs`, MIT OR Apache-2.0, at `dd80203d8e`); see
//! ATTRIBUTION.md. Here a file in memory is handed over by its one read, so a big model is not held
//! twice.

#[cfg(not(target_arch = "wasm32"))]
pub use disk::{read, write};
#[cfg(target_arch = "wasm32")]
pub use page::{forget_unread, insert, read, take_written, write};

#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use std::path::Path;

    use crate::IoError;

    /// The bytes of the file at `path`, refused past `max` of them.
    pub fn read(path: &Path, max: u64) -> Result<Vec<u8>, IoError> {
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() {
            return Err(IoError::Format(format!("{} is not a file", path.display())));
        }
        if meta.len() > max {
            return Err(super::too_large(meta.len(), max));
        }
        Ok(std::fs::read(path)?)
    }

    /// Write `bytes` to `path`, whole or not at all; with `backup`, the file replaced is kept
    /// ([`crate::write_atomic`]).
    pub fn write(path: &Path, bytes: Vec<u8>, backup: bool) -> Result<(), IoError> {
        Ok(crate::write_atomic(path, &bytes, backup)?)
    }
}

fn too_large(len: u64, max: u64) -> crate::IoError {
    crate::IoError::TooLarge(format!("{len} bytes, the limit is {max}"))
}

/// Files in memory.
#[cfg(any(test, target_arch = "wasm32"))]
mod memory {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use crate::IoError;

    pub struct Memory {
        unread: BTreeMap<PathBuf, Vec<u8>>,
        written: Vec<(PathBuf, Vec<u8>)>,
        /// Files inserted so far.
        count: u64,
    }

    impl Memory {
        pub const fn new() -> Memory {
            Memory { unread: BTreeMap::new(), written: Vec::new(), count: 0 }
        }

        /// Keep a file until it is read, at a path of its own that ends in `name`: two files picked
        /// from different folders can have the same one.
        pub fn insert(&mut self, name: &str, bytes: Vec<u8>) -> PathBuf {
            self.count += 1;
            // Only its last part, so a name can't lead to another file's path.
            let name = Path::new(name).file_name().unwrap_or("file".as_ref());
            let path = Path::new("/").join(self.count.to_string()).join(name);
            self.unread.insert(path.clone(), bytes);
            path
        }

        pub fn read(&mut self, path: &Path, max: u64) -> Result<Vec<u8>, IoError> {
            let bytes = self.unread.remove(path).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
            if bytes.len() as u64 > max { Err(super::too_large(bytes.len() as u64, max)) } else { Ok(bytes) }
        }

        pub fn write(&mut self, path: &Path, bytes: Vec<u8>) {
            self.written.push((path.to_path_buf(), bytes));
        }

        pub fn take_written(&mut self) -> Vec<(PathBuf, Vec<u8>)> {
            std::mem::take(&mut self.written)
        }

        pub fn forget_unread(&mut self) {
            self.unread.clear();
        }
    }
}

/// The page's files.
#[cfg(target_arch = "wasm32")]
mod page {
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::memory::Memory;
    use crate::IoError;

    static FILES: Mutex<Memory> = Mutex::new(Memory::new());

    fn files() -> MutexGuard<'static, Memory> {
        FILES.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep a file the user gave until a command reads it, at the path answered.
    pub fn insert(name: &str, bytes: Vec<u8>) -> PathBuf {
        files().insert(name, bytes)
    }

    /// The bytes [`insert`]ed at `path`, refused past `max` of them. A file is read once.
    pub fn read(path: &Path, max: u64) -> Result<Vec<u8>, IoError> {
        files().read(path, max)
    }

    /// Leave `bytes` for [`take_written`].
    pub fn write(path: &Path, bytes: Vec<u8>, _backup: bool) -> Result<(), IoError> {
        files().write(path, bytes);
        Ok(())
    }

    /// What commands wrote since the last call, oldest first.
    pub fn take_written() -> Vec<(PathBuf, Vec<u8>)> {
        files().take_written()
    }

    /// Drop the files no command read: an open the user cancelled.
    pub fn forget_unread() {
        files().forget_unread();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::memory::Memory;
    use crate::IoError;

    #[test]
    fn a_file_in_memory_is_read_once_under_its_own_name() {
        let mut m = Memory::new();
        let (a, b) = (m.insert("part.stl", vec![1]), m.insert("part.stl", vec![2, 2]));
        assert_ne!(a, b, "two files of one name");
        assert_eq!((a.file_name(), b.file_name()), (Some("part.stl".as_ref()), Some("part.stl".as_ref())));
        assert_eq!(m.read(&b, 2).unwrap(), [2, 2]);
        assert!(matches!(m.read(&b, 2), Err(IoError::Io(_))), "handed over by its first read");
        assert!(matches!(m.read(&a, 0), Err(IoError::TooLarge(_))));
        // Hostile names stay in their own folder.
        for name in ["", "..", "/", "../../1/part.stl", "a/b.stl"] {
            let p = m.insert(name, vec![3]);
            assert_eq!(p.components().count(), 3, "{name}: {}", p.display());
            assert_eq!(m.read(&p, 1).unwrap(), [3], "{name}");
        }
        let c = m.insert("c.stl", vec![4]);
        m.forget_unread();
        assert!(m.read(&c, 1).is_err());
        m.write(Path::new("plate.rsup"), vec![5]);
        assert_eq!(m.take_written(), [("plate.rsup".into(), vec![5])]);
        assert!(m.take_written().is_empty());
    }
}
