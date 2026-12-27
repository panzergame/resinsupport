//! L5: the egui desktop front end. Thin by design: panels read the session and act through
//! [`ResinApp::run`], which runs engine commands.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod autosave;
pub mod box_select;
#[cfg(test)]
mod design_capture;
pub mod export;
pub mod gizmo;
pub mod gpu;
pub mod i18n;
pub mod icons;
pub mod keymap;
pub mod layer_image;
pub mod layer_preview;
pub mod layer_view;
pub mod models_card;
pub mod navigation;
pub mod object_duplicate;
pub mod object_label;
pub mod object_settings;
pub mod object_slicing;
pub mod objects;
pub mod preferences;
pub mod prefs;
pub mod prefs_writer;
pub mod print_settings;
mod settings_diff;
pub mod slice_runner;
pub mod source_watch;
pub mod support_brace;
pub mod support_line;
pub mod support_routes;
pub mod support_settings;
pub mod supports;
pub mod theme;
pub mod toolbar;
pub mod transform;
pub mod ui_kit;
#[cfg(test)]
mod ui_kit_guard_tests;
#[cfg(test)]
mod user_guide_tests;
pub mod viewport;
#[cfg(target_arch = "wasm32")]
mod web_files;
#[cfg(target_arch = "wasm32")]
mod web_shelf;
#[cfg(target_arch = "wasm32")]
pub mod web_worker;

use resin_engine::Session;
use resin_engine::io::project::is_project_path;
use resin_engine::render::{Camera, CameraAnim};
use serde_json::{Value, json};

use crate::prefs::Prefs;
use crate::theme::Tokens;
use crate::ui_kit::Tip as _;

/// The edit mode: what a left click in the viewport works on. Tab switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    /// Object edition: select models, then move, rotate or scale them.
    #[default]
    Object,
    /// Support edition: place and select support tips.
    Support,
    /// Slicing: the scene is sliced in the background with the print settings shown.
    Slice,
}

impl EditMode {
    /// Every mode, in the order of their tabs and of Tab.
    pub const ALL: [EditMode; 3] = [EditMode::Object, EditMode::Support, EditMode::Slice];

    /// Catalog id of its name.
    pub fn label(self) -> &'static str {
        match self {
            EditMode::Object => "mode.object",
            EditMode::Support => "mode.support",
            EditMode::Slice => "mode.slice",
        }
    }
    /// Catalog id of its tab's name.
    pub fn tab(self) -> &'static str {
        match self {
            EditMode::Object => "tab.object",
            EditMode::Support => "tab.support",
            EditMode::Slice => "tab.slice",
        }
    }
    fn next(self) -> EditMode {
        match self {
            EditMode::Object => EditMode::Support,
            EditMode::Support => EditMode::Slice,
            EditMode::Slice => EditMode::Object,
        }
    }
}

/// A tool of the current edition: its card, its gizmo or its gesture in the view. One slot holds
/// it, so opening a tool puts away the one open (keeping what that one did to the scene), as
/// Rotate does to Move. An edition's settings card is not a tool and stays beside it.
pub(crate) enum ActiveTool {
    /// Move, Rotate or Scale, in Object edition.
    Transform(transform::Tool),
    /// The card that duplicates the selected models several times, in Object edition.
    Duplicate,
    /// The label card of this model, in Object edition.
    Label(u64),
    /// The tip line, in Support edition.
    Line(support_line::LineTool),
    /// The brace card and the struts it would add, in Support edition.
    Brace(support_brace::Preview),
    /// Branches placed from this support, in Support edition. Each press on a surface is a step of
    /// its own; putting the tool away leaves the undo history alone.
    Branch(u64),
    /// This support's tip being moved, hidden until the next press, in Support edition. As for a
    /// branch, the scene is left alone until that press.
    MoveTip(u64),
}

impl ActiveTool {
    /// Whether undo and redo leave it open. Those that do check every frame that what they hold is
    /// still there: branching its parent (`supports::handle`), the label and brace cards their
    /// model and supports.
    fn survives_undo(&self) -> bool {
        match self {
            ActiveTool::Branch(_) | ActiveTool::Label(_) | ActiveTool::Brace(_) => true,
            ActiveTool::Transform(_) | ActiveTool::Duplicate | ActiveTool::Line(_) | ActiveTool::MoveTip(_) => false,
        }
    }

    /// Catalog id of what the status bar asks for while it waits for a press in the view.
    fn prompt(&self) -> Option<&'static str> {
        match self {
            ActiveTool::Branch(_) => Some("status.branch_place"),
            ActiveTool::MoveTip(_) => Some("status.tip_place"),
            ActiveTool::Line(t) => t.to.is_none().then_some("status.line_place"),
            ActiveTool::Transform(_) | ActiveTool::Duplicate | ActiveTool::Label(_) | ActiveTool::Brace(_) => None,
        }
    }
}

pub struct ResinApp {
    pub session: Session,
    pub prefs: Prefs,
    pub mode: EditMode,
    /// The one tool open.
    pub(crate) tool: Option<ActiveTool>,
    /// A press this frame, or a drag, on the gizmo: neither the camera nor picking may take it.
    pub(crate) gizmo_grab: bool,
    /// The Preferences window is open, on this page.
    pub(crate) prefs_open: bool,
    pub(crate) prefs_page: usize,
    /// The Shortcuts page: its search and the key being recorded.
    pub(crate) keymap: keymap::KeymapUi,
    pub(crate) nav: navigation::NavState,
    pub(crate) supports: supports::SupportTool,
    pub(crate) line: support_line::LineState,
    pub(crate) brace: support_brace::BraceState,
    pub(crate) duplicate: object_duplicate::DuplicateSettings,
    /// The selection box while it is dragged.
    pub(crate) boxsel: Option<box_select::BoxDrag>,
    /// Every support's route to the plate, and the solids it is drawn with.
    pub(crate) routes: support_routes::RouteCache,
    /// The models whose supports are not drawn: moved by a transform gesture, until their routes
    /// and raft are redone where the gesture left them.
    pub(crate) held_supports: std::collections::BTreeSet<u64>,
    pub(crate) viewport_rect: Option<egui::Rect>,
    anim: Option<CameraAnim>,
    /// egui's clock this frame, for camera animations.
    time: f64,
    /// The last command's outcome, shown in the status bar.
    status: Option<(String, bool)>,
    /// Files to import once the viewport has a size (from the command line).
    pending: Vec<std::path::PathBuf>,
    /// The support settings card's tab.
    pub(crate) settings_tab: usize,
    /// Restore defaults was clicked: its confirmation is open.
    pub(crate) confirm_reset: bool,
    /// The print settings card's tab.
    pub(crate) print_tab: usize,
    /// The background slice.
    pub(crate) slicer: slice_runner::SliceRunner,
    /// Every card's preset row: the name being typed, the delete being confirmed.
    pub(crate) preset_rows: ui_kit::PresetRows,
    /// The Models card: folded or not, the name being typed.
    pub(crate) models_card: models_card::ModelsCard,
    /// Which models' files changed since they were read.
    pub(crate) sources: source_watch::SourceWatch,
    /// The layers shown in Slice edition, and how.
    pub(crate) preview: layer_preview::LayerPreview,
    /// The device's largest texture side: a layer is cut into tiles no bigger.
    pub(crate) max_texture: u32,
    prefs_writer: prefs_writer::PrefsWriter,
    /// The copy of unsaved work, and those left to recover.
    pub(crate) autosave: autosave::Autosave,
    /// The window title last sent, so it is sent only when it changes.
    title: String,
    /// A project waiting for its confirmation (the scene has unsaved changes, and opening can't
    /// be undone), and the STLs to import into it once open.
    pub(crate) pending_open: Option<(std::path::PathBuf, Vec<std::path::PathBuf>)>,
    /// The window's GPU, for drawing a file's previews off screen; none in tests.
    pub(crate) render_state: Option<egui_wgpu::RenderState>,
    /// A CTB export under way: the window shows nothing else until it is done.
    pub(crate) export: Option<export::Export>,
    /// Files the browser is reading.
    #[cfg(target_arch = "wasm32")]
    web: web_files::Inbox,
}

