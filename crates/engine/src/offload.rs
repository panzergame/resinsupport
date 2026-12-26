//! Slicing, and writing a print or project file, in another process, or in the browser's worker, which shares no
//! memory with its page: the work as bytes ([`Task`]), done there ([`run`]), and what it tells back
//! as it goes ([`News`]). Plain bytes in and out, so both ends run natively in the tests. Both ends
//! are the same build: this is not a file format. What can't be read is an error, never a panic.

use std::sync::Arc;

use resin_geom::{Mesh, MeshIndex};
use resin_io::Project;
use resin_io::printer_file::{self, Preview, Previews, WriteOptions};
use resin_slice::wire::{Reader, write_bytes, write_layer, write_number};
use resin_slice::{Cancel, CtbFormat, FileFormat, JobStats, Layer, PrintSettings, PrinterProfile, Progress, SlicedJob, Stamp, Step, slice_with};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{PrintConfig, Scene, SliceSource, SupportSettings};

const SLICE: u8 = 1;
const WRITE: u8 = 2;
const PROJECT: u8 = 3;

const LAYERS: u8 = 1;
const LAYER: u8 = 2;
const SLICED: u8 = 3;
const WRITING: u8 = 4;
/// [`News::File`]'s kind: its bytes are the file, so a page can hand them on without reading them.
pub const FILE: u8 = 5;
const FAILED: u8 = 6;

/// At most so many [`News::Writing`] for a file.
const WRITING_STEPS: usize = 200;

type Read<T> = Result<T, String>;

fn unreadable<T>(what: &str) -> Read<T> {
    Err(format!("could not read {what}"))
}

/// What a task tells back: a kind and its bytes, read with [`News::read`].
pub type Tell = Arc<dyn Fn(u8, Vec<u8>) + Send + Sync>;

/// What a [`run`] tells, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The slice has this many layers to do.
    Layers(usize),
    Layer(usize, Layer),
    /// Every layer is told: the statistics, and how many supports were left out.
    Sliced(JobStats, usize),
    /// Layers written, and to write.
    Writing(usize, usize),
    /// The file written.
    File(Vec<u8>),
    Failed(String),
}

impl News {
    pub fn read(kind: u8, bytes: Vec<u8>) -> Read<News> {
        let mut r = Reader::new(&bytes);
        let mut size = || r.number().and_then(|n| usize::try_from(n).ok());
        let news = match kind {
            LAYERS => size().map(News::Layers),
            WRITING => size().zip(size()).map(|(done, total)| News::Writing(done, total)),
            LAYER => match size() {
                Some(i) => r.layer().map(|l| News::Layer(i, l)),
                None => None,
            },
            SLICED => match size() {
                Some(left_out) => Some(News::Sliced(json(&mut r)?, left_out)),
                None => None,
            },
            FILE => return Ok(News::File(bytes)),
            FAILED => return Ok(News::Failed(String::from_utf8_lossy(&bytes).into_owned())),
            _ => None,
        };
        news.map_or_else(|| unreadable("the worker's news"), Ok)
    }
}

fn write_json(v: &impl Serialize, out: &mut Vec<u8>) -> Read<()> {
    write_bytes(&serde_json::to_vec(v).map_err(|e| e.to_string())?, out);
    Ok(())
}

