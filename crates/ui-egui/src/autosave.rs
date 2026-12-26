//! Unsaved work kept by itself. A moment after the scene changes, a copy of it goes on a [`Shelf`]:
//! a folder on the desktop ([`disk`]), the browser's own storage on the web (`web_shelf`). Saving,
//! or anything else after which nothing is unsaved, removes it. A copy the app left when it last
//! ended (a crash, a power cut, a window or tab closed on unsaved work) is offered at the next
//! start: Recover opens it with its changes still unsaved, Discard deletes it, Not Now asks again
//! next time. Copies of apps or tabs still running are never offered.

use std::path::PathBuf;

use resin_engine::io::Project;
use resin_engine::io::recovery::Kept;
use serde_json::json;
use web_time::{SystemTime, UNIX_EPOCH};

use crate::theme::Tokens;
use crate::ui_kit::{Action, Confirm};
use crate::{ResinApp, file_name, i18n};

/// The scene is kept once it has been still this long, seconds…
const QUIET: f64 = 1.0;
/// …or at the latest this long after the first change not kept.
const MAX_WAIT: f64 = 20.0;

/// Where copies are kept. Everything asked is done in order, away from the frame where there are
/// threads; what comes of it is told by [`Shelf::next`], after a repaint.
pub(crate) trait Shelf {
    /// Keep `project`, in place of this app's last copy. Told as [`Event::Kept`].
    fn keep(&mut self, project: Project, file: Option<String>);
    /// Delete copy `id`, or this app's own.
    fn remove(&mut self, id: Option<String>);
    /// Make a copy ready to be read by path: [`Event::Ready`].
    fn fetch(&mut self, kept: Kept);
    /// The first is always [`Event::Found`].
    fn next(&mut self) -> Option<Event>;
}

pub(crate) enum Event {
    /// What other apps, now gone, left: the newest first.
    Found(Vec<Kept>),
    Ready(Kept, Result<PathBuf, String>),
    Kept(Result<(), String>),
}

#[derive(Default)]
pub(crate) struct Autosave {
    shelf: Option<Box<dyn Shelf>>,
    /// The shelf has told what was left.
    looked: bool,
    offers: Vec<Kept>,
    /// The copy being fetched to be recovered.
    fetching: bool,
    /// The copy the scene was recovered from, deleted once this app has its own, or needs none.
    recovered: Option<String>,
    /// The scene revision last kept.
    kept: Option<u64>,
    /// The newest revision seen, when (egui's clock), and since when changes wait.
    seen: Option<(u64, f64)>,
    waiting: Option<f64>,
    writing: bool,
    /// The user was told that copies can't be kept.
    failed: bool,
}

impl Autosave {
    fn new(shelf: impl Shelf + 'static) -> Autosave {
        Autosave { shelf: Some(Box::new(shelf)), ..Autosave::default() }
    }

    /// Whether files given at the start can be opened: nothing left is still to be answered.
    pub(crate) fn settled(&self) -> bool {
        self.shelf.is_none() || (self.looked && self.offers.is_empty())
    }

    /// Keep or delete the copy as the scene needs; how long until there is something to do.
    fn follow(&mut self, app: &ResinApp, now: f64, busy: bool) -> Option<f64> {
        let shelf = self.shelf.as_mut()?;
        if !app.session.modified() {
            if self.kept.take().is_some() {
                shelf.remove(None);
            }
            if let Some(id) = self.recovered.take() {
                shelf.remove(Some(id));
            }
            (self.seen, self.waiting) = (None, None);
            return None;
        }
        let revision = app.session.scene.revision();
        if self.kept == Some(revision) {
            return None;
        }
        let changed = match self.seen {
            Some((seen, at)) if seen == revision => at,
            _ => now,
        };
        self.seen = Some((revision, changed));
        let at = (changed + QUIET).min(*self.waiting.get_or_insert(now) + MAX_WAIT);
        // Not in the middle of a drag, nor before the last copy is written.
        if now < at || busy || self.writing {
            return Some((at - now).max(0.1));
        }
        shelf.keep(app.session.scene.project(), app.session.file().map(str::to_owned));
        (self.kept, self.waiting, self.writing) = (Some(revision), None, true);
        None
    }
}

