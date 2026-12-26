// Ported from SolidCraft (MIT OR Apache-2.0), apps/solidcraft-web/src/files.rs (`choose_files`,
// `blob_bytes`, `download`) at dd80203d8e; see ATTRIBUTION.md. Reduced: files come in through a
// file input or a drop, and go out as downloads; nothing is kept in the browser's storage.

//! Files in the browser. What the user picks or drops is read into [`resin_engine::io::files`],
//! where commands find it by path, and what commands write there is downloaded. Reading a file is
//! asynchronous: its path comes through the [`Inbox`] a few frames after the dialog.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use resin_engine::io::files;
use resin_engine::io::stl::MAX_FILE_BYTES;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Document, File, HtmlAnchorElement, HtmlInputElement};

use crate::i18n;

/// The files of one dialog or drop, and what is wrong with the last one left out.
pub type Arrival = (Vec<PathBuf>, Option<String>);

pub struct Inbox {
    pub ctx: egui::Context,
    tx: Sender<Arrival>,
    rx: Receiver<Arrival>,
}

impl Default for Inbox {
    fn default() -> Inbox {
        let (tx, rx) = channel();
        Inbox { ctx: egui::Context::default(), tx, rx }
    }
}

impl Inbox {
    pub fn take(&self) -> Option<Arrival> {
        self.rx.try_recv().ok()
    }

    /// Read `list` for a later [`Inbox::take`].
    pub fn read(&self, list: Vec<File>) {
        if list.is_empty() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        spawn_local(async move {
            let (mut paths, mut problem) = (Vec::new(), None);
            for file in list {
                match bytes(&file).await {
                    Ok(b) => paths.push(files::insert(&file.name(), b)),
                    Err(e) => problem = Some(e),
                }
            }
            // The app is gone when nobody listens.
            let _ = tx.send((paths, problem));
            ctx.request_repaint();
        });
    }

    /// Show the browser's file dialog for files with these extensions (`.stl,.rsup`). It only opens
    /// soon after a click or a key press.
    pub fn pick(&self, accept: &str, multiple: bool) -> Result<(), String> {
        let doc = document()?;
        let input = doc.create_element("input").map_err(text)?.dyn_into::<HtmlInputElement>().map_err(|e| text(e.into()))?;
        input.set_type("file");
        input.set_accept(accept);
        input.set_multiple(multiple);
        // In the page, hidden, while it is open: some browsers ignore a click on a detached input.
        input.set_attribute("style", "display:none").map_err(text)?;
        doc.body().ok_or("the page has no body")?.append_child(&input).map_err(text)?;
        let inbox = Inbox { ctx: self.ctx.clone(), tx: self.tx.clone(), rx: channel().1 };
        // One answer for a pick or a cancel, read from the event so it does not keep the input.
        let done = Closure::once_into_js(move |event: web_sys::Event| {
            let Some(input) = event.target().and_then(|t| t.dyn_into::<HtmlInputElement>().ok()) else { return };
            input.set_onchange(None);
            input.set_oncancel(None);
            input.remove();
            let Some(list) = input.files() else { return };
            inbox.read((0..list.length()).filter_map(|i| list.get(i)).collect());
        });
        input.set_onchange(Some(done.unchecked_ref()));
        input.set_oncancel(Some(done.unchecked_ref()));
        input.click();
        Ok(())
    }
}

async fn bytes(file: &File) -> Result<Vec<u8>, String> {
    // Before reading it: a page that runs out of memory stops for good.
    if file.size() > MAX_FILE_BYTES as f64 {
        let (size, limit) = (format!("{:.0}", file.size() / 1e6), MAX_FILE_BYTES / 1_000_000);
        return Err(i18n::format("status.web_too_large", &[("name", &file.name()), ("size", &size), ("limit", &limit)]));
    }
    match JsFuture::from(file.array_buffer()).await {
        Ok(buffer) => Ok(js_sys::Uint8Array::new(&buffer).to_vec()),
        Err(e) => Err(i18n::format("status.web_read_failed", &[("name", &file.name()), ("error", &text(e))])),
    }
}

/// Give the user `bytes` as a download named `name`.
pub fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    download_array(name, &js_sys::Uint8Array::from(bytes))
}

/// [`download`], of bytes the browser already has.
pub fn download_array(name: &str, bytes: &js_sys::Uint8Array) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let parts = js_sys::Array::of1(bytes);
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/octet-stream");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(text)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(text)?;
    let a = document()?.create_element("a").map_err(text)?.dyn_into::<HtmlAnchorElement>().map_err(|e| text(e.into()))?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    // The browser starts the download before the URL goes.
    let revoke = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000);
    Ok(())
}

/// The browser tab's title: eframe sets a window's only.
pub fn set_title(title: &str) {
    if let Ok(doc) = document() {
        doc.set_title(title);
    }
}

fn document() -> Result<Document, String> {
    Ok(web_sys::window().and_then(|w| w.document()).ok_or("no document")?)
}

fn text(e: JsValue) -> String {
    e.dyn_ref::<js_sys::Error>().map_or_else(|| format!("{e:?}"), |e| String::from(e.message()))
}
