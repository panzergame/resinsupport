//! The browser's shelf for unsaved work ([`crate::autosave`]): one IndexedDB store of copies, which
//! every tab of this site shares. A tab holds a browser lock named after its copy while it is open,
//! however it ends, as SolidCraft's kept designs do (`apps/solidcraft-web/src/keep.rs`; the idea,
//! own code), so a copy whose lock nobody holds is one a closed tab left.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use resin_engine::io::recovery::Kept;
use resin_engine::io::{Project, files, write_project};
use resin_engine::offload::{self, News};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, IdbDatabase, IdbObjectStore, IdbOpenDbRequest, IdbRequest, IdbTransactionMode};
use web_time::{SystemTime, UNIX_EPOCH};

use crate::autosave::{Event, Shelf};
use crate::web_worker::{Message, Worker};

const DATABASE: &str = "resinsupport-recovery";
const STORE: &str = "copies";
const LOCK: &str = "resinsupport.recovery.";

type Fault = String;

fn text(e: JsValue) -> Fault {
    let message = Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string()).filter(|m| !m.is_empty());
    message.unwrap_or_else(|| format!("{e:?}"))
}

/// What is asked, in order. The database takes a while to open: until then it waits here.
enum Ask {
    Keep(Kept, Blob),
    Remove(String),
    Fetch(Kept),
}

struct Inner {
    ctx: egui::Context,
    tx: Sender<Event>,
    /// None until the database is open, or known not to.
    database: RefCell<Option<Result<IdbDatabase, Fault>>>,
    waiting: RefCell<Vec<Ask>>,
}

/// The page's worker writing the project to keep: hashing a big mesh would hold the page.
struct Writing {
    worker: Worker,
    kept: Kept,
    /// For the page, should the worker not start.
    project: Project,
}

pub struct WebShelf {
    id: String,
    writing: Option<Writing>,
    inner: Rc<Inner>,
    told: Receiver<Event>,
}

impl WebShelf {
    pub fn start(ctx: egui::Context) -> WebShelf {
        let (tx, told) = channel();
        let id = format!("{:x}-{:x}", js_sys::Date::now() as u64, (js_sys::Math::random() * 4_294_967_296.0) as u64);
        hold(&format!("{LOCK}{id}"));
        let inner = Rc::new(Inner { ctx, tx, database: RefCell::new(None), waiting: RefCell::default() });
        let this = Rc::clone(&inner);
        spawn_local(async move {
            let database = open().await;
            let left = match &database {
                Ok(db) => left(db).await,
                Err(e) => Err(e.clone()),
            };
            this.tell(Event::Found(left.unwrap_or_else(|e| {
                log::warn!("autosave: {e}");
                Vec::new()
            })));
            *this.database.borrow_mut() = Some(database);
            let waiting = this.waiting.take();
            for ask in waiting {
                Inner::ask(&this, ask);
            }
        });
        WebShelf { id, writing: None, inner, told }
    }
}

impl Inner {
    fn tell(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }

    fn ask(this: &Rc<Inner>, ask: Ask) {
        let database = this.database.borrow();
        let Some(database) = &*database else { return this.waiting.borrow_mut().push(ask) };
        // The transaction starts here, not in the future: the browser runs them in this order.
        let store = |mode| database.as_ref().map_err(Fault::clone).and_then(|db| store(db, mode));
        let this = Rc::clone(this);
        match ask {
            Ask::Keep(kept, blob) => {
                let put = store(IdbTransactionMode::Readwrite).and_then(|s| {
                    s.put_with_key(&record(&kept, &blob)?.into(), &kept.id.as_str().into()).map_err(text)?;
                    Ok(finished(&s))
                });
                spawn_local(async move {
                    let done = match put {
                        Ok(done) => JsFuture::from(done).await.map(drop).map_err(text),
                        Err(e) => Err(e),
                    };
                    this.tell(Event::Kept(done));
                });
            }
            Ask::Remove(id) => {
                if let Err(e) = store(IdbTransactionMode::Readwrite).and_then(|s| s.delete(&id.into()).map_err(text)) {
                    log::warn!("autosave: {e}");
                }
            }
            Ask::Fetch(kept) => {
                let get = store(IdbTransactionMode::Readonly).and_then(|s| s.get(&kept.id.as_str().into()).map_err(text));
                spawn_local(async move {
                    let bytes = match get {
                        Ok(get) => project(get).await,
                        Err(e) => Err(e),
                    };
                    let path = bytes.map(|b| files::insert("recovered.rsup", b));
                    this.tell(Event::Ready(kept, path));
                });
            }
        }
    }
}

