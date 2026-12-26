// Ported from SolidCraft (MIT OR Apache-2.0), apps/solidcraft-web/src/form_check_worker.rs (`Port`)
// and compute_worker.rs at dd80203d8e; see ATTRIBUTION.md. Changed: a worker does one task
// ([`resin_engine::offload`]) and is gone with it, which gives its memory back (a wasm memory never
// shrinks) and makes Cancel immediate; it tells many things, not one reply.

//! The browser's worker, so that slicing and writing a print file or the copy of unsaved work
//! leave the page free. A page has
//! no threads; its worker is a second copy of the app, with a memory of its own, that the page
//! talks to in messages.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use js_sys::{Array, Object, Reflect, Uint8Array};
use resin_engine::offload::{self, News};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{DedicatedWorkerGlobalScope, Event, MessageEvent, WorkerOptions, WorkerType};
use web_time::Instant;

/// The kind of the worker's first message: it waits for its task.
const READY: u8 = 0;
/// A worker that hasn't started by then won't: its files came with the page's.
const START_TIMEOUT: Duration = Duration::from_secs(30);

pub enum Message {
    News(News),
    /// The file, left where the browser has it.
    File(Uint8Array),
    /// The worker could not start: the page can do the work itself.
    NotStarted(String),
    /// The worker stopped at work, most likely out of memory: the page would too.
    Stopped,
}

#[derive(Default)]
struct Shared {
    inbox: RefCell<VecDeque<Message>>,
    /// Until the worker is ready for it.
    task: RefCell<Option<Uint8Array>>,
    ready: Cell<bool>,
}

/// A worker at its task. Dropped, it stops at once.
pub struct Worker {
    worker: web_sys::Worker,
    shared: Rc<Shared>,
    started: Instant,
    _receive: Closure<dyn FnMut(MessageEvent)>,
    _failure: Closure<dyn FnMut(Event)>,
}

/// `href` names one of the app's own files next to the page: `resinsupport-web[-<hash>]<suffix>`.
/// (`worker.js` checks again that it is in the page's folder.)
fn app_file(href: &str, suffix: &str) -> bool {
    let name = href.strip_prefix("./").unwrap_or(href);
    let hash = name.strip_prefix("resinsupport-web").and_then(|rest| rest.strip_suffix(suffix));
    hash.is_some_and(|h| h.is_empty() || h.strip_prefix('-').is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit())))
}