/// Each frame: hear the shelf, keep the scene, and offer what was left.
pub(crate) fn drive(app: &mut ResinApp, ctx: &egui::Context, t: &Tokens) {
    while let Some(event) = app.autosave.shelf.as_mut().and_then(|s| s.next()) {
        match event {
            Event::Found(list) => (app.autosave.looked, app.autosave.offers) = (true, list),
            Event::Ready(kept, path) => recover(app, kept, path),
            Event::Kept(Ok(())) => {
                let auto = &mut app.autosave;
                (auto.writing, auto.failed) = (false, false);
                if let (Some(id), Some(shelf)) = (auto.recovered.take(), &mut auto.shelf) {
                    shelf.remove(Some(id));
                }
            }
            Event::Kept(Err(e)) => {
                log::warn!("autosave: {e}");
                app.autosave.writing = false;
                if !std::mem::replace(&mut app.autosave.failed, true) {
                    app.status = Some((i18n::format("status.autosave_failed", &[("error", &e)]), true));
                }
            }
        }
    }
    let mut auto = std::mem::take(&mut app.autosave);
    if let Some(wait) = auto.follow(app, app.time, ctx.input(|i| i.pointer.any_down())) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    app.autosave = auto;
    offer(app, ctx, t);
}

/// The window closes: keep what has changed since the last copy.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn finish(app: &mut ResinApp) {
    let mut auto = std::mem::take(&mut app.autosave);
    auto.writing = false;
    auto.follow(app, f64::INFINITY, false);
    // Dropped, the shelf writes what it was asked to first.
}

fn name(kept: &Kept) -> String {
    kept.file.as_ref().map_or_else(|| i18n::tr("recover.untitled").into(), |f| file_name(std::path::Path::new(f)))
}

fn age(saved: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let minutes = usize::try_from(now.saturating_sub(saved) / 60).unwrap_or(usize::MAX);
    match minutes {
        0 => i18n::tr("recover.just_now").into(),
        1..60 => i18n::count("recover.minutes", minutes, &[]),
        60..1440 => i18n::count("recover.hours", minutes / 60, &[]),
        _ => i18n::count("recover.days", minutes / 1440, &[]),
    }
}

fn offer(app: &mut ResinApp, ctx: &egui::Context, t: &Tokens) {
    // Never over unsaved work: recovering replaces the scene.
    if app.autosave.fetching || app.session.modified() {
        return;
    }
    let Some(kept) = app.autosave.offers.first().cloned() else { return };
    let message = i18n::format("recover.message", &[("name", &name(&kept)), ("age", &age(kept.saved))]);
    let confirm = Confirm {
        id: egui::Id::unique("recover"),
        icon: "import",
        title: i18n::tr("recover.title"),
        message: &message,
        ok: "recover.ok",
        choice: Some(("recover.discard", "recover.later")),
    };
    let action = confirm.show(ctx, t);
    let auto = &mut app.autosave;
    let Some(shelf) = &mut auto.shelf else { return };
    match action {
        Action::Ok => {
            auto.fetching = true;
            shelf.fetch(kept);
        }
        Action::Reset => {
            shelf.remove(Some(kept.id));
            auto.offers.remove(0);
            ctx.request_repaint();
        }
        Action::Cancel => auto.offers.clear(),
        Action::Fold | Action::None => {}
    }
}

fn recover(app: &mut ResinApp, kept: Kept, path: Result<PathBuf, String>) {
    app.autosave.fetching = false;
    let path = path.and_then(|p| p.into_os_string().into_string().map_err(|p| i18n::format("status.bad_utf8", &[("path", &p.display())])));
    let path = match path {
        Ok(path) => path,
        Err(e) => {
            app.status = Some((e, true));
            app.autosave.offers.retain(|k| k.id != kept.id);
            return;
        }
    };
    // What the tool remembers describes models the recovered scene replaces.
    app.cancel_pending();
    app.tool = None;
    let from = app.session.camera;
    if app.run("file.recover", json!({ "path": path, "file": kept.file })).is_none() {
        // Its error is in the status bar. The copy stays: a newer version may read it.
        app.autosave.offers.retain(|k| k.id != kept.id);
        return;
    }
    app.run("view.fit", json!({ "aspect": app.aspect() }));
    app.animate_from(from);
    app.status = Some((i18n::format("status.recovered", &[("name", &name(&kept))]), false));
    app.autosave.recovered = Some(kept.id);
    // The others are offered next time.
    app.autosave.offers.clear();
}

impl ResinApp {
    /// Keep unsaved work in the folder `dir`, and offer what was left there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_unsaved_work(&mut self, ctx: &egui::Context, dir: PathBuf) {
        match disk::DiskShelf::start(ctx.clone(), dir) {
            Ok(shelf) => self.autosave = Autosave::new(shelf),
            Err(e) => log::warn!("autosave: {e}"),
        }
    }

    /// Keep unsaved work in this browser, and offer what was left there.
    #[cfg(target_arch = "wasm32")]
    pub fn keep_unsaved_work(&mut self, ctx: &egui::Context) {
        self.autosave = Autosave::new(crate::web_shelf::WebShelf::start(ctx.clone()));
    }
}

