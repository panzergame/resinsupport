//! Copies of unsaved work, so a crash, a power cut or a window closed too soon doesn't lose it. A
//! [`Shelf`] is a folder every running copy of the app shares: `<id>.rsup` (the project),
//! `<id>.json` (its [`Kept`]) and `<id>.lock`, locked while the app that writes them runs. The
//! system lets go of the lock however that app ends, so a copy whose lock is free is one it left.

use serde::{Deserialize, Serialize};

/// A copy of unsaved work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// Which copy, among all there are.
    pub id: String,
    /// The file the scene had, if it had one.
    pub file: Option<String>,
    /// Seconds since the Unix epoch.
    pub saved: u64,
}

#[cfg(not(target_arch = "wasm32"))]
pub use disk::Shelf;

#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use std::fs::{self, File, TryLockError};
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::Kept;
    use crate::{IoError, Project, files, write_atomic, write_project};

    /// A copy's `.json` is small: a bigger one isn't ours.
    const MAX_META: u64 = 64 * 1024;

    pub struct Shelf {
        dir: PathBuf,
        id: String,
        /// Locked until it is dropped.
        _lock: File,
    }

    fn lock_file(path: &Path) -> std::io::Result<File> {
        File::options().read(true).write(true).create(true).truncate(false).open(path)
    }

    fn remove(path: &Path) -> std::io::Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }

    impl Shelf {
        /// The shelf in `dir`, made if it isn't there, with a place of its own for this app's copy.
        pub fn open(dir: &Path) -> std::io::Result<Shelf> {
            fs::create_dir_all(dir)?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let id = format!("{now:x}-{}", std::process::id());
            let lock = lock_file(&dir.join(format!("{id}.lock")))?;
            if let Err(e) = lock.try_lock() {
                // A file system without locks: the copies are kept all the same.
                log::warn!("recovery: could not lock {id}: {e}");
            }
            Ok(Shelf { dir: dir.to_path_buf(), id, _lock: lock })
        }

        fn file(&self, id: &str, extension: &str) -> PathBuf {
            self.dir.join(format!("{id}.{extension}"))
        }

        /// This app's copy.
        pub fn id(&self) -> &str {
            &self.id
        }

        /// The project of copy `id`.
        pub fn project(&self, id: &str) -> PathBuf {
            self.file(id, crate::project::EXTENSION)
        }

        /// Keep `project`, in place of this app's last copy. `file` is the scene's.
        pub fn keep(&self, project: &Project, file: Option<String>) -> Result<(), IoError> {
            write_atomic(&self.project(&self.id), &write_project(project)?, false)?;
            let saved = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            let kept = Kept { id: self.id.clone(), file, saved };
            // Last: a copy without it isn't listed.
            let meta = serde_json::to_vec(&kept).map_err(|e| IoError::Format(e.to_string()))?;
            Ok(write_atomic(&self.file(&self.id, "json"), &meta, false)?)
        }

        /// The copies apps that no longer run left, the newest first.
        pub fn left(&self) -> std::io::Result<Vec<Kept>> {
            let mut list = Vec::new();
            for entry in fs::read_dir(&self.dir)?.flatten() {
                let path = entry.path();
                let Some(id) = path.file_stem().and_then(|s| s.to_str()).filter(|_| path.extension().is_some_and(|e| e == "json")) else { continue };
                if id == self.id || !self.is_free(id) || !self.project(id).is_file() {
                    continue;
                }
                match files::read(&path, MAX_META).and_then(|b| serde_json::from_slice::<Kept>(&b).map_err(|e| IoError::Format(e.to_string()))) {
                    // Its own name, whatever it says inside: only files in this folder are touched.
                    Ok(kept) => list.push(Kept { id: id.to_owned(), ..kept }),
                    Err(e) => log::warn!("recovery: {}: {e}", path.display()),
                }
            }
            list.sort_by_key(|k| std::cmp::Reverse(k.saved));
            Ok(list)
        }

        /// Whether the app that kept copy `id` is gone.
        fn is_free(&self, id: &str) -> bool {
            match File::open(self.file(id, "lock")) {
                Ok(lock) => !matches!(lock.try_lock(), Err(TryLockError::WouldBlock)),
                Err(_) => true,
            }
        }

        /// Delete copy `id`.
        pub fn remove(&self, id: &str) -> std::io::Result<()> {
            // First what lists it.
            remove(&self.file(id, "json"))?;
            remove(&self.project(id))?;
            if id == self.id { Ok(()) } else { remove(&self.file(id, "lock")) }
        }
    }

    impl Drop for Shelf {
        fn drop(&mut self) {
            if !self.file(&self.id, "json").exists() {
                let _ = remove(&self.file(&self.id, "lock"));
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn names(dir: &Path) -> Vec<String> {
            let mut n: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            n.sort();
            n
        }

        #[test]
        fn a_copy_is_left_only_once_its_app_is_gone() {
            let dir = std::env::temp_dir().join(format!("resin-shelf-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            let one = Shelf::open(&dir).unwrap();
            let two = Shelf::open(&dir).unwrap();
            assert_ne!(one.id(), two.id());
            one.keep(&Project::default(), Some("/a/plate.rsup".into())).unwrap();
            one.keep(&Project::default(), Some("/a/plate.rsup".into())).unwrap();
            assert_eq!(two.left().unwrap(), [], "its app still runs");
            assert_eq!(one.left().unwrap(), [], "its own");
            let id = one.id().to_owned();
            drop(one);
            let left = two.left().unwrap();
            assert_eq!(left.iter().map(|k| (k.id.as_str(), k.file.as_deref())).collect::<Vec<_>>(), [(id.as_str(), Some("/a/plate.rsup"))]);
            assert!(crate::read_project_file(&two.project(&id)).is_ok());
            // Broken or foreign files are passed over.
            fs::write(dir.join("junk.json"), b"{").unwrap();
            fs::write(dir.join("junk.rsup"), b"").unwrap();
            fs::write(dir.join("alone.json"), serde_json::to_vec(&left[0]).unwrap()).unwrap();
            assert_eq!(two.left().unwrap(), left);
            for f in ["junk.json", "junk.rsup", "alone.json"] {
                fs::remove_file(dir.join(f)).unwrap();
            }
            two.remove(&id).unwrap();
            two.remove(&id).unwrap();
            assert_eq!(two.left().unwrap(), []);
            drop(two);
            assert_eq!(names(&dir), [""; 0], "nothing kept, nothing left behind");
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
