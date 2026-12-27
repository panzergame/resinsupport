// The layer RLE (`LayerEncoder`, `LayerDecoder`), the layer cipher (`xor_cypher`) and the preview
// encoding (`PreviewImage::to_bytes`, `from_bytes`) are ported from mslicer (GPL-3.0),
// `format/ctb_format/src/shared/encoding.rs` and `shared/preview.rs` at 355aca2
// (https://github.com/connorslade/mslicer); see ATTRIBUTION.md. The v2 layout below was written
// from the field definitions in UVtools `UVtools.Core/FileFormats/ChituboxFile.cs` at c2d984c
// (`Header`, `PrintParameters`, `SlicerInfo`, `Preview`, `LayerDef`, `OnBeforeEncode`,
// `EncodeInternally`): facts about the format, no UVtools code, so this file is GPL-3.0.

//! Chitubox `.ctb` files: plain version 2 here, the encrypted version 5 that an Elegoo Saturn 2
//! reads in [`encrypted`], which shares the layer encoding, the cipher and the previews.
//!
//! All numbers are little-endian, `f32` is IEEE 754 and offsets are `u32` from the file's start.
//! The sections follow one another in this order: header, large preview, small preview, print
//! parameters, slicer info and the machine name, layer table, layer data. A layer is its runs of
//! grey, 7 bits kept, run-length encoded and then XORed with a key stream unless the key is 0.
//!
//! [`read_ctb`] reads both, telling them apart by their magic, and treats its bytes as hostile: every offset is checked against the file, counts are
//! capped before anything is allocated, and nothing panics.

pub use resin_slice::CtbFormat;
use resin_slice::{Cancel, PrintSettings, Progress, Run, SlicedJob, Travel};

use crate::IoError;
pub use crate::printer_file::{Preview, Previews};

mod chitubox;
mod encrypted;
pub use chitubox::{CBDDLP_VERSION, GKTWO_VERSION, LAYER_DEF_EX_SIZE, MAGIC_CBDDLP, MAGIC_GKTWO, MAGIC_V4, PRINT_PARAMS_V4_SIZE, PrintParamsV4};
pub(crate) use chitubox::{Plain, write_cbddlp, write_plain};
pub use encrypted::{MAGIC as ENCRYPTED_MAGIC, UNSET_KEY as ENCRYPTED_UNSET_KEY, VERSION as ENCRYPTED_VERSION};

pub const MAGIC: u32 = 0x12FD_0086;
pub const VERSION: u32 = 2;
pub const HEADER_SIZE: usize = 112;
pub const PREVIEW_HEADER_SIZE: usize = 32;
pub const PRINT_PARAMS_SIZE: usize = 60;
/// Without the machine name that follows it.
pub const SLICER_INFO_SIZE: usize = 76;
pub const LAYER_DEF_SIZE: usize = 36;
/// The preview sizes Chitubox writes (UVtools `ThumbnailsOriginalSize`).
pub const LARGE_PREVIEW: (u32, u32) = (400, 300);
pub const SMALL_PREVIEW: (u32, u32) = (200, 125);
/// The previews a CTB file holds, in [`Previews`]' order.
pub const PREVIEWS: &[(u32, u32)] = &[LARGE_PREVIEW, SMALL_PREVIEW];
/// mslicer's key: any nonzero one works, a fixed one keeps the output reproducible.
pub const DEFAULT_KEY: u32 = 0x67;
/// The file name extension.
pub const EXTENSION: &str = "ctb";

const PAGE: u64 = 1 << 32;
const MAX_RUN: u64 = 0x0FFF_FFFF;
const MAX_PREVIEW_RUN: u32 = 0xFFF;
const PREVIEW_REPEAT: u16 = 0x20;
/// UVtools' default, Chitubox 1.9.0.
const SOFTWARE_VERSION: u32 = 0x0109_0000;
/// Written in the print parameters' last word by v2 files (UVtools `OnBeforeEncode`).
const V2_MARKER: u32 = 0x1234;
const AA_FLAG_OFF: u8 = 0x07;
const AA_FLAG_ON: u8 = 0x0F;
const MAX_LAYERS: u32 = 1_000_000;
const MAX_RESOLUTION: u32 = 32_768;
const MAX_PREVIEW_PIXELS: u64 = 1024 * 1024;
const MAX_NAME_BYTES: u32 = 1024;

/// What [`write_ctb`] needs besides the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtbOptions {
    pub format: CtbFormat,
    /// A plain CTB's version, 2 to 5; the encrypted one is always 5.
    pub version: u32,
    /// 0 writes the layers unciphered.
    pub encryption_key: u32,
    /// Minutes since the Unix epoch: a parameter, so the same job writes the same bytes.
    pub modified_minutes: u32,
}

impl Default for CtbOptions {
    fn default() -> Self {
        CtbOptions { format: CtbFormat::default(), version: VERSION, encryption_key: DEFAULT_KEY, modified_minutes: 0 }
    }
}

/// The large and the small preview, as [`PREVIEWS`] orders them.
fn large_and_small(previews: &Previews) -> Result<(&Preview, &Preview), IoError> {
    match previews.0.as_slice() {
        [large, small, ..] => Ok((large, small)),
        _ => Err(IoError::Format("a CTB file needs a large and a small preview".into())),
    }
}

/// The file header, at offset 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Header {
    pub magic: u32,
    pub version: u32,
    /// The screen's width and depth and the build height, mm.
    pub bed: [f32; 3],
    /// The last layer's top, mm.
    pub total_height: f32,
    pub layer_height: f32,
    /// Seconds.
    pub exposure: f32,
    pub bottom_exposure: f32,
    pub light_off_delay: f32,
    pub bottom_layers: u32,
    pub resolution_x: u32,
    pub resolution_y: u32,
    pub large_preview_offset: u32,
    pub layer_table_offset: u32,
    pub layer_count: u32,
    pub small_preview_offset: u32,
    /// Seconds.
    pub print_time: u32,
    /// 0 normal, 1 the screen mirrored along X.
    pub projector_type: u32,
    pub print_params_offset: u32,
    pub print_params_size: u32,
    /// Always 1 in a CTB: the real level is in the slicer info.
    pub aa_level: u32,
    pub light_pwm: u16,
    pub bottom_light_pwm: u16,
    pub encryption_key: u32,
    pub slicer_info_offset: u32,
    pub slicer_info_size: u32,
}

/// Heights in mm, speeds in mm/min, times in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PrintParams {
    pub bottom_lift_height: f32,
    pub bottom_lift_speed: f32,
    pub lift_height: f32,
    pub lift_speed: f32,
    pub retract_speed: f32,
    pub volume_ml: f32,
    pub weight_g: f32,
    pub cost: f32,
    pub bottom_light_off_delay: f32,
    pub light_off_delay: f32,
    pub bottom_layer_count: u32,
    /// [`V2_MARKER`] in a v2 file.
    pub marker: u32,
}

/// The slicer info. The second phases, the rests and the print parameters v4's offset are v4's;
/// v2 and v3 leave them 0. Heights in mm, speeds in mm/min, times in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlicerInfo {
    pub bottom_lift_height_2: f32,
    pub bottom_lift_speed_2: f32,
    pub lift_height_2: f32,
    pub lift_speed_2: f32,
    pub retract_height_2: f32,
    pub retract_speed_2: f32,
    pub rest_after_lift: f32,
    pub machine_name_offset: u32,
    pub machine_name_size: u32,
    pub aa_flag: u8,
    pub per_layer_settings: u8,
    pub modified_minutes: u32,
    pub aa_level: u32,
    pub software_version: u32,
    /// The wait before each exposure.
    pub rest_after_retract: f32,
    pub rest_after_lift_2: f32,
    pub transition_layers: u32,
    pub print_params_v4_offset: u32,
}

/// One entry of the layer table.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerDef {
    /// The layer's top, mm.
    pub z: f32,
    pub exposure: f32,
    pub light_off: f32,
    /// Within page `page` of 4 GiB.
    pub data_offset: u32,
    pub data_size: u32,
    pub page: u32,
    pub table_size: u32,
}

/// A lift and retract as a file holds them: up `lift_height` in all, the first
/// `lift_height - lift_height_2` at `lift_speed` and the last `lift_height_2` at `lift_speed_2`;
/// back down the whole lift at `retract_speed`, the last `retract_height_2` of it at
/// `retract_speed_2`. Heights in mm, speeds in mm/min. v2 has only the first phases. UVtools 7.1.2
/// writes the encrypted format's fields so (`set-properties`, then the settings decrypted).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Phases {
    pub lift_height: f32,
    pub lift_speed: f32,
    pub lift_height_2: f32,
    pub lift_speed_2: f32,
    pub retract_speed: f32,
    pub retract_height_2: f32,
    pub retract_speed_2: f32,
}

impl Phases {
    /// `t`'s slow lift then fast, fast retract then slow; a phase that does not move leaves the
    /// other as the first, so no reader sees a first phase of 0 mm.
    pub fn from_travel(t: &Travel) -> Phases {
        let (lift_height, lift_speed, lift_height_2, lift_speed_2) = if t.lift_distance_slow > 0.0 {
            (t.lift_distance(), t.lift_speed_slow, t.lift_distance_fast, t.lift_speed_fast)
        } else {
            (t.lift_distance_fast, t.lift_speed_fast, 0.0, 0.0)
        };
        // The allowance takes a slow retract typed as the whole lift for the whole of it.
        let (retract_speed, retract_height_2, retract_speed_2) = if t.retract_distance_fast() > 1e-9 {
            (t.retract_speed_fast, t.retract_distance_slow, t.retract_speed_slow)
        } else {
            (t.retract_speed_slow, 0.0, 0.0)
        };
        Phases {
            lift_height: lift_height as f32,
            lift_speed: lift_speed as f32,
            lift_height_2: lift_height_2 as f32,
            lift_speed_2: lift_speed_2 as f32,
            retract_speed: retract_speed as f32,
            retract_height_2: retract_height_2 as f32,
            retract_speed_2: retract_speed_2 as f32,
        }
    }
}

/// A layer as read back: where it is, how it is exposed and moved, and its runs, neighbours of
/// one grey merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CtbLayer {
    pub z: f32,
    pub exposure: f32,
    /// The wait before the exposure: v2's light-off delay, the encrypted format's rest after the
    /// retract.
    pub light_off: f32,
    /// None (all 0) in v2, whose layers move as the print parameters say.
    pub phases: Phases,
    pub runs: Vec<Run>,
}