fn written_here(project: &Project) -> Result<Uint8Array, Fault> {
    write_project(project).map(|bytes| Uint8Array::from(bytes.as_slice())).map_err(|e| e.to_string())
}

impl WebShelf {
    fn keep_bytes(&self, kept: Kept, bytes: Result<Uint8Array, Fault>) {
        match bytes.and_then(|bytes| Blob::new_with_u8_array_sequence(&Array::of1(&bytes)).map_err(text)) {
            Ok(blob) => Inner::ask(&self.inner, Ask::Keep(kept, blob)),
            Err(e) => self.inner.tell(Event::Kept(Err(e))),
        }
    }

    /// Take in what the worker told since the last frame.
    fn hear(&mut self) {
        let Some(message) = self.writing.as_ref().and_then(|w| w.worker.next()) else { return };
        let Some(Writing { kept, project, .. }) = self.writing.take() else { return };
        let bytes = match message {
            Message::File(bytes) => Ok(bytes),
            Message::NotStarted(e) => {
                log::warn!("no background worker: {e}; writing on the page");
                written_here(&project)
            }
            Message::News(News::Failed(e)) => Err(e),
            Message::News(_) | Message::Stopped => Err(crate::i18n::tr("status.worker_stopped").into()),
        };
        self.keep_bytes(kept, bytes);
    }
}

impl Shelf for WebShelf {
    fn keep(&mut self, project: Project, file: Option<String>) {
        let saved = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let kept = Kept { id: self.id.clone(), file, saved };
        match offload::Task::project(project.clone()).and_then(|task| Worker::start(&self.inner.ctx, &task)) {
            Ok(worker) => self.writing = Some(Writing { worker, kept, project }),
            Err(e) => {
                log::warn!("no background worker: {e}; writing on the page");
                self.keep_bytes(kept, written_here(&project));
            }
        }
    }

    fn remove(&mut self, id: Option<String>) {
        // Its own, still being written: it isn't wanted any more.
        if id.is_none() && self.writing.take().is_some() {
            self.inner.tell(Event::Kept(Ok(())));
        }
        Inner::ask(&self.inner, Ask::Remove(id.unwrap_or_else(|| self.id.clone())));
    }

    fn fetch(&mut self, kept: Kept) {
        Inner::ask(&self.inner, Ask::Fetch(kept));
    }

    fn next(&mut self) -> Option<Event> {
        self.hear();
        self.told.try_recv().ok()
    }
}

/// A promise of what `listen` settles, given its resolve and reject functions.
fn promise(mut listen: impl FnMut(&Function, &Function)) -> Promise {
    Promise::new(&mut |resolve, reject| listen(&resolve, &reject))
}

/// A listener that rejects with `source`'s own error, not the event.
fn reject_with(reject: &Function, source: &JsValue) -> Function {
    let (reject, source) = (reject.clone(), source.clone());
    Closure::once_into_js(move |event: web_sys::Event| {
        event.prevent_default();
        let error = Reflect::get(&source, &"error".into()).ok().filter(|e| !e.is_null() && !e.is_undefined());
        let _ = reject.call1(&JsValue::NULL, &error.unwrap_or_else(|| "the browser refused".into()));
    })
    .unchecked_into()
}

async fn answer(request: &IdbRequest) -> Result<JsValue, Fault> {
    let done = promise(|resolve, reject| {
        request.set_onsuccess(Some(resolve));
        request.set_onerror(Some(&reject_with(reject, request)));
    });
    JsFuture::from(done).await.map_err(text)?;
    request.result().map_err(text)
}