impl ResinApp {
    /// Set up the viewport renderer and restore saved preferences. Fails when the window has no
    /// wgpu renderer (eframe started with another backend).
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<ResinApp, String> {
        let rs = cc.wgpu_render_state.as_ref().ok_or("the window has no wgpu renderer")?;
        gpu::Renderer::install(rs);
        theme::apply(&cc.egui_ctx);
        let (prefs, problems) = cc.storage.map(prefs::load).unwrap_or_default();
        let mut app = ResinApp::build(prefs, &problems);
        app.max_texture = rs.device.limits().max_texture_dimension_2d;
        app.render_state = Some(rs.clone());
        #[cfg(target_arch = "wasm32")]
        {
            app.web.ctx = cc.egui_ctx.clone();
            app.slicer.ctx = cc.egui_ctx.clone();
        }
        Ok(app)
    }

    /// The app on these preferences; `problems` names the stored ones that fell back to defaults.
    pub(crate) fn build(prefs: Prefs, problems: &[String]) -> ResinApp {
        let mut session = Session::new();
        if let Err(e) = session.set_support_settings(prefs.support_settings) {
            log::warn!("support settings: {e}");
        }
        if let Err(e) = session.set_print_config(prefs.print_config.clone()) {
            log::warn!("print settings: {e}");
        }
        if let Err(e) = session.set_presets(prefs.presets.clone()) {
            log::warn!("presets: {e}");
        }
        if let Err(e) = session.set_lift_height(prefs.lift_height) {
            log::warn!("lift height: {e}");
        }
        let mut brace = support_brace::BraceState::default();
        let mut line = support_line::LineState::default();
        let mut duplicate = object_duplicate::DuplicateSettings::default();
        let mut problems = problems.to_vec();
        problems.extend(duplicate.restore(&prefs.duplicate_tool).into_iter().map(|f| format!("duplicate_tool.{f}")));
        problems.extend(brace.restore(&prefs.brace_tool).into_iter().map(|f| format!("brace_tool.{f}")));
        problems.extend(line.restore(&prefs.line_tool).into_iter().map(|f| format!("line_tool.{f}")));
        let status = (!problems.is_empty()).then(|| (i18n::format("status.prefs_reset", &[("fields", &problems.join(", "))]), true));
        let writer = prefs_writer::PrefsWriter::read(prefs::to_json(&prefs));
        let mut app = ResinApp {
            session,
            prefs,
            mode: EditMode::default(),
            tool: None,
            gizmo_grab: false,
            prefs_open: false,
            prefs_page: 0,
            keymap: Default::default(),
            nav: Default::default(),
            supports: Default::default(),
            line,
            brace,
            duplicate,
            boxsel: None,
            routes: Default::default(),
            held_supports: Default::default(),
            viewport_rect: None,
            anim: None,
            time: 0.0,
            status,
            pending: Vec::new(),
            settings_tab: 0,
            confirm_reset: false,
            print_tab: 0,
            slicer: Default::default(),
            preset_rows: Default::default(),
            models_card: Default::default(),
            sources: Default::default(),
            preview: Default::default(),
            max_texture: DEFAULT_MAX_TEXTURE,
            prefs_writer: writer,
            autosave: Default::default(),
            title: String::new(),
            pending_open: None,
            render_state: None,
            export: None,
            #[cfg(target_arch = "wasm32")]
            web: Default::default(),
        };
        app.keep_settings();
        app
    }

    /// Import these files (open a project) once the window is up.
    pub fn open_later(&mut self, paths: impl IntoIterator<Item = std::path::PathBuf>) {
        self.pending.extend(paths);
    }

    /// Run a command, reporting a failure in the status bar.
    pub fn run(&mut self, id: &str, params: Value) -> Option<Value> {
        match self.session.execute(id, &params) {
            Ok(v) => {
                self.keep_settings();
                Some(v)
            }
            Err(e) => {
                log::warn!("{id}: {e}");
                self.status = Some((e.to_string(), true));
                None
            }
        }
    }

    /// Copy the session's support and print settings, presets and lift height, and the brace and tip line
    /// tools' settings, into the preferences when they changed, whoever changed them (a card, a
    /// script, undo), so they are saved.
    fn keep_settings(&mut self) {
        if self.prefs.support_settings != *self.session.support_settings() {
            self.prefs.support_settings = *self.session.support_settings();
        }
        if self.prefs.print_config != *self.session.print_config() {
            self.prefs.print_config = self.session.print_config().clone();
        }
        if self.prefs.presets != *self.session.presets() {
            self.prefs.presets = self.session.presets().clone();
        }
        let lift = self.session.scene.lift_height();
        if self.prefs.lift_height != lift {
            self.prefs.lift_height = lift;
        }
        let brace = self.brace.settings();
        if self.prefs.brace_tool != brace {
            self.prefs.brace_tool = brace;
        }
        let line = self.line.settings();
        if self.prefs.line_tool != line {
            self.prefs.line_tool = line;
        }
        if self.prefs.duplicate_tool != self.duplicate {
            self.prefs.duplicate_tool = self.duplicate.clone();
        }
    }

    /// The preferences changed without input that can change them: write them this frame.
    pub(crate) fn prefs_changed(&mut self) {
        self.prefs_writer.changed();
    }

    /// Switch edit mode. Every mode change comes here, so its side effects live in one place.
    pub fn set_mode(&mut self, mode: EditMode) {
        if mode == self.mode {
            return;
        }
        // Every tool belongs to the edition left.
        self.cancel_pending();
        self.tool = None;
        self.mode = mode;
        self.boxsel = None;
        if mode == EditMode::Slice && !self.slice_is_fresh() {
            self.slice_now();
        }
    }

    /// Whether the window is in `mode`, the edition the tool named `tool` (a catalog id) works in; if
    /// not, the status bar says it is needed.
    pub(crate) fn in_edition(&mut self, mode: EditMode, tool: &'static str) -> bool {
        if self.mode == mode {
            return true;
        }
        let needs = match mode {
            EditMode::Object => "tool.needs_object_edition",
            EditMode::Support => "tool.needs_support_edition",
            // No tool opens in Slice edition.
            EditMode::Slice => return false,
        };
        self.status = Some((i18n::format(needs, &[("tool", &i18n::tr(tool))]), true));
        false
    }

    /// Whether the kept job or the running one matches the scene and settings, or the user
    /// cancelled at them: nothing to start.
    fn slice_is_fresh(&self) -> bool {
        let stamp = self.session.slice_stamp();
        self.session.job_matches(stamp) || self.slicer.running_stamp() == Some(stamp) || self.slicer.held == Some(stamp)
    }

    /// Slice the scene as it is now, cancelling a job already running.
    pub(crate) fn slice_now(&mut self) {
        self.slicer.start(self.session.slice_source(), self.preview.top);
    }

