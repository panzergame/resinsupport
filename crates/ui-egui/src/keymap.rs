// Ported from SolidCraft (MIT OR Apache-2.0), crates/ui-egui/src/keymap.rs at cd1d2449b (`chord`,
// `canonical_key`, `key_name`, `modifier_prefix`, `Modifier`, `keys_value`, `saved_keys`,
// `Recorder`, `bind_at`, `set_keys`); see ATTRIBUTION.md. Reduced: the actions are this table, not
// the engine's commands; scopes are the edit modes; no settings export or modifier picker.

//! Keyboard shortcuts: every action a key runs, its keys and where it works. Each action has its
//! default keys in [`ACTIONS`]; the user can rebind or clear any of them or give one several keys
//! (Preferences › Shortcuts), and only the changed ones are kept ([`Custom`]). A key another action
//! of the same edition uses is reported and only taken over on request; the keys the app itself
//! handles ([`RESERVED`]) can't be bound. [`press`] runs what a key press asks for; a held action
//! ([`Kind::Hold`]) is read where it acts ([`held`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::theme::Tokens;
use crate::ui_kit::{self, CapLook, MenuItem, StatusTone, Tip as _};
use crate::{EditMode, ResinApp, i18n, layer_preview, models_card, object_duplicate, object_label, support_brace, support_line, transform};

/// Where an action's keys work: in every edition, or in one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Object,
    Support,
    Slice,
}

impl Scope {
    /// In the order of the Shortcuts page.
    pub const ALL: [Scope; 4] = [Scope::All, Scope::Object, Scope::Support, Scope::Slice];

    fn of(mode: EditMode) -> Scope {
        match mode {
            EditMode::Object => Scope::Object,
            EditMode::Support => Scope::Support,
            EditMode::Slice => Scope::Slice,
        }
    }

    /// Catalog id of its section's name.
    pub fn title(self) -> &'static str {
        match self {
            Scope::All => "prefs.shortcuts.scope.all",
            Scope::Object => "prefs.shortcuts.scope.object",
            Scope::Support => "prefs.shortcuts.scope.support",
            Scope::Slice => "prefs.shortcuts.scope.slice",
        }
    }
}

/// How an action's key acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Once per press.
    Press,
    /// Once per press, and again while the key is held (stepping the layers).
    Repeat,
    /// For as long as the key is held: read where it acts ([`held`]).
    Hold,
}

/// An action a key can run.
pub struct Action {
    /// Dotted, lower-case, sorted in [`ACTIONS`]. Its label is the message `prefs.key.<id>`.
    pub id: &'static str,
    pub scope: Scope,
    pub kind: Kind,
    /// Its keys until the user changes them, the first one shown in menus and tooltips.
    pub defaults: &'static [&'static str],
}

