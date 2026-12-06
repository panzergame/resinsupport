// SPDX-License-Identifier: AGPL-3.0-or-later
// Ported from UVtools (AGPL-3.0, https://github.com/sn4k3/UVtools) at 940a9db:
// `UVtools.Core/FileFormats/ChituboxFile.cs` (`SlicerInfo`, `PrintParametersV4`,
// `ResinParameters`, `LayerDef`, `LayerDefEx`, the per-version property setters,
// `SanitizeMagicVersion`, `OnBeforeEncode`, `EncodeInternally`, `DecodeInternally`,
// `LayerDef.EncodeCbddlpImage`) and `UVtools.Core/FileFormats/BitPlaneRle.cs` (`EncodePlane`,
// `DecodePlane`, `CountsToGray`); see ATTRIBUTION.md, licence text in
// `licenses/LICENSE-AGPL-UVtools`.
//
// Where this differs from UVtools, on purpose:
// - Plain v4 and v5 files carry magic 0x12FD0106, as Chitubox writes them; UVtools' converter keeps
//   0x12FD0086 unless the file is named `.v4.ctb` or `.v5.ctb`.
// - A layer key of 0 writes the layers unciphered; UVtools draws a random key instead
//   (`CtbOptions::encryption_key`, so the same job writes the same bytes).
// - v3 lifts and retracts in one phase as v2 does (the whole lift at the speed that peels the layer
//   off): its fields have no second phase.
// - The reader refuses what UVtools would read anyway: layer data adding up to more than the file,
//   CBDDLP layers sharing more data than the file holds, a plane running off the image.

//! Plain CTB versions 3 to 5, the UniFormation GKtwo's CTB (version 4 under its own magic) and
//! CBDDLP, the Anycubic Photon's `.photon`, which stores each layer as one bit plane per
//! anti-aliasing level.
//!
//! v3 adds, before each layer's data, an extended definition (`LayerDefEx`, 84 bytes): the layer's
//! own lift, retract and light power. v4 adds the second lift and retract phases, the waits, the
//! disclaimer and the print parameters v4 after the slicer info; v5 the resin parameters after them.

use std::collections::HashMap;

use resin_slice::{Cancel, CtbFormat, PrintSettings, Progress, Run, SlicedJob};

use super::{
    CtbFile, CtbLayer, CtbOptions, HEADER_SIZE, Header, LAYER_DEF_SIZE, LayerDef, MAGIC, MAX_LAYERS, MAX_NAME_BYTES, MAX_RESOLUTION, PAGE,
    PRINT_PARAMS_SIZE, Phases, PrintParams, Reader, SLICER_INFO_SIZE, SOFTWARE_VERSION, SlicerInfo, aa_flag, aa_level, cost, crypt, decode_layer,
    encode_layer, encode_preview, large_and_small, put_f32, put_u32, read_preview, section, v2_lift_speed, v2_retract_speed, write_preview,
};
use crate::IoError;

/// Plain CTB v4 and v5 (`MAGIC_CTBv4`).
pub const MAGIC_V4: u32 = 0x12FD_0106;
/// The UniFormation GKtwo's CTB, version 4 (`MAGIC_CTBv4_GKtwo`).
pub const MAGIC_GKTWO: u32 = 0xFF22_0810;
/// CBDDLP, the Anycubic Photon's `.photon` (`MAGIC_CBDDLP`).
pub const MAGIC_CBDDLP: u32 = 0x12FD_0019;
/// The version GKtwo files are written in.
pub const GKTWO_VERSION: u32 = 4;
/// The version CBDDLP files are written in: the one with print parameters.
pub const CBDDLP_VERSION: u32 = 2;
/// The extended layer definition before each layer's data, v3 on.
pub const LAYER_DEF_EX_SIZE: usize = 84;
/// The print parameters v4, their reserved tail included.
pub const PRINT_PARAMS_V4_SIZE: usize = 464;

const V4_RESERVED: usize = 380;
const GKTWO_DISCLAIMER: &str = "Layout and record format for the jxs,ctb and cbddlp file types are the copyrighted programs or codes of CBD Technology (China) Inc.The Customer or User shall not in any manner reproduce, distribute, modify, decompile, disassemble, decrypt, extract, reverse engineer, lease, assign, or sublicense the said programs or codes.";
/// `Four1` and `Four2` in the print parameters v4: always 4.
const FOUR: f32 = 4.0;
/// `Unknown3` in the print parameters v4.
const V4_UNKNOWN_3: u32 = 5;
/// The pixels one byte of a bit plane holds at most (`RLE8EncodingLimit`).
const PLANE_RUN: u64 = 125;
const MAX_PLANES: u32 = 16;
/// The runs a CBDDLP file may decode to, every layer's together: layers sharing their planes would
/// otherwise let a small file ask for any number of them.
const MAX_CBDDLP_RUNS: usize = 16 << 20;

/// The second half of the print parameters, v4 on. Heights in mm, speeds in mm/min, times in
/// seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PrintParamsV4 {
    pub bottom_retract_speed: f32,
    pub bottom_retract_speed_2: f32,
    pub four_1: f32,
    pub four_2: f32,
    /// The wait before each exposure.
    pub rest_after_retract: f32,
    pub rest_after_lift: f32,
    /// The wait after each exposure.
    pub rest_before_lift: f32,
    pub bottom_retract_height_2: f32,
    pub unknown_3: u32,
    pub last_layer_index: u32,
    pub disclaimer_offset: u32,
    pub disclaimer_size: u32,
    /// 0 before v5.
    pub resin_offset: u32,
}

impl PrintParamsV4 {
    fn write(&self, out: &mut Vec<u8>) {
        put_f32(out, self.bottom_retract_speed);
        put_f32(out, self.bottom_retract_speed_2);
        put_u32(out, 0);
        put_f32(out, self.four_1);
        put_u32(out, 0);
        put_f32(out, self.four_2);
        for v in [self.rest_after_retract, self.rest_after_lift, self.rest_before_lift, self.bottom_retract_height_2, 0.0] {
            put_f32(out, v);
        }
        for v in [0, self.unknown_3, self.last_layer_index, 0, 0, 0, 0, self.disclaimer_offset, self.disclaimer_size, self.resin_offset] {
            put_u32(out, v);
        }
        out.resize(out.len() + V4_RESERVED, 0);
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let (bottom_retract_speed, bottom_retract_speed_2) = (r.f32()?, r.f32()?);
        r.skip(4)?;
        let four_1 = r.f32()?;
        r.skip(4)?;
        let four_2 = r.f32()?;
        let (rest_after_retract, rest_after_lift, rest_before_lift, bottom_retract_height_2) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?);
        r.skip(8)?;
        let (unknown_3, last_layer_index) = (r.u32()?, r.u32()?);
        r.skip(16)?;
        Ok(PrintParamsV4 {
            bottom_retract_speed,
            bottom_retract_speed_2,
            four_1,
            four_2,
            rest_after_retract,
            rest_after_lift,
            rest_before_lift,
            bottom_retract_height_2,
            unknown_3,
            last_layer_index,
            disclaimer_offset: r.u32()?,
            disclaimer_size: r.u32()?,
            resin_offset: r.u32()?,
        })
    }
}

/// The extended definition before a layer's data, v3 on: the table's entry again, then the
/// layer's own motion. v3 fills only the first phases and the light power.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LayerDefEx {
    def: LayerDef,
    /// This definition and the layer's data, bytes.
    total_size: u32,
    phases: Phases,
    rest_before_lift: f32,
    rest_after_lift: f32,
    rest_after_retract: f32,
    light_pwm: f32,
}

impl LayerDefEx {
    fn write(&self, out: &mut Vec<u8>) {
        self.def.write(out);
        put_u32(out, self.total_size);
        let p = &self.phases;
        for v in [
            p.lift_height,
            p.lift_speed,
            p.lift_height_2,
            p.lift_speed_2,
            p.retract_speed,
            p.retract_height_2,
            p.retract_speed_2,
            self.rest_before_lift,
            self.rest_after_lift,
            self.rest_after_retract,
            self.light_pwm,
        ] {
            put_f32(out, v);
        }
    }

