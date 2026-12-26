//! Slicing off the window thread. One job at a time on a worker thread, its layers spread over
//! scoped threads, the one on screen first and readable before the job is in; starting another
//! cancels it. The browser has no threads: there the job runs in a worker of the page's
//! (`web_worker`), one layer after another, and its layers come back as they are done.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use resin_engine::SliceSource;
use resin_engine::slice::{Cancel, Layer, PrinterProfile, Progress, SlicedJob, Stamp, slice_with};

/// How long after the last print settings change a new slice starts, seconds.
pub const DEBOUNCE: f64 = 0.5;

/// A finished job and the supports it left out, or why there is none.
pub type Outcome = Result<(SlicedJob, usize), String>;

struct Running {
    stamp: Stamp,
    profile: PrinterProfile,
    progress: Arc<Progress>,
    cancel: Arc<Cancel>,
    done: Receiver<Outcome>,
    #[cfg(target_arch = "wasm32")]
    remote: Option<Remote>,
}

/// The job in the browser's worker, which stops when this is dropped.
#[cfg(target_arch = "wasm32")]
struct Remote {
    worker: crate::web_worker::Worker,
    slicing: resin_engine::offload::Slicing,
    /// For the page, should the worker not start.
    source: SliceSource,
    tx: mpsc::Sender<Outcome>,
}

#[derive(Default)]
pub struct SliceRunner {
    running: Option<Running>,
    /// The stamp a change left, and when (egui's clock) to slice it unless it changes again.
    pub(crate) pending: Option<(Stamp, f64)>,
    /// The stamp the user cancelled at: nothing starts on its own again until the scene or a
    /// setting moves past it.
    pub(crate) held: Option<Stamp>,
    /// Jobs started so far.
    pub(crate) started: u64,
    /// The window to wake when a worker is done.
    #[cfg(target_arch = "wasm32")]
    pub(crate) ctx: egui::Context,
}

impl SliceRunner {
    /// Cancel the running job, if any, and slice `source`, layer `shown` first.
    pub fn start(&mut self, source: SliceSource, shown: usize) {
        self.stop();
        self.pending = None;
        self.held = None;
        self.started += 1;
        let (progress, cancel) = (Arc::new(Progress::default()), Arc::new(Cancel::default()));
        let (tx, done) = mpsc::channel();
        progress.want(shown);
        let (stamp, profile) = (source.stamp(), source.profile().clone());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (p, c) = (Arc::clone(&progress), Arc::clone(&cancel));
            // The receiver is gone when this job was cancelled: nobody wants its result.
            let job = move || drop(tx.send(slice(&source, &p, &c)));
            if let Err(e) = std::thread::Builder::new().name("slicer".into()).spawn(job) {
                log::error!("could not start the slicer thread: {e}");
            }
            self.running = Some(Running { stamp, profile, progress, cancel, done });
        }
        #[cfg(target_arch = "wasm32")]
        {
            use resin_engine::offload;
            let remote = match offload::Task::slice(&source, shown).and_then(|task| crate::web_worker::Worker::start(&self.ctx, &task)) {
                Ok(worker) => Some(Remote { worker, slicing: offload::Slicing::new(&source), source, tx }),
                Err(e) => {
                    log::warn!("no background worker: {e}; slicing on the page");
                    let _ = tx.send(slice(&source, &progress, &cancel));
                    None
                }
            };
            self.running = Some(Running { stamp, profile, progress, cancel, done, remote });
        }
    }

    /// Take in what the worker told since the last frame.
    #[cfg(target_arch = "wasm32")]
    fn hear(&mut self) {
        use crate::web_worker::Message;
        let Some(r) = &mut self.running else { return };
        let Some(remote) = &r.remote else { return };
        while let Some(message) = remote.worker.next() {
            let outcome = match message {
                Message::News(news) => remote.slicing.receive(news, &r.progress),
                Message::NotStarted(e) => {
                    log::warn!("no background worker: {e}; slicing on the page");
                    Some(slice(&remote.source, &r.progress, &r.cancel))
                }
                Message::Stopped => Some(Err(crate::i18n::tr("status.worker_stopped").into())),
                Message::File(_) => None,
            };
            if let Some(outcome) = outcome {
                let _ = remote.tx.send(outcome);
                r.remote = None;
                return;
            }
        }
    }

    /// Cancel the running job; its result is dropped.
    pub fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            r.cancel.cancel();
        }
    }

    /// Cancel the running job at the user's word: nothing starts on its own until `stamp`
    /// changes.
    pub fn hold(&mut self, stamp: Stamp) {
        self.stop();
        self.pending = None;
        self.held = Some(stamp);
    }

    /// The running job's result, once it is there.
    pub fn poll(&mut self) -> Option<Outcome> {
        #[cfg(target_arch = "wasm32")]
        self.hear();
        let r = self.running.as_ref()?;
        let out = match r.done.try_recv() {
            Ok(out) => out,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the slicer stopped without a result".into()),
        };
        self.running = None;
        Some(out)
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// What the running job was started from.
    pub fn running_stamp(&self) -> Option<Stamp> {
        self.running.as_ref().map(|r| r.stamp)
    }

    /// The running job's layers done and to do; to do is 0 while its solids are being built.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.running.as_ref().map(|r| r.progress.get())
    }

    /// Slice the running job's layer `i` next.
    pub fn want(&self, i: usize) {
        if let Some(r) = &self.running {
            r.progress.want(i);
        }
    }

    /// Which of the running job's layers stands for layer `i` (its last one when `i` is past
    /// the end, as a kept job would show), once its layers are counted.
    pub fn layer_key(&self, i: usize) -> Option<(Stamp, usize)> {
        let r = self.running.as_ref()?;
        let (_, total) = r.progress.get();
        (total > 0).then(|| (r.stamp, i.min(total - 1)))
    }

    /// The running job's layer `i`, once sliced, and the printer it is sliced for.
    pub fn layer(&self, i: usize) -> Option<(Layer, &PrinterProfile)> {
        let r = self.running.as_ref()?;
        Some((r.progress.layer(i)?, &r.profile))
    }
}

fn slice(source: &SliceSource, progress: &Progress, cancel: &Cancel) -> Outcome {
    let (input, unreachable) = source.input();
    slice_with(&input, progress, cancel, &run_workers).map(|j| (j, unreachable)).map_err(|e| e.to_string())
}

/// The slicer's workers: as many as the machine has threads, this one among them.
#[cfg(not(target_arch = "wasm32"))]
fn run_workers(count: usize, work: &(dyn Fn() -> bool + Sync)) {
    let helpers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(count).saturating_sub(1);
    std::thread::scope(|s| {
        for _ in 0..helpers {
            // A helper that cannot start leaves its share to the others.
            let _ = std::thread::Builder::new().name("slicer-layer".into()).spawn_scoped(s, || while work() {});
        }
        while work() {}
    });
}

#[cfg(target_arch = "wasm32")]
fn run_workers(_: usize, work: &(dyn Fn() -> bool + Sync)) {
    while work() {}
}