const fn action(id: &'static str, scope: Scope, defaults: &'static [&'static str]) -> Action {
    Action { id, scope, kind: Kind::Press, defaults }
}

const fn repeating(id: &'static str, scope: Scope, defaults: &'static [&'static str]) -> Action {
    Action { id, scope, kind: Kind::Repeat, defaults }
}

/// Every action, sorted by id.
pub const ACTIONS: &[Action] = &[
    action("app.preferences", Scope::All, &[]),
    action("edit.redo", Scope::All, &["Ctrl+Y", "Ctrl+Shift+Z"]),
    action("edit.undo", Scope::All, &["Ctrl+Z"]),
    action("edition.next", Scope::All, &["Tab"]),
    action("file.export_print", Scope::All, &["Ctrl+E"]),
    action("file.import_stl", Scope::All, &["Ctrl+I"]),
    action("file.open", Scope::All, &["Ctrl+O"]),
    action("file.save", Scope::All, &["Ctrl+S"]),
    action("file.save_as", Scope::All, &["Ctrl+Shift+S"]),
    action("model.hide", Scope::All, &["H"]),
    action("model.show_all", Scope::All, &["Alt+H"]),
    action("object.duplicate", Scope::Object, &["Ctrl+D"]),
    action("object.duplicate_many", Scope::Object, &["Ctrl+Shift+D"]),
    action("object.label", Scope::Object, &["L"]),
    action("object.move", Scope::Object, &["T"]),
    action("object.rename", Scope::Object, &["F2"]),
    action("object.rotate", Scope::Object, &["R"]),
    action("object.scale", Scope::Object, &["S"]),
    action("object.select_all", Scope::Object, &["Ctrl+A"]),
    action("scene.clear", Scope::All, &[]),
    repeating("slice.first_layer", Scope::Slice, &["Home"]),
    repeating("slice.last_layer", Scope::Slice, &["End"]),
    repeating("slice.layer_down", Scope::Slice, &["Down", "PageDown"]),
    repeating("slice.layer_down_ten", Scope::Slice, &["Shift+Down", "Shift+PageDown"]),
    repeating("slice.layer_up", Scope::Slice, &["Up", "PageUp"]),
    repeating("slice.layer_up_ten", Scope::Slice, &["Shift+Up", "Shift+PageUp"]),
    action("slice.now", Scope::Slice, &[]),
    action("support.brace", Scope::Support, &["Z"]),
    action("support.clear", Scope::Support, &[]),
    action("support.line", Scope::Support, &["L"]),
    Action { id: "support.see_through", scope: Scope::Support, kind: Kind::Hold, defaults: &["X"] },
    Action { id: "support.select_only", scope: Scope::Support, kind: Kind::Hold, defaults: &["Shift+X"] },
    action("view.back", Scope::All, &[]),
    action("view.bottom", Scope::All, &[]),
    action("view.fit", Scope::All, &["F"]),
    action("view.front", Scope::All, &[]),
    action("view.home", Scope::All, &[]),
    action("view.iso", Scope::All, &[]),
    action("view.left", Scope::All, &[]),
    action("view.projection", Scope::All, &["P"]),
    action("view.right", Scope::All, &[]),
    action("view.top", Scope::All, &[]),
];

/// Keys the app handles itself, before any shortcut: Esc puts the tool away, Delete and Backspace
/// delete, Enter confirms a card, Space pans while held, and the window system sends Ctrl+C and
/// Ctrl+V as Copy and Paste.
pub const RESERVED: &[&str] = &["Escape", "Delete", "Backspace", "Enter", "Space", "Ctrl+C", "Ctrl+V"];

/// The most keys one action keeps; more from a settings file are dropped.
pub const MAX_KEYS: usize = 8;

pub fn find(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// The action's label, from the catalog.
pub fn label(a: &Action) -> String {
    i18n::tr_built(&format!("prefs.key.{}", a.id))
}

/// The keys the user changed: action id → its keys, none for an action left without one. Saved as
/// `""` (no key), one key, or a list of them. Read leniently: an unknown action, a key that does
/// not read or a reserved one is dropped alone, never the whole map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Custom(pub BTreeMap<String, Vec<String>>);

impl Serialize for Custom {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let map: serde_json::Map<String, Value> = self.0.iter().map(|(id, keys)| (id.clone(), keys_value(keys))).collect();
        Value::Object(map).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Custom {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Custom::from_stored(&Value::deserialize(d)?))
    }
}

impl Custom {
    pub fn from_stored(v: &Value) -> Custom {
        let Some(o) = v.as_object() else { return Custom::default() };
        Custom(
            o.iter()
                .take(ACTIONS.len())
                .filter_map(|(id, v)| {
                    let a = find(id)?;
                    let keys = saved_keys(a.id, v)?;
                    (!keys.iter().map(String::as_str).eq(a.defaults.iter().copied())).then(|| (a.id.to_string(), keys))
                })
                .collect(),
        )
    }
}

/// An action's keys as they are saved: `""` (none), one key, or a list of them.
fn keys_value(keys: &[String]) -> Value {
    match keys {
        [] => json!(""),
        [key] => json!(key),
        _ => json!(keys),
    }
}

/// An action's saved keys: `""` (none), one key, or a list of them.
fn saved_keys(id: &str, v: &Value) -> Option<Vec<String>> {
    let raw: Vec<&str> = match v {
        Value::String(key) => vec![key.as_str()],
        Value::Array(keys) => keys.iter().filter_map(Value::as_str).take(MAX_KEYS).collect(),
        _ => return None,
    };
    let mut keys = Vec::new();
    for key in raw.into_iter().filter(|key| !key.is_empty()) {
        let Some(key) = canonical_key(key).filter(|key| !RESERVED.contains(&key.as_str())) else {
            log::warn!("shortcuts: an unreadable or reserved key of `{id}` is ignored");
            continue;
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Some(keys)
}

/// The same chord name recording a key gives, whatever the case and the modifiers' order.
fn canonical_key(text: &str) -> Option<String> {
    chord(text).map(|shortcut| key_name(shortcut.logical_key, shortcut.modifiers))
}

/// A chord name as egui's shortcut: the last part is the key, those before it the modifiers.
pub fn chord(text: &str) -> Option<egui::KeyboardShortcut> {
    if text.len() > 64 {
        return None;
    }
    let text = text.trim();
    if text.is_empty() || (text.starts_with('+') && text != "+") {
        return None;
    }
    let (prefix, name) = if text == "+" {
        ("", "+")
    } else if let Some(prefix) = text.strip_suffix("++") {
        (prefix, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    let mut mods = egui::Modifiers::NONE;
    if !prefix.is_empty() {
        for part in prefix.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "cmd" | "command" => mods.mac_cmd = true,
                "alt" | "option" => mods.alt = true,
                "shift" => mods.shift = true,
                _ => return None,
            }
        }
    }
    mods.command = mods.ctrl || mods.mac_cmd;
    let name = name.trim();
    let key = match name.to_ascii_lowercase().as_str() {
        "esc" => egui::Key::Escape,
        "return" => egui::Key::Enter,
        _ => egui::Key::ALL.iter().copied().find(|key| key.name().eq_ignore_ascii_case(name)).or_else(|| egui::Key::from_name(name))?,
    };
    // A modifier alone is not a shortcut here: nothing would tell it from a modifier of a chord.
    if Modifier::of(key).is_some() {
        return None;
    }
    Some(egui::KeyboardShortcut::new(mods, key))
}

/// A key press as a chord name: `E`, `Shift+E`, `Ctrl+Alt+K`, `F5`, `PageUp`. On macOS Command is
/// the app's Ctrl, so a chord saved on one system works on the other.
pub fn key_name(key: egui::Key, mods: egui::Modifiers) -> String {
    let mut s = modifier_prefix(mods);
    s.push_str(key.name());
    s
}

fn modifier_prefix(mods: egui::Modifiers) -> String {
    let mut s = String::new();
    if mods.command || mods.ctrl {
        s.push_str("Ctrl+");
    }
    // A physical Control pressed with macOS Command is a chord of its own.
    if mods.mac_cmd && mods.ctrl {
        s.push_str("Cmd+");
    }
    if mods.alt {
        s.push_str("Alt+");
    }
    if mods.shift {
        s.push_str("Shift+");
    }
    s
}

/// The modifier a key is, when it is one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Modifier {
    Ctrl,
    Alt,
    Shift,
}

impl Modifier {
    fn of(key: egui::Key) -> Option<Self> {
        match key {
            egui::Key::ShiftLeft | egui::Key::ShiftRight => Some(Modifier::Shift),
            egui::Key::ControlLeft | egui::Key::ControlRight | egui::Key::SuperLeft | egui::Key::SuperRight => Some(Modifier::Ctrl),
            egui::Key::AltLeft | egui::Key::AltRight => Some(Modifier::Alt),
            _ => None,
        }
    }
}

/// Every key an action runs from now.
pub fn keys(app: &ResinApp, a: &Action) -> Vec<String> {
    match app.prefs.shortcuts.0.get(a.id) {
        Some(keys) => keys.clone(),
        None => a.defaults.iter().map(|k| (*k).to_string()).collect(),
    }
}

/// Whether the user changed the action's keys.
fn customised(app: &ResinApp, a: &Action) -> bool {
    app.prefs.shortcuts.0.contains_key(a.id)
}

/// The key menus and tooltips show for action `id` (its first), as this system writes it.
pub fn display(app: &ResinApp, ctx: &egui::Context, id: &str) -> Option<String> {
    let a = find(id)?;
    keys(app, a).first().and_then(|k| chord(k)).map(|s| ctx.format_shortcut(&s))
}

/// A chord as this system writes it (`Ctrl+S`, `⌘S`), else as saved.
fn shown(ctx: &egui::Context, key: &str) -> String {
    chord(key).map_or_else(|| key.to_string(), |s| ctx.format_shortcut(&s))
}

/// Whether actions of these scopes can't share a key: two of one edition, or one working in every
/// edition with any other.
fn clash(a: Scope, b: Scope) -> bool {
    a == b || a == Scope::All || b == Scope::All
}

/// The actions bound to `key` now.
fn actions_for(app: &ResinApp, key: &str) -> Vec<&'static Action> {
    ACTIONS.iter().filter(|a| keys(app, a).iter().any(|k| k == key)).collect()
}

/// The action a press of `key` runs in the current edition: one of this edition, else one of every
/// edition, else one of another edition, which then says which edition it needs (T in Support
/// edition). Held actions are not pressed.
fn action_for(app: &ResinApp, key: &str) -> Option<&'static Action> {
    let here = Scope::of(app.mode);
    let bound: Vec<&'static Action> = actions_for(app, key).into_iter().filter(|a| a.kind != Kind::Hold).collect();
    let pick = |scope: Scope| bound.iter().copied().find(|a| a.scope == scope);
    pick(here).or_else(|| pick(Scope::All)).or_else(|| [Scope::Support, Scope::Object, Scope::Slice].into_iter().find_map(pick))
}

/// Whether a held action's key is down now, with its modifiers (others may be held too: Shift
/// adds to the selection whatever else is held).
pub fn held(app: &ResinApp, input: &egui::InputState, id: &str) -> bool {
    let Some(a) = find(id) else { return false };
    input.focused
        && keys(app, a).iter().filter_map(|k| chord(k)).any(|s| {
            let m = s.modifiers;
            input.key_down(s.logical_key)
                && (!m.command || input.modifiers.command)
                && (!m.alt || input.modifiers.alt)
                && (!m.shift || input.modifiers.shift)
        })
}

/// Run what a press of `key` with `mods` asks for; `repeat` for a key held down. Whether a shortcut
/// took it.
pub fn press(app: &mut ResinApp, ctx: &egui::Context, key: egui::Key, mods: egui::Modifiers, repeat: bool) -> bool {
    let Some(a) = action_for(app, &key_name(key, mods)) else { return false };
    if repeat && a.kind != Kind::Repeat {
        return true;
    }
    run(app, ctx, a.id);
    true
}

/// Do what action `id` does, as its key would.
pub fn run(app: &mut ResinApp, ctx: &egui::Context, id: &str) {
    let object = app.mode == EditMode::Object;
    match id {
        "app.preferences" => app.prefs_open = true,
        "edit.redo" => app.step_history(true),
        "edit.undo" => app.step_history(false),
        "edition.next" => {
            // egui has moved the focus on with this Tab; the key is ours.
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            app.set_mode(app.mode.next());
        }
        "file.export_print" => app.export_dialog(),
        "file.import_stl" => app.import_dialog(),
        "file.open" => app.open_dialog(),
        "file.save" => app.save_project(false),
        "file.save_as" => app.save_project(true),
        "model.hide" => models_card::hide_selected(app),
        "model.show_all" => models_card::show_all(app),
        "object.duplicate" if object => models_card::duplicate_selected(app),
        "object.duplicate_many" => object_duplicate::open(app),
        "object.label" => object_label::open(app),
        "object.move" => transform::open(app, transform::Op::Move),
        "object.rename" if object => models_card::rename_selected(app),
        "object.rotate" => transform::open(app, transform::Op::Rotate),
        "object.scale" => transform::open(app, transform::Op::Scale),
        "object.select_all" if object => {
            let ids: Vec<u64> = app.session.scene.models().iter().map(|m| m.id).collect();
            app.run("model.select", json!({ "ids": ids }));
        }
        "scene.clear" if !app.session.scene.models().is_empty() => {
            app.run("scene.clear", json!({}));
        }
        "slice.first_layer" => layer_preview::go_to(app, Some(0)),
        "slice.last_layer" => layer_preview::go_to(app, None),
        "slice.layer_down" => layer_preview::step(app, -1),
        "slice.layer_down_ten" => layer_preview::step(app, -layer_preview::BIG_STEP),
        "slice.layer_up" => layer_preview::step(app, 1),
        "slice.layer_up_ten" => layer_preview::step(app, layer_preview::BIG_STEP),
        "slice.now" if app.mode == EditMode::Slice => app.slice_now(),
        "support.brace" => support_brace::open(app),
        "support.clear" if app.mode == EditMode::Support => app.clear_supports(),
        "support.line" => support_line::open(app),
        "view.fit" if layer_preview::active(app) && app.preview.flat => app.preview.fit = true,
        "view.fit" => app.animate_command("view.fit", json!({ "aspect": app.aspect() })),
        "view.home" => app.animate_home(app.aspect()),
        "view.projection" => app.toggle_projection(),
        _ => {
            if let Some(view) = id.strip_prefix("view.") {
                app.animate_command("view.standard", json!({ "view": view }));
            }
        }
    }
}

/// Why a key was not given to an action.
#[derive(Clone, Debug, PartialEq)]
pub enum BindError {
    UnknownAction,
    UnknownKey,
    /// The app keeps the key for itself.
    Reserved(String),
    /// Other actions where this one works use the key.
    InUse(String, Vec<&'static str>),
    TooMany,
}

/// Give action `id` the key `key`: in place of its key at `slot`, one past the last adding a key,
/// `""` there removing that key. Refused for a reserved key, and when other actions where it
/// works use the key unless `replace` (they lose that key and keep their others).
pub fn bind_at(app: &mut ResinApp, id: &str, slot: usize, key: &str, replace: bool) -> Result<(), BindError> {
    let a = find(id).ok_or(BindError::UnknownAction)?;
    let canonical = if key.is_empty() { String::new() } else { canonical_key(key).ok_or(BindError::UnknownKey)? };
    if RESERVED.contains(&canonical.as_str()) {
        return Err(BindError::Reserved(canonical));
    }
    let mut list = keys(app, a);
    if slot >= list.len() && !canonical.is_empty() && list.len() >= MAX_KEYS {
        return Err(BindError::TooMany);
    }
    if !canonical.is_empty() {
        let others: Vec<&'static Action> = actions_for(app, &canonical).into_iter().filter(|o| o.id != a.id && clash(o.scope, a.scope)).collect();
        if !others.is_empty() && !replace {
            return Err(BindError::InUse(canonical, others.iter().map(|o| o.id).collect()));
        }
        for o in others {
            let mut theirs = keys(app, o);
            theirs.retain(|k| *k != canonical);
            set_keys(app, o, theirs);
        }
    }
    match list.get_mut(slot) {
        Some(old) if canonical.is_empty() => *old = String::new(),
        Some(old) => *old = canonical,
        None => list.push(canonical),
    }
    let mut unique: Vec<String> = Vec::new();
    for k in list {
        if !k.is_empty() && !unique.contains(&k) {
            unique.push(k);
        }
    }
    set_keys(app, a, unique);
    Ok(())
}

/// Keep an action's keys, as a change only when they aren't its default.
fn set_keys(app: &mut ResinApp, a: &Action, keys: Vec<String>) {
    if keys.iter().map(String::as_str).eq(a.defaults.iter().copied()) {
        app.prefs.shortcuts.0.remove(a.id);
    } else {
        app.prefs.shortcuts.0.insert(a.id.to_string(), keys);
    }
}

/// Put action `id`'s keys back to its defaults.
pub fn reset(app: &mut ResinApp, id: &str) {
    app.prefs.shortcuts.0.remove(id);
}

/// A chord is one ordinary key plus the modifiers held with it. It is kept once every key is up
/// and nothing changed for this long, so modifiers can come after the key.
const RECORD_SETTLE_SECONDS: f64 = 1.0;

#[derive(Default)]
struct Recorder {
    key: Option<egui::Key>,
    modifiers: egui::Modifiers,
    changed_at: f64,
}

enum Recording {
    Waiting,
    Cancelled,
    MultipleKeys,
    Complete(String),
}

impl Recorder {
    fn add_modifiers(&mut self, modifiers: egui::Modifiers, now: f64) {
        if self.key.is_none() {
            // Before the key, only what is held now: a modifier pressed and let go while choosing
            // is not part of the chord.
            self.modifiers = modifiers;
        } else {
            let combined = self.modifiers | modifiers;
            if combined != self.modifiers {
                self.modifiers = combined;
                self.changed_at = now;
            }
        }
    }

    /// What is held so far, as a chord name ending in `…`.
    fn preview(&self) -> Option<String> {
        match self.key {
            Some(key) => Some(format!("{}…", key_name(key, self.modifiers))),
            None if !self.modifiers.is_none() => Some(format!("{}…", modifier_prefix(self.modifiers))),
            None => None,
        }
    }

    /// Catalog id of what to do next.
    fn hint(&self, input: &egui::InputState, hold: bool) -> &'static str {
        if self.key.is_none() {
            if !self.modifiers.is_none() {
                "prefs.shortcuts.capture_add_key"
            } else if hold {
                "prefs.shortcuts.capture_hold"
            } else {
                "prefs.shortcuts.capture_press"
            }
        } else if !input.keys_down.is_empty() || !input.modifiers.is_none() {
            "prefs.shortcuts.capture_release"
        } else {
            "prefs.shortcuts.capture_settling"
        }
    }

    fn update(&mut self, input: &egui::InputState) -> Recording {
        if input.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(false))) {
            return Recording::Cancelled;
        }
        for event in &input.events {
            match event {
                egui::Event::Key { key, pressed, repeat, modifiers, .. } if Modifier::of(*key).is_none() => {
                    if *pressed && *key == egui::Key::Escape {
                        return Recording::Cancelled;
                    }
                    if *pressed && !repeat {
                        if self.key.is_some_and(|previous| previous != *key) {
                            return Recording::MultipleKeys;
                        }
                        if self.key.is_none() {
                            self.key = Some(*key);
                            self.modifiers = *modifiers;
                            self.changed_at = input.time;
                        }
                    }
                    self.add_modifiers(*modifiers, input.time);
                }
                // A modifier's own key event carries the modifiers held, never the chord's key.
                egui::Event::Key { modifiers, .. } => self.add_modifiers(*modifiers, input.time),
                _ => {}
            }
        }
        self.add_modifiers(input.modifiers, input.time);
        if let Some(key) = self.key
            && input.keys_down.is_empty()
            && input.modifiers.is_none()
            && input.time - self.changed_at >= RECORD_SETTLE_SECONDS
        {
            return Recording::Complete(key_name(key, self.modifiers));
        }
        Recording::Waiting
    }
}

