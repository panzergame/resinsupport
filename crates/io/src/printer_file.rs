// The versions each kind of file comes in are UVtools' (`UVtools.Core/FileFormats/*.cs` at
// 940a9db, `AvailableVersions` and `GetAvailableVersionsForExtension`): facts about the formats,
// no UVtools code, so this file is GPL-3.0.

//! The printer files, one row per [`FileFormat`]: which ResinSupport writes and reads, the
//! previews each holds and the versions it comes in. Export goes through [`write`], so a format
//! gets written once its row has a writer, and the refusal for one that has none comes from here.

use std::path::{Path, PathBuf};

use resin_slice::{Cancel, CtbFormat, FILE_FORMATS, FileFormat, Progress, SlicedJob};

use crate::IoError;
use crate::{ctb, goo};

/// An RGB image, 8 bits a channel, row-major.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The images the printer lists a file with, in the sizes and the order of its
/// [`FormatSpec::previews`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Previews(pub Vec<Preview>);

const PLAIN_BACKGROUND: [u8; 3] = [0x30, 0x30, 0x30];
const PLAIN_SHAPE: [u8; 3] = [0xFF, 0xFF, 0xFF];

impl Previews {
    /// The job seen from above, every layer at once, in white on dark grey, in each of `sizes`:
    /// for when there is no renderer to draw the scene.
    pub fn plain(job: &SlicedJob, sizes: &[(u32, u32)]) -> Previews {
        Previews(sizes.iter().map(|&size| plain_preview(job, size)).collect())
    }
}

/// What every writer takes besides the job and its previews. Each uses the fields its format has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteOptions {
    /// The file's version, one of [`FormatSpec::versions`]; none for the format's default.
    pub version: Option<u32>,
    /// Which CTB, for [`FileFormat::CTB`]: encrypted, or plain in `version` (2 without one).
    pub ctb_format: CtbFormat,
    /// 0 writes the layers unciphered, where a format ciphers them.
    pub encryption_key: u32,
    /// Minutes since the Unix epoch: a parameter, so the same job writes the same bytes.
    pub modified_minutes: u32,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions { version: None, ctb_format: CtbFormat::default(), encryption_key: ctb::DEFAULT_KEY, modified_minutes: 0 }
    }
}

/// What a reader tells of a printer file, the same for every format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSummary {
    pub version: u32,
    pub resolution: (u32, u32),
    pub layers: usize,
    /// Each preview's width and height, in the file's order.
    pub previews: Vec<(u32, u32)>,
}

pub type WriteFn = fn(&SlicedJob, &Previews, &WriteOptions, &Progress, &Cancel) -> Result<Vec<u8>, IoError>;
pub type ReadFn = fn(&[u8]) -> Result<FileSummary, IoError>;

/// One kind of printer file.
pub struct FormatSpec {
    /// Its [`FileFormat`] id.
    pub id: &'static str,
    /// The previews' sizes, px, in the order [`Previews`] holds them.
    pub previews: &'static [(u32, u32)],
    /// The versions it comes in, as UVtools numbers them; empty for a format without versions.
    pub versions: &'static [u32],
    pub write: Option<WriteFn>,
    pub read: Option<ReadFn>,
}

const fn unwritten(id: &'static str, versions: &'static [u32]) -> FormatSpec {
    FormatSpec { id, previews: &[], versions, write: None, read: None }
}

/// UVtools' Anycubic versions by extension (`AnycubicFile.GetAvailableVersionsForExtension`).
const ANYCUBIC_1: &[u32] = &[1];
const ANYCUBIC_1_516: &[u32] = &[1, 515, 516];
const ANYCUBIC_515_516: &[u32] = &[515, 516];
const ANYCUBIC_515_517: &[u32] = &[515, 516, 517];
const ANYCUBIC_517: &[u32] = &[517];
const ANYCUBIC_518: &[u32] = &[518];
const ANYCUBIC_ALL: &[u32] = &[1, 515, 516, 517, 518];