fn json<T: DeserializeOwned>(r: &mut Reader) -> Read<T> {
    let Some(bytes) = r.bytes() else { return unreadable("the task's settings") };
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

fn write_stamp(s: Stamp, out: &mut Vec<u8>) {
    for v in [s.scene, s.print, s.supports] {
        write_number(v, out);
    }
}

fn stamp(r: &mut Reader) -> Option<Stamp> {
    Some(Stamp { scene: r.number()?, print: r.number()?, supports: r.number()? })
}

fn write_mesh(mesh: &Mesh, out: &mut Vec<u8>) {
    write_number(mesh.triangles.len() as u64, out);
    out.reserve(mesh.triangles.len() * 36);
    for v in mesh.triangles.iter().flatten().flatten() {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn mesh(r: &mut Reader) -> Option<Mesh> {
    let count = r.count(36)?;
    let mut triangles = Vec::with_capacity(count);
    for _ in 0..count {
        let mut t = [[0f32; 3]; 3];
        for v in t.iter_mut().flatten() {
            *v = f32::from_le_bytes(r.array()?);
        }
        triangles.push(t);
    }
    Some(Mesh::new(triangles))
}

/// A project file of `project` but its meshes, then those as they are, each with its `index` if it
/// has one: a project file hashes its meshes, which on a big model would hold the page.
fn write_project<'a>(mut project: Project, index: &dyn Fn(&Arc<Mesh>) -> Option<&'a MeshIndex>, out: &mut Vec<u8>) -> Read<()> {
    let mut meshes: Vec<Arc<Mesh>> = Vec::new();
    let mut which = Vec::with_capacity(project.models.len());
    let empty = Arc::new(Mesh::new(Vec::new()));
    for m in &mut project.models {
        let mesh = std::mem::replace(&mut m.mesh, Arc::clone(&empty));
        let at = meshes.iter().position(|k| Arc::ptr_eq(k, &mesh)).unwrap_or(meshes.len());
        if at == meshes.len() {
            meshes.push(mesh);
        }
        which.push(at);
    }
    write_bytes(&resin_io::write_project(&project).map_err(|e| e.to_string())?, out);
    for i in which {
        write_number(i as u64, out);
    }
    write_number(meshes.len() as u64, out);
    for mesh in &meshes {
        write_mesh(mesh, out);
        let mut bytes = Vec::new();
        if let Some(index) = index(mesh) {
            index.write(&mut bytes);
        }
        write_bytes(&bytes, out);
    }
    Ok(())
}

/// What [`write_project`] wrote, and its meshes with their indexes (an empty one for none, which
/// answers by a scan).
fn read_project(r: &mut Reader) -> Read<(Project, Vec<(Arc<Mesh>, Arc<MeshIndex>)>)> {
    let Some(bytes) = r.bytes() else { return unreadable("the scene") };
    let mut project = resin_io::read_project(bytes).map_err(|e| e.to_string())?;
    let which: Vec<_> = project.models.iter().map(|_| r.number()).collect();
    let mut meshes = Vec::new();
    for _ in 0..r.count(1).unwrap_or(0) {
        let (Some(m), Some(index)) = (mesh(r), r.bytes()) else { return unreadable("a mesh") };
        let index = if index.is_empty() { Some(MeshIndex::default()) } else { MeshIndex::from_bytes(index) };
        let Some(index) = index else { return unreadable("a mesh's index") };
        meshes.push((Arc::new(m), Arc::new(index)));
    }
    for (m, i) in project.models.iter_mut().zip(which) {
        let Some((mesh, _)) = i.and_then(|i| meshes.get(usize::try_from(i).ok()?)) else { return unreadable("a model's mesh") };
        m.mesh = Arc::clone(mesh);
    }
    Ok((project, meshes))
}

/// Work to do elsewhere, as [`run`] reads it.
pub struct Task;

impl Task {
    /// Slice `source`, layer `shown` first.
    pub fn slice(source: &SliceSource, shown: usize) -> Read<Vec<u8>> {
        let mut out = vec![SLICE];
        write_number(shown as u64, &mut out);
        write_stamp(source.stamp, &mut out);
        write_json(&source.settings, &mut out)?;
        write_json(&source.config, &mut out)?;
        // Only supports are routed around the models: without any, nothing asks the indexes.
        let routed = !source.scene.supports().is_empty();
        let models = source.scene.models();
        let index = |mesh: &Arc<Mesh>| models.iter().find(|m| routed && Arc::ptr_eq(&m.mesh, mesh)).map(|m| &*m.index);
        write_project(source.scene.project(), &index, &mut out)?;
        Ok(out)
    }

    /// Write `project` as a project file.
    pub fn project(project: Project) -> Read<Vec<u8>> {
        let mut out = vec![PROJECT];
        write_project(project, &|_| None, &mut out)?;
        Ok(out)
    }

    /// Write `job` as a `format` file, with the plain previews when there are none.
    pub fn write(job: &SlicedJob, previews: Option<&Previews>, format: FileFormat, options: &WriteOptions) -> Read<Vec<u8>> {
        let mut out = vec![WRITE];
        write_bytes(format.id().as_bytes(), &mut out);
        write_json(&options.version, &mut out)?;
        write_bytes(options.ctb_format.id().as_bytes(), &mut out);
        write_number(options.encryption_key.into(), &mut out);
        write_number(options.modified_minutes.into(), &mut out);
        out.push(u8::from(previews.is_some()));
        if let Some(Previews(list)) = previews {
            write_number(list.len() as u64, &mut out);
            for p in list {
                write_number(p.width.into(), &mut out);
                write_number(p.height.into(), &mut out);
                write_bytes(&p.rgb, &mut out);
            }
        }
        write_json(&job.profile, &mut out)?;
        write_json(&job.settings, &mut out)?;
        write_json(&job.stats, &mut out)?;
        write_stamp(job.stamp, &mut out);
        write_number(job.layers.len() as u64, &mut out);
        for l in &job.layers {
            write_layer(l, &mut out);
        }
        Ok(out)
    }
}

fn source(r: &mut Reader) -> Read<SliceSource> {
    let Some(stamp) = stamp(r) else { return unreadable("the slice's stamp") };
    let settings: SupportSettings = json(r)?;
    let config: PrintConfig = json(r)?;
    let (project, meshes) = read_project(r)?;
    let mut scene = Scene::default();
    let index = |mesh: &Arc<Mesh>| meshes.iter().find(|(m, _)| Arc::ptr_eq(m, mesh)).map_or_else(Arc::default, |(_, i)| Arc::clone(i));
    scene.append_indexed(project, settings.active, &index).map_err(|e| e.to_string())?;
    Ok(SliceSource { scene, settings, config, stamp })
}

fn slice(r: &mut Reader, tell: &Tell) -> Read<()> {
    let Some(shown) = r.number() else { return unreadable("the task") };
    let source = source(r)?;
    let (input, unreachable) = source.input();
    drop(source);
    let news = Arc::clone(tell);
    let progress = Progress::watched(move |step| match step {
        Step::Begin(count) => news(LAYERS, numbers(&[count])),
        Step::Layer(i, layer) => {
            let mut out = numbers(&[i]);
            write_layer(layer, &mut out);
            news(LAYER, out);
        }
        Step::Done(..) => {}
    });
    progress.want(usize::try_from(shown).unwrap_or(usize::MAX));
    let job = slice_with(&input, &progress, &Cancel::default(), &|_, work| while work() {}).map_err(|e| e.to_string())?;
    let mut out = numbers(&[unreachable]);
    write_json(&job.stats, &mut out)?;
    tell(SLICED, out);
    Ok(())
}

fn numbers(list: &[usize]) -> Vec<u8> {
    let mut out = Vec::new();
    for &n in list {
        write_number(n as u64, &mut out);
    }
    out
}

fn text<'a>(r: &mut Reader<'a>) -> Option<&'a str> {
    r.bytes().and_then(|b| std::str::from_utf8(b).ok())
}

