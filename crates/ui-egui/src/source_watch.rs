//! Which models' files changed since they were read: the Models card offers to read those again
//! (`model.reload`). A file's length and modification time are looked at every few seconds and
//! when the window takes the focus; only when they move is the file hashed, off the window thread,
//! and it has changed when its hash is no longer the one the model was read with. A file that is
//! gone, or can't be read, has not changed: there is nothing to read again. The browser has no
//! files: nothing is ever stale there.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, Receiver};

#[cfg(not(target_arch = "wasm32"))]
use resin_engine::io::FileStamp;
use resin_engine::{Model, Scene};

/// How often the files are looked at, seconds.
pub const POLL: f64 = 2.0;

/// What is known of a file's bytes at a stamp.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq)]
enum Hash {
    /// To be hashed.
    Pending,
    Hashed(String),
    /// Could not be read or hashed: not tried again until its stamp moves.
    Failed,
}

/// What a file held when last looked at.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    stamp: FileStamp,
    hash: Hash,
}

#[derive(Default)]
pub struct SourceWatch {
    /// By path.
    #[cfg(not(target_arch = "wasm32"))]
    seen: BTreeMap<String, Seen>,
    /// The file being hashed, with the stamp it had.
    #[cfg(not(target_arch = "wasm32"))]
    hashing: Option<(String, FileStamp, Receiver<Option<String>>)>,
    /// When the files were last looked at (egui's clock).
    last: Option<f64>,
    #[cfg(target_arch = "wasm32")]
    seen: BTreeMap<String, ()>,
}