    /// Cancel the running slice; nothing starts on its own until the scene or a setting changes.
    pub(crate) fn cancel_slice(&mut self) {
        self.slicer.hold(self.session.slice_stamp());
    }

    /// Each frame: keep a finished job if it still matches, and in Slice edition slice again a
    /// moment after the scene or a setting changed.
    fn drive_slicer(&mut self, ctx: &egui::Context) {
        if let Some(outcome) = self.slicer.poll() {
            match outcome {
                Ok((job, unreachable)) => {
                    if !self.session.adopt_job(job, unreachable) && self.mode == EditMode::Slice {
                        self.slice_now();
                    }
                }
                Err(e) => self.status = Some((i18n::format("status.slice_failed", &[("error", &e)]), true)),
            }
        }
        if self.mode == EditMode::Slice {
            if self.slice_is_fresh() {
                self.slicer.pending = None;
            } else {
                // Every further change pushes the start back: a dragged field slices once, at
                // the end.
                let stamp = self.session.slice_stamp();
                match self.slicer.pending {
                    Some((s, t)) if s == stamp && self.time >= t => self.slice_now(),
                    Some((s, t)) if s == stamp => ctx.request_repaint_after(std::time::Duration::from_secs_f64((t - self.time).max(0.0))),
                    _ => {
                        self.slicer.pending = Some((stamp, self.time + slice_runner::DEBOUNCE));
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(slice_runner::DEBOUNCE));
                    }
                }
            }
        }
        if self.slicer.is_running() {
            // The slider may have moved to a layer not sliced yet.
            self.slicer.want(self.preview.top);
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Cancel whatever is pending, as its own Cancel would: the open Move, Rotate or Scale tool.
    pub(crate) fn cancel_pending(&mut self) {
        transform::cancel(self);
    }

    /// Undo (`forward` false) or redo the last step. The tool is put away: what it remembers
    /// (placements to cancel back to, a drag's start) may describe models the step removes.
    pub fn step_history(&mut self, forward: bool) {
        // Undo while typing an amount takes back the amount alone.
        if transform::typing(self) {
            transform::abort_typed(self);
            return;
        }
        if !self.tool.as_ref().is_some_and(ActiveTool::survives_undo) {
            self.tool = None;
        }
        let (id, msg) = if forward { ("edit.redo", "status.redone") } else { ("edit.undo", "status.undone") };
        if let Some(v) = self.run(id, json!({})) {
            let step = i18n::tr_built(&format!("cmd.{}", v["command"].as_str().unwrap_or_default()));
            self.status = Some((i18n::format(msg, &[("step", &step)]), false));
        }
    }

    /// Run a view command and animate the camera to where it leaves it. Taps add up: a command
    /// run during an animation starts from where that animation is going.
    pub fn animate_command(&mut self, id: &str, params: Value) {
        if let Some(a) = self.anim.take() {
            self.session.camera = a.to;
        }
        let from = self.session.camera;
        if self.run(id, params).is_some() {
            self.animate_from(from);
        }
    }

    /// The iso view, framing everything.
    pub fn animate_home(&mut self, aspect: f64) {
        if let Some(a) = self.anim.take() {
            self.session.camera = a.to;
        }
        let from = self.session.camera;
        if self.run("view.standard", json!({ "view": "iso" })).is_some() && self.run("view.fit", json!({ "aspect": aspect })).is_some() {
            self.animate_from(from);
        }
    }

    /// Switch projection at once: a field-of-view blend reads as a dolly zoom, not a view change.
    /// A move in progress carries on in the new projection.
    pub fn toggle_projection(&mut self) {
        if self.run("view.projection", json!({ "mode": "toggle" })).is_some() {
            let fov = self.session.camera.fov;
            if let Some(a) = &mut self.anim {
                a.from.fov = fov;
                a.to.fov = fov;
            }
        }
    }

    fn animate_from(&mut self, from: Camera) {
        let to = self.session.camera;
        if to != from {
            self.session.camera = from;
            self.anim = Some(CameraAnim::new(from, to, self.time));
        }
    }

    pub(crate) fn cancel_view_animation(&mut self) {
        self.anim = None;
    }

    pub(crate) fn step_view_animation(&mut self, ctx: &egui::Context) {
        let Some(a) = self.anim else { return };
        let (cam, done) = a.sample(ctx.input(|i| i.time));
        self.session.camera = cam;
        if done {
            self.anim = None;
        } else {
            ctx.request_repaint();
        }
    }

    fn aspect(&self) -> f64 {
        self.viewport_rect.map_or(1.0, |r| f64::from(r.aspect_ratio()))
    }

    /// Why the printer's job cannot be exported, if it cannot: the reason's message id.
    pub(crate) fn export_refusal(&self) -> Option<&'static str> {
        (!resin_engine::io::printer_file::is_written(self.session.print_config().printer.file_format)).then_some("reason.format_not_written")
    }

    /// Ask where to export the scene as the file the printer reads, then export it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_dialog(&mut self) {
        if let Some(reason) = self.export_refusal() {
            self.status = Some((i18n::tr(reason).to_owned(), true));
            return;
        }
        let Some(first) = self.session.scene.models().first() else { return };
        let format = self.session.print_config().printer.file_format;
        // A filter matches the last extension only: `gktwo.ctb` files are listed as `ctb` ones.
        let last = format.id().rsplit('.').next().unwrap_or(format.id());
        let mut dialog = rfd::FileDialog::new()
            .add_filter(i18n::format("menu.print_filter", &[("format", &format.name())]), &[last.to_owned(), last.to_uppercase()])
            .set_title(i18n::tr("menu.export_title"))
            .set_file_name(format!("{}.{}", first.name, format.id()));
        if let Some(dir) = self.session.file().and_then(|p| std::path::Path::new(p).parent()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else { return };
        export::start(self, path);
    }