    fn read(r: &mut Reader) -> Result<Self, IoError> {
        let def = LayerDef::read(r)?;
        let total_size = r.u32()?;
        let phases = Phases {
            lift_height: r.f32()?,
            lift_speed: r.f32()?,
            lift_height_2: r.f32()?,
            lift_speed_2: r.f32()?,
            retract_speed: r.f32()?,
            retract_height_2: r.f32()?,
            retract_speed_2: r.f32()?,
        };
        Ok(LayerDefEx {
            def,
            total_size,
            phases,
            rest_before_lift: r.f32()?,
            rest_after_lift: r.f32()?,
            rest_after_retract: r.f32()?,
            light_pwm: r.f32()?,
        })
    }
}

/// Which plain CTB to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plain {
    /// Version 3, 4 or 5.
    Ctb(u32),
    GkTwo,
}

/// How `travel` is written: both phases from v4 on; in v3 one phase each way, as v2 moves, with
/// the regular retract speed for every layer since v3 has no bottom retract speed of its own.
fn phases_of(s: &PrintSettings, travel: &resin_slice::Travel, v4: bool) -> Phases {
    if v4 {
        return Phases::from_travel(travel);
    }
    Phases {
        lift_height: travel.lift_distance() as f32,
        lift_speed: v2_lift_speed(travel) as f32,
        retract_speed: v2_retract_speed(&s.motion.regular()) as f32,
        ..Phases::default()
    }
}

/// Whether some layer differs from what the file's globals give its kind of layer, bottom or
/// regular, as UVtools tells it (`OnBeforeEncode`, `UsingPerLayerSettings`): the transition
/// layers do.
fn per_layer(job: &SlicedJob, v4: bool) -> bool {
    let (s, e) = (&job.settings, &job.settings.exposure);
    let globals = |bottom: bool| {
        let (exposure, wait, travel) =
            if bottom { (e.bottom, e.bottom_light_off, s.motion.bottom()) } else { (e.normal, e.light_off, s.motion.regular()) };
        (exposure as f32, wait as f32, phases_of(s, &travel, v4))
    };
    let (bottom, regular) = (globals(true), globals(false));
    (0u32..).zip(&job.layers).any(|(i, l)| {
        let (exposure, wait, phases) = if i < s.layers.bottom_count { bottom } else { regular };
        l.exposure != exposure || l.light_off != wait || phases_of(s, &job.layer_motion(i).travel, v4) != phases
    })
}

/// The light power of layer `i`: the bottom layers' for them, the regular one for the others.
fn light_pwm(s: &PrintSettings, i: u32) -> f32 {
    f32::from(if i < s.layers.bottom_count { s.exposure.bottom_power } else { s.exposure.power })
}

fn offset(v: usize) -> Result<u32, IoError> {
    u32::try_from(v).map_err(|_| IoError::TooLarge("the previews, settings and layer table pass 4 GiB".into()))
}