fn previews(r: &mut Reader) -> Option<Option<Previews>> {
    if r.byte()? == 0 {
        return Some(None);
    }
    let mut list = Vec::new();
    for _ in 0..r.count(3)? {
        let mut side = || r.number().and_then(|n| u32::try_from(n).ok());
        let (width, height) = (side()?, side()?);
        list.push(Preview { width, height, rgb: r.bytes()?.to_vec() });
    }
    Some(Some(Previews(list)))
}

fn job(r: &mut Reader) -> Read<SlicedJob> {
    let (profile, settings, stats) = (json(r)?, json(r)?, json(r)?);
    let (Some(stamp), Some(count)) = (stamp(r), r.count(14)) else { return unreadable("the sliced job") };
    let mut layers = Vec::with_capacity(count);
    for _ in 0..count {
        let Some(l) = r.layer() else { return unreadable("a layer") };
        layers.push(l);
    }
    Ok(SlicedJob { layers, profile, settings, stats, stamp })
}

fn write(r: &mut Reader, tell: &Tell) -> Read<()> {
    let Some(format) = text(r).and_then(FileFormat::from_id) else { return unreadable("the file format") };
    let version = json(r)?;
    let Some(ctb_format) = text(r).and_then(CtbFormat::from_id) else { return unreadable("the CTB format") };
    let mut small = || r.number().and_then(|n| u32::try_from(n).ok());
    let (Some(encryption_key), Some(modified_minutes)) = (small(), small()) else { return unreadable("the file's options") };
    let options = WriteOptions { version, ctb_format, encryption_key, modified_minutes };
    let Some(previews) = previews(r) else { return unreadable("the previews") };
    let job = job(r)?;
    let previews = previews.unwrap_or_else(|| Previews::plain(&job, printer_file::spec(format).previews));
    let news = Arc::clone(tell);
    let progress = Progress::watched(move |step| {
        if let Step::Done(done, total) = step
            && done % (total / WRITING_STEPS).max(1) == 0
        {
            news(WRITING, numbers(&[done, total]));
        }
    });
    let file = printer_file::write(&job, &previews, format, &options, &progress, &Cancel::default()).map_err(|e| e.to_string())?;
    tell(FILE, file);
    Ok(())
}

/// Do a [`Task`]'s bytes on this thread, telling each step, then how it ended: [`News::Sliced`],
/// [`News::File`] or [`News::Failed`].
pub fn run(task: &[u8], tell: &Tell) {
    let mut r = Reader::new(task);
    let done = match r.byte() {
        Some(SLICE) => slice(&mut r, tell),
        Some(WRITE) => write(&mut r, tell),
        Some(PROJECT) => read_project(&mut r).and_then(|(project, _)| {
            tell(FILE, resin_io::write_project(&project).map_err(|e| e.to_string())?);
            Ok(())
        }),
        _ => unreadable("the task"),
    };
    if let Err(e) = done {
        tell(FAILED, e.into_bytes());
    }
}

/// Who asked for a slice elsewhere: puts its news together again.
#[derive(Clone, Debug)]
pub struct Slicing {
    profile: PrinterProfile,
    settings: PrintSettings,
    stamp: Stamp,
}

impl Slicing {
    pub fn new(source: &SliceSource) -> Slicing {
        Slicing { profile: source.config.printer.clone(), settings: source.config.settings, stamp: source.stamp }
    }

    /// Take `news` into `progress`; the slice's outcome once it is over.
    pub fn receive(&self, news: News, progress: &Progress) -> Option<Result<(SlicedJob, usize), String>> {
        match news {
            News::Layers(count) => progress.expect(count),
            News::Layer(i, layer) => progress.receive(i, layer),
            News::Sliced(stats, left_out) => {
                let job = progress.assemble(self.profile.clone(), self.settings, stats, self.stamp);
                return Some(job.map(|j| (j, left_out)).map_err(|e| e.to_string()));
            }
            News::Failed(e) => return Some(Err(e)),
            News::Writing(..) | News::File(_) => {}
        }
        None
    }
}