/// What the Shortcuts page is doing.
#[derive(Default)]
pub struct KeymapUi {
    filter: String,
    /// The action waiting for a key, and which of its keys the press replaces (one past the last
    /// adds a key).
    capturing: Option<(&'static str, usize)>,
    recorder: Recorder,
    /// A key another action uses: the action, its slot, the key, the other actions.
    conflict: Option<(&'static str, usize, String, Vec<&'static str>)>,
    /// What went wrong with the last key, under its action's row.
    refused: Option<(&'static str, String)>,
    /// Two ordinary keys were pressed: the next try says so.
    two_keys: bool,
}

/// Is the page waiting for a key (so the key must not also run an action)?
pub fn capturing(app: &ResinApp) -> bool {
    app.prefs_open && app.prefs_page == crate::prefs::SHORTCUTS && app.keymap.capturing.is_some()
}

/// Stop waiting for a key (Preferences closed, another page).
pub fn stop_capture(app: &mut ResinApp) {
    app.keymap.capturing = None;
    app.keymap.recorder = Recorder::default();
    app.keymap.conflict = None;
    app.keymap.refused = None;
    app.keymap.two_keys = false;
}

fn start_capture(app: &mut ResinApp, id: &'static str, slot: usize) {
    stop_capture(app);
    app.keymap.capturing = Some((id, slot));
}

/// While a key is awaited: read this frame's keys into it, keep the chord once it settles, and
/// take every key event away so no card, field or button also acts on it. Call before the cards.
pub fn record(app: &mut ResinApp, ctx: &egui::Context) {
    let Some((id, slot)) = app.keymap.capturing.filter(|_| capturing(app)) else { return };
    match ctx.input(|i| app.keymap.recorder.update(i)) {
        Recording::Waiting => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
        Recording::Cancelled => stop_capture(app),
        Recording::MultipleKeys => {
            app.keymap.recorder = Recorder::default();
            app.keymap.two_keys = true;
        }
        Recording::Complete(key) => {
            app.keymap.capturing = None;
            app.keymap.recorder = Recorder::default();
            app.keymap.two_keys = false;
            apply(app, id, slot, &key, false);
            ctx.request_repaint();
        }
    }
    ctx.input_mut(|i| {
        i.events
            .retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)))
    });
}