impl Worker {
    /// Start a worker on `task`: the page's own script and compiled wasm again. `ctx` draws a
    /// frame when it is done; its progress is for whoever looks.
    pub fn start(ctx: &egui::Context, task: &[u8]) -> Result<Worker, String> {
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no page")?;
        // Trunk's preload links name the files this page runs.
        let link = |selector: &str| document.query_selector(selector).ok().flatten().and_then(|e| e.get_attribute("href"));
        let glue = link("link[rel='modulepreload'][href*='resinsupport-web']").filter(|h| app_file(h, ".js"));
        let wasm = link("link[rel='preload'][href$='_bg.wasm']").filter(|h| app_file(h, "_bg.wasm"));
        let (Some(glue), Some(wasm)) = (glue, wasm) else { return Err("the app's files aren't named on this page".into()) };
        let options = WorkerOptions::new();
        options.set_type(WorkerType::Module);
        let worker = web_sys::Worker::new_with_options("worker.js", &options).map_err(|e| format!("{e:?}"))?;

        let shared = Rc::new(Shared { task: RefCell::new(Some(Uint8Array::from(task))), ..Shared::default() });
        let (port, state, wake) = (worker.clone(), Rc::clone(&shared), ctx.clone());
        let receive = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let message = match read(&event.data()) {
                Some((READY, _)) => {
                    state.ready.set(true);
                    let Some(task) = state.task.take() else { return };
                    if port.post_message_with_transfer(&task, &Array::of1(&task.buffer())).is_ok() {
                        return;
                    }
                    Message::Stopped
                }
                Some((offload::FILE, bytes)) => Message::File(bytes),
                Some((kind, bytes)) => News::read(kind, bytes.to_vec()).map_or(Message::Stopped, Message::News),
                None => Message::Stopped,
            };
            if !matches!(message, Message::News(News::Layers(_) | News::Layer(..) | News::Writing(..))) {
                wake.request_repaint();
            }
            state.inbox.borrow_mut().push_back(message);
        });
        let (state, wake) = (Rc::clone(&shared), ctx.clone());
        let failure = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            // Told here: not the page's own error.
            event.prevent_default();
            let why = event.dyn_ref::<web_sys::ErrorEvent>().map(|e| e.message()).unwrap_or_default();
            log::error!("the background worker failed: {why}");
            let message = if state.ready.get() { Message::Stopped } else { Message::NotStarted(why) };
            state.inbox.borrow_mut().push_back(message);
            wake.request_repaint();
        });
        worker.set_onmessage(Some(receive.as_ref().unchecked_ref()));
        worker.set_onmessageerror(Some(failure.as_ref().unchecked_ref()));
        worker.set_onerror(Some(failure.as_ref().unchecked_ref()));
        let this = Worker { worker, shared, started: Instant::now(), _receive: receive, _failure: failure };

        let start = Object::new();
        let set = |key: &str, value: &JsValue| Reflect::set(&start, &key.into(), value).is_ok();
        // The compiled module where the browser can send one (no second compile); else the worker
        // compiles the wasm from its URL.
        let named = set("glue", &glue.into()) && set("wasm", &wasm.into());
        let sent = named && set("module", &wasm_bindgen::module()) && this.worker.post_message(&start).is_ok();
        if !sent && !(named && set("module", &JsValue::UNDEFINED) && this.worker.post_message(&start).is_ok()) {
            return Err("could not send the worker the app".into());
        }
        Ok(this)
    }

    /// The next thing the worker told.
    pub fn next(&self) -> Option<Message> {
        let next = self.shared.inbox.borrow_mut().pop_front();
        let late = next.is_none() && !self.shared.ready.get() && self.started.elapsed() > START_TIMEOUT;
        if late { Some(Message::NotStarted("no answer".into())) } else { next }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.worker.set_onmessage(None);
        self.worker.set_onmessageerror(None);
        self.worker.set_onerror(None);
        self.worker.terminate();
    }
}

fn read(data: &JsValue) -> Option<(u8, Uint8Array)> {
    let pair = data.dyn_ref::<Array>()?;
    Some((pair.get(0).as_f64()? as u8, pair.get(1).dyn_into().ok()?))
}

fn scope() -> Option<DedicatedWorkerGlobalScope> {
    js_sys::global().dyn_into().ok()
}

/// Tell the page. A message it can't be sent ends the worker as an error does, so the page isn't
/// left waiting.
fn tell(kind: u8, bytes: Vec<u8>) {
    let array = Uint8Array::from(bytes.as_slice());
    drop(bytes);
    let Some(scope) = scope() else { return };
    if let Err(e) = scope.post_message_with_transfer(&Array::of2(&kind.into(), &array), &Array::of1(&array.buffer())) {
        wasm_bindgen::throw_val(e);
    }
}

/// Do the page's task when this copy of the app was started in a worker; false in a page.
pub fn serve() -> bool {
    let Some(scope) = scope() else { return false };
    let receive = Closure::<dyn FnMut(MessageEvent)>::new(|event: MessageEvent| {
        let Ok(task) = event.data().dyn_into::<Uint8Array>() else { return };
        let tell: offload::Tell = Arc::new(tell);
        offload::run(&task.to_vec(), &tell);
    });
    scope.set_onmessage(Some(receive.as_ref().unchecked_ref()));
    // It listens for as long as the worker lives.
    receive.forget();
    tell(READY, Vec::new());
    true
}