/// Every format, sorted by id as [`FILE_FORMATS`] is (`the_table_has_every_format_once`).
const SPECS: &[FormatSpec] = &[
    // Plain v1 to v5 and encrypted v4 and v5 (`ChituboxFile`, `CTBEncryptedFile`).
    FormatSpec { id: "ctb", previews: ctb::PREVIEWS, versions: &[1, 2, 3, 4, 5], write: Some(write_ctb), read: Some(read_ctb) },
    unwritten("cws", &[]),
    unwritten("cxdlp", &[2, 3]),
    unwritten("cxdlpv4", &[]),
    unwritten("dl2p", ANYCUBIC_515_517),
    unwritten("dlp", ANYCUBIC_1_516),
    unwritten("fdg", &[2]),
    // UVtools lists every CTB version for it but writes version 4 whatever it is given.
    FormatSpec { id: "gktwo.ctb", previews: ctb::PREVIEWS, versions: &[4], write: Some(write_gktwo), read: Some(read_gktwo) },
    // V3.0 (`GooFile`) and V5.0 to V5.2 (`GooV5File`).
    FormatSpec { id: "goo", previews: goo::PREVIEWS, versions: &[30, 50, 51, 52], write: Some(write_goo), read: Some(read_goo) },
    unwritten("jxs", &[]),
    unwritten("lgs", &[]),
    unwritten("lgs120", &[]),
    unwritten("lgs30", &[]),
    unwritten("lgs4k", &[]),
    unwritten("m5sp", ANYCUBIC_518),
    unwritten("n4", &[3]),
    unwritten("n7", &[3]),
    unwritten("nanodlp", &[1, 2]),
    unwritten("osf", &[4]),
    FormatSpec { id: "photon", previews: ctb::PREVIEWS, versions: &[1, 2], write: Some(write_photon), read: Some(read_photon) },
    unwritten("phz", &[2]),
    unwritten("pm3", ANYCUBIC_515_516),
    unwritten("pm3m", ANYCUBIC_515_516),
    unwritten("pm3n", ANYCUBIC_517),
    unwritten("pm3r", ANYCUBIC_515_517),
    unwritten("pm4n", ANYCUBIC_ALL),
    unwritten("pm4u", &[]),
    unwritten("pm5", ANYCUBIC_517),
    unwritten("pm5s", ANYCUBIC_518),
    unwritten("pm7", &[]),
    unwritten("pm7m", &[]),
    unwritten("pmsq", ANYCUBIC_1_516),
    unwritten("pmx2", ANYCUBIC_515_517),
    unwritten("pp1", &[]),
    unwritten("pp1m", &[]),
    unwritten("pw0", ANYCUBIC_1),
    unwritten("pwma", ANYCUBIC_515_516),
    unwritten("pwmb", ANYCUBIC_515_517),
    unwritten("pwmo", ANYCUBIC_1_516),
    unwritten("pwms", ANYCUBIC_1_516),
    unwritten("pwmx", ANYCUBIC_1_516),
    unwritten("pws", ANYCUBIC_1),
    unwritten("pwsz", &[]),
    unwritten("pwx", ANYCUBIC_1),
    unwritten("px6s", ANYCUBIC_517),
    unwritten("qdt", &[]),
    unwritten("rgb.cws", &[]),
    unwritten("sl1", &[]),
    unwritten("svgx", &[]),
    unwritten("xml.cws", &[]),
    unwritten("zcode", &[]),
    unwritten("zcodex", &[]),
    unwritten("zip", &[]),
];

const NONE: FormatSpec = unwritten("", &[]);

/// `format`'s row.
pub fn spec(format: FileFormat) -> &'static FormatSpec {
    SPECS.iter().find(|s| s.id == format.id()).unwrap_or(&NONE)
}

/// Whether ResinSupport writes `format`.
pub fn is_written(format: FileFormat) -> bool {
    spec(format).write.is_some()
}

/// The format `path`'s name ends in, case aside: the longest that fits, so `plate.gktwo.ctb` is
/// GKtwo's and `plate.ctb` plain CTB's. None for a name that is only the extension.
pub fn format_of_path(path: &Path) -> Option<FileFormat> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    FILE_FORMATS
        .iter()
        .filter(|id| name.strip_suffix(**id).and_then(|stem| stem.strip_suffix('.')).is_some_and(|stem| !stem.is_empty()))
        .max_by_key(|id| id.len())
        .and_then(|id| FileFormat::from_id(id))
}

/// `path`, with `format`'s extension added unless its name already ends in it: file dialogs
/// leave the extension to the name typed.
pub fn with_extension(path: PathBuf, format: FileFormat) -> PathBuf {
    if format_of_path(&path) == Some(format) {
        return path;
    }
    let mut s = path.into_os_string();
    s.push(".");
    s.push(format.id());
    s.into()
}