/// A whole file as read back. An encrypted file's settings are spread over the v2 sections that
/// hold the same fields; the offsets and sizes v2 alone has are 0, and `params` holds its first
/// phases.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CtbFile {
    pub format: CtbFormat,
    pub header: Header,
    pub params: PrintParams,
    pub slicer: SlicerInfo,
    /// v4 and v5's second print parameters.
    pub params_v4: Option<PrintParamsV4>,
    pub bottom_phases: Phases,
    pub phases: Phases,
    /// Seconds: the encrypted format's waits before each exposure, 0 in v2.
    pub bottom_rest_after_retract: f32,
    pub rest_after_retract: f32,
    pub machine_name: String,
    pub large_preview: Option<Preview>,
    pub small_preview: Option<Preview>,
    pub layers: Vec<CtbLayer>,
}

/// Now, in minutes since the Unix epoch, for [`CtbOptions::modified_minutes`].
pub fn minutes_now() -> u32 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| u32::try_from(d.as_secs() / 60).unwrap_or(u32::MAX))
}

/// Whether `path` names a CTB file.
pub fn is_ctb_path(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// v2 lifts in one phase: the whole lift at the speed that peels the layer off, as UVtools
/// writes v2, unless the slow phase has no distance.
fn v2_lift_speed(t: &Travel) -> f64 {
    if t.lift_distance_slow > 0.0 { t.lift_speed_slow } else { t.lift_speed_fast }
}

/// v2 retracts in one phase, with one speed for every layer: the first phase's, as UVtools
/// writes v2, unless the slow phase is the whole retract.
fn v2_retract_speed(t: &Travel) -> f64 {
    // The allowance takes a slow retract typed as the whole lift for the whole of it.
    if t.retract_distance_fast() > 1e-9 { t.retract_speed_fast } else { t.retract_speed_slow }
}

/// `job` as a CTB file in `opts.format`.
pub fn write_ctb(job: &SlicedJob, previews: &Previews, opts: &CtbOptions) -> Result<Vec<u8>, IoError> {
    write_ctb_with(job, previews, opts, &Progress::default(), &Cancel::default())
}

/// [`write_ctb`], counting the layers written in `progress` and stopping with
/// [`IoError::Cancelled`] once `cancel` is set.
pub fn write_ctb_with(job: &SlicedJob, previews: &Previews, opts: &CtbOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    match (opts.format, opts.version) {
        (CtbFormat::Encrypted, _) => encrypted::write(job, previews, opts, progress, cancel),
        (CtbFormat::V2, VERSION) => write_v2(job, previews, opts, progress, cancel),
        (CtbFormat::V2, v) => write_plain(job, previews, opts, Plain::Ctb(v), progress, cancel),
    }
}

/// The anti-aliasing level a file says. The greys carry the anti-aliasing; the level only tells
/// readers there is some. Exact coverage has no sub-sample count, so it says 8 as UVtools does for
/// PrusaSlicer's greys (`UVtools.Core/FileFormats/SL1File.cs` at `5fdcc53`, `AntiAliasing`), and a
/// gamma of 0 leaves no grey to tell of.
pub(crate) fn aa_level(s: &PrintSettings) -> u32 {
    if s.slicing.gamma <= 0.0 {
        1
    } else if s.slicing.exact {
        8
    } else {
        u32::from(s.slicing.anti_aliasing.max(1))
    }
}

fn aa_flag(aa_level: u32) -> u8 {
    if aa_level == 1 { AA_FLAG_OFF } else { AA_FLAG_ON }
}

fn write_v2(job: &SlicedJob, previews: &Previews, opts: &CtbOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let (p, s) = (&job.profile, &job.settings);
    let count = u32::try_from(job.layers.len()).map_err(|_| IoError::TooLarge("too many layers".into()))?;
    if count == 0 {
        return Err(IoError::Format("the job has no layers".into()));
    }
    let pixels = u64::from(p.resolution_x) * u64::from(p.resolution_y);
    let (large_preview, small_preview) = large_and_small(previews)?;
    let large = encode_preview(large_preview)?;
    let small = encode_preview(small_preview)?;
    let name = p.name.as_bytes();

    let large_at = HEADER_SIZE as u64;
    let small_at = large_at + (PREVIEW_HEADER_SIZE + large.len()) as u64;
    let params_at = small_at + (PREVIEW_HEADER_SIZE + small.len()) as u64;
    let slicer_at = params_at + PRINT_PARAMS_SIZE as u64;
    let name_at = slicer_at + SLICER_INFO_SIZE as u64;
    let table_at = name_at + name.len() as u64;
    let data_at = table_at + LAYER_DEF_SIZE as u64 * u64::from(count);
    // Only the layer data may pass 4 GiB, through its page number.
    let below_4g = |v: u64| u32::try_from(v).map_err(|_| IoError::TooLarge("the previews, settings and layer table pass 4 GiB".into()));
    below_4g(data_at)?;

    let header = Header {
        magic: MAGIC,
        version: VERSION,
        large_preview_offset: below_4g(large_at)?,
        layer_table_offset: below_4g(table_at)?,
        small_preview_offset: below_4g(small_at)?,
        print_params_offset: below_4g(params_at)?,
        encryption_key: opts.encryption_key,
        slicer_info_offset: below_4g(slicer_at)?,
        slicer_info_size: SLICER_INFO_SIZE as u32,
        ..Header::of(job, count)
    };
    let params = PrintParams { marker: V2_MARKER, ..PrintParams::one_phase(job) };
    let aa_level = aa_level(s);
    let slicer = SlicerInfo {
        machine_name_offset: below_4g(name_at)?,
        machine_name_size: below_4g(name.len() as u64)?,
        aa_flag: aa_flag(aa_level),
        // Per-layer settings disallowed.
        per_layer_settings: 0,
        modified_minutes: opts.modified_minutes,
        aa_level,
        software_version: SOFTWARE_VERSION,
        transition_layers: s.layers.transition_count,
        ..SlicerInfo::default()
    };

    let mut out = Vec::with_capacity(data_at as usize);
    header.write(&mut out);
    write_preview(&mut out, large_preview, &large);
    write_preview(&mut out, small_preview, &small);
    params.write(&mut out);
    slicer.write(&mut out);
    out.extend_from_slice(name);
    let table = out.len();
    out.resize(table + LAYER_DEF_SIZE * job.layers.len(), 0);

    progress.begin(job.layers.len());
    let mut entry = Vec::with_capacity(LAYER_DEF_SIZE);
    for (i, layer) in (0u32..).zip(&job.layers) {
        if cancel.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        let mut data = encode_layer(&layer.runs, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        crypt(&mut data, opts.encryption_key, i);
        let at = out.len() as u64;
        let def = LayerDef {
            z: layer.z,
            exposure: layer.exposure,
            light_off: layer.light_off,
            data_offset: (at % PAGE) as u32,
            data_size: u32::try_from(data.len()).map_err(|_| IoError::TooLarge(format!("layer {i} is over 4 GiB")))?,
            page: u32::try_from(at / PAGE).map_err(|_| IoError::TooLarge("the file is too large".into()))?,
            table_size: LAYER_DEF_SIZE as u32,
        };
        entry.clear();
        def.write(&mut entry);
        let slot = table + i as usize * LAYER_DEF_SIZE;
        if let Some(dst) = out.get_mut(slot..slot + LAYER_DEF_SIZE) {
            dst.copy_from_slice(&entry);
        }
        out.extend_from_slice(&data);
        progress.advance();
    }
    Ok(out)
}

/// A file's screen and layer count are in range: every reader's first check.
fn check_size(rx: u32, ry: u32, layer_count: u32) -> Result<(), IoError> {
    if !(1..=MAX_RESOLUTION).contains(&rx) || !(1..=MAX_RESOLUTION).contains(&ry) {
        return Err(IoError::Format(format!("bad screen resolution {rx} × {ry}")));
    }
    if layer_count > MAX_LAYERS {
        return Err(IoError::TooLarge(format!("{layer_count} layers")));
    }
    Ok(())
}

/// The slicer info and the machine name as stored; none at offset 0.
fn read_slicer(bytes: &[u8], header: &Header) -> Result<(SlicerInfo, String), IoError> {
    if header.slicer_info_offset == 0 {
        return Ok((SlicerInfo::default(), String::new()));
    }
    if (header.slicer_info_size as usize) < SLICER_INFO_SIZE {
        return Err(IoError::Format("the slicer info is too short".into()));
    }
    let slicer = SlicerInfo::read(&mut Reader::at(bytes, header.slicer_info_offset.into(), SLICER_INFO_SIZE)?)?;
    if slicer.machine_name_size > MAX_NAME_BYTES {
        return Err(IoError::TooLarge("the machine name".into()));
    }
    let name = section(bytes, slicer.machine_name_offset.into(), slicer.machine_name_size.into())?;
    Ok((slicer, String::from_utf8_lossy(name).into_owned()))
}

/// Read a CTB file: plain v2 to v5, GKtwo's, encrypted, or CBDDLP (`.photon`), told apart by
/// their magic and version.
pub fn read_ctb(bytes: &[u8]) -> Result<CtbFile, IoError> {
    if Reader::at(bytes, 0, 4)?.u32()? == ENCRYPTED_MAGIC {
        return encrypted::read(bytes);
    }
    let header = Header::read(&mut Reader::at(bytes, 0, HEADER_SIZE)?)?;
    match (header.magic, header.version) {
        (MAGIC, VERSION) => {}
        (MAGIC | MAGIC_V4 | MAGIC_GKTWO, 3..=5) => return chitubox::read_plain(bytes, header),
        (MAGIC_CBDDLP, _) => return chitubox::read_cbddlp(bytes, header),
        (MAGIC | MAGIC_V4 | MAGIC_GKTWO, v) => return Err(IoError::Format(format!("CTB version {v} is not supported"))),
        _ => return Err(IoError::Format("not a CTB file".into())),
    }
    let (rx, ry) = header.check()?;
    let count = header.layer_count as usize;
    let params = PrintParams::read(&mut Reader::at(bytes, header.print_params_offset.into(), PRINT_PARAMS_SIZE)?)?;
    let (slicer, machine_name) = read_slicer(bytes, &header)?;
    let large_preview = read_preview(bytes, header.large_preview_offset)?;
    let small_preview = read_preview(bytes, header.small_preview_offset)?;

    let mut table = Reader::at(bytes, header.layer_table_offset.into(), LAYER_DEF_SIZE * count)?;
    let pixels = u64::from(rx) * u64::from(ry);
    let mut layers = Vec::with_capacity(count);
    // v2 files never share a layer's data, and entries that did could make a small file decode
    // the same block over and over: the data read may not add up to more than the file.
    let mut read = 0u64;
    for i in 0..header.layer_count {
        let def = LayerDef::read(&mut table)?;
        let at = u64::from(def.page) * PAGE + u64::from(def.data_offset);
        read += u64::from(def.data_size);
        if read > bytes.len() as u64 {
            return Err(IoError::Format("the layers' data adds up to more than the file".into()));
        }
        let mut data = section(bytes, at, def.data_size.into())?.to_vec();
        crypt(&mut data, header.encryption_key, i);
        let runs = decode_layer(&data, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        layers.push(CtbLayer { z: def.z, exposure: def.exposure, light_off: def.light_off, phases: Phases::default(), runs });
    }
    let first_phases = |lift_height, lift_speed| Phases { lift_height, lift_speed, retract_speed: params.retract_speed, ..Phases::default() };
    Ok(CtbFile {
        format: CtbFormat::V2,
        header,
        params,
        slicer,
        params_v4: None,
        bottom_phases: first_phases(params.bottom_lift_height, params.bottom_lift_speed),
        phases: first_phases(params.lift_height, params.lift_speed),
        bottom_rest_after_retract: 0.0,
        rest_after_retract: 0.0,
        machine_name,
        large_preview,
        small_preview,
        layers,
    })
}

/// `runs` as the layer RLE: one stream over the whole image, runs crossing row ends. Neighbours
/// whose 7-bit grey is the same are merged, runs too long for one record split. An error if they
/// do not cover exactly `pixels`.
fn encode_layer(runs: &[Run], pixels: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut pending: Option<(u8, u64)> = None;
    for r in runs {
        total = total.checked_add(r.len).ok_or("the runs overflow")?;
        if r.len == 0 {
            continue;
        }
        let v = r.grey >> 1;
        match &mut pending {
            Some((pv, n)) if *pv == v => *n += r.len,
            _ => {
                if let Some((pv, n)) = pending {
                    push_run(&mut out, pv, n);
                }
                pending = Some((v, r.len));
            }
        }
    }
    if let Some((pv, n)) = pending {
        push_run(&mut out, pv, n);
    }
    if total != pixels {
        return Err(format!("the runs cover {total} pixels, not {pixels}"));
    }
    Ok(out)
}

/// One run of 7-bit grey `v`, in as many records as it needs.
fn push_run(out: &mut Vec<u8>, v: u8, mut len: u64) {
    while len > 0 {
        let n = len.min(MAX_RUN);
        out.push(v | if n > 1 { 0x80 } else { 0 });
        match n {
            1 => {}
            2..=0x7F => out.push(n as u8),
            0x80..=0x3FFF => out.extend_from_slice(&[(n >> 8) as u8 | 0x80, n as u8]),
            0x4000..=0x1F_FFFF => out.extend_from_slice(&[(n >> 16) as u8 | 0xC0, (n >> 8) as u8, n as u8]),
            _ => out.extend_from_slice(&[(n >> 24) as u8 | 0xE0, (n >> 16) as u8, (n >> 8) as u8, n as u8]),
        }
        len -= n;
    }
}

/// The layer RLE back to runs, neighbours of one grey merged. An error unless they cover exactly
/// `pixels`; at most one run per byte, so what is allocated is bounded by the data.
fn decode_layer(data: &[u8], pixels: u64) -> Result<Vec<Run>, String> {
    let truncated = || "the layer data is cut short".to_string();
    let mut runs: Vec<Run> = Vec::new();
    let (mut total, mut i) = (0u64, 0usize);
    while let Some(&b) = data.get(i) {
        i += 1;
        let v = b & 0x7F;
        let len = if b & 0x80 == 0 {
            1
        } else {
            let first = u64::from(*data.get(i).ok_or_else(truncated)?);
            let (extra, top) = match first {
                f if f & 0x80 == 0 => (0, f),
                f if f & 0xC0 == 0x80 => (1, f & 0x3F),
                f if f & 0xE0 == 0xC0 => (2, f & 0x1F),
                f if f & 0xF0 == 0xE0 => (3, f & 0x0F),
                _ => return Err("a run's length is malformed".into()),
            };
            let rest = data.get(i + 1..i + 1 + extra).ok_or_else(truncated)?;
            i += 1 + extra;
            rest.iter().fold(top, |acc, &b| acc << 8 | u64::from(b))
        };
        if len == 0 {
            continue;
        }
        total = total.saturating_add(len);
        if total > pixels {
            return Err(format!("the runs cover more than {pixels} pixels"));
        }
        let grey = if v == 0 { 0 } else { (v << 1) | 1 };
        match runs.last_mut() {
            Some(r) if r.grey == grey => r.len += len,
            _ => runs.push(Run { len, grey }),
        }
    }
    if total != pixels {
        return Err(format!("the runs cover {total} pixels, not {pixels}"));
    }
    Ok(runs)
}

/// XOR layer `layer`'s data with its key stream; its own inverse. Key 0 leaves the data alone.
fn crypt(data: &mut [u8], key: u32, layer: u32) {
    if key == 0 {
        return;
    }
    let init = key.wrapping_mul(0x2D83_CDAC).wrapping_add(0xD8A8_3423);
    let mut k = layer.wrapping_mul(0x1E15_30CD).wrapping_add(0xEC3D_47CD).wrapping_mul(init);
    for chunk in data.chunks_mut(4) {
        for (b, kb) in chunk.iter_mut().zip(k.to_le_bytes()) {
            *b ^= kb;
        }
        k = k.wrapping_add(init);
    }
}

/// RGB565 with the repeat flag, green's lowest bit, cleared.
fn rgb565(&[r, g, b]: &[u8; 3]) -> u16 {
    (u16::from(b >> 3) | u16::from(g >> 2) << 5 | u16::from(r >> 3) << 11) & !PREVIEW_REPEAT
}

/// A preview's pixels, run-length encoded.
fn encode_preview(p: &Preview) -> Result<Vec<u8>, IoError> {
    if p.rgb.len() as u64 != u64::from(p.width) * u64::from(p.height) * 3 {
        return Err(IoError::Format(format!("a {} × {} preview with {} bytes of pixels", p.width, p.height, p.rgb.len())));
    }
    let mut out = Vec::new();
    let mut push = |c: u16, n: u32| {
        if n <= 2 {
            (0..n).for_each(|_| out.extend_from_slice(&c.to_le_bytes()));
        } else {
            out.extend_from_slice(&(c | PREVIEW_REPEAT).to_le_bytes());
            out.extend_from_slice(&((n - 1) as u16 | 0x3000).to_le_bytes());
        }
    };
    let mut run: Option<(u16, u32)> = None;
    for px in p.rgb.as_chunks::<3>().0 {
        let c = rgb565(px);
        match &mut run {
            Some((rc, n)) if *rc == c && *n < MAX_PREVIEW_RUN => *n += 1,
            _ => {
                if let Some((rc, n)) = run {
                    push(rc, n);
                }
                run = Some((c, 1));
            }
        }
    }
    if let Some((rc, n)) = run {
        push(rc, n);
    }
    Ok(out)
}

/// A preview's pixels back to RGB, 3 bits short in each channel. Fewer pixels than its size
/// leave the rest black.
fn decode_preview(data: &[u8], width: u32, height: u32) -> Result<Preview, IoError> {
    let total = width as usize * height as usize;
    let mut rgb = Vec::with_capacity(total * 3);
    let mut words = data.as_chunks::<2>().0.iter().map(|&w| u16::from_le_bytes(w));
    if !data.len().is_multiple_of(2) {
        return Err(IoError::Format("a preview's data has an odd length".into()));
    }
    while let Some(c) = words.next() {
        let n = if c & PREVIEW_REPEAT == 0 {
            1
        } else {
            1 + usize::from(words.next().ok_or_else(|| IoError::Format("a preview's run is cut short".into()))? & 0x0FFF)
        };
        if rgb.len() / 3 + n > total {
            return Err(IoError::Format("a preview has more pixels than its size".into()));
        }
        let px = [(((c >> 11) & 0x1F) << 3) as u8, (((c >> 6) & 0x1F) << 3) as u8, ((c & 0x1F) << 3) as u8];
        (0..n).for_each(|_| rgb.extend_from_slice(&px));
    }
    rgb.resize(total * 3, 0);
    Ok(Preview { width, height, rgb })
}

fn write_preview(out: &mut Vec<u8>, p: &Preview, data: &[u8]) {
    let data_at = (out.len() + PREVIEW_HEADER_SIZE) as u32;
    for v in [p.width, p.height, data_at, data.len() as u32, 0, 0, 0, 0] {
        put_u32(out, v);
    }
    out.extend_from_slice(data);
}

/// The preview whose header is at `offset`, none at offset 0.
fn read_preview(bytes: &[u8], offset: u32) -> Result<Option<Preview>, IoError> {
    if offset == 0 {
        return Ok(None);
    }
    let mut r = Reader::at(bytes, offset.into(), PREVIEW_HEADER_SIZE)?;
    let (width, height, data_at, len) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    if u64::from(width) * u64::from(height) > MAX_PREVIEW_PIXELS {
        return Err(IoError::TooLarge(format!("a {width} × {height} preview")));
    }
    decode_preview(section(bytes, data_at.into(), len.into())?, width, height).map(Some)
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// `len` bytes at `offset`, or an error if they are not all inside `bytes`.
pub(crate) fn section(bytes: &[u8], offset: u64, len: u64) -> Result<&[u8], IoError> {
    let end = offset.checked_add(len).ok_or_else(|| IoError::Format("an offset overflows".into()))?;
    let (from, to) = (usize::try_from(offset), usize::try_from(end));
    match (from, to) {
        (Ok(from), Ok(to)) => bytes.get(from..to).ok_or_else(|| IoError::Format(format!("{len} bytes at {offset} are past the file's end"))),
        _ => Err(IoError::Format("an offset is past the file's end".into())),
    }
}

/// Little-endian fields read in turn from a section already known to be in the file.
struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    fn at(bytes: &'a [u8], offset: u64, len: usize) -> Result<Self, IoError> {
        Ok(Reader { data: section(bytes, offset, len as u64)? })
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], IoError> {
        let (head, rest) = self.data.split_first_chunk::<N>().ok_or_else(|| IoError::Format("a section is cut short".into()))?;
        self.data = rest;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, IoError> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, IoError> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, IoError> {
        self.take().map(u32::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32, IoError> {
        self.take().map(f32::from_le_bytes)
    }

    fn skip(&mut self, n: usize) -> Result<(), IoError> {
        self.data = self.data.get(n..).ok_or_else(|| IoError::Format("a section is cut short".into()))?;
        Ok(())
    }
}

impl Header {
    /// What `job` alone decides. The magic, the version, the offsets, the slicer info's size and the
    /// key are the writer's.
    fn of(job: &SlicedJob, layer_count: u32) -> Header {
        let (p, s, e) = (&job.profile, &job.settings, &job.settings.exposure);
        Header {
            bed: [p.display_x as f32, p.display_y as f32, p.build_height as f32],
            total_height: job.layers.last().map_or(0.0, |l| l.z),
            layer_height: s.layers.height as f32,
            exposure: e.normal as f32,
            bottom_exposure: e.bottom as f32,
            light_off_delay: e.light_off as f32,
            bottom_layers: s.layers.bottom_count,
            resolution_x: p.resolution_x,
            resolution_y: p.resolution_y,
            layer_count,
            print_time: job.stats.print_time_s.ceil() as u32,
            // The rasterizer has already mirrored the image; this tells the printer it was.
            projector_type: u32::from(p.mirror_x),
            print_params_size: PRINT_PARAMS_SIZE as u32,
            aa_level: 1,
            light_pwm: e.power.into(),
            bottom_light_pwm: e.bottom_power.into(),
            ..Header::default()
        }
    }

    /// The resolution, once the header's sizes and counts are known to be in range.
    fn check(&self) -> Result<(u32, u32), IoError> {
        check_size(self.resolution_x, self.resolution_y, self.layer_count)?;
        if (self.print_params_size as usize) < PRINT_PARAMS_SIZE {
            return Err(IoError::Format("the print parameters are too short".into()));
        }
        Ok((self.resolution_x, self.resolution_y))
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_u32(out, self.magic);
        put_u32(out, self.version);
        self.bed.iter().for_each(|&v| put_f32(out, v));
        put_u32(out, 0);
        put_u32(out, 0);
        for v in [self.total_height, self.layer_height, self.exposure, self.bottom_exposure, self.light_off_delay] {
            put_f32(out, v);
        }
        for v in [
            self.bottom_layers,
            self.resolution_x,
            self.resolution_y,
            self.large_preview_offset,
            self.layer_table_offset,
            self.layer_count,
            self.small_preview_offset,
            self.print_time,
            self.projector_type,
            self.print_params_offset,
            self.print_params_size,
            self.aa_level,
        ] {
            put_u32(out, v);
        }
        out.extend_from_slice(&self.light_pwm.to_le_bytes());
        out.extend_from_slice(&self.bottom_light_pwm.to_le_bytes());
        for v in [self.encryption_key, self.slicer_info_offset, self.slicer_info_size] {
            put_u32(out, v);
        }
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let (magic, version) = (r.u32()?, r.u32()?);
        let bed = [r.f32()?, r.f32()?, r.f32()?];
        r.skip(8)?;
        Ok(Header {
            magic,
            version,
            bed,
            total_height: r.f32()?,
            layer_height: r.f32()?,
            exposure: r.f32()?,
            bottom_exposure: r.f32()?,
            light_off_delay: r.f32()?,
            bottom_layers: r.u32()?,
            resolution_x: r.u32()?,
            resolution_y: r.u32()?,
            large_preview_offset: r.u32()?,
            layer_table_offset: r.u32()?,
            layer_count: r.u32()?,
            small_preview_offset: r.u32()?,
            print_time: r.u32()?,
            projector_type: r.u32()?,
            print_params_offset: r.u32()?,
            print_params_size: r.u32()?,
            aa_level: r.u32()?,
            light_pwm: r.u16()?,
            bottom_light_pwm: r.u16()?,
            encryption_key: r.u32()?,
            slicer_info_offset: r.u32()?,
            slicer_info_size: r.u32()?,
        })
    }
}

impl PrintParams {
    /// `job`'s print parameters, lifting and retracting in one phase.
    fn one_phase(job: &SlicedJob) -> PrintParams {
        let (s, e) = (&job.settings, &job.settings.exposure);
        let (bottom, regular) = (s.motion.bottom(), s.motion.regular());
        PrintParams {
            bottom_lift_height: bottom.lift_distance() as f32,
            bottom_lift_speed: v2_lift_speed(&bottom) as f32,
            lift_height: regular.lift_distance() as f32,
            lift_speed: v2_lift_speed(&regular) as f32,
            retract_speed: v2_retract_speed(&regular) as f32,
            volume_ml: job.stats.volume_ml as f32,
            weight_g: job.weight_g() as f32,
            cost: job.cost() as f32,
            bottom_light_off_delay: e.bottom_light_off as f32,
            light_off_delay: e.light_off as f32,
            bottom_layer_count: s.layers.bottom_count,
            marker: 0,
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        for v in [
            self.bottom_lift_height,
            self.bottom_lift_speed,
            self.lift_height,
            self.lift_speed,
            self.retract_speed,
            self.volume_ml,
            self.weight_g,
            self.cost,
            self.bottom_light_off_delay,
            self.light_off_delay,
        ] {
            put_f32(out, v);
        }
        for v in [self.bottom_layer_count, 0, 0, 0, self.marker] {
            put_u32(out, v);
        }
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let p = PrintParams {
            bottom_lift_height: r.f32()?,
            bottom_lift_speed: r.f32()?,
            lift_height: r.f32()?,
            lift_speed: r.f32()?,
            retract_speed: r.f32()?,
            volume_ml: r.f32()?,
            weight_g: r.f32()?,
            cost: r.f32()?,
            bottom_light_off_delay: r.f32()?,
            light_off_delay: r.f32()?,
            bottom_layer_count: r.u32()?,
            marker: 0,
        };
        r.skip(12)?;
        Ok(PrintParams { marker: r.u32()?, ..p })
    }
}

impl SlicerInfo {
    fn write(&self, out: &mut Vec<u8>) {
        for v in [
            self.bottom_lift_height_2,
            self.bottom_lift_speed_2,
            self.lift_height_2,
            self.lift_speed_2,
            self.retract_height_2,
            self.retract_speed_2,
            self.rest_after_lift,
        ] {
            put_f32(out, v);
        }
        put_u32(out, self.machine_name_offset);
        put_u32(out, self.machine_name_size);
        out.push(self.aa_flag);
        out.extend_from_slice(&[0, 0]);
        out.push(self.per_layer_settings);
        for v in [self.modified_minutes, self.aa_level, self.software_version] {
            put_u32(out, v);
        }
        put_f32(out, self.rest_after_retract);
        put_f32(out, self.rest_after_lift_2);
        for v in [self.transition_layers, self.print_params_v4_offset, 0, 0] {
            put_u32(out, v);
        }
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let phases = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let (machine_name_offset, machine_name_size, aa_flag) = (r.u32()?, r.u32()?, r.u8()?);
        r.skip(2)?;
        let per_layer_settings = r.u8()?;
        let (modified_minutes, aa_level, software_version) = (r.u32()?, r.u32()?, r.u32()?);
        let (rest_after_retract, rest_after_lift_2) = (r.f32()?, r.f32()?);
        let [bottom_lift_height_2, bottom_lift_speed_2, lift_height_2, lift_speed_2, retract_height_2, retract_speed_2, rest_after_lift] = phases;
        Ok(SlicerInfo {
            bottom_lift_height_2,
            bottom_lift_speed_2,
            lift_height_2,
            lift_speed_2,
            retract_height_2,
            retract_speed_2,
            rest_after_lift,
            machine_name_offset,
            machine_name_size,
            aa_flag,
            per_layer_settings,
            modified_minutes,
            aa_level,
            software_version,
            rest_after_retract,
            rest_after_lift_2,
            transition_layers: r.u32()?,
            print_params_v4_offset: r.u32()?,
        })
    }
}

impl LayerDef {
    fn write(&self, out: &mut Vec<u8>) {
        for v in [self.z, self.exposure, self.light_off] {
            put_f32(out, v);
        }
        for v in [self.data_offset, self.data_size, self.page, self.table_size, 0, 0] {
            put_u32(out, v);
        }
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let d = LayerDef {
            z: r.f32()?,
            exposure: r.f32()?,
            light_off: r.f32()?,
            data_offset: r.u32()?,
            data_size: r.u32()?,
            page: r.u32()?,
            table_size: r.u32()?,
        };
        r.skip(8)?;
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resin_slice::{JobStats, Layer, PrintSettings, PrinterProfile, Stamp};

    /// A small deterministic generator, so the random tests repeat.
    pub(super) struct XorShift(pub(super) u64);

    impl XorShift {
        pub(super) fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// The runs a reader gets back: greys cut to 7 bits, neighbours of one grey merged.
    pub(super) fn normalised(runs: &[Run]) -> Vec<Run> {
        let mut out: Vec<Run> = Vec::new();
        for r in runs.iter().filter(|r| r.len > 0) {
            let v = r.grey >> 1;
            let grey = if v == 0 { 0 } else { (v << 1) | 1 };
            match out.last_mut() {
                Some(o) if o.grey == grey => o.len += r.len,
                _ => out.push(Run { len: r.len, grey }),
            }
        }
        out
    }

    fn push(runs: &mut Vec<Run>, len: u64, grey: u8) {
        match runs.last_mut() {
            Some(r) if r.grey == grey => r.len += len,
            _ if len > 0 => runs.push(Run { len, grey }),
            _ => {}
        }
    }

    /// The runs lighting every pixel whose centre is inside one of `rects`, `[x0, y0, x1, y1]` on
    /// the plate in mm, placed as the rasterizer places them.
    pub(super) fn rect_runs(p: &PrinterProfile, rects: &[[f64; 4]]) -> Vec<Run> {
        let ([sx, sy], [ox, oy]) = p.image_map(1);
        let (w, h) = (p.resolution_x, p.resolution_y);
        let range = |a: f64, b: f64, max: u32| {
            let (lo, hi) = (a.min(b), a.max(b));
            ((lo - 0.5).ceil().clamp(0.0, f64::from(max)) as u32, (hi - 0.5).ceil().clamp(0.0, f64::from(max)) as u32)
        };
        let boxes: Vec<_> = rects.iter().map(|r| (range(r[0] * sx + ox, r[2] * sx + ox, w), range(r[1] * sy + oy, r[3] * sy + oy, h))).collect();
        let mut runs = Vec::new();
        for row in 0..h {
            let mut spans: Vec<(u32, u32)> = boxes.iter().filter(|(_, (r0, r1))| (*r0..*r1).contains(&row)).map(|(c, _)| *c).collect();
            spans.sort();
            let mut at = 0;
            for (a, b) in spans {
                let a = a.max(at);
                if b > a {
                    push(&mut runs, u64::from(a - at), 0);
                    push(&mut runs, u64::from(b - a), 255);
                    at = b;
                }
            }
            push(&mut runs, u64::from(w - at), 0);
        }
        runs
    }

    /// `count` identical layers of `runs`, exposed and timed as the slicer would.
    pub(super) fn job_of(profile: PrinterProfile, runs: Vec<Run>, count: u32) -> SlicedJob {
        let settings = PrintSettings::default();
        let lit: u64 = runs.iter().filter(|r| r.grey > 0).map(|r| r.len).sum();
        let h = settings.layers.height;
        let (px, py) = profile.pixel_pitch();
        let layers: Vec<Layer> = (0..count)
            .map(|i| Layer {
                runs: runs.clone(),
                z: ((f64::from(i) + 1.0) * h) as f32,
                exposure: settings.exposure_for(i),
                light_off: settings.layer_motion(i).light_off as f32,
                lit,
            })
            .collect();
        let stats = JobStats {
            volume_ml: f64::from(count) * lit as f64 * px * py * h / 1000.0,
            print_time_s: (0..count).map(|i| settings.layer_motion(i).seconds()).sum(),
            ..JobStats::default()
        };
        SlicedJob { layers, profile, settings, stats, stamp: Stamp::default() }
    }

    /// The default printer unmirrored: the layout as written, the mirror having its own test.
    pub(super) fn unmirrored() -> PrinterProfile {
        PrinterProfile { mirror_x: false, mirror_y: false, ..PrinterProfile::default() }
    }

    pub(super) fn cube() -> SlicedJob {
        let p = unmirrored();
        let runs = rect_runs(&p, &[[-5.0, -5.0, 5.0, 5.0]]);
        job_of(p, runs, 200)
    }

    /// A 20 mm F with 2 mm strokes, 5 mm in from the plate's +X +Y corner.
    pub(super) fn letter_f() -> SlicedJob {
        let p = unmirrored();
        let (x0, y0) = (p.display_x / 2.0 - 5.0 - 12.0, p.display_y / 2.0 - 5.0 - 20.0);
        let runs = rect_runs(&p, &[[x0, y0, x0 + 2.0, y0 + 20.0], [x0, y0 + 18.0, x0 + 12.0, y0 + 20.0], [x0, y0 + 9.0, x0 + 9.0, y0 + 11.0]]);
        job_of(p, runs, 40)
    }

    /// A tiny job with greys of every kind, for the tests that read a whole file many times.
    pub(super) fn tiny() -> SlicedJob {
        let p = PrinterProfile { resolution_x: 16, resolution_y: 8, display_x: 16.0, display_y: 8.0, ..PrinterProfile::default() };
        let mut job = job_of(p, vec![Run { len: 40, grey: 0 }, Run { len: 3, grey: 255 }, Run { len: 1, grey: 128 }, Run { len: 84, grey: 0 }], 3);
        job.layers[1].runs = vec![Run { len: 1, grey: 7 }, Run { len: 126, grey: 200 }, Run { len: 1, grey: 1 }];
        job
    }

    pub(super) fn tiny_previews() -> Previews {
        let image = |w: u32, h: u32| Preview { width: w, height: h, rgb: (0..w * h * 3).map(|i| (i * 37) as u8).collect() };
        Previews(vec![image(4, 3), image(2, 2)])
    }

    fn v2() -> CtbOptions {
        CtbOptions { format: CtbFormat::V2, ..CtbOptions::default() }
    }

    fn encrypted() -> CtbOptions {
        CtbOptions { format: CtbFormat::Encrypted, ..CtbOptions::default() }
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn sections_have_their_sizes() {
        let mut v = Vec::new();
        Header::default().write(&mut v);
        assert_eq!(v.len(), HEADER_SIZE);
        v.clear();
        write_preview(&mut v, &Preview::default(), &[]);
        assert_eq!(v.len(), PREVIEW_HEADER_SIZE);
        v.clear();
        PrintParams::default().write(&mut v);
        assert_eq!(v.len(), PRINT_PARAMS_SIZE);
        v.clear();
        SlicerInfo::default().write(&mut v);
        assert_eq!(v.len(), SLICER_INFO_SIZE);
        v.clear();
        LayerDef::default().write(&mut v);
        assert_eq!(v.len(), LAYER_DEF_SIZE);
    }

    #[test]
    fn v2_moves_at_the_speed_of_the_phase_that_moves() {
        let mut job = cube();
        let m = &mut job.settings.motion;
        (m.lift_speed_slow, m.lift_speed_fast, m.retract_speed_fast, m.retract_speed_slow) = (60.0, 240.0, 300.0, 90.0);
        (m.bottom_lift_speed_slow, m.bottom_lift_speed_fast) = (30.0, 120.0);
        let params = |job: &SlicedJob| {
            let opts = CtbOptions { format: CtbFormat::V2, encryption_key: DEFAULT_KEY, modified_minutes: 0, ..CtbOptions::default() };
            let f = read_ctb(&write_ctb(job, &Previews::plain(job, PREVIEWS), &opts).unwrap()).unwrap();
            (f.params.lift_speed, f.params.bottom_lift_speed, f.params.retract_speed)
        };
        // Both phases in use: the lift at its slow speed, the retract at its fast one.
        assert_eq!(params(&job), (60.0, 30.0, 300.0));
        // A lift in the fast phase only, and a retract slow all the way (0.7 + 0.1 mm of lift).
        let m = &mut job.settings.motion;
        (m.lift_distance_slow, m.lift_distance_fast, m.retract_distance_slow) = (0.0, 5.0, 5.0);
        (m.bottom_lift_distance_slow, m.bottom_lift_distance_fast) = (0.0, 5.0);
        assert_eq!(params(&job), (240.0, 120.0, 90.0));
        let m = &mut job.settings.motion;
        (m.lift_distance_slow, m.lift_distance_fast, m.retract_distance_slow) = (0.7, 0.1, 0.8);
        assert_eq!(params(&job), (60.0, 120.0, 90.0));
    }

    #[test]
    fn a_job_reads_back() {
        let job = cube();
        let opts = CtbOptions { format: CtbFormat::V2, encryption_key: DEFAULT_KEY, modified_minutes: 29_000_000, ..CtbOptions::default() };
        let bytes = write_ctb(&job, &Previews::plain(&job, PREVIEWS), &opts).unwrap();
        let f = read_ctb(&bytes).unwrap();
        let (p, s) = (&job.profile, &job.settings);
        let h = &f.header;
        assert_eq!((h.magic, h.version, h.resolution_x, h.resolution_y), (MAGIC, 2, 7680, 4320));
        assert_eq!(h.bed, [p.display_x as f32, p.display_y as f32, p.build_height as f32]);
        assert_eq!(h.total_height, job.layers[199].z);
        assert_eq!(h.layer_height, s.layers.height as f32);
        assert_eq!((h.exposure, h.bottom_exposure, h.light_off_delay), (s.exposure.normal as f32, s.exposure.bottom as f32, 1.0));
        assert_eq!((h.bottom_layers, h.layer_count, h.aa_level, h.projector_type), (s.layers.bottom_count, 200, 1, 0));
        assert_eq!((h.light_pwm, h.bottom_light_pwm, h.encryption_key), (255, 255, DEFAULT_KEY));
        assert_eq!(h.print_time, job.stats.print_time_s.ceil() as u32);
        assert_eq!((h.print_params_size, h.slicer_info_size), (60, 76));
        let (bottom, regular) = (s.motion.bottom(), s.motion.regular());
        assert_eq!((f.params.lift_height, f.params.lift_speed), (regular.lift_distance() as f32, regular.lift_speed_slow as f32));
        assert_eq!((f.params.bottom_lift_height, f.params.bottom_lift_speed), (bottom.lift_distance() as f32, bottom.lift_speed_slow as f32));
        assert_eq!(f.params.retract_speed, regular.retract_speed_fast as f32);
        assert_eq!(f.params.volume_ml, job.stats.volume_ml as f32);
        assert_eq!((f.params.bottom_layer_count, f.params.marker), (s.layers.bottom_count, 0x1234));
        assert_eq!(f.slicer.machine_name_offset, h.slicer_info_offset + 76);
        assert_eq!(f.machine_name, p.name);
        assert_eq!((f.slicer.aa_flag, f.slicer.aa_level, f.slicer.per_layer_settings), (0x07, 1, 0));
        assert_eq!((f.slicer.modified_minutes, f.slicer.software_version), (29_000_000, 0x0109_0000));
        assert_eq!(f.slicer.transition_layers, s.layers.transition_count);
        assert_eq!(f.large_preview.as_ref().map(|p| (p.width, p.height)), Some(LARGE_PREVIEW));
        assert_eq!(f.small_preview.as_ref().map(|p| (p.width, p.height)), Some(SMALL_PREVIEW));
        assert_eq!(f.layers.len(), job.layers.len());
        for (got, want) in f.layers.iter().zip(&job.layers) {
            assert_eq!((got.z, got.exposure, got.light_off), (want.z, want.exposure, want.light_off));
            assert_eq!(got.runs, normalised(&want.runs));
        }
        assert!(f.layers[0].exposure > f.layers[199].exposure, "bottom layers are exposed longer");
    }

    #[test]
    fn sections_follow_one_another() {
        let job = tiny();
        let bytes = write_ctb(&job, &tiny_previews(), &v2()).unwrap();
        let h = read_ctb(&bytes).unwrap().header;
        assert_eq!(h.large_preview_offset, 112);
        assert_eq!(h.small_preview_offset, 112 + 32 + u32_at(&bytes, 112 + 12));
        let small_len = u32_at(&bytes, h.small_preview_offset as usize + 12);
        assert_eq!(h.print_params_offset, h.small_preview_offset + 32 + small_len);
        assert_eq!(h.slicer_info_offset, h.print_params_offset + 60);
        assert_eq!(h.layer_table_offset, h.slicer_info_offset + 76 + job.profile.name.len() as u32);
        assert_eq!(u32_at(&bytes, h.layer_table_offset as usize + 12), h.layer_table_offset + 3 * 36, "the first layer's data follows the table");
    }

    #[test]
    fn mirroring_x_is_the_projector_type() {
        let mut job = tiny();
        job.profile.mirror_x = true;
        let bytes = write_ctb(&job, &tiny_previews(), &v2()).unwrap();
        assert_eq!(read_ctb(&bytes).unwrap().header.projector_type, 1);
    }

    #[test]
    fn anti_aliasing_goes_in_the_slicer_info() {
        let mut job = tiny();
        job.settings.slicing.anti_aliasing = 4;
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &v2()).unwrap()).unwrap();
        assert_eq!((f.header.aa_level, f.slicer.aa_level, f.slicer.aa_flag), (1, 4, 0x0F));
        job.settings.slicing.exact = true;
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &v2()).unwrap()).unwrap();
        assert_eq!((f.slicer.aa_level, f.slicer.aa_flag), (8, 0x0F));
        job.settings.slicing.gamma = 0.0;
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &v2()).unwrap()).unwrap();
        assert_eq!((f.slicer.aa_level, f.slicer.aa_flag), (1, 0x07));
    }

    #[test]
    fn rle_round_trips_every_length_class() {
        let lengths = [1u64, 2, 0x7F, 0x80, 0x3FFF, 0x4000, 0x1F_FFFF, 0x20_0000, 0xFFF_FFFF, 0xFFF_FFFF + 5, 3 * 0xFFF_FFFF + 1];
        let runs: Vec<Run> = lengths.iter().enumerate().map(|(i, &len)| Run { len, grey: if i % 2 == 0 { 255 } else { 0 } }).collect();
        let pixels = lengths.iter().sum();
        let data = encode_layer(&runs, pixels).unwrap();
        assert_eq!(decode_layer(&data, pixels).unwrap(), normalised(&runs));
        // Lengths at a class's top take that class's bytes.
        for (len, bytes) in [(1u64, 1usize), (2, 2), (0x7F, 2), (0x80, 3), (0x3FFF, 3), (0x4000, 4), (0x1F_FFFF, 4), (0x20_0000, 5), (0xFFF_FFFF, 5)]
        {
            assert_eq!(encode_layer(&[Run { len, grey: 255 }], len).unwrap().len(), bytes, "length {len:#x}");
        }
        assert_eq!(
            encode_layer(&[Run { len: 0xFFF_FFFF + 1, grey: 255 }], 0xFFF_FFFF + 1).unwrap().len(),
            6,
            "split into a full record and one pixel"
        );
    }

    #[test]
    fn rle_round_trips_random_runs() {
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        for _ in 0..200 {
            let runs: Vec<Run> = (0..rng.next() % 300)
                .map(|_| {
                    let len = match rng.next() % 4 {
                        0 => 1 + rng.next() % 3,
                        1 => 1 + rng.next() % 0x200,
                        2 => 1 + rng.next() % 0x5_0000,
                        _ => rng.next() % 0x30_0000,
                    };
                    Run { len, grey: rng.next() as u8 }
                })
                .collect();
            let pixels = runs.iter().map(|r| r.len).sum();
            let data = encode_layer(&runs, pixels).unwrap();
            assert_eq!(decode_layer(&data, pixels).unwrap(), normalised(&runs));
        }
    }

    #[test]
    fn rle_needs_the_runs_to_cover_the_screen() {
        let runs = [Run { len: 10, grey: 255 }];
        assert!(encode_layer(&runs, 11).is_err());
        assert!(encode_layer(&runs, 9).is_err());
        assert!(encode_layer(&[Run { len: u64::MAX, grey: 0 }, Run { len: 2, grey: 0 }], 1).is_err());
        let data = encode_layer(&runs, 10).unwrap();
        assert!(decode_layer(&data, 9).is_err() && decode_layer(&data, 11).is_err());
        let job = SlicedJob { layers: vec![Layer { runs: runs.to_vec(), ..Layer::default() }], ..tiny() };
        assert!(matches!(write_ctb(&job, &tiny_previews(), &v2()), Err(IoError::Format(_))));
    }

    #[test]
    fn cipher_is_its_own_inverse() {
        let plain: Vec<u8> = (0..1001u32).map(|i| (i * 7) as u8).collect();
        for key in [0, 1, DEFAULT_KEY, u32::MAX] {
            for layer in [0, 1, 199, u32::MAX] {
                let mut data = plain.clone();
                crypt(&mut data, key, layer);
                assert_eq!(data == plain, key == 0, "key {key:#x} layer {layer}");
                crypt(&mut data, key, layer);
                assert_eq!(data, plain);
            }
        }
    }

    #[test]
    fn mslicer_cipher_agrees() {
        // mslicer's `xor_cypher`, byte by byte, as the reference for the chunked version.
        let reference = |data: &mut [u8], seed: u32, layer: u32| {
            let init = seed.wrapping_mul(0x2D83CDAC).wrapping_add(0xD8A83423);
            let mut key = layer.wrapping_mul(0x1E1530CD).wrapping_add(0xEC3D47CD).wrapping_mul(init);
            let mut index = 0;
            for byte in data.iter_mut() {
                let k = (key >> (8 * index)) as u8;
                index += 1;
                if index & 3 == 0 {
                    key = key.wrapping_add(init);
                    index = 0;
                }
                *byte ^= k;
            }
        };
        let plain: Vec<u8> = (0..103u32).map(|i| (i * 13) as u8).collect();
        let (mut a, mut b) = (plain.clone(), plain);
        crypt(&mut a, DEFAULT_KEY, 5);
        reference(&mut b, DEFAULT_KEY, 5);
        assert_eq!(a, b);
    }

    #[test]
    fn key_0_writes_the_rle_as_it_is() {
        let job = tiny();
        let pixels = 16 * 8;
        for key in [0, DEFAULT_KEY] {
            let bytes = write_ctb(
                &job,
                &tiny_previews(),
                &CtbOptions { format: CtbFormat::V2, encryption_key: key, modified_minutes: 0, ..CtbOptions::default() },
            )
            .unwrap();
            let table = read_ctb(&bytes).unwrap().header.layer_table_offset as usize;
            let entry = table + LAYER_DEF_SIZE;
            let (at, len) = (u32_at(&bytes, entry + 12) as usize, u32_at(&bytes, entry + 16) as usize);
            let raw = encode_layer(&job.layers[1].runs, pixels).unwrap();
            assert_eq!(bytes[at..at + len] == raw[..], key == 0, "key {key:#x}");
        }
    }

    #[test]
    fn previews_round_trip() {
        let quantised = |rgb: &[u8]| rgb.iter().map(|&c| c & 0xF8).collect::<Vec<u8>>();
        let (w, h) = LARGE_PREVIEW;
        let gradient = Preview { width: w, height: h, rgb: (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, (i % 7 * 40) as u8]).collect() };
        let data = encode_preview(&gradient).unwrap();
        assert_eq!(decode_preview(&data, w, h).unwrap().rgb, quantised(&gradient.rgb));

        let flat = Preview { width: w, height: h, rgb: [10, 200, 30].repeat((w * h) as usize) };
        let data = encode_preview(&flat).unwrap();
        let runs = (w * h).div_ceil(0xFFF) as usize;
        assert_eq!(data.len(), runs * 4, "runs split at 0xFFF pixels, each a colour and a length");
        assert_eq!(decode_preview(&data, w, h).unwrap().rgb, quantised(&flat.rgb));

        let short = Preview { width: 3, height: 1, rgb: vec![0; 8] };
        assert!(encode_preview(&short).is_err());
    }

    #[test]
    fn the_plain_preview_shows_the_shape() {
        let job = cube();
        let p = Previews::plain(&job, PREVIEWS);
        let at = |img: &Preview, x: u32, y: u32| img.rgb[((y * img.width + x) * 3) as usize];
        assert_eq!(p.0.iter().map(|i| (i.width, i.height)).collect::<Vec<_>>(), PREVIEWS);
        for img in &p.0 {
            assert_eq!(img.rgb.len() as u32, img.width * img.height * 3);
            assert_eq!(at(img, img.width / 2, img.height / 2), 0xFF, "the centred cube is white");
            assert_eq!(at(img, 0, 0), 0x30, "the corners are dark grey");
        }
    }

    #[test]
    fn the_f_sits_at_the_plus_x_plus_y_corner_upright() {
        let job = letter_f();
        let w = u64::from(job.profile.resolution_x);
        let (mut rows, mut cols) = ((u64::MAX, 0), (u64::MAX, 0));
        let mut at = 0;
        let mut top_row_len = 0;
        for r in &job.layers[0].runs {
            if r.grey > 0 {
                let (row, col) = (at / w, at % w);
                if row < rows.0 {
                    top_row_len = r.len;
                }
                rows = (rows.0.min(row), rows.1.max(row));
                cols = (cols.0.min(col), cols.1.max(col + r.len - 1));
            }
            at += r.len;
        }
        let (h, w) = (u64::from(job.profile.resolution_y), w);
        assert!(cols.0 > w / 2 && rows.1 < h / 2, "+X is right and +Y is row 0: the F is in the image's top right");
        assert!(top_row_len > 5 * (cols.1 - cols.0) / 6, "the top bar is the first lit row: the F is upright");
    }

    #[test]
    fn progress_counts_layers_and_cancel_stops() {
        let job = tiny();
        let (progress, cancel) = (Progress::default(), Cancel::default());
        write_ctb_with(&job, &tiny_previews(), &v2(), &progress, &cancel).unwrap();
        assert_eq!(progress.get(), (3, 3));
        cancel.cancel();
        assert!(matches!(write_ctb_with(&job, &tiny_previews(), &v2(), &progress, &cancel), Err(IoError::Cancelled)));
    }

    #[test]
    fn an_empty_job_is_refused() {
        let job = SlicedJob { layers: Vec::new(), ..tiny() };
        assert!(write_ctb(&job, &tiny_previews(), &v2()).is_err());
    }

    #[test]
    fn hostile_files_are_errors_not_panics() {
        let good = write_ctb(&tiny(), &tiny_previews(), &v2()).unwrap();
        assert!(read_ctb(&good).is_ok());
        for len in 0..good.len() {
            assert!(read_ctb(&good[..len]).is_err(), "cut to {len} bytes");
        }

        let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
        for _ in 0..2000 {
            let noise: Vec<u8> = (0..rng.next() % 600).map(|_| rng.next() as u8).collect();
            let _ = read_ctb(&noise);
            let mut with_header = good[..8].to_vec();
            with_header.extend_from_slice(&noise);
            let _ = read_ctb(&with_header);
            let mut flipped = good.clone();
            for _ in 0..1 + rng.next() % 4 {
                let at = (rng.next() % flipped.len() as u64) as usize;
                flipped[at] ^= 1 << (rng.next() % 8);
            }
            let _ = read_ctb(&flipped);
        }

        let table = read_ctb(&good).unwrap().header.layer_table_offset as usize;
        // Offsets and counts past the file's end are errors; sizes of fixed sections are only
        // checked to be large enough.
        let offsets = [60usize, 64, 68, 72, 84, 104, table + 12, table + 16, table + 20, table + 36 + 12];
        let sizes = [88usize, 108];
        let len = good.len() as u32;
        for at in offsets.into_iter().chain(sizes) {
            for v in [0, 1, len - 1, len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = good.clone();
                bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
                let read = read_ctb(&bad);
                if v >= len && offsets.contains(&at) {
                    assert!(read.is_err(), "{v:#x} at {at}");
                }
            }
        }
        let mut huge = good.clone();
        huge[52..56].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_ctb(&huge).is_err(), "a resolution over the cap");
        // Unciphered, every entry would decode one block again and again.
        let checker = PrinterProfile { resolution_x: 256, resolution_y: 256, display_x: 25.6, display_y: 25.6, ..PrinterProfile::default() };
        let one_pixel_runs = (0..256 * 256).map(|i| Run { len: 1, grey: if i % 2 == 0 { 0 } else { 255 } }).collect();
        let mut repeated = write_ctb(
            &job_of(checker, one_pixel_runs, 400),
            &tiny_previews(),
            &CtbOptions { format: CtbFormat::V2, encryption_key: 0, modified_minutes: 0, ..CtbOptions::default() },
        )
        .unwrap();
        let table = read_ctb(&repeated).unwrap().header.layer_table_offset as usize;
        let block = repeated[table + 12..table + 20].to_vec();
        let data_len = u32_at(&repeated, table + 16) as usize;
        for i in 1..400 {
            let at = table + i * LAYER_DEF_SIZE + 12;
            repeated[at..at + 8].copy_from_slice(&block);
        }
        let mut grown = repeated[..repeated.len() - 399 * data_len].to_vec();
        grown.resize(grown.len() + 2 * data_len, 0);
        assert!(read_ctb(&grown).is_err(), "400 entries on one block in a file far smaller than their sum");
        let mut v4 = good;
        v4[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert!(read_ctb(&v4).is_err(), "a plain CTB is read only as v2");
    }

    /// `job`'s motion in two phases each way, bottom and regular alike different.
    fn two_phase(mut job: SlicedJob) -> SlicedJob {
        let m = &mut job.settings.motion;
        (m.lift_distance_slow, m.lift_distance_fast, m.retract_distance_slow) = (1.5, 3.0, 2.0);
        (m.lift_speed_slow, m.lift_speed_fast, m.retract_speed_fast, m.retract_speed_slow) = (60.0, 240.0, 300.0, 90.0);
        (m.bottom_lift_distance_slow, m.bottom_lift_distance_fast, m.bottom_retract_distance_slow) = (2.5, 4.0, 3.0);
        (m.bottom_lift_speed_slow, m.bottom_lift_speed_fast, m.bottom_retract_speed_fast, m.bottom_retract_speed_slow) = (30.0, 120.0, 200.0, 45.0);
        job
    }

    /// The decrypted settings of an encrypted file, changed by `edit`, encrypted back in place.
    fn with_settings(bytes: &[u8], edit: impl Fn(&mut [u8])) -> Vec<u8> {
        let mut out = bytes.to_vec();
        let range = encrypted::HEADER_SIZE..encrypted::HEADER_SIZE + encrypted::SETTINGS_SIZE;
        encrypted::decrypt(&mut out[range.clone()]).unwrap();
        edit(&mut out[range.clone()]);
        encrypted::encrypt(&mut out[range]).unwrap();
        out
    }

    #[test]
    fn the_saturn_2_gets_encrypted_files_by_default() {
        assert_eq!(CtbOptions::default().format, CtbFormat::Encrypted);
        assert_eq!(PrinterProfile::default().ctb_format, CtbFormat::Encrypted);
        let job = tiny();
        let bytes = write_ctb(&job, &tiny_previews(), &CtbOptions::default()).unwrap();
        assert_eq!((u32_at(&bytes, 0), u32_at(&bytes, 16)), (ENCRYPTED_MAGIC, ENCRYPTED_VERSION));
        assert_eq!(read_ctb(&bytes).unwrap().format, CtbFormat::Encrypted);
        let bytes = write_ctb(&job, &tiny_previews(), &v2()).unwrap();
        assert_eq!((u32_at(&bytes, 0), u32_at(&bytes, 4)), (MAGIC, VERSION));
        assert_eq!(read_ctb(&bytes).unwrap().format, CtbFormat::V2);
    }

    #[test]
    fn phases_keep_a_moving_first_phase() {
        let s = two_phase(cube()).settings;
        let p = Phases::from_travel(&s.motion.regular());
        assert_eq!((p.lift_height, p.lift_speed, p.lift_height_2, p.lift_speed_2), (4.5, 60.0, 3.0, 240.0), "the whole lift, then its fast part");
        assert_eq!((p.retract_speed, p.retract_height_2, p.retract_speed_2), (300.0, 2.0, 90.0));
        // A lift in the fast phase only, a retract slow all the way.
        let mut t = s.motion.regular();
        (t.lift_distance_slow, t.lift_distance_fast, t.retract_distance_slow) = (0.0, 5.0, 5.0);
        let p = Phases::from_travel(&t);
        assert_eq!((p.lift_height, p.lift_speed, p.lift_height_2, p.lift_speed_2), (5.0, 240.0, 0.0, 0.0));
        assert_eq!((p.retract_speed, p.retract_height_2, p.retract_speed_2), (90.0, 0.0, 0.0));
    }

    #[test]
    fn an_encrypted_job_reads_back() {
        let mut job = two_phase(cube());
        job.settings.slicing.anti_aliasing = 4;
        job.settings.exposure.bottom_power = 200;
        let opts = CtbOptions { modified_minutes: 29_000_000, ..encrypted() };
        let bytes = write_ctb(&job, &Previews::plain(&job, PREVIEWS), &opts).unwrap();
        let f = read_ctb(&bytes).unwrap();
        let (p, s) = (&job.profile, &job.settings);
        let h = &f.header;
        assert_eq!((h.magic, h.version, h.resolution_x, h.resolution_y), (ENCRYPTED_MAGIC, 5, 7680, 4320));
        assert_eq!(h.bed, [p.display_x as f32, p.display_y as f32, p.build_height as f32]);
        assert_eq!((h.total_height, h.layer_height), (job.layers[199].z, s.layers.height as f32));
        assert_eq!((h.exposure, h.bottom_exposure, h.light_off_delay), (s.exposure.normal as f32, s.exposure.bottom as f32, 0.0));
        assert_eq!((h.bottom_layers, h.layer_count, h.projector_type), (s.layers.bottom_count, 200, 0));
        assert_eq!((h.light_pwm, h.bottom_light_pwm, h.encryption_key), (255, 200, DEFAULT_KEY));
        assert_eq!(h.print_time, job.stats.print_time_s.ceil() as u32);
        assert_eq!((f.bottom_phases, f.phases), (Phases::from_travel(&s.motion.bottom()), Phases::from_travel(&s.motion.regular())));
        assert_eq!((f.bottom_rest_after_retract, f.rest_after_retract), (s.exposure.bottom_light_off as f32, s.exposure.light_off as f32));
        assert_eq!((f.params.volume_ml, f.params.bottom_layer_count), (job.stats.volume_ml as f32, s.layers.bottom_count));
        assert_eq!(f.machine_name, p.name);
        assert_eq!((f.slicer.aa_flag, f.slicer.aa_level, f.slicer.per_layer_settings), (0x0F, 4, 0x40));
        assert_eq!((f.slicer.modified_minutes, f.slicer.transition_layers), (29_000_000, s.layers.transition_count));
        assert_eq!(f.large_preview.as_ref().map(|p| (p.width, p.height)), Some(LARGE_PREVIEW));
        assert_eq!(f.small_preview.as_ref().map(|p| (p.width, p.height)), Some(SMALL_PREVIEW));
        assert_eq!(f.layers.len(), job.layers.len());
        for (i, (got, want)) in (0u32..).zip(f.layers.iter().zip(&job.layers)) {
            assert_eq!((got.z, got.exposure, got.light_off), (want.z, want.exposure, want.light_off), "layer {i}");
            assert_eq!(got.phases, Phases::from_travel(&s.layer_motion(i).travel), "layer {i}");
            assert_eq!(got.runs, normalised(&want.runs), "layer {i}");
        }
        let (bottom, transition) = (s.layers.bottom_count as usize, s.layers.transition_count as usize);
        assert!(f.layers[bottom].phases.lift_height > f.phases.lift_height, "a transition layer steps from the bottom motion");
        assert_eq!(f.layers[bottom + transition].phases, f.phases);
    }

    #[test]
    fn encrypted_sections_follow_one_another() {
        let job = tiny();
        let bytes = write_ctb(&job, &tiny_previews(), &encrypted()).unwrap();
        let f = read_ctb(&bytes).unwrap();
        // UVtools' order (`CTBEncryptedFile.EncodeInternally`): header, settings, previews,
        // machine name, disclaimer, resin parameters, layer pointers, layers, then the signature.
        assert_eq!((u32_at(&bytes, 4), u32_at(&bytes, 8), u32_at(&bytes, 20)), (288, 48, 32));
        let (large, small) = (tiny_previews().0[0].clone(), tiny_previews().0[1].clone());
        let preview_size = |p: &Preview| (PREVIEW_HEADER_SIZE + encode_preview(p).unwrap().len()) as u32;
        assert_eq!(f.header.large_preview_offset, 48 + 288);
        assert_eq!(f.header.small_preview_offset, f.header.large_preview_offset + preview_size(&large));
        let name_at = f.header.small_preview_offset + preview_size(&small);
        let name = job.profile.name.as_bytes();
        assert_eq!((f.slicer.machine_name_offset, f.slicer.machine_name_size), (name_at, name.len() as u32), "no NUL, as UVtools writes it");
        let disclaimer_at = name_at as usize + name.len();
        assert!(bytes[disclaimer_at..].starts_with(b"Layout and record format"));
        let resin_at = disclaimer_at + 320;
        let table = f.header.layer_table_offset as usize;
        assert_eq!(table, resin_at + encrypted::RESIN_SIZE + name.len(), "the resin parameters end with the machine name");
        // Each pointer is to a definition, its data right after it.
        let mut at = table + 3 * 16;
        for i in 0..3 {
            assert_eq!((u32_at(&bytes, table + 16 * i), u32_at(&bytes, table + 16 * i + 8)), (at as u32, 0x58), "layer {i}");
            assert_eq!(u32_at(&bytes, at + 16), at as u32 + 0x58, "layer {i}");
            at += 0x58 + u32_at(&bytes, at + 24) as usize;
        }
        // The signature last, between its markers.
        let signature_at = u32_at(&bytes, 24) as usize;
        assert_eq!(signature_at, at + 8);
        assert_eq!((u32_at(&bytes, at), u32_at(&bytes, at + 4), u32_at(&bytes, signature_at + 32)), (0x4220_52FA, 0, 0x6D42_32B3));
        assert_eq!(signature_at + 36, bytes.len());
    }

    #[test]
    fn an_encrypted_file_has_a_key_and_says_what_uvtools_says() {
        let job = tiny();
        // Key 0 would leave the layers unciphered; UVtools writes its own key in its place.
        let opts = CtbOptions { encryption_key: 0, ..encrypted() };
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &opts).unwrap()).unwrap();
        assert_eq!(f.header.encryption_key, encrypted::UNSET_KEY);
        assert_eq!(f.layers.iter().map(|l| l.runs.clone()).collect::<Vec<_>>(), job.layers.iter().map(|l| normalised(&l.runs)).collect::<Vec<_>>());
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &CtbOptions { encryption_key: 5, ..encrypted() }).unwrap()).unwrap();
        assert_eq!(f.header.encryption_key, 5);
        // The anti-aliasing flag is always on, the level within 1 to 16.
        let mut job = tiny();
        job.settings.slicing.gamma = 0.0;
        let f = read_ctb(&write_ctb(&job, &tiny_previews(), &encrypted()).unwrap()).unwrap();
        assert_eq!((f.slicer.aa_flag, f.slicer.aa_level), (0x0F, 1));
        // One wait before cure in the settings, written twice; the bottom one is in the layers.
        let mut job = tiny();
        (job.settings.exposure.light_off, job.settings.exposure.bottom_light_off) = (1.5, 4.0);
        for (i, layer) in (0u32..).zip(&mut job.layers) {
            layer.light_off = job.settings.layer_motion(i).light_off as f32;
        }
        let bytes = write_ctb(&job, &tiny_previews(), &encrypted()).unwrap();
        let f = read_ctb(&bytes).unwrap();
        assert_eq!((f.rest_after_retract, f.bottom_rest_after_retract, f.layers[0].light_off), (1.5, 4.0, 4.0));
        let mut plain = bytes[encrypted::HEADER_SIZE..encrypted::HEADER_SIZE + encrypted::SETTINGS_SIZE].to_vec();
        encrypted::decrypt(&mut plain).unwrap();
        let f32_at = |at: usize| f32::from_le_bytes(plain[at..at + 4].try_into().unwrap());
        assert_eq!((f32_at(180), f32_at(216), f32_at(48), f32_at(116)), (1.5, 1.5, 0.0, 0.0), "the waits, not the light-off delays");
    }

    #[test]
    fn per_layer_settings_are_on_only_when_a_layer_strays() {
        let per_layer = |job: &SlicedJob| read_ctb(&write_ctb(job, &tiny_previews(), &encrypted()).unwrap()).unwrap().slicer.per_layer_settings;
        // The layers timed as the slicer would for `bottom` bottom and `transition` transition
        // layers.
        let timed = |mut job: SlicedJob, bottom: u32, transition: u32| {
            (job.settings.layers.bottom_count, job.settings.layers.transition_count) = (bottom, transition);
            for (i, layer) in (0u32..).zip(&mut job.layers) {
                (layer.exposure, layer.light_off) = (job.settings.exposure_for(i), job.settings.layer_motion(i).light_off as f32);
            }
            job
        };
        // Each layer follows the settings of its kind, bottom or regular.
        assert_eq!(per_layer(&timed(two_phase(tiny()), 1, 0)), 0);
        assert_eq!(per_layer(&timed(two_phase(tiny()), 3, 0)), 0);
        // A transition layer's exposure may step; the same layer exposed alike but moving between
        // the bottom and regular motion may not.
        let mut alike = tiny();
        let m = &mut alike.settings.motion;
        (m.bottom_lift_distance_fast, m.bottom_lift_distance_slow, m.bottom_lift_speed_fast, m.bottom_lift_speed_slow) =
            (m.lift_distance_fast, m.lift_distance_slow, m.lift_speed_fast, m.lift_speed_slow);
        (m.bottom_retract_distance_slow, m.bottom_retract_speed_fast, m.bottom_retract_speed_slow) =
            (m.retract_distance_slow, m.retract_speed_fast, m.retract_speed_slow);
        alike.settings.exposure.bottom_light_off = alike.settings.exposure.light_off;
        let alike = timed(alike, 1, 1);
        assert_ne!(alike.layers[1].exposure, alike.settings.exposure.normal as f32, "the transition layer's exposure steps");
        assert_eq!(per_layer(&alike), 0);
        assert_eq!(per_layer(&timed(two_phase(tiny()), 1, 1)), 0x40);
        // One layer exposed apart from the rest.
        let mut job = timed(tiny(), 3, 0);
        job.layers[2].exposure += 1.0;
        assert_eq!(per_layer(&job), 0x40);
    }

    /// One bottom layer, then two regular ones. On 1 mm pixels, layer 0 lights 4 mm² and layer 1
    /// 100 mm²: with dynamic lift from 0.5 mm at 10 mm² to two_phase's 1.5 mm at 50 mm², layer 1
    /// (peeling layer 0) lifts 0.5 mm slowly, layer 2 1.5 mm. The encrypted CTB and plain v4 write
    /// each layer's own lift and say so; without dynamic lift both layers lift alike.
    #[test]
    fn dynamic_lift_writes_each_layers_own_lift() {
        let mut job = two_phase(tiny());
        (job.settings.layers.bottom_count, job.settings.layers.transition_count) = (1, 0);
        for (i, layer) in (0u32..).zip(&mut job.layers) {
            (layer.exposure, layer.light_off) = (job.settings.exposure_for(i), job.settings.layer_motion(i).light_off as f32);
        }
        (job.layers[0].lit, job.layers[1].lit) = (4, 100);
        let m = &mut job.settings.motion;
        (m.lift_area_small, m.lift_area_large, m.lift_distance_slow_small, m.lift_speed_slow_small) = (10.0, 50.0, 0.5, 30.0);
        let plain = CtbOptions { format: CtbFormat::V2, version: 4, ..CtbOptions::default() };
        for opts in [encrypted(), plain] {
            let what = format!("{:?}", opts.format);
            let off = read_ctb(&write_ctb(&job, &tiny_previews(), &opts).unwrap()).unwrap();
            assert_eq!(off.slicer.per_layer_settings, 0, "{what}");
            assert_eq!(off.layers[1].phases, off.layers[2].phases, "{what}");
            let mut on = job.clone();
            on.settings.motion.dynamic_lift = true;
            let f = read_ctb(&write_ctb(&on, &tiny_previews(), &opts).unwrap()).unwrap();
            assert_eq!(f.slicer.per_layer_settings, 0x40, "{what}");
            for (i, got) in (0u32..).zip(&f.layers) {
                assert_eq!(got.phases, Phases::from_travel(&on.layer_motion(i).travel), "{what} layer {i}");
            }
            assert_eq!((on.layer_motion(1).travel.lift_distance_slow, on.layer_motion(2).travel.lift_distance_slow), (0.5, 1.5));
            assert!(f.layers[1].phases.lift_height < f.layers[2].phases.lift_height, "{what}");
            assert_eq!(f.phases, Phases::from_travel(&on.settings.motion.regular()), "{what}: the regular lift as the global");
        }
    }

    #[test]
    fn an_encrypted_file_cut_inside_its_end_marker_is_refused() {
        let good = write_ctb(&tiny(), &tiny_previews(), &encrypted()).unwrap();
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(read_ctb(&bad).is_err());
        assert!(read_ctb(&good[..good.len() - 4]).is_err());
    }

    #[test]
    fn a_tampered_encrypted_file_is_refused() {
        let good = write_ctb(&tiny(), &tiny_previews(), &encrypted()).unwrap();
        assert!(read_ctb(&good).is_ok());
        let signature_at = u32_at(&good, 24) as usize;
        // The signature covers only the checksum, the settings' first AES block: CBC keeps a
        // change elsewhere to the blocks it touches, which only their own checks can catch.
        for at in [48, 48 + 7, 48 + 15, signature_at, signature_at + 31] {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            assert!(read_ctb(&bad).is_err(), "byte {at} flipped");
        }
        // A new checksum without a new signature.
        let resigned = with_settings(&good, |s| s[0] ^= 1);
        assert!(read_ctb(&resigned).is_err());
        let mut v6 = good;
        v6[16..20].copy_from_slice(&6u32.to_le_bytes());
        assert!(read_ctb(&v6).is_err(), "only versions 4 and 5 are read");
    }

    #[test]
    fn hostile_encrypted_files_are_errors_not_panics() {
        let good = write_ctb(&tiny(), &tiny_previews(), &encrypted()).unwrap();
        for len in 0..good.len() {
            assert!(read_ctb(&good[..len]).is_err(), "cut to {len} bytes");
        }
        let mut rng = XorShift(0x0BAD_5EED_1234_5678);
        for _ in 0..2000 {
            let mut flipped = good.clone();
            for _ in 0..1 + rng.next() % 4 {
                let at = (rng.next() % flipped.len() as u64) as usize;
                flipped[at] ^= 1 << (rng.next() % 8);
            }
            let _ = read_ctb(&flipped);
            let noise: Vec<u8> = (0..rng.next() % 600).map(|_| rng.next() as u8).collect();
            let mut with_header = good[..48].to_vec();
            with_header.extend_from_slice(&noise);
            let _ = read_ctb(&with_header);
        }
        let len = good.len() as u32;
        // Header offsets and sizes.
        for at in [4usize, 8, 20, 24] {
            for v in [0, 1, 15, 17, len - 1, len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = good.clone();
                bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
                if v != u32_at(&good, at) {
                    assert!(read_ctb(&bad).is_err(), "{v:#x} at {at}");
                }
            }
        }
        // Offsets and counts in the settings, signed as the writer signs them.
        let table = read_ctb(&good).unwrap().header.layer_table_offset as usize;
        for at in [8usize, 56, 60, 64, 68, 72, 160, 164] {
            for v in [len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let bad = with_settings(&good, |s| s[at..at + 4].copy_from_slice(&v.to_le_bytes()));
                assert!(read_ctb(&bad).is_err(), "{v:#x} at settings {at}");
            }
        }
        // A pointer, a definition's data offset and size, its encrypted span's size.
        let def = u32_at(&good, table) as usize;
        for at in [table, table + 4, def + 16, def + 20, def + 24, def + 36] {
            for v in [len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = good.clone();
                bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
                assert!(read_ctb(&bad).is_err(), "{v:#x} at {at}");
            }
        }
    }
}