/// Bind and say why when refused.
fn apply(app: &mut ResinApp, id: &'static str, slot: usize, key: &str, replace: bool) {
    app.keymap.conflict = None;
    app.keymap.refused = None;
    match bind_at(app, id, slot, key, replace) {
        Ok(()) => app.prefs_changed(),
        Err(BindError::InUse(key, others)) => app.keymap.conflict = Some((id, slot, key, others)),
        Err(BindError::Reserved(key)) => app.keymap.refused = Some((id, key)),
        Err(BindError::TooMany | BindError::UnknownAction | BindError::UnknownKey) => {
            app.keymap.refused = Some((id, String::new()));
        }
    }
}

/// What a click on the page asked for, done once the page is drawn.
enum Act {
    Capture(&'static str, usize),
    Remove(&'static str, usize),
    Reset(&'static str),
    UseAnyway,
    Cancel,
}

/// The Shortcuts page of Preferences: a search, then a fold per edition of its actions, each
/// with its keys. A click on a key waits for the new one; a right-click adds or removes a key.
pub fn page(app: &mut ResinApp, ui: &mut egui::Ui, t: &Tokens, height: f32) {
    let mut acts = Vec::new();
    let before = app.keymap.filter.clone();
    let search = ui_kit::search_field(ui, t, &mut app.keymap.filter, i18n::tr("prefs.shortcuts.search"), 64);
    if search.gained_focus() || app.keymap.filter != before {
        stop_capture(app);
    }
    ui.add_space(crate::theme::metrics::SPACE_4);
    let query = app.keymap.filter.trim().to_lowercase();
    let room = (height - ui.min_rect().height()).max(crate::theme::metrics::CONTROL_HEIGHT * 4.0);
    ui_kit::scroll_list(ui, "shortcuts", room, i18n::tr("prefs.page.shortcuts"), |ui| {
        let mut any = false;
        for scope in Scope::ALL {
            let shown: Vec<&'static Action> = ACTIONS
                .iter()
                .filter(|a| a.scope == scope)
                .filter(|a| {
                    query.is_empty()
                        || label(a).to_lowercase().contains(&query)
                        || keys(app, a).iter().any(|k| shown(ui.ctx(), k).to_lowercase().contains(&query) || k.to_lowercase().contains(&query))
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            any = true;
            let title = i18n::format("prefs.shortcuts.section", &[("scope", &i18n::tr(scope.title())), ("n", &shown.len())]);
            ui_kit::section_unfolded(ui, t, ("shortcuts", scope.title()), &title, scope == Scope::All, !query.is_empty(), |ui| {
                for a in shown {
                    action_row(app, ui, t, a, &mut acts);
                }
            });
        }
        if !any {
            ui_kit::hint(ui, t, i18n::tr("prefs.shortcuts.no_match"));
        }
    });
    for act in acts {
        match act {
            Act::Capture(id, slot) => start_capture(app, id, slot),
            Act::Remove(id, slot) => {
                stop_capture(app);
                apply(app, id, slot, "", false);
            }
            Act::Reset(id) => {
                stop_capture(app);
                reset(app, id);
                app.prefs_changed();
            }
            Act::UseAnyway => {
                if let Some((id, slot, key, _)) = app.keymap.conflict.take() {
                    apply(app, id, slot, &key, true);
                }
            }
            Act::Cancel => stop_capture(app),
        }
    }
}

/// One action's row, its caps right-aligned, and under it what recording it says.
fn action_row(app: &ResinApp, ui: &mut egui::Ui, t: &Tokens, a: &'static Action, acts: &mut Vec<Act>) {
    let name = label(a);
    let list = keys(app, a);
    let recording = app.keymap.capturing.filter(|(id, _)| *id == a.id).map(|(_, slot)| slot);
    let conflict = app.keymap.conflict.as_ref().filter(|(id, ..)| *id == a.id);
    let ctx = ui.ctx().clone();
    let pressing = i18n::tr("prefs.shortcuts.press").to_string();
    // Each cap: its slot, its text and look.
    let mut caps: Vec<(usize, String, CapLook)> = list.iter().enumerate().map(|(slot, k)| (slot, shown(&ctx, k), CapLook::Key)).collect();
    if let Some(slot) = recording {
        let text = app.keymap.recorder.preview().unwrap_or_else(|| pressing.clone());
        match caps.get_mut(slot) {
            Some(cap) => *cap = (slot, text, CapLook::Recording),
            None => caps.push((slot, text, CapLook::Recording)),
        }
    } else if let Some((_, slot, key, _)) = conflict {
        let cap = (*slot, shown(&ctx, key), CapLook::Conflict);
        match caps.get_mut(*slot) {
            Some(old) => *old = cap,
            None => caps.push(cap),
        }
    }
    if caps.is_empty() {
        caps.push((0, i18n::tr("prefs.shortcuts.unset").to_string(), CapLook::Unset));
    }
    let can_add = list.len() < MAX_KEYS;
    let changed = customised(app, a);
    ui_kit::shortcut_row(ui, t, &name, |ui| {
        for (slot, text, look) in caps.iter().rev() {
            let spoken = i18n::format("prefs.shortcuts.cap", &[("action", &name), ("key", text)]);
            let response = ui.push_id((a.id, *slot), |ui| ui_kit::key_cap(ui, t, text, *look, &spoken)).inner;
            let response = response.tip(i18n::tr("prefs.shortcuts.cap_tip"));
            if response.clicked() {
                acts.push(Act::Capture(a.id, *slot));
            }
            egui::Popup::context_menu(&response).show(|ui| {
                ui_kit::menu_list(ui, |ui| {
                    if MenuItem::new(i18n::tr("prefs.shortcuts.add_key")).enabled(can_add).show(ui, t).clicked() {
                        acts.push(Act::Capture(a.id, list.len()));
                    }
                    let removable = *look != CapLook::Unset && *slot < list.len();
                    if MenuItem::new(i18n::tr("prefs.shortcuts.remove_key")).enabled(removable).show(ui, t).clicked() {
                        acts.push(Act::Remove(a.id, *slot));
                    }
                    if MenuItem::new(i18n::tr("prefs.shortcuts.reset")).enabled(changed).show(ui, t).clicked() {
                        acts.push(Act::Reset(a.id));
                    }
                });
            });
        }
        if a.kind == Kind::Hold && recording.is_none() {
            ui_kit::key_caption(ui, t, i18n::tr("prefs.shortcuts.hold"));
        }
    });
    if recording.is_some() {
        let hint =
            if app.keymap.two_keys { "prefs.shortcuts.capture_two_keys" } else { ui.input(|i| app.keymap.recorder.hint(i, a.kind == Kind::Hold)) };
        ui_kit::hint(ui, t, i18n::tr(hint));
    }
    if let Some((_, _, key, others)) = conflict {
        let names: Vec<String> = others.iter().filter_map(|o| find(o)).map(label).collect();
        let text = i18n::format("prefs.shortcuts.in_use", &[("key", &shown(&ctx, key)), ("actions", &names.join(", "))]);
        ui_kit::status_line(ui, t, &format!("⚠ {text}"), StatusTone::Warning);
        ui.horizontal(|ui| {
            if ui_kit::button(ui, i18n::tr("prefs.shortcuts.use_anyway")).clicked() {
                acts.push(Act::UseAnyway);
            }
            if ui_kit::button(ui, i18n::tr("ui.cancel")).clicked() {
                acts.push(Act::Cancel);
            }
        });
    }
    if let Some((_, key)) = app.keymap.refused.as_ref().filter(|(id, _)| *id == a.id) {
        let text = if key.is_empty() {
            i18n::format("prefs.shortcuts.not_taken", &[("n", &MAX_KEYS)])
        } else {
            i18n::format("prefs.shortcuts.reserved", &[("key", &shown(&ctx, key))])
        };
        ui_kit::status_line(ui, t, &format!("⚠ {text}"), StatusTone::Warning);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;

    fn app() -> ResinApp {
        ResinApp::build(Prefs::default(), &[])
    }

    #[test]
    fn actions_are_sorted_dotted_and_labelled() {
        let ids: Vec<&str> = ACTIONS.iter().map(|a| a.id).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(ids, sorted, "sorted, each once");
        for a in ACTIONS {
            assert!(a.id.contains('.') && a.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_'), "{}", a.id);
            assert!(i18n::has(&format!("prefs.key.{}", a.id)), "prefs.key.{} is in the catalog", a.id);
            for k in a.defaults {
                assert_eq!(canonical_key(k).as_deref(), Some(*k), "{}'s default {k} is a canonical chord", a.id);
                assert!(!RESERVED.contains(k), "{}'s default {k} is reserved", a.id);
            }
        }
    }

    /// No two actions that can run in the same edition share a default key.
    #[test]
    fn default_keys_never_clash() {
        for (i, a) in ACTIONS.iter().enumerate() {
            for b in &ACTIONS[i + 1..] {
                if clash(a.scope, b.scope) {
                    for k in a.defaults {
                        assert!(!b.defaults.contains(k), "{} and {} share {k}", a.id, b.id);
                    }
                }
            }
        }
    }

    #[test]
    fn chord_names_read_back_whatever_their_spelling() {
        assert_eq!(canonical_key("shift+ctrl+s").as_deref(), Some("Ctrl+Shift+S"));
        assert_eq!(canonical_key("Cmd+O").as_deref(), Some("Ctrl+O"));
        assert_eq!(canonical_key("Option+H").as_deref(), Some("Alt+H"));
        assert_eq!(canonical_key("pageup").as_deref(), Some("PageUp"));
        assert_eq!(canonical_key("Esc").as_deref(), Some("Escape"));
        assert_eq!(key_name(egui::Key::ArrowUp, egui::Modifiers::SHIFT), "Shift+Up");
        for junk in ["", "+x", "Hyper+X", "Ctrl+", "Shift", "Ctrl+Nope", &"A".repeat(100)] {
            assert_eq!(canonical_key(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn rebinding_refuses_reserved_and_used_keys_unless_asked_and_resets() {
        let mut a = app();
        assert_eq!(bind_at(&mut a, "support.see_through", 0, "Escape", false), Err(BindError::Reserved("Escape".into())));
        assert_eq!(bind_at(&mut a, "nope", 0, "Q", false), Err(BindError::UnknownAction));
        assert_eq!(bind_at(&mut a, "support.see_through", 0, "Nope", false), Err(BindError::UnknownKey));
        // Z is Brace's in Support edition, the same edition: refused, then taken on request.
        assert_eq!(bind_at(&mut a, "support.see_through", 0, "z", false), Err(BindError::InUse("Z".into(), vec!["support.brace"])));
        bind_at(&mut a, "support.see_through", 0, "Z", true).unwrap();
        assert_eq!(keys(&a, find("support.see_through").unwrap()), ["Z"]);
        assert!(keys(&a, find("support.brace").unwrap()).is_empty(), "Brace lost Z");
        // R is Rotate's, in Object edition: Support's actions may share it.
        bind_at(&mut a, "support.brace", 0, "R", false).unwrap();
        // F is View fit's, in every edition: no action may share it.
        assert!(matches!(bind_at(&mut a, "slice.now", 0, "F", false), Err(BindError::InUse(..))));
        // Back to the default, the change is forgotten.
        bind_at(&mut a, "support.see_through", 0, "X", false).unwrap();
        assert!(!a.prefs.shortcuts.0.contains_key("support.see_through"));
        reset(&mut a, "support.brace");
        assert_eq!(keys(&a, find("support.brace").unwrap()), ["Z"]);
    }

    #[test]
    fn an_action_runs_from_several_keys_and_loses_one() {
        let mut a = app();
        bind_at(&mut a, "view.fit", 1, "G", false).unwrap();
        assert_eq!(keys(&a, find("view.fit").unwrap()), ["F", "G"]);
        bind_at(&mut a, "view.fit", 0, "", false).unwrap();
        assert_eq!(keys(&a, find("view.fit").unwrap()), ["G"]);
        for n in 1..MAX_KEYS {
            bind_at(&mut a, "view.fit", n, &format!("Alt+{n}"), false).unwrap();
        }
        assert_eq!(bind_at(&mut a, "view.fit", MAX_KEYS, "Alt+9", false), Err(BindError::TooMany));
    }

    #[test]
    fn saved_shortcuts_round_trip_and_bad_ones_are_dropped_alone() {
        let mut a = app();
        bind_at(&mut a, "support.see_through", 0, "Alt+X", false).unwrap();
        bind_at(&mut a, "view.projection", 0, "", false).unwrap();
        bind_at(&mut a, "edit.undo", 1, "Ctrl+U", false).unwrap();
        let saved = serde_json::to_value(&a.prefs.shortcuts).unwrap();
        assert_eq!(saved, json!({ "edit.undo": ["Ctrl+Z", "Ctrl+U"], "support.see_through": "Alt+X", "view.projection": "" }));
        assert_eq!(Custom::from_stored(&saved), a.prefs.shortcuts);
        let junk = json!({ "support.brace": ["Escape", "shift+b", 7, "Shift+B"], "no.such": "Q", "view.fit": 3, "model.hide": "Nope", "edit.undo": "Ctrl+Z" });
        let read = Custom::from_stored(&junk);
        assert_eq!(read.0.get("support.brace"), Some(&vec!["Shift+B".to_string()]), "the reserved, repeated and unreadable keys are dropped");
        assert_eq!(read.0.get("model.hide"), Some(&Vec::new()), "an unreadable key leaves the action without one");
        assert!(!read.0.contains_key("no.such") && !read.0.contains_key("view.fit"));
        assert!(!read.0.contains_key("edit.undo"), "a saved default is no change");
        for junk in [json!(null), json!([1, 2]), json!("x"), json!({ "view.fit": { "a": 1 } })] {
            let _ = Custom::from_stored(&junk);
        }
    }

    #[test]
    fn a_key_runs_the_action_of_the_edition_first() {
        let mut a = app();
        let id = |a: &ResinApp, k: &str| action_for(a, k).map(|x| x.id);
        assert_eq!(id(&a, "L"), Some("object.label"));
        a.set_mode(EditMode::Support);
        assert_eq!(id(&a, "L"), Some("support.line"));
        assert_eq!(id(&a, "X"), None, "a held action is not pressed");
        // Another edition's key still runs, to say which edition it needs.
        assert_eq!(id(&a, "T"), Some("object.move"));
        a.mode = EditMode::Slice;
        assert_eq!(id(&a, "L"), Some("support.line"), "as before shortcuts could change");
        assert_eq!(id(&a, "Ctrl+Z"), Some("edit.undo"));
        assert_eq!(id(&a, "Ctrl+Alt+Z"), None);
    }

    #[test]
    fn the_see_through_key_is_held_with_its_modifiers() {
        let mut a = app();
        let ctx = egui::Context::default();
        let down = |a: &ResinApp, key: egui::Key, modifiers: egui::Modifiers| {
            let events =
                vec![egui::Event::ModifiersChanged(modifiers), egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }];
            let raw = egui::RawInput { events, focused: true, ..Default::default() };
            let mut held_now = false;
            let mut out = ctx.run_ui(raw, |ui| held_now = ui.input(|i| held(a, i, "support.see_through")));
            out.textures_delta.clear();
            let release = vec![
                egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ];
            let mut out = ctx.run_ui(egui::RawInput { events: release, focused: true, ..Default::default() }, |_| {});
            out.textures_delta.clear();
            held_now
        };
        assert!(down(&a, egui::Key::X, egui::Modifiers::NONE));
        assert!(down(&a, egui::Key::X, egui::Modifiers::SHIFT), "Shift still toggles the selection while X is held");
        bind_at(&mut a, "support.see_through", 0, "Alt+V", false).unwrap();
        assert!(!down(&a, egui::Key::X, egui::Modifiers::NONE));
        assert!(!down(&a, egui::Key::V, egui::Modifiers::NONE));
        assert!(down(&a, egui::Key::V, egui::Modifiers::ALT));
    }

    fn frame(ctx: &egui::Context, a: &mut ResinApp, time: f64, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(time),
            events: std::iter::once(egui::Event::ModifiersChanged(modifiers)).chain(events).collect(),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            a.keys(ui.ctx());
            crate::preferences::window(a, ui.ctx());
        });
        out.textures_delta.clear();
    }

    fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
    }

    #[test]
    fn recording_waits_for_late_modifiers_and_runs_nothing_meanwhile() {
        let mut a = app();
        let ctx = egui::Context::default();
        a.set_mode(EditMode::Support);
        (a.prefs_open, a.prefs_page) = (true, crate::prefs::SHORTCUTS);
        start_capture(&mut a, "support.see_through", 0);
        assert!(capturing(&a));
        let shift = egui::Modifiers::SHIFT;
        // L would open the tip line: while recording it is the key being recorded.
        frame(&ctx, &mut a, 1.0, vec![key(egui::Key::L, true, egui::Modifiers::NONE)], egui::Modifiers::NONE);
        frame(&ctx, &mut a, 1.2, vec![key(egui::Key::ShiftLeft, true, shift)], shift);
        frame(
            &ctx,
            &mut a,
            1.4,
            vec![key(egui::Key::L, false, shift), key(egui::Key::ShiftLeft, false, egui::Modifiers::NONE)],
            egui::Modifiers::NONE,
        );
        assert!(a.tool.is_none(), "no tool opened while recording");
        assert!(capturing(&a), "not kept before the keys settle");
        frame(&ctx, &mut a, 2.6, vec![], egui::Modifiers::NONE);
        assert!(!capturing(&a));
        assert_eq!(keys(&a, find("support.see_through").unwrap()), ["Shift+L"]);
        assert!(a.prefs_open, "Preferences stay open");
    }

    #[test]
    fn escape_cancels_recording_alone_and_a_used_key_asks_first() {
        let mut a = app();
        let ctx = egui::Context::default();
        (a.prefs_open, a.prefs_page) = (true, crate::prefs::SHORTCUTS);
        start_capture(&mut a, "support.see_through", 0);
        let escape = vec![key(egui::Key::Escape, true, egui::Modifiers::NONE), key(egui::Key::Escape, false, egui::Modifiers::NONE)];
        frame(&ctx, &mut a, 1.0, escape, egui::Modifiers::NONE);
        assert!(!capturing(&a) && a.prefs_open, "Esc stops recording, Preferences stay open");
        assert_eq!(keys(&a, find("support.see_through").unwrap()), ["X"]);
        start_capture(&mut a, "support.see_through", 0);
        frame(
            &ctx,
            &mut a,
            3.0,
            vec![key(egui::Key::Z, true, egui::Modifiers::NONE), key(egui::Key::Z, false, egui::Modifiers::NONE)],
            egui::Modifiers::NONE,
        );
        frame(&ctx, &mut a, 4.5, vec![], egui::Modifiers::NONE);
        assert_eq!(a.keymap.conflict.as_ref().map(|c| c.3.clone()), Some(vec!["support.brace"]));
        assert_eq!(keys(&a, find("support.see_through").unwrap()), ["X"], "nothing changes before Use anyway");
    }

    #[test]
    fn a_rebound_key_runs_its_action_and_the_old_one_nothing() {
        let mut a = app();
        let ctx = egui::Context::default();
        a.set_mode(EditMode::Support);
        bind_at(&mut a, "support.brace", 0, "B", false).unwrap();
        frame(&ctx, &mut a, 1.0, vec![key(egui::Key::Z, true, egui::Modifiers::NONE)], egui::Modifiers::NONE);
        assert!(a.tool.is_none(), "Z is no longer Brace's");
        frame(&ctx, &mut a, 2.0, vec![key(egui::Key::B, true, egui::Modifiers::NONE)], egui::Modifiers::NONE);
        assert!(support_brace::tool(&a).is_some(), "B opens Brace");
    }

    /// Every key of the edition table before shortcuts could change still does what it did.
    #[test]
    fn the_default_keys_are_the_keys_from_before() {
        let a = app();
        let id = |k: &str| action_for(&a, k).map(|x| x.id);
        for (k, want) in [
            ("Ctrl+Z", "edit.undo"),
            ("Ctrl+Y", "edit.redo"),
            ("Ctrl+Shift+Z", "edit.redo"),
            ("Ctrl+I", "file.import_stl"),
            ("Ctrl+O", "file.open"),
            ("Ctrl+S", "file.save"),
            ("Ctrl+Shift+S", "file.save_as"),
            ("Ctrl+E", "file.export_print"),
            ("Tab", "edition.next"),
            ("F", "view.fit"),
            ("P", "view.projection"),
            ("H", "model.hide"),
            ("Alt+H", "model.show_all"),
            ("Ctrl+A", "object.select_all"),
            ("Ctrl+D", "object.duplicate"),
            ("F2", "object.rename"),
            ("T", "object.move"),
            ("R", "object.rotate"),
            ("S", "object.scale"),
            ("L", "object.label"),
            ("Z", "support.brace"),
            ("Up", "slice.layer_up"),
            ("PageDown", "slice.layer_down"),
            ("Shift+PageUp", "slice.layer_up_ten"),
            ("Home", "slice.first_layer"),
            ("End", "slice.last_layer"),
        ] {
            assert_eq!(id(k), Some(want), "{k}");
        }
    }
}