impl SourceWatch {
    /// Look at the models' files if it is time (`now`, egui's clock) or `focused` (the window just
    /// took the focus), and take a finished hash in. How soon the next frame should come to go on
    /// watching, if any model has a file.
    pub fn poll(&mut self, scene: &Scene, now: f64, focused: bool) -> Option<std::time::Duration> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (scene, now, focused, &mut self.last, &self.seen);
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.take_hash();
            let due = focused || self.last.is_none_or(|t| now - t >= POLL || now < t);
            if due {
                self.last = Some(now);
                let paths: std::collections::BTreeSet<&str> =
                    scene.models().iter().filter_map(|m| m.source.as_ref().map(|s| s.path.as_str())).collect();
                self.seen.retain(|p, _| paths.contains(p.as_str()));
                for path in paths {
                    match resin_engine::io::file_stamp(std::path::Path::new(path)) {
                        Some(stamp) if self.seen.get(path).is_some_and(|s| s.stamp == stamp) => {}
                        Some(stamp) => {
                            self.seen.insert(path.to_string(), Seen { stamp, hash: Hash::Pending });
                        }
                        None => {
                            self.seen.remove(path);
                        }
                    }
                }
            }
            self.start_hash();
            if self.hashing.is_some() {
                Some(std::time::Duration::from_millis(100))
            } else {
                scene.models().iter().any(|m| m.source.is_some()).then(|| std::time::Duration::from_secs_f64(POLL))
            }
        }
    }

    /// Whether `m`'s file holds other bytes than it was read from.
    pub fn stale(&self, m: &Model) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (m, &self.seen);
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(src) = &m.source else { return false };
            self.seen.get(&src.path).is_some_and(|s| matches!(&s.hash, Hash::Hashed(h) if *h != src.sha256))
        }
    }

    /// Whether every file looked at is hashed or failed: nothing under way.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.hashing.is_none() && self.seen.values().all(|s| s.hash != Hash::Pending)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_hash(&mut self) {
        let Some((path, stamp, rx)) = &self.hashing else { return };
        let hash = match rx.try_recv() {
            Ok(hash) => hash,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        // Changed again while it was hashed: the next look hashes it again.
        if let Some(seen) = self.seen.get_mut(path).filter(|s| s.stamp == *stamp) {
            seen.hash = hash.map_or(Hash::Failed, Hash::Hashed);
        }
        self.hashing = None;
    }

    /// Hash one file that has moved and is not hashed yet, if none is being hashed.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_hash(&mut self) {
        if self.hashing.is_some() {
            return;
        }
        let Some((path, seen)) = self.seen.iter().find(|(_, s)| s.hash == Hash::Pending) else { return };
        let (path, stamp) = (path.clone(), seen.stamp);
        let (tx, rx) = mpsc::channel();
        let file = path.clone();
        let job = move || {
            let hash = resin_engine::io::file_sha256(std::path::Path::new(&file)).ok();
            let _ = tx.send(hash);
        };
        match std::thread::Builder::new().name("source-hash".into()).spawn(job) {
            Ok(_) => self.hashing = Some((path, stamp, rx)),
            Err(e) => {
                log::error!("could not start the source hash thread: {e}");
                // Not tried again until it moves: a failed spawn must not retry every frame.
                if let Some(s) = self.seen.get_mut(&path) {
                    s.hash = Hash::Failed;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resin_engine::Session;
    use serde_json::json;

    fn write_cube(path: &std::path::Path, size: f32) {
        let v = |x: f32, y: f32, z: f32| format!("vertex {} {} {}\n", x * size, y * size, z * size);
        let quads = [
            [(0., 0., 0.), (0., 1., 0.), (1., 1., 0.), (1., 0., 0.)],
            [(0., 0., 1.), (1., 0., 1.), (1., 1., 1.), (0., 1., 1.)],
            [(0., 0., 0.), (1., 0., 0.), (1., 0., 1.), (0., 0., 1.)],
            [(0., 1., 0.), (0., 1., 1.), (1., 1., 1.), (1., 1., 0.)],
            [(0., 0., 0.), (0., 0., 1.), (0., 1., 1.), (0., 1., 0.)],
            [(1., 0., 0.), (1., 1., 0.), (1., 1., 1.), (1., 0., 1.)],
        ];
        let mut text = String::from("solid cube\n");
        for [a, b, c, d] in quads {
            for [p, q, r] in [[a, b, c], [a, c, d]] {
                text += &format!("facet normal 0 0 0\nouter loop\n{}{}{}endloop\nendfacet\n", v(p.0, p.1, p.2), v(q.0, q.1, q.2), v(r.0, r.1, r.2));
            }
        }
        text += "endsolid cube\n";
        std::fs::write(path, text).unwrap();
    }

    /// Polls until no hash is under way.
    fn settle(w: &mut SourceWatch, scene: &Scene, now: f64) {
        for _ in 0..2000 {
            w.poll(scene, now, false);
            if w.idle() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the hash never came");
    }

    #[test]
    fn a_changed_file_is_stale_and_a_touched_one_is_not() {
        let dir = std::env::temp_dir().join(format!("resin-ui-source-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cube.stl");
        write_cube(&path, 10.0);
        let mut s = Session::new();
        let id = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
        let mut w = SourceWatch::default();
        settle(&mut w, &s.scene, 0.0);
        let model = |s: &Session| s.scene.model(id).cloned().unwrap();
        assert!(!w.stale(&model(&s)), "as read");
        // The same bytes written again: its time moves, its hash does not.
        write_cube(&path, 10.0);
        w.poll(&s.scene, 0.0, true);
        settle(&mut w, &s.scene, 0.0);
        assert!(!w.stale(&model(&s)));
        // Longer text, so the change shows in the length whatever the clock's resolution.
        write_cube(&path, 12.5);
        w.poll(&s.scene, 0.0, true);
        settle(&mut w, &s.scene, 0.0);
        assert!(w.stale(&model(&s)), "other bytes");
        let id = s.execute("model.reload", &json!({ "id": id })).unwrap()["id"].as_u64().unwrap();
        assert!(!w.stale(&s.scene.model(id).cloned().unwrap()), "read again");
        std::fs::remove_file(&path).unwrap();
        w.poll(&s.scene, 0.0, true);
        assert!(!w.stale(&s.scene.model(id).cloned().unwrap()), "a file that is gone has nothing to read again");
        // A file that could not be hashed is not tried again, nor stale, until it moves.
        write_cube(&path, 10.0);
        let src = s.scene.model(id).and_then(|m| m.source.clone()).unwrap();
        w.seen.insert(src.path.clone(), Seen { stamp: resin_engine::io::file_stamp(&path).unwrap(), hash: Hash::Failed });
        w.poll(&s.scene, 0.0, true);
        assert!(w.hashing.is_none() && !w.stale(&s.scene.model(id).cloned().unwrap()));
    }
}