/// `job` as a plain CTB file, version 3 to 5, or a GKtwo one.
pub(crate) fn write_plain(
    job: &SlicedJob,
    previews: &super::Previews,
    opts: &CtbOptions,
    kind: Plain,
    progress: &Progress,
    cancel: &Cancel,
) -> Result<Vec<u8>, IoError> {
    let (version, magic) = match kind {
        Plain::Ctb(v @ 3) => (v, MAGIC),
        Plain::Ctb(v @ (4 | 5)) => (v, MAGIC_V4),
        Plain::Ctb(v) => return Err(IoError::Format(format!("plain CTB version {v} is not written here"))),
        Plain::GkTwo => (GKTWO_VERSION, MAGIC_GKTWO),
    };
    let v4 = version >= 4;
    let (p, s, e, m) = (&job.profile, &job.settings, &job.settings.exposure, &job.settings.motion);
    let count = u32::try_from(job.layers.len()).map_err(|_| IoError::TooLarge("too many layers".into()))?;
    if count == 0 {
        return Err(IoError::Format("the job has no layers".into()));
    }
    let pixels = u64::from(p.resolution_x) * u64::from(p.resolution_y);
    let (large_preview, small_preview) = large_and_small(previews)?;
    let large = encode_preview(large_preview)?;
    let small = encode_preview(small_preview)?;
    let name = p.name.as_bytes();
    let (bottom, regular) = (m.bottom(), m.regular());
    let (bottom_phases, phases) = (Phases::from_travel(&bottom), Phases::from_travel(&regular));
    // v4 on, the wait before each exposure is its own field, and the light-off delays are 0
    // (UVtools' `WaitTimeBeforeCure` setter).
    let light_off = |wait: f64| if v4 { 0.0 } else { wait as f32 };

    // The header is written last, once every offset is known.
    let mut out = vec![0; HEADER_SIZE];
    let large_at = out.len();
    write_preview(&mut out, large_preview, &large);
    let small_at = out.len();
    write_preview(&mut out, small_preview, &small);
    let params_at = out.len();
    let volume = job.stats.volume_ml;
    let params = if v4 {
        PrintParams {
            bottom_lift_height: bottom_phases.lift_height,
            bottom_lift_speed: bottom_phases.lift_speed,
            lift_height: phases.lift_height,
            lift_speed: phases.lift_speed,
            retract_speed: phases.retract_speed,
            ..PrintParams::default()
        }
    } else {
        PrintParams {
            bottom_lift_height: bottom.lift_distance() as f32,
            bottom_lift_speed: v2_lift_speed(&bottom) as f32,
            lift_height: regular.lift_distance() as f32,
            lift_speed: v2_lift_speed(&regular) as f32,
            retract_speed: v2_retract_speed(&regular) as f32,
            ..PrintParams::default()
        }
    };
    PrintParams {
        volume_ml: volume as f32,
        weight_g: (volume * s.estimates.resin_density) as f32,
        cost: cost(job) as f32,
        bottom_light_off_delay: light_off(e.bottom_light_off),
        light_off_delay: light_off(e.light_off),
        bottom_layer_count: s.layers.bottom_count,
        marker: 0,
        ..params
    }
    .write(&mut out);

    let slicer_at = out.len();
    let name_at = slicer_at + SLICER_INFO_SIZE;
    let disclaimer = if kind == Plain::GkTwo { GKTWO_DISCLAIMER } else { super::encrypted::DISCLAIMER };
    let disclaimer_at = name_at + name.len();
    let v4_at = disclaimer_at + disclaimer.len();
    let aa = aa_level(s);
    let mut slicer = SlicerInfo {
        machine_name_offset: offset(name_at)?,
        machine_name_size: offset(name.len())?,
        aa_flag: aa_flag(aa),
        per_layer_settings: if per_layer(job, v4) { (version * 0x10) as u8 } else { 0 },
        modified_minutes: opts.modified_minutes,
        aa_level: aa,
        software_version: SOFTWARE_VERSION,
        transition_layers: s.layers.transition_count,
        ..SlicerInfo::default()
    };
    if v4 {
        slicer = SlicerInfo {
            bottom_lift_height_2: bottom_phases.lift_height_2,
            bottom_lift_speed_2: bottom_phases.lift_speed_2,
            lift_height_2: phases.lift_height_2,
            lift_speed_2: phases.lift_speed_2,
            retract_height_2: phases.retract_height_2,
            retract_speed_2: phases.retract_speed_2,
            rest_after_retract: e.light_off as f32,
            print_params_v4_offset: offset(v4_at)?,
            ..slicer
        };
    }
    slicer.write(&mut out);
    out.extend_from_slice(name);
    if v4 {
        out.extend_from_slice(disclaimer.as_bytes());
        let resin_at = v4_at + PRINT_PARAMS_V4_SIZE;
        PrintParamsV4 {
            bottom_retract_speed: bottom_phases.retract_speed,
            bottom_retract_speed_2: bottom_phases.retract_speed_2,
            four_1: FOUR,
            four_2: FOUR,
            rest_after_retract: e.light_off as f32,
            rest_after_lift: 0.0,
            rest_before_lift: 0.0,
            bottom_retract_height_2: bottom_phases.retract_height_2,
            unknown_3: V4_UNKNOWN_3,
            last_layer_index: count - 1,
            disclaimer_offset: offset(disclaimer_at)?,
            disclaimer_size: offset(disclaimer.len())?,
            resin_offset: if version >= 5 { offset(resin_at)? } else { 0 },
        }
        .write(&mut out);
        if version >= 5 {
            // UVtools' default resin: no colour, no type, no name.
            super::encrypted::write_resin_named(&mut out, "", "", &p.name, s.estimates.resin_density as f32)?;
        }
    }

    let table_at = out.len();
    out.resize(table_at + LAYER_DEF_SIZE * job.layers.len(), 0);
    let header = Header {
        magic,
        version,
        bed: [p.display_x as f32, p.display_y as f32, p.build_height as f32],
        total_height: job.layers.last().map_or(0.0, |l| l.z),
        layer_height: s.layers.height as f32,
        exposure: e.normal as f32,
        bottom_exposure: e.bottom as f32,
        light_off_delay: light_off(e.light_off),
        bottom_layers: s.layers.bottom_count,
        resolution_x: p.resolution_x,
        resolution_y: p.resolution_y,
        large_preview_offset: offset(large_at)?,
        layer_table_offset: offset(table_at)?,
        layer_count: count,
        small_preview_offset: offset(small_at)?,
        print_time: job.stats.print_time_s.ceil() as u32,
        // The rasterizer has already mirrored the image; this tells the printer it was.
        projector_type: u32::from(p.mirror_x),
        print_params_offset: offset(params_at)?,
        print_params_size: PRINT_PARAMS_SIZE as u32,
        aa_level: 1,
        light_pwm: e.power.into(),
        bottom_light_pwm: e.bottom_power.into(),
        encryption_key: opts.encryption_key,
        slicer_info_offset: offset(slicer_at)?,
        slicer_info_size: SLICER_INFO_SIZE as u32,
    };
    let mut bytes = Vec::with_capacity(HEADER_SIZE);
    header.write(&mut bytes);
    if let Some(dst) = out.get_mut(..HEADER_SIZE) {
        dst.copy_from_slice(&bytes);
    }

    progress.begin(job.layers.len());
    for (i, layer) in (0u32..).zip(&job.layers) {
        if cancel.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        let mut data = encode_layer(&layer.runs, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        crypt(&mut data, opts.encryption_key, i);
        let data_at = out.len() as u64 + LAYER_DEF_EX_SIZE as u64;
        let data_size = u32::try_from(data.len()).map_err(|_| IoError::TooLarge(format!("layer {i} is over 4 GiB")))?;
        let def = LayerDef {
            z: layer.z,
            exposure: layer.exposure,
            light_off: light_off(f64::from(layer.light_off)),
            data_offset: (data_at % PAGE) as u32,
            data_size,
            page: u32::try_from(data_at / PAGE).map_err(|_| IoError::TooLarge("the file is too large".into()))?,
            // The table entry and the extended definition together (`LayerDef` + `LayerDefEx.TABLE_SIZE`).
            table_size: LAYER_DEF_EX_SIZE as u32,
        };
        let ex = LayerDefEx {
            def,
            total_size: (LAYER_DEF_EX_SIZE as u32).saturating_add(data_size),
            phases: phases_of(s, &job.layer_motion(i).travel, v4),
            rest_before_lift: 0.0,
            rest_after_lift: 0.0,
            rest_after_retract: if v4 { layer.light_off } else { 0.0 },
            light_pwm: light_pwm(s, i),
        };
        let mut entry = Vec::with_capacity(LAYER_DEF_EX_SIZE);
        ex.write(&mut entry);
        out.extend_from_slice(&entry);
        out.extend_from_slice(&data);
        entry.truncate(LAYER_DEF_SIZE);
        let slot = table_at + i as usize * LAYER_DEF_SIZE;
        if let Some(dst) = out.get_mut(slot..slot + LAYER_DEF_SIZE) {
            dst.copy_from_slice(&entry);
        }
        progress.advance();
    }
    Ok(out)
}

/// Read a plain CTB file of version 3 to 5, or a GKtwo one, as hostile input.
pub(super) fn read_plain(bytes: &[u8], header: Header) -> Result<CtbFile, IoError> {
    let version = header.version;
    let v4 = version >= 4;
    let (rx, ry) = check_header(&header)?;
    let count = header.layer_count as usize;
    let params = PrintParams::read(&mut Reader::at(bytes, header.print_params_offset.into(), PRINT_PARAMS_SIZE)?)?;
    let (slicer, machine_name) = read_slicer(bytes, &header)?;
    let params_v4 = if v4 {
        if slicer.print_params_v4_offset == 0 {
            return Err(IoError::Format("a v4 file without its print parameters v4".into()));
        }
        Some(PrintParamsV4::read(&mut Reader::at(bytes, slicer.print_params_v4_offset.into(), PRINT_PARAMS_V4_SIZE)?)?)
    } else {
        None
    };
    let large_preview = read_preview(bytes, header.large_preview_offset)?;
    let small_preview = read_preview(bytes, header.small_preview_offset)?;

    let mut table = Reader::at(bytes, header.layer_table_offset.into(), LAYER_DEF_SIZE * count)?;
    let pixels = u64::from(rx) * u64::from(ry);
    let mut layers = Vec::with_capacity(count);
    // Plain CTB files never share a layer's data: what is read may not add up to more than the file.
    let mut read = 0u64;
    for i in 0..header.layer_count {
        let def = LayerDef::read(&mut table)?;
        let at = u64::from(def.page) * PAGE + u64::from(def.data_offset);
        read += u64::from(def.data_size) + LAYER_DEF_EX_SIZE as u64;
        if read > bytes.len() as u64 {
            return Err(IoError::Format("the layers' data adds up to more than the file".into()));
        }
        let ex_at = at.checked_sub(LAYER_DEF_EX_SIZE as u64).ok_or_else(|| IoError::Format(format!("layer {i} starts before the file")))?;
        let ex = LayerDefEx::read(&mut Reader::at(bytes, ex_at, LAYER_DEF_EX_SIZE)?)?;
        let mut data = section(bytes, at, def.data_size.into())?.to_vec();
        crypt(&mut data, header.encryption_key, i);
        let runs = decode_layer(&data, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        let (light_off, phases) = if v4 {
            (ex.rest_after_retract, ex.phases)
        } else {
            let p = ex.phases;
            (def.light_off, Phases { lift_height: p.lift_height, lift_speed: p.lift_speed, retract_speed: p.retract_speed, ..Phases::default() })
        };
        layers.push(CtbLayer { z: def.z, exposure: def.exposure, light_off, phases, runs });
    }
    let (bottom_phases, phases, bottom_rest, rest) = match params_v4 {
        Some(v) => (
            Phases {
                lift_height: params.bottom_lift_height,
                lift_speed: params.bottom_lift_speed,
                lift_height_2: slicer.bottom_lift_height_2,
                lift_speed_2: slicer.bottom_lift_speed_2,
                retract_speed: v.bottom_retract_speed,
                retract_height_2: v.bottom_retract_height_2,
                retract_speed_2: v.bottom_retract_speed_2,
            },
            Phases {
                lift_height: params.lift_height,
                lift_speed: params.lift_speed,
                lift_height_2: slicer.lift_height_2,
                lift_speed_2: slicer.lift_speed_2,
                retract_speed: params.retract_speed,
                retract_height_2: slicer.retract_height_2,
                retract_speed_2: slicer.retract_speed_2,
            },
            // The bottom layers' wait has no field of its own: the first bottom layer's, as UVtools
            // reads it.
            layers.first().filter(|_| header.bottom_layers > 0).map_or(0.0, |l| l.light_off),
            v.rest_after_retract,
        ),
        None => {
            let first = |lift_height, lift_speed| Phases { lift_height, lift_speed, retract_speed: params.retract_speed, ..Phases::default() };
            (first(params.bottom_lift_height, params.bottom_lift_speed), first(params.lift_height, params.lift_speed), 0.0, 0.0)
        }
    };
    Ok(CtbFile {
        format: CtbFormat::V2,
        header,
        params,
        slicer,
        params_v4,
        bottom_phases,
        phases,
        bottom_rest_after_retract: bottom_rest,
        rest_after_retract: rest,
        machine_name,
        large_preview,
        small_preview,
        layers,
    })
}

/// The resolution, once the header's sizes and counts are known to be in range.
fn check_header(header: &Header) -> Result<(u32, u32), IoError> {
    let (rx, ry) = (header.resolution_x, header.resolution_y);
    if !(1..=MAX_RESOLUTION).contains(&rx) || !(1..=MAX_RESOLUTION).contains(&ry) {
        return Err(IoError::Format(format!("bad screen resolution {rx} × {ry}")));
    }
    if header.layer_count > MAX_LAYERS {
        return Err(IoError::TooLarge(format!("{} layers", header.layer_count)));
    }
    if (header.print_params_size as usize) < PRINT_PARAMS_SIZE {
        return Err(IoError::Format("the print parameters are too short".into()));
    }
    Ok((rx, ry))
}

/// The slicer info and the machine name; none at offset 0.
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
    Ok((slicer, String::from_utf8_lossy(name).trim_end_matches('\0').to_owned()))
}

/// The planes an `aa`-level file splits a layer into, and the grey from which a pixel is on in
/// each: 127 with one plane, else 255, then down in even steps (`EncodeCbddlpImage`).
fn thresholds(aa: u32) -> Vec<u8> {
    if aa <= 1 {
        return vec![127];
    }
    (0..aa).map(|bit| (256 / aa * bit).wrapping_sub(1) as u8).collect()
}

/// `runs` as one bit plane: a pixel is on when its grey is at least `threshold`; each byte is a
/// run of at most 125 pixels, on when its high bit is set.
fn encode_plane(runs: &[Run], threshold: u8, pixels: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut pending: Option<(bool, u64)> = None;
    let flush = |out: &mut Vec<u8>, on: bool, mut len: u64| {
        while len > 0 {
            let n = len.min(PLANE_RUN);
            out.push(n as u8 | if on { 0x80 } else { 0 });
            len -= n;
        }
    };
    for r in runs.iter().filter(|r| r.len > 0) {
        total = total.checked_add(r.len).ok_or("the runs overflow")?;
        let on = r.grey >= threshold;
        match &mut pending {
            Some((o, n)) if *o == on => *n += r.len,
            _ => {
                if let Some((o, n)) = pending {
                    flush(&mut out, o, n);
                }
                pending = Some((on, r.len));
            }
        }
    }
    if let Some((o, n)) = pending {
        flush(&mut out, o, n);
    }
    if total != pixels {
        return Err(format!("the runs cover {total} pixels, not {pixels}"));
    }
    Ok(out)
}

/// A bit plane back to runs of on and off, stopping once the image is full (what follows is
/// ignored, as UVtools does); pixels it leaves out are off. At most one run per byte.
fn decode_plane(data: &[u8], pixels: u64) -> Result<Vec<(u64, bool)>, String> {
    let mut runs: Vec<(u64, bool)> = Vec::new();
    let mut at = 0u64;
    for &b in data {
        if at == pixels {
            break;
        }
        let (n, on) = (u64::from(b & 0x7F), b & 0x80 != 0);
        if n > pixels - at {
            return Err("a plane runs off the image".into());
        }
        at += n;
        match runs.last_mut() {
            Some((len, o)) if *o == on => *len += n,
            _ if n > 0 => runs.push((n, on)),
            _ => {}
        }
    }
    if at < pixels {
        runs.push((pixels - at, false));
    }
    Ok(runs)
}

/// The grey of a pixel on in `count` of `aa` planes (`CountsToGray`).
fn plane_grey(count: u32, aa: u32) -> u8 {
    let step = 256 / aa.max(1);
    (count * step).saturating_sub(1).min(255) as u8
}

/// A layer's planes merged back to runs of grey, neighbours of one grey merged.
fn planes_to_runs(planes: &[&[(u64, bool)]], aa: u32, pixels: u64) -> Vec<Run> {
    let mut next = vec![0usize; planes.len()];
    let mut left: Vec<u64> = planes.iter().map(|p| p.first().map_or(0, |r| r.0)).collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0u64;
    while at < pixels {
        let step = left.iter().copied().filter(|&l| l > 0).min().unwrap_or(pixels - at).min(pixels - at);
        let on = planes.iter().zip(&next).zip(&left).filter(|((p, n), l)| **l > 0 && p.get(**n).is_some_and(|r| r.1)).count();
        let grey = if on == 0 { 0 } else { plane_grey(on as u32, aa) };
        match runs.last_mut() {
            Some(r) if r.grey == grey => r.len += step,
            _ => runs.push(Run { len: step, grey }),
        }
        at += step;
        for ((p, n), l) in planes.iter().zip(next.iter_mut()).zip(left.iter_mut()) {
            if *l == 0 {
                continue;
            }
            *l -= step;
            if *l == 0 {
                *n += 1;
                *l = p.get(*n).map_or(0, |r| r.0);
            }
        }
    }
    runs
}

/// `job` as a CBDDLP file (the Anycubic Photon's `.photon`), version 2: no slicer info, no cipher,
/// a layer table per anti-aliasing plane, and layers whose planes are alike sharing their data.
pub(crate) fn write_cbddlp(job: &SlicedJob, previews: &super::Previews, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let (p, s, e, m) = (&job.profile, &job.settings, &job.settings.exposure, &job.settings.motion);
    let count = u32::try_from(job.layers.len()).map_err(|_| IoError::TooLarge("too many layers".into()))?;
    if count == 0 {
        return Err(IoError::Format("the job has no layers".into()));
    }
    let pixels = u64::from(p.resolution_x) * u64::from(p.resolution_y);
    let (large_preview, small_preview) = large_and_small(previews)?;
    let large = encode_preview(large_preview)?;
    let small = encode_preview(small_preview)?;
    let aa = aa_level(s).clamp(1, MAX_PLANES);
    let thresholds = thresholds(aa);

    let mut out = vec![0; HEADER_SIZE];
    let large_at = out.len();
    write_preview(&mut out, large_preview, &large);
    let small_at = out.len();
    write_preview(&mut out, small_preview, &small);
    let params_at = out.len();
    let (bottom, regular) = (m.bottom(), m.regular());
    let volume = job.stats.volume_ml;
    PrintParams {
        bottom_lift_height: bottom.lift_distance() as f32,
        bottom_lift_speed: v2_lift_speed(&bottom) as f32,
        lift_height: regular.lift_distance() as f32,
        lift_speed: v2_lift_speed(&regular) as f32,
        retract_speed: v2_retract_speed(&regular) as f32,
        volume_ml: volume as f32,
        weight_g: (volume * s.estimates.resin_density) as f32,
        cost: cost(job) as f32,
        bottom_light_off_delay: e.bottom_light_off as f32,
        light_off_delay: e.light_off as f32,
        bottom_layer_count: s.layers.bottom_count,
        marker: 0,
    }
    .write(&mut out);
    let table_at = out.len();
    let entries = job.layers.len() * thresholds.len();
    out.resize(table_at + LAYER_DEF_SIZE * entries, 0);
    let header = Header {
        magic: MAGIC_CBDDLP,
        version: CBDDLP_VERSION,
        bed: [p.display_x as f32, p.display_y as f32, p.build_height as f32],
        total_height: job.layers.last().map_or(0.0, |l| l.z),
        layer_height: s.layers.height as f32,
        exposure: e.normal as f32,
        bottom_exposure: e.bottom as f32,
        light_off_delay: e.light_off as f32,
        bottom_layers: s.layers.bottom_count,
        resolution_x: p.resolution_x,
        resolution_y: p.resolution_y,
        large_preview_offset: offset(large_at)?,
        layer_table_offset: offset(table_at)?,
        layer_count: count,
        small_preview_offset: offset(small_at)?,
        print_time: job.stats.print_time_s.ceil() as u32,
        projector_type: u32::from(p.mirror_x),
        print_params_offset: offset(params_at)?,
        print_params_size: PRINT_PARAMS_SIZE as u32,
        aa_level: thresholds.len() as u32,
        light_pwm: e.power.into(),
        bottom_light_pwm: e.bottom_power.into(),
        encryption_key: 0,
        slicer_info_offset: 0,
        slicer_info_size: 0,
    };
    let mut bytes = Vec::with_capacity(HEADER_SIZE);
    header.write(&mut bytes);
    if let Some(dst) = out.get_mut(..HEADER_SIZE) {
        dst.copy_from_slice(&bytes);
    }

    // Where each plane's data already is, by a hash of it (UVtools' `CanHash`).
    let mut written: HashMap<u64, Vec<(u64, u32)>> = HashMap::new();
    progress.begin(job.layers.len());
    let mut entry = Vec::with_capacity(LAYER_DEF_SIZE);
    for (i, layer) in job.layers.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        for (plane, &threshold) in thresholds.iter().enumerate() {
            let data = encode_plane(&layer.runs, threshold, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
            let size = u32::try_from(data.len()).map_err(|_| IoError::TooLarge(format!("layer {i} is over 4 GiB")))?;
            let hash = fnv1a(&data);
            let same = written.get(&hash).and_then(|at| {
                at.iter().copied().find(|&(a, n)| n == size && usize::try_from(a).ok().and_then(|a| out.get(a..a + data.len())) == Some(&data[..]))
            });
            let at = match same {
                Some((a, _)) => a,
                None => {
                    let a = out.len() as u64;
                    out.extend_from_slice(&data);
                    written.entry(hash).or_default().push((a, size));
                    a
                }
            };
            let def = LayerDef {
                z: layer.z,
                exposure: layer.exposure,
                light_off: layer.light_off,
                data_offset: (at % PAGE) as u32,
                data_size: size,
                page: u32::try_from(at / PAGE).map_err(|_| IoError::TooLarge("the file is too large".into()))?,
                table_size: LAYER_DEF_SIZE as u32,
            };
            entry.clear();
            def.write(&mut entry);
            let slot = table_at + (plane * job.layers.len() + i) * LAYER_DEF_SIZE;
            if let Some(dst) = out.get_mut(slot..slot + LAYER_DEF_SIZE) {
                dst.copy_from_slice(&entry);
            }
        }
        progress.advance();
    }
    Ok(out)
}

/// FNV-1a, enough to find planes written before.
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
}