    /// Export the scene as the file the printer reads: a download, whose place is the browser's to ask.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn export_dialog(&mut self) {
        if let Some(reason) = self.export_refusal() {
            self.status = Some((i18n::tr(reason).to_owned(), true));
            return;
        }
        let Some(first) = self.session.scene.models().first() else { return };
        let name = format!("{}.{}", first.name, self.session.print_config().printer.file_format.id());
        export::start(self, name.into());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().add_filter("STL", &["stl", "STL"]).set_title(i18n::tr("menu.import_title")).pick_files() {
            self.import_all(paths);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_dialog(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter(i18n::tr("menu.project_filter"), &[PROJECT, "RSUP"]).set_title(i18n::tr("menu.open_title"));
        if let Some(path) = dialog.pick_file() {
            self.open_project(path, Vec::new());
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn import_dialog(&mut self) {
        self.pick(".stl", true);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn open_dialog(&mut self) {
        self.pick(".rsup", false);
    }

    #[cfg(target_arch = "wasm32")]
    fn pick(&mut self, accept: &str, multiple: bool) {
        if let Err(e) = self.web.pick(accept, multiple) {
            self.status = Some((i18n::format("status.web_dialog_failed", &[("error", &e)]), true));
        }
    }

    /// Take in the files the browser has read, and download what commands wrote.
    #[cfg(target_arch = "wasm32")]
    fn exchange_files(&mut self) {
        while let Some((paths, problem)) = self.web.take() {
            self.import_all(paths);
            if let Some(problem) = problem {
                self.status = Some((problem, true));
            }
        }
        // An open the user cancelled, or all but the last of several projects.
        if self.pending_open.is_none() {
            resin_engine::io::files::forget_unread();
        }
        for (path, bytes) in resin_engine::io::files::take_written() {
            let name = file_name(&path);
            if let Err(e) = web_files::download(&name, &bytes) {
                self.status = Some((i18n::format("status.web_download_failed", &[("name", &name), ("error", &e)]), true));
            }
        }
    }

    /// Replace the scene with the project at `path`, then import `then` into it. Opening starts a
    /// fresh undo history, so unsaved changes wait for [`ResinApp::confirm_open`] first.
    pub(crate) fn open_project(&mut self, path: std::path::PathBuf, then: Vec<std::path::PathBuf>) {
        if self.session.modified() {
            self.pending_open = Some((path, then));
            return;
        }
        self.pending_open = None;
        self.open_now(&path);
        self.import_all(then);
    }

    /// Ask before an open drops unsaved changes.
    fn confirm_open(&mut self, ctx: &egui::Context, t: &Tokens) {
        let Some((path, _)) = &self.pending_open else { return };
        let message = i18n::format("open.discard_confirm", &[("name", &file_name(path))]);
        let confirm = ui_kit::Confirm {
            id: egui::Id::unique("open_discard"),
            icon: "import",
            title: i18n::tr("open.discard_title"),
            message: &message,
            ok: "open.discard_ok",
            choice: None,
        };
        match confirm.show(ctx, t) {
            ui_kit::Action::Ok => {
                if let Some((path, then)) = self.pending_open.take() {
                    self.open_now(&path);
                    self.import_all(then);
                }
            }
            ui_kit::Action::Cancel => self.pending_open = None,
            ui_kit::Action::Reset | ui_kit::Action::Fold | ui_kit::Action::None => {}
        }
    }

    /// `path` as a command's parameter, or say in the status bar why it cannot be one.
    fn utf8_path<'a>(&mut self, path: &'a std::path::Path) -> Option<&'a str> {
        let utf8 = path.to_str();
        if utf8.is_none() {
            self.status = Some((i18n::format("status.bad_utf8", &[("path", &path.display())]), true));
        }
        utf8
    }

    fn open_now(&mut self, path: &std::path::Path) {
        let Some(path_str) = self.utf8_path(path) else { return };
        // What the tool remembers describes models the open removes.
        self.tool = None;
        let from = self.session.camera;
        if self.run("file.open", json!({ "path": path_str })).is_some() {
            if !self.session.scene.models().is_empty() {
                self.run("view.fit", json!({ "aspect": self.aspect() }));
            }
            self.animate_from(from);
            self.status = Some((i18n::format("status.opened", &[("name", &file_name(path))]), false));
        }
    }

    /// Save to the scene's file, or ask where (`ask`, or the scene has none: Save As).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn save_project(&mut self, ask: bool) {
        let path = match self.session.file() {
            Some(p) if !ask => std::path::PathBuf::from(p),
            current => {
                let mut dialog = rfd::FileDialog::new()
                    .add_filter(i18n::tr("menu.project_filter"), &[PROJECT, "RSUP"])
                    .set_title(i18n::tr("menu.save_title"))
                    .set_file_name(self.project_name());
                if let Some(dir) = current.and_then(|p| std::path::Path::new(p).parent()) {
                    dialog = dialog.set_directory(dir);
                }
                let Some(path) = dialog.save_file() else { return };
                with_project_extension(path)
            }
        };
        self.save_to(&path);
    }

    /// Download the project: where to is the browser's to ask.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn save_project(&mut self, _ask: bool) {
        if !self.session.scene.models().is_empty() {
            self.save_to(&with_project_extension(self.project_name().into()));
        }
    }