/// `job` as a `format` file, counting the layers written in `progress` and stopping with
/// [`IoError::Cancelled`] once `cancel` is set.
pub fn write(
    job: &SlicedJob,
    previews: &Previews,
    format: FileFormat,
    opts: &WriteOptions,
    progress: &Progress,
    cancel: &Cancel,
) -> Result<Vec<u8>, IoError> {
    let spec = spec(format);
    let write = spec.write.ok_or_else(|| IoError::Format(format!("ResinSupport cannot write {} files yet", format.name())))?;
    if let Some(v) = opts.version
        && !spec.versions.contains(&v)
    {
        return Err(IoError::Format(format!("{} files have no version {v}", format.name())));
    }
    write(job, previews, opts, progress, cancel)
}

/// Read a `format` file, as hostile input.
pub fn read(bytes: &[u8], format: FileFormat) -> Result<FileSummary, IoError> {
    let read = spec(format).read.ok_or_else(|| IoError::Format(format!("ResinSupport cannot read {} files yet", format.name())))?;
    read(bytes)
}

fn not_written(format: &str, v: u32) -> IoError {
    IoError::Format(format!("{format} version {v} is not written"))
}

/// Encrypted CTB is version 5; plain CTB its version, 2 without one. Version 1 has no print
/// parameters, and is not written.
fn write_ctb(job: &SlicedJob, previews: &Previews, opts: &WriteOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let version = match (opts.ctb_format, opts.version) {
        (CtbFormat::Encrypted, None | Some(ctb::ENCRYPTED_VERSION)) => ctb::ENCRYPTED_VERSION,
        (CtbFormat::Encrypted, Some(v)) => return Err(not_written("encrypted CTB", v)),
        (CtbFormat::V2, None) => ctb::VERSION,
        (CtbFormat::V2, Some(v @ 2..=5)) => v,
        (CtbFormat::V2, Some(v)) => return Err(not_written("plain CTB", v)),
    };
    let ctb_opts = ctb::CtbOptions { format: opts.ctb_format, version, encryption_key: opts.encryption_key, modified_minutes: opts.modified_minutes };
    ctb::write_ctb_with(job, previews, &ctb_opts, progress, cancel)
}

/// GKtwo's CTB is version 4.
fn write_gktwo(job: &SlicedJob, previews: &Previews, opts: &WriteOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let ctb_opts = ctb::CtbOptions {
        format: CtbFormat::V2,
        version: ctb::GKTWO_VERSION,
        encryption_key: opts.encryption_key,
        modified_minutes: opts.modified_minutes,
    };
    ctb::write_plain(job, previews, &ctb_opts, ctb::Plain::GkTwo, progress, cancel)
}

/// CBDDLP version 2, the one with print parameters.
fn write_photon(job: &SlicedJob, previews: &Previews, opts: &WriteOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    match opts.version {
        None | Some(ctb::CBDDLP_VERSION) => ctb::write_cbddlp(job, previews, progress, cancel),
        Some(v) => Err(not_written("CBDDLP", v)),
    }
}

/// GOO V3.0 without a version, as UVtools writes it then (`GooFile`); V5 in two panels.
fn write_goo(job: &SlicedJob, previews: &Previews, opts: &WriteOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let goo_opts = goo::GooOptions { version: opts.version.unwrap_or(30), created_minutes: opts.modified_minutes, ..goo::GooOptions::default() };
    goo::write_goo(job, previews, &goo_opts, progress, cancel)
}

fn read_goo(bytes: &[u8]) -> Result<FileSummary, IoError> {
    let f = goo::read_goo(bytes)?;
    Ok(FileSummary {
        version: f.version(),
        resolution: (f.header.resolution_x.into(), f.header.resolution_y.into()),
        layers: f.layers.len(),
        previews: [&f.small_preview, &f.big_preview].iter().map(|p| (p.width, p.height)).collect(),
    })
}

/// `bytes` read as CTB of any kind, refused unless their magic is one of `magics`.
fn read_chitubox(bytes: &[u8], magics: &[u32], what: &str) -> Result<FileSummary, IoError> {
    let f = ctb::read_ctb(bytes)?;
    if !magics.contains(&f.header.magic) {
        return Err(IoError::Format(format!("not a {what} file")));
    }
    Ok(FileSummary {
        version: f.header.version,
        resolution: (f.header.resolution_x, f.header.resolution_y),
        layers: f.layers.len(),
        previews: [&f.large_preview, &f.small_preview].into_iter().flatten().map(|p| (p.width, p.height)).collect(),
    })
}