/// Read a CBDDLP file, version 1 or 2, as hostile input. Layers may share their planes' data; the
/// data decoded, each block once, may not add up to more than the file.
pub(super) fn read_cbddlp(bytes: &[u8], header: Header) -> Result<CtbFile, IoError> {
    if !(1..=CBDDLP_VERSION).contains(&header.version) {
        return Err(IoError::Format(format!("CBDDLP version {} is not supported", header.version)));
    }
    let aa = if header.version == 1 || header.aa_level == 0 { 1 } else { header.aa_level };
    if aa > MAX_PLANES {
        return Err(IoError::Format(format!("{aa} anti-aliasing planes")));
    }
    let (rx, ry) = (header.resolution_x, header.resolution_y);
    if !(1..=MAX_RESOLUTION).contains(&rx) || !(1..=MAX_RESOLUTION).contains(&ry) {
        return Err(IoError::Format(format!("bad screen resolution {rx} × {ry}")));
    }
    if header.layer_count > MAX_LAYERS {
        return Err(IoError::TooLarge(format!("{} layers", header.layer_count)));
    }
    let params = if header.print_params_offset == 0 {
        PrintParams::default()
    } else {
        if (header.print_params_size as usize) < PRINT_PARAMS_SIZE {
            return Err(IoError::Format("the print parameters are too short".into()));
        }
        PrintParams::read(&mut Reader::at(bytes, header.print_params_offset.into(), PRINT_PARAMS_SIZE)?)?
    };
    let large_preview = read_preview(bytes, header.large_preview_offset)?;
    let small_preview = read_preview(bytes, header.small_preview_offset)?;

    let count = header.layer_count as usize;
    let entries = count.checked_mul(aa as usize).ok_or_else(|| IoError::TooLarge("the layer table".into()))?;
    let mut table = Reader::at(bytes, header.layer_table_offset.into(), LAYER_DEF_SIZE * entries)?;
    let defs = (0..entries).map(|_| LayerDef::read(&mut table)).collect::<Result<Vec<_>, _>>()?;
    let pixels = u64::from(rx) * u64::from(ry);
    let mut decoded: HashMap<(u64, u32), Vec<(u64, bool)>> = HashMap::new();
    let mut read = 0u64;
    let mut runs_out = 0usize;
    let mut layers = Vec::with_capacity(count);
    for i in 0..count {
        let mut keys = Vec::with_capacity(aa as usize);
        for plane in 0..aa as usize {
            let def = defs.get(plane * count + i).ok_or_else(|| IoError::Format("the layer table is cut short".into()))?;
            let key = (u64::from(def.page) * PAGE + u64::from(def.data_offset), def.data_size);
            if let std::collections::hash_map::Entry::Vacant(slot) = decoded.entry(key) {
                read += u64::from(def.data_size);
                if read > bytes.len() as u64 {
                    return Err(IoError::Format("the layers' data adds up to more than the file".into()));
                }
                let runs = decode_plane(section(bytes, key.0, key.1.into())?, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
                slot.insert(runs);
            }
            keys.push(key);
        }
        let planes: Vec<&[(u64, bool)]> = keys.iter().filter_map(|k| decoded.get(k).map(Vec::as_slice)).collect();
        // A layer has at most as many runs as its planes together.
        runs_out += planes.iter().map(|p| p.len()).sum::<usize>();
        if runs_out > MAX_CBDDLP_RUNS {
            return Err(IoError::TooLarge("the layers decode to too many runs".into()));
        }
        let first = defs.get(i).copied().unwrap_or_default();
        layers.push(CtbLayer {
            z: first.z,
            exposure: first.exposure,
            light_off: first.light_off,
            phases: Phases::default(),
            runs: planes_to_runs(&planes, aa, pixels),
        });
    }
    let first = |lift_height, lift_speed| Phases { lift_height, lift_speed, retract_speed: params.retract_speed, ..Phases::default() };
    Ok(CtbFile {
        format: CtbFormat::V2,
        header,
        params,
        slicer: SlicerInfo::default(),
        params_v4: None,
        bottom_phases: first(params.bottom_lift_height, params.bottom_lift_speed),
        phases: first(params.lift_height, params.lift_speed),
        bottom_rest_after_retract: 0.0,
        rest_after_retract: 0.0,
        machine_name: String::new(),
        large_preview,
        small_preview,
        layers,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{XorShift, job_of, letter_f, normalised, tiny, tiny_previews, unmirrored};
    use super::super::{CtbOptions, DEFAULT_KEY, ENCRYPTED_MAGIC, PREVIEWS, Previews, read_ctb, write_ctb, write_ctb_with};
    use super::*;
    use resin_slice::{PrinterProfile, Run};

    fn plain(version: u32) -> CtbOptions {
        CtbOptions { format: CtbFormat::V2, version, ..CtbOptions::default() }
    }

    fn gktwo(job: &SlicedJob, previews: &Previews) -> Vec<u8> {
        write_plain(job, previews, &plain(GKTWO_VERSION), Plain::GkTwo, &Progress::default(), &Cancel::default()).unwrap()
    }

    fn photon(job: &SlicedJob, previews: &Previews) -> Vec<u8> {
        write_cbddlp(job, previews, &Progress::default(), &Cancel::default()).unwrap()
    }

    /// `job` with two phases each way that differ between bottom and regular layers, waits before
    /// each exposure, transition layers and light powers of its own; its layers timed again.
    fn moving(mut job: SlicedJob) -> SlicedJob {
        let s = &mut job.settings;
        s.layers.bottom_count = 3;
        s.layers.transition_count = 2;
        s.exposure.light_off = 1.5;
        s.exposure.bottom_light_off = 2.5;
        s.exposure.power = 200;
        s.exposure.bottom_power = 240;
        let m = &mut s.motion;
        (m.lift_distance_slow, m.lift_distance_fast, m.lift_speed_slow, m.lift_speed_fast) = (2.0, 4.0, 60.0, 180.0);
        (m.retract_distance_slow, m.retract_speed_fast, m.retract_speed_slow) = (1.5, 210.0, 50.0);
        (m.bottom_lift_distance_slow, m.bottom_lift_distance_fast, m.bottom_lift_speed_slow, m.bottom_lift_speed_fast) = (3.0, 5.0, 40.0, 120.0);
        (m.bottom_retract_distance_slow, m.bottom_retract_speed_fast, m.bottom_retract_speed_slow) = (2.0, 150.0, 30.0);
        let s = job.settings;
        for (i, l) in (0u32..).zip(job.layers.iter_mut()) {
            l.exposure = s.exposure_for(i);
            l.light_off = s.layer_motion(i).light_off as f32;
        }
        job
    }

    /// Where each file of every kind starts its sections, read back by offset: header, previews,
    /// print parameters, slicer info and the name, then v4's disclaimer and parameters, v5's resin.
    #[test]
    fn plain_v3_to_v5_and_gktwo_read_back() {
        let job = moving(letter_f());
        let (s, e, m) = (&job.settings, &job.settings.exposure, &job.settings.motion);
        let previews = Previews::plain(&job, PREVIEWS);
        let cases = [(3, MAGIC, None), (4, MAGIC_V4, None), (5, MAGIC_V4, None), (4, MAGIC_GKTWO, Some(GKTWO_DISCLAIMER))];
        for (version, magic, gk) in cases {
            let bytes = if gk.is_some() { gktwo(&job, &previews) } else { write_ctb(&job, &previews, &plain(version)).unwrap() };
            let f = read_ctb(&bytes).unwrap();
            let what = format!("v{version} {magic:#x}");
            assert_eq!((f.header.magic, f.header.version, f.format), (magic, version, CtbFormat::V2), "{what}");
            assert_eq!(f.machine_name, job.profile.name, "{what}");
            assert_eq!((f.header.encryption_key, f.header.aa_level), (DEFAULT_KEY, 1), "{what}");
            assert_eq!(f.slicer.per_layer_settings, (version * 0x10) as u8, "{what}: the transition layers differ from their kind's settings");
            assert_eq!(f.large_preview.as_ref().map(|p| (p.width, p.height)), Some(PREVIEWS[0]), "{what}");
            assert_eq!(f.small_preview.as_ref().map(|p| (p.width, p.height)), Some(PREVIEWS[1]), "{what}");
            assert_eq!(f.layers.len(), job.layers.len(), "{what}");
            for (i, (got, want)) in (0u32..).zip(f.layers.iter().zip(&job.layers)) {
                assert_eq!((got.z, got.exposure, got.light_off), (want.z, want.exposure, want.light_off), "{what} layer {i}");
                assert_eq!(got.runs, normalised(&want.runs), "{what} layer {i}");
                let travel = s.layer_motion(i).travel;
                let phases = if version >= 4 {
                    Phases::from_travel(&travel)
                } else {
                    Phases {
                        lift_height: travel.lift_distance() as f32,
                        lift_speed: v2_lift_speed(&travel) as f32,
                        retract_speed: v2_retract_speed(&m.regular()) as f32,
                        ..Phases::default()
                    }
                };
                assert_eq!(got.phases, phases, "{what} layer {i}");
            }
            if version >= 4 {
                assert_eq!((f.bottom_phases, f.phases), (Phases::from_travel(&m.bottom()), Phases::from_travel(&m.regular())), "{what}");
                assert_eq!((f.bottom_rest_after_retract, f.rest_after_retract), (e.bottom_light_off as f32, e.light_off as f32), "{what}");
                assert_eq!((f.header.light_off_delay, f.params.light_off_delay, f.params.bottom_light_off_delay), (0.0, 0.0, 0.0), "{what}");
                let v4 = f.params_v4.unwrap();
                assert_eq!((v4.four_1, v4.four_2, v4.unknown_3, v4.last_layer_index), (4.0, 4.0, 5, job.layers.len() as u32 - 1), "{what}");
                let disclaimer = section(&bytes, v4.disclaimer_offset.into(), v4.disclaimer_size.into()).unwrap();
                assert_eq!(disclaimer, gk.unwrap_or(super::super::encrypted::DISCLAIMER).as_bytes(), "{what}");
                assert_eq!(v4.resin_offset == 0, version < 5, "{what}: the resin parameters are v5's");
            } else {
                assert_eq!((f.header.light_off_delay, f.params.bottom_light_off_delay), (e.light_off as f32, e.bottom_light_off as f32), "{what}");
                assert!(f.params_v4.is_none());
            }
            assert_eq!(f.params.marker, 0, "{what}: the v2 marker is v2's");
        }
        assert_eq!((super::super::encrypted::DISCLAIMER.len(), GKTWO_DISCLAIMER.len()), (320, 323), "UVtools' disclaimer sizes");
    }

    /// Without transition layers every layer has its kind's globals, a v3 bottom layer's retract
    /// included (v3 has no bottom retract speed), and the slicer info says no per-layer settings.
    #[test]
    fn only_layers_unlike_their_kind_ask_for_per_layer_settings() {
        let mut job = moving(tiny());
        job.settings.layers.transition_count = 0;
        let s = job.settings;
        for (i, l) in (0u32..).zip(job.layers.iter_mut()) {
            l.exposure = s.exposure_for(i);
            l.light_off = s.layer_motion(i).light_off as f32;
        }
        for v in [3, 4, 5] {
            let f = read_ctb(&write_ctb(&job, &tiny_previews(), &plain(v)).unwrap()).unwrap();
            assert_eq!(f.slicer.per_layer_settings, 0, "v{v}");
            if v == 3 {
                assert!(f.layers.iter().all(|l| l.phases.retract_speed == f.params.retract_speed), "v3: one retract speed");
            }
        }
        job.layers[1].exposure += 1.0;
        assert_eq!(read_ctb(&write_ctb(&job, &tiny_previews(), &plain(4)).unwrap()).unwrap().slicer.per_layer_settings, 0x40);
    }

    #[test]
    fn plain_sections_follow_one_another() {
        let job = moving(tiny());
        let count = job.layers.len();
        for version in [3, 4, 5] {
            let bytes = write_ctb(&job, &tiny_previews(), &plain(version)).unwrap();
            let f = read_ctb(&bytes).unwrap();
            let h = f.header;
            let preview_end = |at: u32| {
                let p = section(&bytes, at.into(), 16).unwrap();
                let (data_at, len) = (u32::from_le_bytes(p[8..12].try_into().unwrap()), u32::from_le_bytes(p[12..16].try_into().unwrap()));
                assert_eq!(data_at, at + 32, "the data follows its preview header");
                data_at + len
            };
            assert_eq!(h.large_preview_offset as usize, HEADER_SIZE);
            assert_eq!(h.small_preview_offset, preview_end(h.large_preview_offset));
            assert_eq!(h.print_params_offset, preview_end(h.small_preview_offset));
            assert_eq!(h.slicer_info_offset, h.print_params_offset + PRINT_PARAMS_SIZE as u32);
            assert_eq!((h.print_params_size, h.slicer_info_size), (60, 76));
            let name_end = f.slicer.machine_name_offset + f.slicer.machine_name_size;
            assert_eq!(f.slicer.machine_name_offset, h.slicer_info_offset + SLICER_INFO_SIZE as u32);
            let table = if let Some(v4) = f.params_v4 {
                assert_eq!(v4.disclaimer_offset, name_end, "v{version}: the disclaimer after the name");
                assert_eq!(f.slicer.print_params_v4_offset, v4.disclaimer_offset + v4.disclaimer_size);
                let v4_end = f.slicer.print_params_v4_offset + PRINT_PARAMS_V4_SIZE as u32;
                if version >= 5 {
                    assert_eq!(v4.resin_offset, v4_end, "the resin parameters after the print parameters v4");
                    v4_end + 40 + job.profile.name.len() as u32
                } else {
                    v4_end
                }
            } else {
                assert_eq!(f.slicer.print_params_v4_offset, 0);
                name_end
            };
            assert_eq!(h.layer_table_offset, table, "v{version}: the layer table after the settings");
            let mut at = table as usize + count * LAYER_DEF_SIZE;
            for i in 0..count {
                let def = LayerDef::read(&mut Reader::at(&bytes, (table as usize + i * LAYER_DEF_SIZE) as u64, LAYER_DEF_SIZE).unwrap()).unwrap();
                let ex = LayerDefEx::read(&mut Reader::at(&bytes, at as u64, LAYER_DEF_EX_SIZE).unwrap()).unwrap();
                assert_eq!(def.table_size, 84, "v{version}: `TableSize`, 36 + 48");
                assert_eq!(ex.def, def, "v{version} layer {i}: the extended definition repeats the entry");
                assert_eq!(def.data_offset as usize, at + LAYER_DEF_EX_SIZE, "v{version} layer {i}: the data after its extended definition");
                assert_eq!(ex.total_size, LAYER_DEF_EX_SIZE as u32 + def.data_size);
                assert_eq!(ex.light_pwm, if (i as u32) < job.settings.layers.bottom_count { 240.0 } else { 200.0 });
                at = def.data_offset as usize + def.data_size as usize;
            }
            assert_eq!(at, bytes.len(), "v{version}: the last layer ends the file");
        }
    }

    #[test]
    fn key_0_leaves_plain_layers_unciphered() {
        let job = tiny();
        let pixels = u64::from(job.profile.resolution_x) * u64::from(job.profile.resolution_y);
        let bytes = write_ctb(&job, &tiny_previews(), &CtbOptions { encryption_key: 0, ..plain(4) }).unwrap();
        let f = read_ctb(&bytes).unwrap();
        let table = f.header.layer_table_offset as u64;
        let def = LayerDef::read(&mut Reader::at(&bytes, table, LAYER_DEF_SIZE).unwrap()).unwrap();
        assert_eq!(section(&bytes, def.data_offset.into(), def.data_size.into()).unwrap(), encode_layer(&job.layers[0].runs, pixels).unwrap());
    }

    #[test]
    fn versions_outside_3_to_5_are_not_written_here() {
        let job = tiny();
        for v in [0, 1, 2, 6] {
            let out = write_plain(&job, &tiny_previews(), &plain(v), Plain::Ctb(v), &Progress::default(), &Cancel::default());
            assert!(matches!(out, Err(IoError::Format(_))), "v{v}");
        }
        assert!(write_ctb(&job, &tiny_previews(), &plain(1)).is_err());
        assert_eq!(read_ctb(&write_ctb(&job, &tiny_previews(), &plain(2)).unwrap()).unwrap().header.version, 2, "v2 stays v2's own writer");
    }

    #[test]
    fn thresholds_are_uvtools() {
        assert_eq!(thresholds(1), [127]);
        assert_eq!(thresholds(2), [255, 127]);
        assert_eq!(thresholds(4), [255, 63, 127, 191]);
        assert_eq!(thresholds(8), [255, 31, 63, 95, 127, 159, 191, 223]);
        assert_eq!((1..=8).map(|c| plane_grey(c, 8)).collect::<Vec<_>>(), [31, 63, 95, 127, 159, 191, 223, 255]);
        assert_eq!((plane_grey(1, 1), plane_grey(1, 2), plane_grey(2, 2)), (255, 127, 255));
    }

    /// The runs a CBDDLP reader gets back from `runs` split into `aa` planes.
    fn quantised(runs: &[Run], aa: u32) -> Vec<Run> {
        let t = thresholds(aa);
        let mut out: Vec<Run> = Vec::new();
        for r in runs.iter().filter(|r| r.len > 0) {
            let on = t.iter().filter(|&&t| r.grey >= t).count() as u32;
            let grey = if on == 0 { 0 } else { plane_grey(on, aa) };
            match out.last_mut() {
                Some(o) if o.grey == grey => o.len += r.len,
                _ => out.push(Run { len: r.len, grey }),
            }
        }
        out
    }

    #[test]
    fn a_plane_round_trips_every_run_length_class() {
        for len in [1u64, 2, 124, 125, 126, 249, 250, 251, 1000, 100_000] {
            for (first, second) in [(0u8, 255u8), (255, 0)] {
                let runs = [Run { len, grey: first }, Run { len: 7, grey: second }, Run { len, grey: first }];
                let pixels = 2 * len + 7;
                let data = encode_plane(&runs, 127, pixels).unwrap();
                assert_eq!(data.len() as u64, 2 * len.div_ceil(PLANE_RUN) + 1, "{len}: a byte per 125 pixels");
                let back = decode_plane(&data, pixels).unwrap();
                assert_eq!(back, vec![(len, first == 255), (7, second == 255), (len, first == 255)], "{len}");
            }
        }
    }

    #[test]
    fn planes_round_trip_random_runs() {
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        for aa in [1, 2, 4, 8] {
            for _ in 0..200 {
                let runs: Vec<Run> = (0..1 + rng.next() % 40).map(|_| Run { len: rng.next() % 400, grey: rng.next() as u8 }).collect();
                let pixels: u64 = runs.iter().map(|r| r.len).sum();
                if pixels == 0 {
                    continue;
                }
                let planes: Vec<Vec<(u64, bool)>> =
                    thresholds(aa).iter().map(|&t| decode_plane(&encode_plane(&runs, t, pixels).unwrap(), pixels).unwrap()).collect();
                let slices: Vec<&[(u64, bool)]> = planes.iter().map(Vec::as_slice).collect();
                assert_eq!(planes_to_runs(&slices, aa, pixels), quantised(&runs, aa), "aa {aa}");
            }
        }
    }

    #[test]
    fn a_plane_must_cover_the_screen() {
        assert!(encode_plane(&[Run { len: 10, grey: 255 }], 127, 11).is_err());
        assert!(encode_plane(&[Run { len: 12, grey: 255 }], 127, 11).is_err());
        assert!(decode_plane(&[0x80 | 12], 11).is_err(), "a run off the image");
        assert_eq!(decode_plane(&[0x80 | 4], 11).unwrap(), [(4, true), (7, false)], "a short plane leaves the rest off");
        assert_eq!(decode_plane(&[0x80 | 11, 0xFF, 0x12], 11).unwrap(), [(11, true)], "what follows a full plane is ignored");
        assert_eq!(decode_plane(&[0, 0x80 | 3, 0, 0x80 | 8], 11).unwrap(), [(11, true)], "empty runs are nothing");
    }

    #[test]
    fn a_photon_reads_back_in_its_planes() {
        for aa in [1u8, 2, 4, 8] {
            let mut job = letter_f();
            job.settings.slicing.anti_aliasing = aa;
            job.settings.slicing.exact = false;
            // Greys of every level, so each plane has something of its own.
            for (i, l) in job.layers.iter_mut().enumerate() {
                for r in l.runs.iter_mut().filter(|r| r.grey > 0) {
                    r.grey = (i * 37 % 256) as u8;
                }
            }
            let bytes = photon(&job, &Previews::plain(&job, PREVIEWS));
            let f = read_ctb(&bytes).unwrap();
            let h = f.header;
            assert_eq!((h.magic, h.version, h.aa_level, h.encryption_key), (MAGIC_CBDDLP, 2, u32::from(aa), 0));
            assert_eq!((h.slicer_info_offset, h.slicer_info_size), (0, 0), "no slicer info");
            assert_eq!(h.layer_count as usize, job.layers.len());
            for (got, want) in f.layers.iter().zip(&job.layers) {
                assert_eq!((got.z, got.exposure, got.light_off), (want.z, want.exposure, want.light_off));
                assert_eq!(got.runs, quantised(&want.runs, u32::from(aa)), "aa {aa}");
            }
            assert_eq!(f.params.marker, 0);
            assert!(f.large_preview.is_some() && f.small_preview.is_some());
        }
    }

    #[test]
    fn photon_layers_alike_share_their_planes() {
        let mut job = letter_f();
        job.settings.slicing.anti_aliasing = 2;
        // Lit in plane 1 only, so the two planes differ.
        job.layers.iter_mut().flat_map(|l| l.runs.iter_mut()).filter(|r| r.grey > 0).for_each(|r| r.grey = 200);
        let bytes = photon(&job, &tiny_previews());
        let h = read_ctb(&bytes).unwrap().header;
        let count = job.layers.len();
        let defs: Vec<LayerDef> = (0..2 * count)
            .map(|i| {
                LayerDef::read(&mut Reader::at(&bytes, u64::from(h.layer_table_offset) + (i * LAYER_DEF_SIZE) as u64, LAYER_DEF_SIZE).unwrap())
                    .unwrap()
            })
            .collect();
        assert!(defs[..count].iter().all(|d| d.data_offset == defs[0].data_offset), "one block for plane 0 of every layer");
        assert!(defs[count..].iter().all(|d| d.data_offset == defs[count].data_offset), "one for plane 1");
        let table_end = h.layer_table_offset as usize + 2 * count * LAYER_DEF_SIZE;
        assert_eq!(bytes.len(), table_end + (defs[0].data_size + defs[count].data_size) as usize, "the data written once");
    }

    #[test]
    fn a_photon_and_a_gktwo_are_not_ctb_to_the_ctb_reader_s_callers() {
        let job = tiny();
        let (p, g) = (photon(&job, &tiny_previews()), gktwo(&job, &tiny_previews()));
        assert_eq!(read_ctb(&p).unwrap().header.magic, MAGIC_CBDDLP);
        assert_eq!(read_ctb(&g).unwrap().header.magic, MAGIC_GKTWO);
        assert_ne!(MAGIC_GKTWO, ENCRYPTED_MAGIC);
    }

    #[test]
    fn progress_counts_layers_and_cancel_stops() {
        let job = tiny();
        let (progress, cancel) = (Progress::default(), Cancel::default());
        write_ctb_with(&job, &tiny_previews(), &plain(4), &progress, &cancel).unwrap();
        assert_eq!(progress.get(), (job.layers.len(), job.layers.len()));
        write_cbddlp(&job, &tiny_previews(), &progress, &cancel).unwrap();
        assert_eq!(progress.get(), (job.layers.len(), job.layers.len()));
        cancel.cancel();
        assert!(matches!(write_ctb_with(&job, &tiny_previews(), &plain(5), &progress, &cancel), Err(IoError::Cancelled)));
        assert!(matches!(write_cbddlp(&job, &tiny_previews(), &progress, &cancel), Err(IoError::Cancelled)));
        let empty = SlicedJob { layers: Vec::new(), ..job };
        assert!(write_ctb(&empty, &tiny_previews(), &plain(3)).is_err());
        assert!(write_cbddlp(&empty, &tiny_previews(), &Progress::default(), &Cancel::default()).is_err());
    }

    /// Every truncation, random bit flips and noise after the header, and every offset in the
    /// header, the slicer info and the layer table set out of range: errors, never panics.
    fn hostile(good: &[u8], offsets: &[usize]) {
        assert!(read_ctb(good).is_ok());
        for len in 0..good.len() {
            assert!(read_ctb(&good[..len]).is_err(), "cut to {len} bytes");
        }
        let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
        for _ in 0..1000 {
            let noise: Vec<u8> = (0..rng.next() % 600).map(|_| rng.next() as u8).collect();
            let mut with_header = good[..8].to_vec();
            with_header.extend_from_slice(&noise);
            let _ = read_ctb(&with_header);
            let mut flipped = good.to_vec();
            for _ in 0..1 + rng.next() % 4 {
                let at = (rng.next() % flipped.len() as u64) as usize;
                flipped[at] ^= 1 << (rng.next() % 8);
            }
            let _ = read_ctb(&flipped);
        }
        let len = good.len() as u32;
        for &at in offsets {
            for v in [len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = good.to_vec();
                bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
                assert!(read_ctb(&bad).is_err(), "{v:#x} at {at}");
            }
        }
        for count in [u32::MAX, 1_000_001] {
            let mut bad = good.to_vec();
            bad[68..72].copy_from_slice(&count.to_le_bytes());
            assert!(read_ctb(&bad).is_err(), "{count} layers");
        }
    }

    #[test]
    fn hostile_plain_files_are_errors_not_panics() {
        let job = moving(tiny());
        for version in [3, 4, 5] {
            let good = write_ctb(&job, &tiny_previews(), &plain(version)).unwrap();
            let f = read_ctb(&good).unwrap();
            let (slicer, table) = (f.header.slicer_info_offset as usize, f.header.layer_table_offset as usize);
            // Previews, table, print parameters, slicer info; the machine name; v4's parameters;
            // each layer entry's data offset.
            let mut offsets = vec![60, 64, 72, 84, 104, slicer + 28, table + 12, table + LAYER_DEF_SIZE + 12];
            if version >= 4 {
                offsets.push(slicer + 64);
            }
            hostile(&good, &offsets);
        }
        hostile(&gktwo(&job, &tiny_previews()), &[60, 64, 72, 84, 104]);
    }

    #[test]
    fn hostile_photons_are_errors_not_panics() {
        let mut job = tiny();
        job.settings.slicing.anti_aliasing = 4;
        let good = photon(&job, &tiny_previews());
        let table = read_ctb(&good).unwrap().header.layer_table_offset as usize;
        hostile(&good, &[60, 64, 72, 84, table + 12, table + 3 * LAYER_DEF_SIZE + 12]);
        let mut planes = good.clone();
        planes[92..96].copy_from_slice(&17u32.to_le_bytes());
        assert!(read_ctb(&planes).is_err(), "more planes than 16");
        // Every entry pointing at one block: decoded once, the file is still read.
        let mut shared = good.clone();
        let first = shared[table + 12..table + 20].to_vec();
        for i in 1..4 * job.layers.len() {
            let at = table + i * LAYER_DEF_SIZE + 12;
            shared[at..at + 8].copy_from_slice(&first);
        }
        assert!(read_ctb(&shared).is_ok());
    }

    /// Every entry of a long table pointing at one block of alternating pixels: a few kilobytes
    /// that would decode to billions of runs.
    #[test]
    fn photons_sharing_a_busy_block_are_capped() {
        let p = PrinterProfile { resolution_x: 1000, resolution_y: 100, display_x: 100.0, display_y: 10.0, ..unmirrored() };
        let runs: Vec<Run> = (0..100_000).map(|i| Run { len: 1, grey: if i % 2 == 0 { 0 } else { 255 } }).collect();
        let mut good = photon(&job_of(p, runs, 2), &tiny_previews());
        let h = read_ctb(&good).unwrap().header;
        let table = h.layer_table_offset as usize;
        let entry = good[table..table + LAYER_DEF_SIZE].to_vec();
        let layers = 2000u32;
        good[68..72].copy_from_slice(&layers.to_le_bytes());
        let data = good[table + 2 * LAYER_DEF_SIZE..].to_vec();
        let mut bad = good[..table].to_vec();
        let data_at = table + layers as usize * LAYER_DEF_SIZE;
        for _ in 0..layers {
            let mut e = entry.clone();
            e[12..16].copy_from_slice(&(data_at as u32).to_le_bytes());
            bad.extend_from_slice(&e);
        }
        bad.extend_from_slice(&data);
        assert!(matches!(read_ctb(&bad), Err(IoError::TooLarge(_))));
    }

    #[test]
    fn the_unmirrored_cube_lights_the_same_pixels_in_every_kind() {
        let p = PrinterProfile { resolution_x: 64, resolution_y: 32, display_x: 64.0, display_y: 32.0, ..unmirrored() };
        let runs = vec![Run { len: 1000, grey: 0 }, Run { len: 48, grey: 255 }, Run { len: 1000, grey: 0 }];
        let job = job_of(p, runs, 5);
        let want = normalised(&job.layers[0].runs);
        for bytes in [write_ctb(&job, &tiny_previews(), &plain(3)).unwrap(), gktwo(&job, &tiny_previews()), photon(&job, &tiny_previews())] {
            assert!(read_ctb(&bytes).unwrap().layers.iter().all(|l| l.runs == want));
        }
    }
}