    /// The project's file name, or one after its first model.
    fn project_name(&self) -> String {
        self.session.file().and_then(|p| std::path::Path::new(p).file_name()).map_or_else(
            || format!("{}.{PROJECT}", self.session.scene.models().first().map_or(i18n::tr("menu.untitled"), |m| m.name.as_str())),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    fn save_to(&mut self, path: &std::path::Path) {
        let Some(path_str) = self.utf8_path(path) else { return };
        if self.run("file.save", json!({ "path": path_str })).is_some() {
            self.status = Some((i18n::format("status.saved", &[("name", &file_name(path))]), false));
        }
    }

    /// The window title: the project's file name, marked while it has unsaved changes.
    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self.session.file().map(|p| file_name(std::path::Path::new(p)));
        let mark = if self.session.modified() { "*" } else { "" };
        let title = match name {
            Some(n) => format!("{n}{mark} — ResinSupport"),
            None => format!("{}{mark} — ResinSupport", i18n::tr("menu.untitled")),
        };
        if title != self.title {
            set_window_title(ctx, &title);
            self.title = title;
        }
    }

    /// Import these files; into an empty scene, the view is then fitted to all of them at once.
    /// A project among them (the last one) is opened first, replacing the scene, and they join it.
    fn import_all(&mut self, paths: Vec<std::path::PathBuf>) {
        let (mut projects, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| is_project_path(p));
        if let Some(project) = projects.pop() {
            self.open_project(project, paths);
            return;
        }
        if paths.is_empty() {
            return;
        }
        let fit = self.session.scene.models().is_empty();
        let from = self.session.camera;
        self.session.begin_step();
        for path in &paths {
            self.import(path);
        }
        self.session.end_step();
        if fit && !self.session.scene.models().is_empty() {
            self.run("view.fit", json!({ "aspect": self.aspect() }));
            self.animate_from(from);
        }
    }

    fn import(&mut self, path: &std::path::Path) {
        // Command parameters are JSON strings, and serialising a non-UTF-8 path through `json!`
        // would panic.
        let Some(path_str) = self.utf8_path(path) else { return };
        if let Some(v) = self.run(
            "file.import_stl",
            json!({ "path": path_str, "fit": false, "lifted": self.prefs.lift_on_import, "arrange": self.prefs.arrange_on_import }),
        ) {
            let dropped = v["dropped"].as_u64().unwrap_or(0) as usize;
            let triangles = v["triangles"].as_u64().unwrap_or(0) as usize;
            let name = v["name"].as_str().unwrap_or(i18n::tr("models.unnamed"));
            let mut msg = i18n::count("status.imported", triangles, &[("name", &name)]);
            if dropped > 0 {
                msg = i18n::count("status.skipped", dropped, &[("imported", &msg)]);
            }
            if v["on_plate"] == false {
                msg = i18n::format("status.beside_plate", &[("imported", &msg)]);
            }
            self.status = Some((msg, false));
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, tokens: &Tokens) {
        ui.horizontal(|ui| {
            let tris: usize = self.session.scene.models().iter().map(|m| m.mesh.triangle_count()).sum();
            let scene = &self.session.scene;
            ui.label(i18n::tr(self.mode.label()));
            ui.separator();
            let selected = match self.mode {
                EditMode::Object | EditMode::Slice => scene.selected_models.len(),
                EditMode::Support => scene.selected.len() + scene.selected_parts.len() + scene.selected_braces.len(),
            };
            ui.label(i18n::format(
                "status.summary",
                &[("models", &scene.models().len()), ("triangles", &tris), ("supports", &scene.supports().len())],
            ));
            if selected > 0 {
                ui.label(i18n::format("status.selected", &[("n", &selected)]));
            }
            if self.mode == EditMode::Slice {
                ui.separator();
                self.slice_status(ui, tokens);
                if let Some(p) = self.preview.probe.filter(|_| layer_preview::active(self) && self.preview.flat) {
                    ui.separator();
                    ui.label(i18n::format(
                        "status.layer_pixel",
                        &[("x", &p.x), ("y", &p.y), ("mx", &format!("{:.3}", p.plate.0)), ("my", &format!("{:.3}", p.plate.1)), ("grey", &p.grey)],
                    ));
                }
            } else {
                if let Some(msg) = self.tool.as_ref().and_then(ActiveTool::prompt) {
                    ui.separator();
                    ui.label(i18n::tr(msg));
                }
                // Support edition counts every support drawn in error; Object edition, those the
                // plate can't take.
                if self.mode == EditMode::Support {
                    let errors = self.routes.in_error(&self.session.scene);
                    if errors > 0 {
                        ui.colored_label(tokens.support_unreachable, i18n::count("status.support_errors", errors, &[]));
                    }
                } else {
                    let unreachable = self.routes.unreachable(&self.session.scene);
                    if unreachable > 0 {
                        ui.colored_label(tokens.support_unreachable, i18n::count("status.unreachable", unreachable, &[]));
                    }
                }
            }
            if let Some((msg, error)) = &self.status {
                ui.separator();
                if *error {
                    ui.colored_label(tokens.error, msg);
                } else {
                    ui.label(msg);
                }
            }
            if self.mode == EditMode::Slice && self.slicer.is_running() {
                let cancel = ui_kit::bar_stop_button(ui, tokens, i18n::tr("ui.cancel"));
                if cancel.tip(i18n::tr("status.cancel_slice_tip")).clicked() {
                    self.cancel_slice();
                }
            }
        });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        // Only typing keeps keys from the shortcuts: a button keeps the focus after a click, and
        // a focused widget alone would otherwise swallow every shortcut. A key being recorded on
        // the Shortcuts page is that key, not its action.
        if ctx.text_edit_focused() || keymap::capturing(self) {
            return;
        }
        self.clipboard_keys(ctx);
        // In the order they came: a slow frame brings several strokes at once, and the `-` of
        // `R - 9 0` is the amount's only once R has opened the tool.
        let mut events = ctx.input(|i| i.events.clone()).into_iter().peekable();
        while let Some(event) = events.next() {
            let (key, mods, repeat) = match event {
                egui::Event::Text(t) => {
                    transform::text(self, &t);
                    continue;
                }
                egui::Event::Key { key, pressed: true, repeat, modifiers, .. } => (key, modifiers, repeat),
                _ => continue,
            };
            // A stroke's own text comes right after its key, and is read first: a digit bound to
            // a tool opens it without being typed in it.
            if let Some(egui::Event::Text(t)) = events.next_if(|e| matches!(e, egui::Event::Text(_))) {
                transform::text(self, &t);
            }
            if !repeat && transform::key(self, key, mods) {
                // Taken from the tool's card too: its Enter and Esc would end the tool its own way.
                ctx.input_mut(|i| i.consume_key(mods, key));
                continue;
            }
            if keymap::press(self, ctx, key, mods, repeat) {
                ctx.input_mut(|i| i.consume_key(mods, key));
                continue;
            }
            if repeat || !mods.is_none() {
                continue;
            }
            match key {
                egui::Key::Escape => {
                    self.tool = None;
                    self.boxsel = None;
                }
                // Backspace too: Mac laptops have no Delete key.
                egui::Key::Delete | egui::Key::Backspace => self.delete_selection(),
                _ => {}
            }
        }
    }
}

impl ResinApp {
    /// Ctrl+C and Ctrl+V on models. The window system sends them as Copy and Paste events, not as
    /// keys, and sends Paste only when the system clipboard holds text: Copy leaves the models'
    /// names there for that reason. Paste ignores the text and pastes the session's own clipboard.
    fn clipboard_keys(&mut self, ctx: &egui::Context) {
        let (copy, paste) = ctx.input(|i| {
            // Linux sends the primary selection as a Paste on a middle click, which navigates here.
            let middle = i.pointer.button_down(egui::PointerButton::Middle)
                || i.pointer.button_pressed(egui::PointerButton::Middle)
                || i.pointer.button_released(egui::PointerButton::Middle);
            let command = |m: &egui::Modifiers| m.command && !m.shift && !m.alt;
            i.events.iter().fold((false, false), |(c, p), e| match e {
                egui::Event::Copy => (true, p),
                egui::Event::Key { key: egui::Key::C, pressed: true, modifiers, .. } if command(modifiers) => (true, p),
                egui::Event::Paste(_) if !middle => (c, true),
                egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if command(modifiers) => (c, true),
                _ => (c, p),
            })
        });
        if self.mode != EditMode::Object {
            return;
        }
        if copy && !self.session.scene.selected_models.is_empty() {
            let names: Vec<String> =
                self.session.scene.models().iter().filter(|m| self.session.scene.selected_models.contains(&m.id)).map(|m| m.name.clone()).collect();
            if let Some(v) = self.run("edit.copy", json!({})) {
                let n = usize::try_from(v["copied"].as_u64().unwrap_or_default()).unwrap_or_default();
                self.status = Some((i18n::count("status.copied_models", n, &[]), false));
                ctx.copy_text(names.join("\n"));
            }
        }
        if paste && self.session.can_paste() {
            // The open tool remembers the selection's placements; the paste replaces the selection.
            self.tool = None;
            if let Some(v) = self.run("edit.paste", json!({})) {
                let n = v["ids"].as_array().map_or(0, Vec::len);
                let beside = v["beside"].as_array().map_or(0, Vec::len);
                let id = if beside > 0 { "status.pasted_models_beside" } else { "status.pasted_models" };
                self.status = Some((i18n::count(id, n, &[("beside", &beside)]), false));
            }
        }
    }

    /// Delete what is selected in the current mode.
    fn delete_selection(&mut self) {
        match self.mode {
            EditMode::Object => {
                let ids: Vec<u64> = self.session.scene.selected_models.iter().copied().collect();
                models_card::delete(self, ids);
            }
            EditMode::Support
                if !self.session.scene.selected.is_empty()
                    || !self.session.scene.selected_parts.is_empty()
                    || !self.session.scene.selected_braces.is_empty() =>
            {
                if let Some(v) = self.run("support.delete", json!({})) {
                    let n = v["removed"].as_array().map_or(0, Vec::len);
                    let braces = v["removed_braces"].as_array().map_or(0, Vec::len);
                    let msg = if n > 0 { i18n::count("status.deleted_supports", n, &[]) } else { i18n::count("status.deleted_braces", braces, &[]) };
                    self.status = Some((msg, false));
                }
            }
            EditMode::Support | EditMode::Slice => {}
        }
    }

    /// Remove every support and brace, selected or not.
    pub(crate) fn clear_supports(&mut self) {
        if let Some(v) = self.run("support.clear", json!({})) {
            let n = v["removed"].as_u64().unwrap_or(0) as usize;
            if n > 0 {
                self.status = Some((i18n::count("status.deleted_supports", n, &[]), false));
            }
        }
    }

    /// The slice's progress, or the kept job's measures and what it left out.
    fn slice_status(&self, ui: &mut egui::Ui, tokens: &Tokens) {
        if let Some((done, total)) = self.slicer.progress() {
            let msg = if total == 0 {
                i18n::tr("status.slice_preparing").to_string()
            } else {
                i18n::format("status.slicing", &[("done", &done), ("total", &total)])
            };
            ui.label(msg);
            return;
        }
        let stamp = self.session.slice_stamp();
        let current = self.session.job_matches(stamp);
        if !current && self.slicer.held == Some(stamp) {
            ui.label(i18n::tr("status.slice_cancelled"));
            return;
        }
        let Some(job) = self.session.job() else { return };
        if !current {
            ui.label(i18n::tr("status.slice_stale"));
            return;
        }
        let (sliced, st) = (&job.sliced, &job.sliced.stats);
        ui.label(i18n::format(
            "status.sliced",
            &[
                ("layers", &sliced.layers.len()),
                ("height", &format!("{:.2}", sliced.height())),
                ("volume", &format!("{:.2}", st.volume_ml)),
                ("time", &duration(st.print_time_s)),
            ],
        ));
        let warn = |ui: &mut egui::Ui, id: &'static str, n: u64| {
            if n > 0 {
                ui.colored_label(tokens.warning, i18n::count(id, n as usize, &[]));
            }
        };
        warn(ui, "status.slice_clipped", u64::from(st.clipped));
        warn(ui, "status.slice_left_out", job.unreachable_supports as u64);
        warn(ui, "status.slice_open_rows", st.open_rows);
    }
}

/// A print time: hours and minutes, or minutes alone under an hour.
fn duration(seconds: f64) -> String {
    let minutes = (seconds.max(0.0) / 60.0).round() as u64;
    if minutes < 60 {
        i18n::format("status.minutes", &[("m", &minutes)])
    } else {
        i18n::format("status.hours", &[("h", &(minutes / 60)), ("m", &format!("{:02}", minutes % 60))])
    }
}

/// wgpu's default largest texture side, until the device says.
const DEFAULT_MAX_TEXTURE: u32 = 8192;

/// A project file's extension.
const PROJECT: &str = resin_engine::io::project::EXTENSION;

/// `path`, with the project extension added unless it has it: file dialogs leave it to the name typed.
fn with_project_extension(path: std::path::PathBuf) -> std::path::PathBuf {
    if is_project_path(&path) {
        return path;
    }
    let mut s = path.into_os_string();
    s.push(".");
    s.push(PROJECT);
    s.into()
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl ResinApp {
    /// One frame of the window, but for writing the preferences (which needs eframe's frame, and
    /// so stays in [`eframe::App::ui`]). False when a CTB export took the whole frame.
    fn frame(&mut self, ui: &mut egui::Ui) -> bool {
        let ctx = ui.ctx().clone();
        self.time = ctx.input(|i| i.time);
        i18n::set_language(i18n::effective_language(&self.prefs.language));
        let tokens = Tokens::for_dark(ui.visuals().dark_mode);
        // A browser gives a dropped file's name and no path: its bytes come through the inbox.
        #[cfg(target_arch = "wasm32")]
        self.web.read(ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.web_file().cloned()).collect()));
        #[cfg(not(target_arch = "wasm32"))]
        let dropped: Vec<_> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if self.export.is_some() {
            self.drive_slicer(&ctx);
            export::drive(self, &ctx);
            if self.export.is_some() {
                // Files dropped meanwhile are imported once the export is done.
                #[cfg(not(target_arch = "wasm32"))]
                self.pending.extend(dropped);
                export::screen(self, ui, &tokens);
                return false;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.import_all(dropped);
        // Fitting the view needs the window's shape, so these wait for a laid-out viewport; and for
        // the answer about unsaved work left, which would replace them.
        if self.viewport_rect.is_some() && self.autosave.settled() {
            let pending = std::mem::take(&mut self.pending);
            self.import_all(pending);
        }
        self.keys(&ctx);
        self.drive_slicer(&ctx);
        let focused = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        if let Some(wait) = self.sources.poll(&self.session.scene, self.time, focused) {
            ctx.request_repaint_after(wait);
        }
        self.preview.sync(self.session.job());
        self.update_title(&ctx);
        toolbar::app_bar(self, ui, &tokens);
        toolbar::ribbon(self, ui, &tokens);
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, &tokens));
        egui::CentralPanel::no_frame().show(ui, |ui| viewport::show(self, ui, &tokens));
        models_card::card(self, &ctx);
        transform::panel(self, &ctx);
        object_label::panel(self, &ctx);
        object_duplicate::card(self, &ctx);
        support_line::card(self, &ctx);
        support_brace::card(self, &ctx);
        // The tools' cards and Shift+wheel change their settings without a command.
        self.keep_settings();
        object_settings::panel(self, &ctx);
        support_settings::panel(self, &ctx);
        print_settings::panel(self, &ctx);
        layer_preview::card(self, &ctx);
        layer_preview::section_card(self, &ctx);
        preferences::window(self, &ctx);
        self.confirm_open(&ctx, &tokens);
        autosave::drive(self, &ctx, &tokens);
        #[cfg(target_arch = "wasm32")]
        self.exchange_files();
        // A gesture's undo step (a gizmo drag, a dragged or typed field) lasts while the button is
        // held or the field is typed in; closing it here, not where it began, means a gesture cut
        // short (Esc mid-drag) can't leave every later command merged into it.
        if self.session.step_open() && !ctx.input(|i| i.pointer.any_down()) && !ctx.text_edit_focused() && !transform::typing(self) {
            self.session.end_step();
        }
        true
    }
}