fn read_ctb(bytes: &[u8]) -> Result<FileSummary, IoError> {
    read_chitubox(bytes, &[ctb::MAGIC, ctb::MAGIC_V4, ctb::ENCRYPTED_MAGIC], "CTB")
}

fn read_gktwo(bytes: &[u8]) -> Result<FileSummary, IoError> {
    read_chitubox(bytes, &[ctb::MAGIC_GKTWO], "GKtwo CTB")
}

fn read_photon(bytes: &[u8]) -> Result<FileSummary, IoError> {
    read_chitubox(bytes, &[ctb::MAGIC_CBDDLP], "CBDDLP")
}

/// The screen fitted into `size`, centred, with every pixel any layer lights in white.
fn plain_preview(job: &SlicedJob, (pw, ph): (u32, u32)) -> Preview {
    let mut rgb: Vec<u8> = PLAIN_BACKGROUND.iter().copied().cycle().take(pw as usize * ph as usize * 3).collect();
    let (w, h) = (u64::from(job.profile.resolution_x), u64::from(job.profile.resolution_y));
    if w == 0 || h == 0 || pw == 0 || ph == 0 {
        return Preview { width: pw, height: ph, rgb };
    }
    let s = (f64::from(pw) / w as f64).min(f64::from(ph) / h as f64);
    let iw = ((w as f64 * s).round() as u32).clamp(1, pw);
    let ih = ((h as f64 * s).round() as u32).clamp(1, ph);
    let (x0, y0) = ((pw - iw) / 2, (ph - ih) / 2);
    let mut lit = vec![false; iw as usize * ih as usize];
    for layer in &job.layers {
        let mut at = 0u64;
        for r in &layer.runs {
            let (mut from, to) = (at, at.saturating_add(r.len).min(w * h));
            at = to;
            if r.grey == 0 {
                continue;
            }
            while from < to {
                let row = from / w;
                let end = to.min((row + 1) * w);
                let cy = ((row as f64 * s) as u32).min(ih - 1);
                let cx0 = (((from - row * w) as f64 * s) as u32).min(iw - 1);
                let cx1 = (((end - row * w) as f64 * s).ceil() as u32).clamp(cx0 + 1, iw);
                let base = cy as usize * iw as usize;
                if let Some(cells) = lit.get_mut(base + cx0 as usize..base + cx1 as usize) {
                    cells.fill(true);
                }
                from = end;
            }
        }
    }
    for (i, _) in lit.iter().enumerate().filter(|(_, l)| **l) {
        let (cx, cy) = (i as u32 % iw, i as u32 / iw);
        let at = ((y0 + cy) as usize * pw as usize + (x0 + cx) as usize) * 3;
        if let Some(px) = rgb.get_mut(at..at + 3) {
            px.copy_from_slice(&PLAIN_SHAPE);
        }
    }
    Preview { width: pw, height: ph, rgb }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resin_slice::{Layer, PrintSettings, PrinterProfile, Run, Stamp};

    fn tiny() -> SlicedJob {
        let profile = PrinterProfile { resolution_x: 16, resolution_y: 8, display_x: 16.0, display_y: 8.0, ..PrinterProfile::default() };
        let runs = vec![Run { len: 40, grey: 0 }, Run { len: 8, grey: 255 }, Run { len: 80, grey: 0 }];
        let layers = (1..=3).map(|i| Layer { runs: runs.clone(), z: i as f32 * 0.05, exposure: 2.0, light_off: 1.0, lit: 8 }).collect();
        SlicedJob { layers, profile, settings: PrintSettings::default(), stats: Default::default(), stamp: Stamp::default() }
    }

    fn format(id: &str) -> FileFormat {
        FileFormat::from_id(id).unwrap()
    }

    #[test]
    fn the_table_has_every_format_once() {
        assert_eq!(SPECS.iter().map(|s| s.id).collect::<Vec<_>>(), FILE_FORMATS);
        for s in SPECS {
            assert_eq!(s.write.is_some(), s.read.is_some(), "{}: a writer has its reader beside it", s.id);
            assert_eq!(s.write.is_some(), !s.previews.is_empty(), "{}: a written format says its previews", s.id);
        }
    }

    #[test]
    fn a_path_names_the_longest_format_it_ends_in() {
        let of = |p: &str| format_of_path(Path::new(p)).map(FileFormat::id);
        assert_eq!(of("dir/plate.ctb"), Some("ctb"));
        assert_eq!(of("plate.CTB"), Some("ctb"));
        assert_eq!(of("plate.gktwo.ctb"), Some("gktwo.ctb"));
        assert_eq!(of("plate.v2.ctb"), Some("ctb"));
        assert_eq!(of("plate.RGB.cws"), Some("rgb.cws"));
        assert_eq!(of("plate.cws"), Some("cws"));
        assert_eq!(of("plate.pm3"), Some("pm3"));
        assert_eq!(of("plate.pm3m"), Some("pm3m"));
        assert_eq!(of("platectb"), None);
        assert_eq!(of(".ctb"), None, "only an extension");
        assert_eq!(of("plate.stl"), None);
        assert_eq!(of("gktwo.ctb"), Some("ctb"), "a stem is not the extension");
    }

    #[test]
    fn the_extension_is_added_unless_it_is_there() {
        let with = |p: &str, f: &str| with_extension(PathBuf::from(p), format(f));
        assert_eq!(with("plate", "ctb"), PathBuf::from("plate.ctb"));
        assert_eq!(with("plate.CTB", "ctb"), PathBuf::from("plate.CTB"));
        assert_eq!(with("/a/plate.stl", "ctb"), PathBuf::from("/a/plate.stl.ctb"));
        assert_eq!(with("plate.ctb", "gktwo.ctb"), PathBuf::from("plate.ctb.gktwo.ctb"));
        assert_eq!(with("plate.gktwo.ctb", "ctb"), PathBuf::from("plate.gktwo.ctb.ctb"));
        assert_eq!(with("plate.v1", "goo"), PathBuf::from("plate.v1.goo"));
    }

    #[test]
    fn export_goes_through_the_table() {
        let job = tiny();
        let previews = Previews::plain(&job, spec(FileFormat::CTB).previews);
        let (progress, cancel) = (Progress::default(), Cancel::default());
        for (ctb_format, version) in [(CtbFormat::V2, 2), (CtbFormat::Encrypted, 5)] {
            let opts = WriteOptions { ctb_format, ..WriteOptions::default() };
            let bytes = write(&job, &previews, FileFormat::CTB, &opts, &progress, &cancel).unwrap();
            let summary = read(&bytes, FileFormat::CTB).unwrap();
            assert_eq!(summary, FileSummary { version, resolution: (16, 8), layers: 3, previews: ctb::PREVIEWS.to_vec() });
        }
        for (id, version) in [("gktwo.ctb", 4), ("photon", 2)] {
            let bytes = write(&job, &previews, format(id), &WriteOptions::default(), &progress, &cancel).unwrap();
            assert_eq!(read(&bytes, format(id)).unwrap().version, version, "{id}");
            assert!(read(&bytes, FileFormat::CTB).is_err(), "{id} is not plain CTB");
        }
        for (ctb_format, version, written) in [(CtbFormat::V2, Some(3), 3), (CtbFormat::V2, Some(5), 5), (CtbFormat::Encrypted, Some(5), 5)] {
            let opts = WriteOptions { ctb_format, version, ..WriteOptions::default() };
            let bytes = write(&job, &previews, FileFormat::CTB, &opts, &progress, &cancel).unwrap();
            assert_eq!(read(&bytes, FileFormat::CTB).unwrap().version, written);
        }
        for (id, ctb_format, version) in [("ctb", CtbFormat::V2, 1), ("ctb", CtbFormat::Encrypted, 4), ("photon", CtbFormat::V2, 1)] {
            let opts = WriteOptions { ctb_format, version: Some(version), ..WriteOptions::default() };
            assert!(
                matches!(write(&job, &previews, format(id), &opts, &progress, &cancel), Err(IoError::Format(_))),
                "{id} v{version} is not written"
            );
        }
        let opts = WriteOptions::default();
        assert!(matches!(write(&job, &previews, format("cxdlp"), &opts, &progress, &cancel), Err(IoError::Format(_))), "no writer yet");
        assert!(matches!(read(&[0; 64], format("cxdlp")), Err(IoError::Format(_))), "no reader yet");
        let unknown = WriteOptions { version: Some(6), ..opts };
        assert!(matches!(write(&job, &previews, FileFormat::CTB, &unknown, &progress, &cancel), Err(IoError::Format(_))), "CTB has no v6");
        let one = Previews(previews.0[..1].to_vec());
        assert!(matches!(write(&job, &one, FileFormat::CTB, &opts, &progress, &cancel), Err(IoError::Format(_))), "a preview short");
    }
}