/// The desktop's shelf: a folder, written by a thread.
#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::JoinHandle;

    use resin_engine::io::recovery;

    use super::{Event, Kept, Project};

    enum Ask {
        Keep(Project, Option<String>),
        Remove(Option<String>),
        Fetch(Kept),
    }

    pub struct DiskShelf {
        ask: Option<Sender<Ask>>,
        told: Receiver<Event>,
        thread: Option<JoinHandle<()>>,
    }

    impl DiskShelf {
        pub fn start(ctx: egui::Context, dir: PathBuf) -> std::io::Result<DiskShelf> {
            let (ask, asked) = channel();
            let (tx, told) = channel();
            let tell = move |event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            let thread = std::thread::Builder::new().name("autosave".into()).spawn(move || serve(&dir, &asked, &tell))?;
            Ok(DiskShelf { ask: Some(ask), told, thread: Some(thread) })
        }

        fn ask(&self, ask: Ask) {
            if let Some(tx) = &self.ask {
                let _ = tx.send(ask);
            }
        }
    }

    fn serve(dir: &std::path::Path, asked: &Receiver<Ask>, tell: &dyn Fn(Event)) {
        let shelf = recovery::Shelf::open(dir);
        let left = shelf.as_ref().map_err(|e| e.to_string()).and_then(|s| s.left().map_err(|e| e.to_string()));
        tell(Event::Found(left.unwrap_or_else(|e| {
            log::warn!("autosave: {}: {e}", dir.display());
            Vec::new()
        })));
        for ask in asked {
            match (ask, &shelf) {
                (Ask::Keep(project, file), Ok(shelf)) => tell(Event::Kept(shelf.keep(&project, file).map_err(|e| e.to_string()))),
                (Ask::Keep(..), Err(e)) => tell(Event::Kept(Err(e.to_string()))),
                (Ask::Remove(id), Ok(shelf)) => {
                    if let Err(e) = shelf.remove(id.as_deref().unwrap_or(shelf.id())) {
                        log::warn!("autosave: {e}");
                    }
                }
                (Ask::Fetch(kept), Ok(shelf)) => {
                    let path = shelf.project(&kept.id);
                    tell(Event::Ready(kept, Ok(path)));
                }
                (Ask::Remove(_) | Ask::Fetch(_), Err(_)) => {}
            }
        }
    }

    impl super::Shelf for DiskShelf {
        fn keep(&mut self, project: Project, file: Option<String>) {
            self.ask(Ask::Keep(project, file));
        }
        fn remove(&mut self, id: Option<String>) {
            self.ask(Ask::Remove(id));
        }
        fn fetch(&mut self, kept: Kept) {
            self.ask(Ask::Fetch(kept));
        }
        fn next(&mut self) -> Option<Event> {
            self.told.try_recv().ok()
        }
    }

    impl Drop for DiskShelf {
        fn drop(&mut self) {
            // The thread does what it was asked, then ends.
            self.ask = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::prefs::Prefs;

    /// One frame at `app.time`, with `key` pressed if given.
    fn frame(ctx: &egui::Context, app: &mut ResinApp, key: Option<egui::Key>) {
        let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            events: events.into_iter().collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| drive(app, ui.ctx(), &Tokens::for_dark(false)));
        out.textures_delta.clear();
    }

    fn until(ctx: &egui::Context, app: &mut ResinApp, what: &str, done: impl Fn(&ResinApp) -> bool) {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed() < Duration::from_secs(30), "{what}");
            frame(ctx, app, None);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn start(ctx: &egui::Context, dir: &std::path::Path) -> ResinApp {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.keep_unsaved_work(ctx, dir.join("recovery"));
        until(ctx, &mut app, "looked", |a| a.autosave.looked);
        app
    }

    fn copies(dir: &std::path::Path) -> usize {
        let list = std::fs::read_dir(dir.join("recovery")).unwrap();
        list.filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "json")).count()
    }

    fn setup(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("resin-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        (dir, stl)
    }

    #[test]
    fn unsaved_work_is_kept_offered_and_recovered() {
        let (dir, stl) = setup("autosave");
        let ctx = egui::Context::default();
        let mut app = start(&ctx, &dir);
        assert!(app.autosave.settled());
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        frame(&ctx, &mut app, None);
        assert!(app.autosave.kept.is_none(), "not at once");
        app.time += QUIET;
        until(&ctx, &mut app, "kept", |a| a.autosave.kept.is_some() && !a.autosave.writing);
        assert_eq!(copies(&dir), 1);
        // Another app running meanwhile isn't offered it.
        assert!(start(&ctx, &dir).autosave.settled());

        // Saved: nothing is unsaved, and the copy goes.
        let project = dir.join("plate.rsup");
        app.run("file.save", json!({ "path": project })).unwrap();
        frame(&ctx, &mut app, None);
        assert!(app.autosave.kept.is_none());
        app.run("model.move", json!({ "by": [5, 0, 0], "ids": [app.session.scene.models()[0].id] })).unwrap();
        let moved = app.session.scene.models()[0].placement;
        // Closed before the change is even a second old.
        finish(&mut app);
        drop(app);
        assert_eq!(copies(&dir), 1);

        // Not Now keeps it for the next start.
        let mut app = start(&ctx, &dir);
        app.open_later([stl.clone()]);
        assert!(!app.autosave.settled(), "files from the command line wait for the answer");
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, Some(egui::Key::Escape));
        assert!(app.autosave.settled() && app.session.scene.models().is_empty());
        drop(app);
        assert_eq!(copies(&dir), 1);

        // Recovered: as it was, still unsaved, and its file is still the one Save writes.
        let mut app = start(&ctx, &dir);
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, Some(egui::Key::Enter));
        until(&ctx, &mut app, "recovered", |a| !a.session.scene.models().is_empty());
        assert_eq!(app.session.scene.models()[0].placement, moved);
        assert!(app.session.modified());
        assert_eq!(app.session.file(), project.to_str());
        assert_eq!(app.session.undo_depth(), 0);
        // Its own copy replaces the one it came from.
        app.time += QUIET;
        until(&ctx, &mut app, "kept again", |a| a.autosave.kept.is_some() && !a.autosave.writing && a.autosave.recovered.is_none());
        app.run("file.save", json!({})).unwrap();
        frame(&ctx, &mut app, None);
        drop(app);
        assert_eq!(std::fs::read_dir(dir.join("recovery")).unwrap().count(), 0, "saved: nothing is left");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_long_edit_is_kept_before_it_ends_and_a_drag_is_not_interrupted() {
        let (dir, stl) = setup("autosave-long");
        let mut app = ResinApp::build(Prefs::default(), &[]);
        struct Fake(std::rc::Rc<std::cell::Cell<usize>>);
        impl Shelf for Fake {
            fn keep(&mut self, _: Project, _: Option<String>) {
                self.0.set(self.0.get() + 1);
            }
            fn remove(&mut self, _: Option<String>) {}
            fn fetch(&mut self, _: Kept) {}
            fn next(&mut self) -> Option<Event> {
                None
            }
        }
        let kept = std::rc::Rc::default();
        let mut auto = Autosave::new(Fake(std::rc::Rc::clone(&kept)));
        let id = app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap()["id"].clone();
        let mut now = 100.0;
        while kept.get() == 0 {
            app.run("model.move", json!({ "by": [0.1, 0, 0], "ids": [id] })).unwrap();
            auto.follow(&app, now, now < 130.0);
            now += QUIET / 2.0;
        }
        // Never still for a second: past `MAX_WAIT`, but not while the button was down.
        assert_eq!(now - QUIET / 2.0, 130.0);
        // The next waits for this one to be written.
        app.run("model.move", json!({ "by": [0.1, 0, 0], "ids": [id] })).unwrap();
        assert!(auto.follow(&app, now, false).is_some());
        assert!(auto.follow(&app, now + 60.0, false).is_some());
        assert_eq!(kept.get(), 1);
        auto.writing = false;
        assert_eq!(auto.follow(&app, now + 60.0, false), None);
        assert_eq!(kept.get(), 2);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_copy_that_cannot_be_read_stays_and_discard_deletes_it() {
        let (dir, _) = setup("autosave-broken");
        let ctx = egui::Context::default();
        let shelf = resin_engine::io::recovery::Shelf::open(&dir.join("recovery")).unwrap();
        shelf.keep(&Project::default(), None).unwrap();
        std::fs::write(shelf.project(shelf.id()), b"PK\x03\x04 broken").unwrap();
        drop(shelf);
        let mut app = start(&ctx, &dir);
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, Some(egui::Key::Enter));
        until(&ctx, &mut app, "answered", |a| a.autosave.settled());
        assert!(app.status.as_ref().is_some_and(|(_, error)| *error));
        assert!(!app.session.modified());
        drop(app);
        assert_eq!(copies(&dir), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_shelf_that_cannot_be_written_is_told_once() {
        let (dir, stl) = setup("autosave-refused");
        let ctx = egui::Context::default();
        // A file where the folder should be.
        std::fs::write(dir.join("recovery"), b"").unwrap();
        let mut app = start(&ctx, &dir);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        frame(&ctx, &mut app, None);
        app.time += QUIET;
        until(&ctx, &mut app, "told", |a| a.autosave.failed);
        assert!(app.status.take().is_some_and(|(_, error)| error));
        app.run("model.move", json!({ "by": [5, 0, 0], "ids": [app.session.scene.models()[0].id] })).unwrap();
        frame(&ctx, &mut app, None);
        app.time += QUIET;
        frame(&ctx, &mut app, None);
        until(&ctx, &mut app, "tried again", |a| !a.autosave.writing);
        assert!(app.status.is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