impl eframe::App for ResinApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if !self.frame(ui) {
            return;
        }
        // After the frame's UI, so a setting changed in it is written now. `Instant` is not there
        // in the browser, where eframe's own saves are left to do it.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ctx = ui.ctx().clone();
            let now = std::time::Instant::now();
            if self.prefs_writer.due(ctx.input(|i| i.events.iter().any(prefs_writer::changes_settings)), now)
                && let Some(storage) = frame.storage_mut()
                && let Some(json) = prefs::to_json(&self.prefs)
                && let Some(wait) = self.prefs_writer.store(storage, json, now)
            {
                ctx.request_repaint_after(wait);
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = frame;
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(json) = prefs::to_json(&self.prefs) {
            storage.set_string(prefs::STORAGE_KEY, json.clone());
            self.prefs_writer.written = Some(json);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self) {
        autosave::finish(self);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn set_window_title(ctx: &egui::Context, title: &str) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.to_owned()));
}

/// The browser tab's: eframe has no title command there.
#[cfg(target_arch = "wasm32")]
fn set_window_title(_ctx: &egui::Context, title: &str) {
    web_files::set_title(title);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the confirmation, with `key` pressed if given.
    fn frame(ctx: &egui::Context, app: &mut ResinApp, key: Option<egui::Key>) {
        let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            events: events.into_iter().collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.confirm_open(ui.ctx(), &Tokens::for_dark(false)));
        out.textures_delta.clear();
    }

    #[test]
    fn opening_over_unsaved_changes_waits_for_its_confirmation() {
        let dir = std::env::temp_dir().join(format!("resin-ui-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let project = dir.join("plate.rsup");
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        app.run("file.save", json!({ "path": project })).unwrap();
        app.open_project(project.clone(), Vec::new());
        assert!(app.pending_open.is_none(), "nothing unsaved: opened at once");
        assert_eq!(app.session.undo_depth(), 0);

        app.run("model.move", json!({ "by": [5, 0, 0], "ids": [app.session.scene.models()[0].id] })).unwrap();
        let moved = app.session.scene.models()[0].placement;
        app.open_project(project.clone(), vec![stl.clone()]);
        assert!(app.pending_open.is_some());
        assert_eq!(app.session.scene.models()[0].placement, moved, "nothing changes before the answer");
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, None);
        assert!(app.pending_open.is_some(), "still asking");
        frame(&ctx, &mut app, Some(egui::Key::Escape));
        assert!(app.pending_open.is_none());
        assert_eq!((app.session.scene.models()[0].placement, app.session.scene.models().len()), (moved, 1), "Cancel keeps the scene");

        app.open_project(project, vec![stl]);
        frame(&ctx, &mut app, None);
        frame(&ctx, &mut app, Some(egui::Key::Enter));
        assert!(app.pending_open.is_none());
        assert_eq!(app.session.scene.models().len(), 2, "opened, then the STL dropped with it imported");
        assert_ne!(app.session.scene.models()[0].placement, moved);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Ctrl+C and Ctrl+V reach the app as the window system's Copy and Paste events, or as keys
    /// where it sends those; Copy leaves text on the clipboard so that a Paste follows.
    #[test]
    fn copy_and_paste_events_duplicate_the_selected_models() {
        let dir = std::env::temp_dir().join(format!("resin-ui-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let id = app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap()["id"].as_u64().unwrap();
        app.run("model.select", json!({ "ids": [id] })).unwrap();
        let ctx = egui::Context::default();
        let send = |app: &mut ResinApp, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.clipboard_keys(ui.ctx()));
            out.textures_delta.clear();
            out.platform_output
        };
        let copied = send(&mut app, vec![egui::Event::Copy]);
        assert!(copied.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "t")), "{:?}", copied.commands);
        send(&mut app, vec![egui::Event::Paste("t".into())]);
        assert_eq!(app.session.scene.models().len(), 2);
        assert!(!app.session.scene.selected_models.contains(&id), "the copy is selected");
        let ctrl_v = egui::Event::Key { key: egui::Key::V, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        send(&mut app, vec![ctrl_v]);
        assert_eq!(app.session.scene.models().len(), 3);
        let ctrl_a = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        let mut out = ctx.run_ui(egui::RawInput { events: vec![ctrl_a], ..Default::default() }, |ui| app.keys(ui.ctx()));
        out.textures_delta.clear();
        assert_eq!(app.session.scene.selected_models.len(), 3, "Ctrl+A selects every model");
        app.mode = EditMode::Support;
        send(&mut app, vec![egui::Event::Paste("t".into())]);
        assert_eq!(app.session.scene.models().len(), 3, "models paste in Arrange only");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Each edition has one tool open at most: opening one puts the other away, with no step, and
    /// leaving the edition puts it away.
    #[test]
    fn one_tool_is_open_at_a_time() {
        let dir = std::env::temp_dir().join(format!("resin-ui-one-tool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(
            &stl,
            "solid t\nfacet normal 0 0 -1\nouter loop\nvertex 0 0 10\nvertex 0 20 10\nvertex 20 0 10\nendloop\nendfacet\nendsolid t\n",
        )
        .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let m = app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap()["id"].as_u64().unwrap();
        std::fs::remove_dir_all(dir).ok();
        let open = |app: &ResinApp| match app.tool {
            None => "none",
            Some(ActiveTool::Transform(_)) => "transform",
            Some(ActiveTool::Duplicate) => "duplicate",
            Some(ActiveTool::Label(_)) => "label",
            Some(ActiveTool::Line(_)) => "line",
            Some(ActiveTool::Brace(_)) => "brace",
            Some(ActiveTool::Branch(_)) => "branch",
            Some(ActiveTool::MoveTip(_)) => "move_tip",
        };

        app.run("model.select", json!({ "ids": [m] })).unwrap();
        transform::open(&mut app, transform::Op::Move);
        assert_eq!(open(&app), "transform");
        object_label::open(&mut app);
        assert_eq!(open(&app), "label");
        object_duplicate::open(&mut app);
        assert_eq!(open(&app), "duplicate");
        transform::open(&mut app, transform::Op::Rotate);
        assert_eq!(open(&app), "transform");
        app.set_mode(EditMode::Support);
        assert_eq!(open(&app), "none");

        let add = |app: &mut ResinApp, x: f64| {
            app.run("support.add", json!({ "model": m, "point": [x, 2, 10], "normal": [0, 0, -1] })).unwrap()["id"].as_u64().unwrap()
        };
        let ids = [add(&mut app, 2.0), add(&mut app, 12.0)];
        app.run("support.select", json!({ "ids": ids })).unwrap();
        let depth = app.session.undo_depth();
        support_line::open(&mut app);
        assert_eq!(open(&app), "line");
        support_brace::open(&mut app);
        assert_eq!(open(&app), "brace");
        support_line::open(&mut app);
        assert_eq!(open(&app), "line");
        assert_eq!(app.session.undo_depth(), depth);
        app.set_mode(EditMode::Object);
        assert_eq!(open(&app), "none");
    }

    /// Drive the slicer until its job is in, as frames would.
    fn finish_slice(app: &mut ResinApp, ctx: &egui::Context) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.slicer.is_running() && std::time::Instant::now() < deadline {
            app.drive_slicer(ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.drive_slicer(ctx);
    }

    #[test]
    fn entering_slice_mode_slices_once_until_something_changes() {
        let dir = std::env::temp_dir().join(format!("resin-ui-slice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 1\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        let ctx = egui::Context::default();
        app.set_mode(EditMode::Slice);
        assert_eq!(app.slicer.started, 1, "entering starts a job");
        assert!(app.slicer.is_running() || app.slicer.poll().is_some());
        finish_slice(&mut app, &ctx);
        assert!(app.session.job_is_current());

        // Nothing changed: leaving and coming back starts nothing.
        app.set_mode(EditMode::Object);
        app.set_mode(EditMode::Slice);
        app.drive_slicer(&ctx);
        assert_eq!(app.slicer.started, 1);

        // Settings changed: a new job, once the changes stop.
        app.run("print.configure", json!({ "exposure": { "normal": 4 } }));
        app.drive_slicer(&ctx);
        assert_eq!(app.slicer.started, 1, "not at once");
        app.time += 0.3;
        app.run("print.configure", json!({ "exposure": { "normal": 5 } }));
        app.drive_slicer(&ctx);
        app.time += 0.3;
        app.drive_slicer(&ctx);
        assert_eq!(app.slicer.started, 1, "the second change pushed the start back");
        app.time += slice_runner::DEBOUNCE - 0.3 + 0.01;
        app.drive_slicer(&ctx);
        assert_eq!(app.slicer.started, 2);

        // Cancelled: nothing starts on its own until something changes again.
        app.cancel_slice();
        assert!(!app.slicer.is_running());
        app.time += 10.0;
        app.drive_slicer(&ctx);
        app.time += 10.0;
        app.drive_slicer(&ctx);
        assert_eq!(app.slicer.started, 2);
        app.slice_now();
        assert_eq!(app.slicer.started, 3);
        finish_slice(&mut app, &ctx);
        assert!(app.session.job_is_current());
        assert_eq!(EditMode::Slice.next(), EditMode::Object);
        std::fs::remove_dir_all(dir).ok();
    }

    /// The status bar's right end holds Cancel while a slice runs, and only then; the bar keeps its
    /// height.
    #[test]
    fn cancel_is_in_the_status_bar_while_slicing() {
        let dir = std::env::temp_dir().join(format!("resin-ui-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 2\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        std::fs::remove_dir_all(dir).ok();
        let ctx = egui::Context::default();
        let tokens = Tokens::for_dark(true);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let mut time = 0.0;
        let mut frame = |app: &mut ResinApp, events: Vec<egui::Event>| {
            time += 0.1;
            let raw = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
            let mut height = 0.0;
            let mut out =
                ctx.run_ui(raw, |ui| height = egui::Panel::bottom("status").show(ui, |ui| app.status_bar(ui, &tokens)).response.rect.height());
            out.textures_delta.clear();
            height
        };
        let click = |frame: &mut dyn FnMut(&mut ResinApp, Vec<egui::Event>) -> f32, app: &mut ResinApp, height: f32| {
            let pos = egui::pos2(screen.right() - 25.0, screen.bottom() - height / 2.0);
            let button =
                |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            frame(app, vec![egui::Event::PointerMoved(pos)]);
            frame(app, vec![button(true)]);
            frame(app, vec![button(false)]);
        };
        frame(&mut app, Vec::new());
        let idle = frame(&mut app, Vec::new());
        click(&mut frame, &mut app, idle);
        assert!(app.slicer.held.is_none(), "nothing to cancel");
        app.set_mode(EditMode::Slice);
        assert!(app.slicer.is_running());
        frame(&mut app, Vec::new());
        assert_eq!(frame(&mut app, Vec::new()), idle);
        click(&mut frame, &mut app, idle);
        assert!(!app.slicer.is_running() && app.slicer.held == Some(app.session.slice_stamp()));
    }

    #[test]
    fn up_and_down_step_the_layer_in_the_3d_and_2d_views() {
        let dir = std::env::temp_dir().join(format!("resin-ui-arrows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 2\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        let ctx = egui::Context::default();
        app.set_mode(EditMode::Slice);
        finish_slice(&mut app, &ctx);
        assert!(layer_preview::active(&app));
        let layers = app.session.job().map_or(0, |j| j.sliced.layers.len());
        assert!(layers > 17, "{layers} layers");
        app.preview.sync(app.session.job());
        app.preview.set_top(5);
        // egui reads a press of a key still down as a repeat: `release` false holds it.
        let press = |app: &mut ResinApp, key: egui::Key, modifiers: egui::Modifiers, release: bool| {
            let events = [true, false]
                .into_iter()
                .take(if release { 2 } else { 1 })
                .map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                .collect();
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.keys(ui.ctx()));
            out.textures_delta.clear();
        };
        let (none, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);

        press(&mut app, egui::Key::ArrowUp, none, true);
        assert_eq!(app.preview.top, 6, "the 3D view steps too");
        press(&mut app, egui::Key::ArrowDown, none, true);
        assert_eq!(app.preview.top, 5);

        app.preview.flat = true;
        press(&mut app, egui::Key::ArrowUp, none, false);
        assert_eq!(app.preview.top, 6);
        press(&mut app, egui::Key::ArrowUp, none, true);
        assert_eq!(app.preview.top, 7, "a held key keeps stepping");
        press(&mut app, egui::Key::ArrowUp, shift, true);
        assert_eq!(app.preview.top, 17);
        press(&mut app, egui::Key::ArrowDown, none, true);
        assert_eq!(app.preview.top, 16);
        press(&mut app, egui::Key::ArrowDown, shift, true);
        assert_eq!(app.preview.top, 6);
        press(&mut app, egui::Key::ArrowDown, egui::Modifiers::CTRL, true);
        assert_eq!(app.preview.top, 6, "Ctrl+arrows do nothing");
        press(&mut app, egui::Key::F, none, false);
        assert!(app.preview.fit);
        app.preview.fit = false;
        press(&mut app, egui::Key::F, none, true);
        assert!(!app.preview.fit, "other shortcuts ignore a held key");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_layer_and_cross_section_cards_fold_to_their_headers_and_move() {
        use serde_json::Value;
        let dir = std::env::temp_dir().join(format!("resin-ui-fold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("tri.stl");
        std::fs::write(&stl, "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 2\nendloop\nendfacet\nendsolid t\n")
            .unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        let ctx = egui::Context::default();
        app.set_mode(EditMode::Slice);
        finish_slice(&mut app, &ctx);
        app.preview.sync(app.session.job());
        app.viewport_rect = Some(egui::Rect::from_min_max(egui::pos2(0.0, 100.0), egui::pos2(1280.0, 800.0)));
        let frame = |app: &mut ResinApp, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut marks = Vec::new();
            let mut out = ctx.run_ui(raw, |ui| {
                marks = design_capture::recording(|| {
                    layer_preview::card(app, ui.ctx());
                    layer_preview::section_card(app, ui.ctx());
                });
            });
            out.textures_delta.clear();
            marks
        };
        let rect = |m: &Value| {
            let r: Vec<f32> = m["rect"].as_array().unwrap().iter().filter_map(Value::as_f64).map(|v| v as f32).collect();
            egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3]))
        };
        let card = |marks: &[Value], title: &str| marks.iter().find(|m| m["kind"] == "card" && m["label"] == title).map(rect).unwrap();
        let fold_in = |marks: &[Value], card: egui::Rect| {
            marks.iter().filter(|m| m["kind"] == "fold_button").map(rect).find(|r| card.contains_rect(*r)).unwrap().center()
        };
        let click = |app: &mut ResinApp, at: egui::Pos2| {
            let press =
                |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            frame(app, vec![egui::Event::PointerMoved(at), press(true)]);
            frame(app, vec![press(false)]);
        };
        let (layer, section) = (i18n::tr("preview.title"), i18n::tr("preview.cross_section.title"));
        frame(&mut app, vec![]);
        let marks = frame(&mut app, vec![]);
        let (open_layer, open_section) = (card(&marks, layer), card(&marks, section));

        click(&mut app, fold_in(&marks, open_layer));
        let marks = frame(&mut app, vec![]);
        assert!(app.preview.layer_folded && !app.preview.section_folded);
        let folded = card(&marks, layer);
        assert!(folded.height() < open_layer.height() / 2.0, "{folded:?} from {open_layer:?}");
        assert!((folded.top() - open_layer.top()).abs() < 1.0, "the header holds: {folded:?} from {open_layer:?}");
        assert_eq!(card(&marks, section), open_section, "the other card stays open");

        click(&mut app, fold_in(&marks, open_section));
        frame(&mut app, vec![]);
        assert!(app.preview.section_folded);
        let marks = frame(&mut app, vec![]);
        click(&mut app, fold_in(&marks, card(&marks, layer)));
        // egui sizes the grown card a frame after it grows.
        frame(&mut app, vec![]);
        let marks = frame(&mut app, vec![]);
        assert!(!app.preview.layer_folded);
        assert_eq!(card(&marks, layer), open_layer, "unfolded where it was");

        // A drag on the header moves the card.
        let grab = egui::pos2(open_layer.center().x, open_layer.top() + 20.0);
        let to = grab + egui::vec2(200.0, -150.0);
        let button =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&mut app, vec![egui::Event::PointerMoved(grab), button(grab, true)]);
        frame(&mut app, vec![egui::Event::PointerMoved(grab + egui::vec2(100.0, -75.0))]);
        frame(&mut app, vec![egui::Event::PointerMoved(to)]);
        frame(&mut app, vec![button(to, false)]);
        let moved = card(&frame(&mut app, vec![]), layer);
        assert!((moved.min - (open_layer.min + egui::vec2(200.0, -150.0))).length() < 1.0, "{moved:?} from {open_layer:?}");
        std::fs::remove_dir_all(dir).ok();
    }
}