/// Once the store's transaction is written: a full disk shows only then.
fn finished(store: &IdbObjectStore) -> Promise {
    let transaction = store.transaction();
    promise(|resolve, reject| {
        transaction.set_oncomplete(Some(resolve));
        transaction.set_onabort(Some(&reject_with(reject, &transaction)));
    })
}

async fn open() -> Result<IdbDatabase, Fault> {
    let factory = web_sys::window().ok_or("no window")?.indexed_db().map_err(text)?.ok_or("this browser keeps nothing")?;
    let request: IdbOpenDbRequest = factory.open_with_u32(DATABASE, 1).map_err(text)?;
    let made = request.clone();
    let upgrade = Closure::once_into_js(move || {
        if let Some(db) = made.result().ok().and_then(|r| r.dyn_into::<IdbDatabase>().ok())
            && let Err(e) = db.create_object_store(STORE)
        {
            log::warn!("autosave: {}", text(e));
        }
    });
    request.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    answer(&request).await?.dyn_into().map_err(text)
}

fn store(db: &IdbDatabase, mode: IdbTransactionMode) -> Result<IdbObjectStore, Fault> {
    db.transaction_with_str_and_mode(STORE, mode).and_then(|t| t.object_store(STORE)).map_err(text)
}

fn record(kept: &Kept, blob: &Blob) -> Result<Object, Fault> {
    let record = Object::new();
    let meta = serde_json::to_string(kept).map_err(|e| e.to_string())?;
    Reflect::set(&record, &"kept".into(), &meta.into()).map_err(text)?;
    Reflect::set(&record, &"project".into(), blob).map_err(text)?;
    Ok(record)
}

/// The copies closed tabs left, the newest first. Their projects stay in the database.
async fn left(db: &IdbDatabase) -> Result<Vec<Kept>, Fault> {
    let request = store(db, IdbTransactionMode::Readonly)?.get_all().map_err(text)?;
    let all: Array = answer(&request).await?.dyn_into().map_err(text)?;
    let kept = |r: JsValue| serde_json::from_str::<Kept>(&Reflect::get(&r, &"kept".into()).ok()?.as_string()?).ok();
    let mut list: Vec<Kept> = all.iter().filter_map(kept).collect();
    if !list.is_empty() {
        let open = held().await;
        list.retain(|k| !open.contains(&format!("{LOCK}{}", k.id)));
    }
    list.sort_by_key(|k| std::cmp::Reverse(k.saved));
    Ok(list)
}

async fn project(get: IdbRequest) -> Result<Vec<u8>, Fault> {
    let record = answer(&get).await?;
    let blob: Blob = Reflect::get(&record, &"project".into()).map_err(text)?.dyn_into().map_err(text)?;
    Ok(Uint8Array::new(&JsFuture::from(blob.array_buffer()).await.map_err(text)?).to_vec())
}

/// `navigator.locks` and its function `name`.
fn locks(name: &str) -> Option<(JsValue, Function)> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
    let locks = Reflect::get(&navigator, &"locks".into()).ok().filter(JsValue::is_object)?;
    let function = Reflect::get(&locks, &name.into()).ok()?.dyn_into().ok()?;
    Some((locks, function))
}

/// Hold the browser lock `name` for as long as this page is open.
fn hold(name: &str) {
    let Some((locks, request)) = locks("request") else { return };
    // Never settled: the lock goes with the page.
    let forever = Closure::once_into_js(|| Promise::new(&mut |_, _| {}));
    if let Err(e) = request.call2(&locks, &name.into(), &forever) {
        log::warn!("autosave: {}", text(e));
    }
}

/// The locks open pages hold; none in a browser without them.
async fn held() -> Vec<String> {
    let Some((locks, query)) = locks("query") else { return Vec::new() };
    let Some(asked) = query.call0(&locks).ok().and_then(|p| p.dyn_into::<Promise>().ok()) else { return Vec::new() };
    let Ok(snapshot) = JsFuture::from(asked).await else { return Vec::new() };
    let Some(held) = Reflect::get(&snapshot, &"held".into()).ok().and_then(|h| h.dyn_into::<Array>().ok()) else { return Vec::new() };
    held.iter().filter_map(|l| Reflect::get(&l, &"name".into()).ok()?.as_string()).collect()
}
