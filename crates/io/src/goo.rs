// SPDX-License-Identifier: AGPL-3.0-or-later
// Ported from UVtools (AGPL-3.0, https://github.com/sn4k3/UVtools) at 940a9db:
// `UVtools.Core/FileFormats/GooFile.cs` (`FileHeader`, `LayerDef`, `LayerDef.EncodeImage`,
// `LayerDef.DecodeImage`, `FileFooter`, the property setters, `OnBeforeEncode`, `EncodeInternally`,
// `DecodeInternally`) and `UVtools.Core/FileFormats/GooV5File.cs` (`VufCodec`, `FileHeader`,
// `LayerDef`, `ResinDef`, `OnBeforeEncode`, `EncodeInternally`, `DecodeInternally`, the MD5
// checksum); see ATTRIBUTION.md, licence text in `licenses/LICENSE-AGPL-UVtools`. The V3.0 header
// was checked against mslicer's (GPL-3.0) `format/goo_format/src/header.rs` at f59fab8.
//
// Where this differs from UVtools, on purpose:
// - The header's weight is in grams, as mslicer writes it and as V5 does; UVtools' V3.0 writer
//   puts the millilitres there.
// - The software and profile names are ResinSupport's, and the creation time is a parameter.
// - The reader refuses what UVtools repairs or guesses: a V5 table whose magic is not where the
//   header says (UVtools scans the file for one), a partition count over 64, layer data adding up
//   to more than the file, a V3.0 file without its footer.
// - V5 splits each layer into the number of panels the caller gives (`GooOptions::partitions`),
//   2 by default as UVtools' `PartitionCount` is for every machine.

//! Elegoo GOO files: V3.0, big-endian, a header with both previews in RGB565 and every setting,
//! then each layer's definition and its run-length image, then a footer; and V5 (5.0 to 5.2),
//! little-endian, the same header with the offsets of four tables after it: the layers'
//! definitions, their images (one per panel the screen is split into, each in the VUF codec with
//! 8 grey levels), the resin and extensions; the file ends with the MD5 of what comes before it.

use md5::{Digest, Md5};
use resin_slice::{Cancel, PrintSettings, Progress, Run, SlicedJob, Travel};

use crate::IoError;
use crate::ctb::Phases;
use crate::printer_file::{Preview, Previews};

/// The previews a GOO file holds, small then large, in [`Previews`]' order.
pub const PREVIEWS: &[(u32, u32)] = &[(116, 116), (290, 290)];
/// The V3.0 header's size, which is also where the layers start (`LayerDefAddress`).
pub const HEADER_SIZE: usize = 195_477;
/// V5's header: V3.0's and the tables' offsets.
pub const V5_HEADER_SIZE: usize = HEADER_SIZE + 19;
/// A layer's definition before its image: V3.0's ends with the image's length.
pub const LAYER_DEF_SIZE: usize = 70;
pub const V5_LAYER_DEF_SIZE: usize = 66;
pub const RESIN_SIZE: usize = 270;
/// The panels V5 splits a layer into unless told otherwise.
pub const DEFAULT_PARTITIONS: u8 = 2;
/// The grey bits V5 images keep (`PixelBitWidth`).
pub const V5_PIXEL_BITS: u8 = 3;

const MAGIC: [u8; 8] = [0x07, 0x00, 0x00, 0x00, 0x44, 0x4C, 0x50, 0x00];
const DELIMITER: [u8; 2] = [0x0D, 0x0A];
const LAYER_MAGIC: u8 = 0x55;
const RESIN_MAGIC: u8 = 0x66;
const LDT_MAGIC: u8 = 0xA1;
const IEDT_MAGIC: u8 = 0xA2;
const RDT_MAGIC: u8 = 0xA3;
const SOFTWARE: &str = "ResinSupport";
const MACHINE_TYPE: &str = "DLP";
const CURRENCY: &str = "$";
/// `DelayModes.WaitTime`: the waits are times, not light-off delays.
const DELAY_MODE_WAIT: u8 = 1;
const MAX_RUN: u64 = 0x0FFF_FFFF;
const MAX_LAYERS: u32 = 1_000_000;
const MAX_PARTITIONS: u8 = 64;
const MAX_RESIN_ENTRIES: u32 = 1024;
const MD5_HEX: usize = 32;
/// The runs V5 panels may join into beyond twice the file's bytes, every layer's together: a part
/// whose edge is the panels' seam joins into two runs a row from one run a panel, and layers
/// sharing their panels would let a small file ask for that any number of times.
const MAX_JOIN_EXTRA: usize = 32 << 20;

/// What a GOO writer takes besides the job and its previews.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GooOptions {
    /// 30 for V3.0, 50 to 52 for V5.0 to V5.2.
    pub version: u32,
    /// The panels V5 splits each layer into; they must divide the screen's width.
    pub partitions: u8,
    /// Minutes since the Unix epoch, written as the creation time: a parameter, so the same job
    /// writes the same bytes.
    pub created_minutes: u32,
}

impl Default for GooOptions {
    fn default() -> Self {
        GooOptions { version: 30, partitions: DEFAULT_PARTITIONS, created_minutes: 0 }
    }
}

/// A lift and retract as GOO holds them: each phase's own distance. Heights in mm, speeds in
/// mm/min.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub lift: f32,
    pub lift_speed: f32,
    pub lift_2: f32,
    pub lift_speed_2: f32,
    pub retract: f32,
    pub retract_speed: f32,
    pub retract_2: f32,
    pub retract_speed_2: f32,
}

impl Motion {
    /// `t` split into its phases: the slow lift first, the fast retract first, as
    /// [`Phases::from_travel`] orders them (UVtools' `LiftHeight`, `RetractHeight`).
    pub fn from_travel(t: &Travel) -> Motion {
        let p = Phases::from_travel(t);
        Motion {
            lift: p.lift_height - p.lift_height_2,
            lift_speed: p.lift_speed,
            lift_2: p.lift_height_2,
            lift_speed_2: p.lift_speed_2,
            retract: p.lift_height - p.retract_height_2,
            retract_speed: p.retract_speed,
            retract_2: p.retract_height_2,
            retract_speed_2: p.retract_speed_2,
        }
    }
}

/// The settings a GOO header holds. Times in seconds; distances in mm.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    /// `V3.0`, `V5.1`, …
    pub version: String,
    pub software: String,
    pub software_version: String,
    pub created: String,
    pub machine_name: String,
    pub machine_type: String,
    pub profile_name: String,
    pub aa_level: u16,
    pub grey_level: u16,
    pub blur_level: u16,
    pub layer_count: u32,
    pub resolution_x: u16,
    pub resolution_y: u16,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub display: [f32; 2],
    pub machine_z: f32,
    pub layer_height: f32,
    pub exposure: f32,
    pub delay_mode: u8,
    pub light_off_delay: f32,
    pub bottom_wait_after_cure: f32,
    pub bottom_wait_after_lift: f32,
    pub bottom_wait_before_cure: f32,
    pub wait_after_cure: f32,
    pub wait_after_lift: f32,
    pub wait_before_cure: f32,
    pub bottom_exposure: f32,
    pub bottom_layers: u32,
    pub bottom_motion: Motion,
    pub motion: Motion,
    pub bottom_light_pwm: u16,
    pub light_pwm: u16,
    pub per_layer_settings: bool,
    pub print_time: u32,
    /// mm³.
    pub volume: f32,
    pub weight_g: f32,
    pub cost: f32,
    pub currency: String,
    pub layer_content_offset: u32,
    pub grey_scale_level: u8,
    pub transition_layers: u16,
    /// V5's: the panels, the tables' offsets, and the grey bits.
    pub partitions: u8,
    pub layer_table_offset: u32,
    pub image_table_offset: u32,
    pub resin_table_offset: u32,
    pub support_aa: u8,
    pub pixel_bits: u8,
    pub ext_table_offset: u32,
}

/// A layer as read back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GooLayer {
    pub pause: bool,
    pub pause_z: f32,
    pub z: f32,
    pub exposure: f32,
    pub light_off_delay: f32,
    pub wait_after_cure: f32,
    pub wait_after_lift: f32,
    pub wait_before_cure: f32,
    pub motion: Motion,
    pub light_pwm: u16,
    /// Neighbours of one grey merged.
    pub runs: Vec<Run>,
}

/// A whole file as read back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GooFile {
    pub header: Header,
    pub small_preview: Preview,
    pub big_preview: Preview,
    pub layers: Vec<GooLayer>,
    /// V5's resin, g/ml.
    pub resin_density: Option<f32>,
}

impl GooFile {
    /// 30 for V3.0, 51 for V5.1.
    pub fn version(&self) -> u32 {
        version_number(&self.header.version).unwrap_or(0)
    }
}

fn version_number(v: &str) -> Option<u32> {
    match v.as_bytes() {
        [b'V', major @ b'0'..=b'9', b'.', minor @ b'0'..=b'9'] => Some(u32::from(major - b'0') * 10 + u32::from(minor - b'0')),
        _ => None,
    }
}

/// The date and time `minutes` after the Unix epoch, UTC, as `yyyy-MM-dd HH:mm:ss`.
fn date_time(minutes: u32) -> String {
    let days = i64::from(minutes / 1440);
    let (hour, minute) = ((minutes % 1440) / 60, minutes % 60);
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:00")
}

/// Big- or little-endian fields written in turn.
struct Out {
    bytes: Vec<u8>,
    big: bool,
}

impl Out {
    fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.bytes.extend_from_slice(&if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    fn u32(&mut self, v: u32) {
        self.bytes.extend_from_slice(&if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    fn f32(&mut self, v: f32) {
        self.bytes.extend_from_slice(&if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    /// `s` in a field of `len` bytes, ended by a 0 and padded with them; cut to fit on a
    /// character boundary.
    fn text(&mut self, s: &str, len: usize) {
        let mut end = s.len().min(len.saturating_sub(1));
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let at = self.bytes.len();
        self.bytes.extend_from_slice(s.as_bytes().get(..end).unwrap_or_default());
        self.bytes.resize(at + len, 0);
    }
    fn motion(&mut self, m: &Motion) {
        for v in [m.lift, m.lift_speed, m.lift_2, m.lift_speed_2, m.retract, m.retract_speed, m.retract_2, m.retract_speed_2] {
            self.f32(v);
        }
    }
}

/// Big- or little-endian fields read in turn from bytes known to be there.
struct In<'a> {
    data: &'a [u8],
    big: bool,
}

impl<'a> In<'a> {
    fn at(bytes: &'a [u8], offset: u64, len: usize, big: bool) -> Result<Self, IoError> {
        Ok(In { data: section(bytes, offset, len as u64)?, big })
    }
    fn take<const N: usize>(&mut self) -> Result<[u8; N], IoError> {
        let (head, rest) = self.data.split_first_chunk::<N>().ok_or_else(|| IoError::Format("a GOO section is cut short".into()))?;
        self.data = rest;
        Ok(*head)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], IoError> {
        if n > self.data.len() {
            return Err(IoError::Format("a GOO section is cut short".into()));
        }
        let (head, rest) = self.data.split_at(n);
        self.data = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8, IoError> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, IoError> {
        let b = self.take()?;
        Ok(if self.big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
    }
    fn u32(&mut self) -> Result<u32, IoError> {
        let b = self.take()?;
        Ok(if self.big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
    }
    fn f32(&mut self) -> Result<f32, IoError> {
        let b = self.take()?;
        Ok(if self.big { f32::from_be_bytes(b) } else { f32::from_le_bytes(b) })
    }
    fn text(&mut self, len: usize) -> Result<String, IoError> {
        let b = self.bytes(len)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(String::from_utf8_lossy(b.get(..end).unwrap_or_default()).into_owned())
    }
    fn motion(&mut self) -> Result<Motion, IoError> {
        Ok(Motion {
            lift: self.f32()?,
            lift_speed: self.f32()?,
            lift_2: self.f32()?,
            lift_speed_2: self.f32()?,
            retract: self.f32()?,
            retract_speed: self.f32()?,
            retract_2: self.f32()?,
            retract_speed_2: self.f32()?,
        })
    }
}

/// `len` bytes at `offset`, or an error if they are not all inside `bytes`.
fn section(bytes: &[u8], offset: u64, len: u64) -> Result<&[u8], IoError> {
    let end = offset.checked_add(len).ok_or_else(|| IoError::Format("an offset overflows".into()))?;
    match (usize::try_from(offset), usize::try_from(end)) {
        (Ok(from), Ok(to)) => bytes.get(from..to).ok_or_else(|| IoError::Format(format!("{len} bytes at {offset} are past the file's end"))),
        _ => Err(IoError::Format("an offset is past the file's end".into())),
    }
}

impl Header {
    /// The header's motion fields, in the file's order: each phase's distance and speed, the
    /// lifts' then the retracts' first phases, then the second phases.
    fn write(&self, o: &mut Out, small: &[u8], big: &[u8], v5: bool) {
        o.bytes.extend_from_slice(self.version.as_bytes().get(..4).unwrap_or(b"V3.0"));
        o.bytes.extend_from_slice(&MAGIC);
        o.text(&self.software, 32);
        o.text(&self.software_version, 24);
        o.text(&self.created, 24);
        o.text(&self.machine_name, 32);
        o.text(&self.machine_type, 32);
        o.text(&self.profile_name, 32);
        o.u16(self.aa_level);
        o.u16(self.grey_level);
        o.u16(self.blur_level);
        o.bytes.extend_from_slice(small);
        o.bytes.extend_from_slice(&DELIMITER);
        o.bytes.extend_from_slice(big);
        o.bytes.extend_from_slice(&DELIMITER);
        o.u32(self.layer_count);
        o.u16(self.resolution_x);
        o.u16(self.resolution_y);
        o.u8(u8::from(self.mirror_x));
        o.u8(u8::from(self.mirror_y));
        for v in [self.display[0], self.display[1], self.machine_z, self.layer_height, self.exposure] {
            o.f32(v);
        }
        o.u8(self.delay_mode);
        for v in [
            self.light_off_delay,
            self.bottom_wait_after_cure,
            self.bottom_wait_after_lift,
            self.bottom_wait_before_cure,
            self.wait_after_cure,
            self.wait_after_lift,
            self.wait_before_cure,
            self.bottom_exposure,
        ] {
            o.f32(v);
        }
        o.u32(self.bottom_layers);
        let (b, m) = (&self.bottom_motion, &self.motion);
        for v in [
            b.lift,
            b.lift_speed,
            m.lift,
            m.lift_speed,
            b.retract,
            b.retract_speed,
            m.retract,
            m.retract_speed,
            b.lift_2,
            b.lift_speed_2,
            m.lift_2,
            m.lift_speed_2,
            b.retract_2,
            b.retract_speed_2,
            m.retract_2,
            m.retract_speed_2,
        ] {
            o.f32(v);
        }
        o.u16(self.bottom_light_pwm);
        o.u16(self.light_pwm);
        o.u8(u8::from(self.per_layer_settings));
        o.u32(self.print_time);
        for v in [self.volume, self.weight_g, self.cost] {
            o.f32(v);
        }
        o.text(&self.currency, 8);
        o.u32(self.layer_content_offset);
        o.u8(self.grey_scale_level);
        o.u16(self.transition_layers);
        if v5 {
            o.u8(self.partitions);
            o.u32(self.layer_table_offset);
            o.u32(self.image_table_offset);
            o.u32(self.resin_table_offset);
            o.u8(self.support_aa);
            o.u8(self.pixel_bits);
            o.u32(self.ext_table_offset);
        }
    }

    /// The header and its two previews, RGB565 in the file's byte order.
    fn read(r: &mut In, v5: bool) -> Result<(Header, Preview, Preview), IoError> {
        let version = String::from_utf8_lossy(r.bytes(4)?).into_owned();
        if r.bytes(8)? != MAGIC {
            return Err(IoError::Format("not a GOO file".into()));
        }
        let (software, software_version, created) = (r.text(32)?, r.text(24)?, r.text(24)?);
        let (machine_name, machine_type, profile_name) = (r.text(32)?, r.text(32)?, r.text(32)?);
        let (aa_level, grey_level, blur_level) = (r.u16()?, r.u16()?, r.u16()?);
        let big = r.big;
        let small = from_rgb565(r.bytes(PREVIEW_BYTES[0])?, PREVIEWS[0], big);
        r.bytes(2)?;
        let large = from_rgb565(r.bytes(PREVIEW_BYTES[1])?, PREVIEWS[1], big);
        r.bytes(2)?;
        let (layer_count, resolution_x, resolution_y) = (r.u32()?, r.u16()?, r.u16()?);
        let (mirror_x, mirror_y) = (r.u8()? != 0, r.u8()? != 0);
        let display = [r.f32()?, r.f32()?];
        let (machine_z, layer_height, exposure, delay_mode) = (r.f32()?, r.f32()?, r.f32()?, r.u8()?);
        let waits = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let (bottom_exposure, bottom_layers) = (r.f32()?, r.u32()?);
        let f: Vec<f32> = (0..16).map(|_| r.f32()).collect::<Result<_, _>>()?;
        let motion = |i: usize| Motion {
            lift: f[i],
            lift_speed: f[i + 1],
            retract: f[i + 4],
            retract_speed: f[i + 5],
            lift_2: f[i + 8],
            lift_speed_2: f[i + 9],
            retract_2: f[i + 12],
            retract_speed_2: f[i + 13],
        };
        let (bottom_motion, motion) = (motion(0), motion(2));
        let (bottom_light_pwm, light_pwm, per_layer_settings, print_time) = (r.u16()?, r.u16()?, r.u8()? != 0, r.u32()?);
        let (volume, weight_g, cost, currency) = (r.f32()?, r.f32()?, r.f32()?, r.text(8)?);
        let (layer_content_offset, grey_scale_level, transition_layers) = (r.u32()?, r.u8()?, r.u16()?);
        let mut h = Header {
            version,
            software,
            software_version,
            created,
            machine_name,
            machine_type,
            profile_name,
            aa_level,
            grey_level,
            blur_level,
            layer_count,
            resolution_x,
            resolution_y,
            mirror_x,
            mirror_y,
            display,
            machine_z,
            layer_height,
            exposure,
            delay_mode,
            light_off_delay: waits[0],
            bottom_wait_after_cure: waits[1],
            bottom_wait_after_lift: waits[2],
            bottom_wait_before_cure: waits[3],
            wait_after_cure: waits[4],
            wait_after_lift: waits[5],
            wait_before_cure: waits[6],
            bottom_exposure,
            bottom_layers,
            bottom_motion,
            motion,
            bottom_light_pwm,
            light_pwm,
            per_layer_settings,
            print_time,
            volume,
            weight_g,
            cost,
            currency,
            layer_content_offset,
            grey_scale_level,
            transition_layers,
            ..Header::default()
        };
        if v5 {
            h.partitions = r.u8()?;
            h.layer_table_offset = r.u32()?;
            h.image_table_offset = r.u32()?;
            h.resin_table_offset = r.u32()?;
            h.support_aa = r.u8()?;
            h.pixel_bits = r.u8()?;
            h.ext_table_offset = r.u32()?;
        }
        Ok((h, small, large))
    }
}

/// Each preview's bytes, 2 a pixel.
const PREVIEW_BYTES: [usize; 2] = [116 * 116 * 2, 290 * 290 * 2];

/// `p` as RGB565, big-endian for V3.0 (`DATATYPE_RGB565_BE`), little-endian for V5; a preview of
/// another size is fitted to `size` by its nearest pixels.
fn to_rgb565(p: &Preview, (w, h): (u32, u32), big: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(w as usize * h as usize * 2);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (
                (u64::from(x) * u64::from(p.width) / u64::from(w.max(1))) as usize,
                (u64::from(y) * u64::from(p.height) / u64::from(h.max(1))) as usize,
            );
            let at = (sy * p.width as usize + sx) * 3;
            let [r, g, b] = p.rgb.get(at..at + 3).and_then(|c| <[u8; 3]>::try_from(c).ok()).unwrap_or([0; 3]);
            let v = (u16::from(r & 0xF8) << 8) | (u16::from(g & 0xFC) << 3) | u16::from(b >> 3);
            out.extend_from_slice(&if big { v.to_be_bytes() } else { v.to_le_bytes() });
        }
    }
    out
}

fn from_rgb565(data: &[u8], (width, height): (u32, u32), big: bool) -> Preview {
    let rgb = data
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|&b| {
            let v = if big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) };
            [((v >> 8) & 0xF8) as u8, ((v >> 3) & 0xFC) as u8, ((v & 0x1F) << 3) as u8]
        })
        .collect();
    Preview { width, height, rgb }
}

/// Whether some layer differs from what the header gives its kind of layer (`OnBeforeEncode`,
/// `UsingPerLayerSettings`): the transition layers do.
fn per_layer(job: &SlicedJob) -> bool {
    let (s, e) = (&job.settings, &job.settings.exposure);
    let kind = |bottom: bool| {
        if bottom {
            (e.bottom as f32, e.bottom_light_off as f32, Motion::from_travel(&s.motion.bottom()))
        } else {
            (e.normal as f32, e.light_off as f32, Motion::from_travel(&s.motion.regular()))
        }
    };
    let (bottom, regular) = (kind(true), kind(false));
    (0u32..).zip(&job.layers).any(|(i, l)| {
        let (exposure, wait, motion) = if i < s.layers.bottom_count { bottom } else { regular };
        l.exposure != exposure || l.light_off != wait || Motion::from_travel(&job.layer_motion(i).travel) != motion
    })
}

fn light_pwm(s: &PrintSettings, i: u32) -> u16 {
    u16::from(if i < s.layers.bottom_count { s.exposure.bottom_power } else { s.exposure.power })
}

/// The header for `job`; the offsets and V5's tables are the caller's.
fn header(job: &SlicedJob, opts: &GooOptions) -> Result<Header, IoError> {
    let (p, s, e, m) = (&job.profile, &job.settings, &job.settings.exposure, &job.settings.motion);
    let res = |v: u32| u16::try_from(v).map_err(|_| IoError::Format(format!("GOO holds resolutions up to 65535 pixels, not {v}")));
    let version = if opts.version < 10 { format!("V{}.0", opts.version) } else { format!("V{}.{}", opts.version / 10, opts.version % 10) };
    let volume = job.stats.volume_ml;
    let x = &s.estimates;
    Ok(Header {
        version,
        software: SOFTWARE.into(),
        software_version: env!("CARGO_PKG_VERSION").into(),
        created: date_time(opts.created_minutes),
        machine_name: p.name.clone(),
        machine_type: MACHINE_TYPE.into(),
        profile_name: SOFTWARE.into(),
        aa_level: crate::ctb::aa_level(s) as u16,
        grey_level: 1,
        blur_level: 0,
        layer_count: u32::try_from(job.layers.len()).map_err(|_| IoError::TooLarge("too many layers".into()))?,
        resolution_x: res(p.resolution_x)?,
        resolution_y: res(p.resolution_y)?,
        mirror_x: p.mirror_x,
        mirror_y: p.mirror_y,
        display: [p.display_x as f32, p.display_y as f32],
        machine_z: p.build_height as f32,
        layer_height: s.layers.height as f32,
        exposure: e.normal as f32,
        // The waits before each exposure are wait times; the light-off delay is 0 (UVtools'
        // `WaitTimeBeforeCure` setter).
        delay_mode: DELAY_MODE_WAIT,
        light_off_delay: 0.0,
        bottom_wait_after_cure: 0.0,
        bottom_wait_after_lift: 0.0,
        bottom_wait_before_cure: e.bottom_light_off as f32,
        wait_after_cure: 0.0,
        wait_after_lift: 0.0,
        wait_before_cure: e.light_off as f32,
        bottom_exposure: e.bottom as f32,
        bottom_layers: s.layers.bottom_count,
        bottom_motion: Motion::from_travel(&m.bottom()),
        motion: Motion::from_travel(&m.regular()),
        bottom_light_pwm: e.bottom_power.into(),
        light_pwm: e.power.into(),
        per_layer_settings: per_layer(job),
        print_time: job.stats.print_time_s.ceil() as u32,
        volume: (volume * 1000.0) as f32,
        weight_g: (volume * x.resin_density) as f32,
        cost: if x.bottle_volume > 0.0 { (volume / x.bottle_volume * x.bottle_cost) as f32 } else { 0.0 },
        currency: CURRENCY.into(),
        layer_content_offset: HEADER_SIZE as u32,
        grey_scale_level: 1,
        transition_layers: u16::try_from(s.layers.transition_count).unwrap_or(u16::MAX),
        ..Header::default()
    })
}

/// A layer's definition before its image (`LayerDef`), the image's length after it in V3.0.
fn write_layer_def(o: &mut Out, job: &SlicedJob, i: u32, data_len: Option<u32>) {
    let (s, l) = (&job.settings, job.layers.get(i as usize));
    o.u16(0);
    o.f32(job.profile.build_height as f32);
    o.f32(l.map_or(0.0, |l| l.z));
    o.f32(l.map_or(0.0, |l| l.exposure));
    // Light-off delay, wait after cure, after lift, before cure.
    for v in [0.0, 0.0, 0.0, l.map_or(0.0, |l| l.light_off)] {
        o.f32(v);
    }
    o.motion(&Motion::from_travel(&job.layer_motion(i).travel));
    o.u16(light_pwm(s, i));
    o.bytes.extend_from_slice(&DELIMITER);
    if let Some(n) = data_len {
        o.u32(n);
    }
}

fn read_layer_def(r: &mut In) -> Result<GooLayer, IoError> {
    Ok(GooLayer {
        pause: r.u16()? != 0,
        pause_z: r.f32()?,
        z: r.f32()?,
        exposure: r.f32()?,
        light_off_delay: r.f32()?,
        wait_after_cure: r.f32()?,
        wait_after_lift: r.f32()?,
        wait_before_cure: r.f32()?,
        motion: r.motion()?,
        light_pwm: {
            let pwm = r.u16()?;
            r.bytes(2)?;
            pwm
        },
        runs: Vec::new(),
    })
}

/// The sum of `data`'s bytes, inverted: what ends a layer's image.
fn checksum(data: &[u8]) -> u8 {
    !data.iter().fold(0u8, |s, &b| s.wrapping_add(b))
}

/// `runs` as V3.0's layer RLE: the magic, chunks of one grey (all 0, all 255, or a grey given),
/// or a difference of at most 15 from the last grey for runs of up to 255 pixels, then the
/// checksum. An error if they do not cover exactly `pixels`.
fn encode_v3(runs: &[Run], pixels: u64) -> Result<Vec<u8>, String> {
    let mut out = vec![LAYER_MAGIC];
    let mut total = 0u64;
    let mut prev = 0u8;
    let mut emit = |out: &mut Vec<u8>, grey: u8, mut len: u64| {
        while len > 0 {
            let n = len.min(MAX_RUN) as u32;
            let diff = grey.abs_diff(prev);
            if diff <= 0xF && n <= 0xFF && grey > 0 && grey < 0xFF {
                let mut b = 0x80 | diff;
                if n > 1 {
                    b |= 0x10;
                }
                if grey < prev {
                    b |= 0x20;
                }
                out.push(b);
                if n > 1 {
                    out.push(n as u8);
                }
            } else {
                let extra: u8 = match n {
                    0..=0xF => 0,
                    0x10..=0xFFF => 1,
                    0x1000..=0xF_FFFF => 2,
                    _ => 3,
                };
                let kind = match grey {
                    0 => 0,
                    0xFF => 0xC0,
                    _ => 0x40,
                };
                out.push(kind | (extra << 4) | (n & 0xF) as u8);
                if kind == 0x40 {
                    out.push(grey);
                }
                for shift in [20, 12, 4].into_iter().skip(3 - extra as usize) {
                    out.push((n >> shift) as u8);
                }
            }
            prev = grey;
            len -= u64::from(n);
        }
    };
    let mut pending: Option<(u8, u64)> = None;
    for r in runs.iter().filter(|r| r.len > 0) {
        total = total.checked_add(r.len).ok_or("the runs overflow")?;
        match &mut pending {
            Some((g, n)) if *g == r.grey => *n += r.len,
            _ => {
                if let Some((g, n)) = pending {
                    emit(&mut out, g, n);
                }
                pending = Some((r.grey, r.len));
            }
        }
    }
    if let Some((g, n)) = pending {
        emit(&mut out, g, n);
    }
    if total != pixels {
        return Err(format!("the runs cover {total} pixels, not {pixels}"));
    }
    let sum = checksum(out.get(1..).unwrap_or_default());
    out.push(sum);
    Ok(out)
}

/// Appends `len` pixels of `grey` to `runs`, merging with the last run of the same grey.
fn push(runs: &mut Vec<Run>, len: u64, grey: u8) {
    match runs.last_mut() {
        Some(r) if r.grey == grey => r.len += len,
        _ if len > 0 => runs.push(Run { len, grey }),
        _ => {}
    }
}

/// V3.0's layer RLE back to runs. At most one run per byte; pixels it leaves out are 0, as UVtools
/// reads them, and 3 bytes or fewer are an empty layer.
fn decode_v3(data: &[u8], pixels: u64) -> Result<Vec<Run>, String> {
    if data.len() <= 3 {
        return Ok(vec![Run { len: pixels, grey: 0 }]);
    }
    let (&last, body) = data.split_last().ok_or("an empty layer")?;
    if body.first() != Some(&LAYER_MAGIC) {
        return Err("a layer does not start with its magic".into());
    }
    let body = body.get(1..).unwrap_or_default();
    if checksum(body) != last {
        return Err("a layer's checksum is wrong".into());
    }
    let truncated = || "a layer's data is cut short".to_string();
    let (mut runs, mut at, mut i, mut grey) = (Vec::new(), 0u64, 0usize, 0u8);
    while let Some(&b) = body.get(i) {
        i += 1;
        let len = match b >> 6 {
            2 => {
                let diff = b & 0xF;
                grey = if b & 0x20 == 0 { grey.wrapping_add(diff) } else { grey.wrapping_sub(diff) };
                if b & 0x10 == 0 {
                    1
                } else {
                    let n = *body.get(i).ok_or_else(truncated)?;
                    i += 1;
                    u64::from(n)
                }
            }
            kind => {
                grey = match kind {
                    0 => 0,
                    3 => 0xFF,
                    _ => {
                        let g = *body.get(i).ok_or_else(truncated)?;
                        i += 1;
                        g
                    }
                };
                let extra = usize::from((b >> 4) & 0x3);
                let more = body.get(i..i + extra).ok_or_else(truncated)?;
                i += extra;
                let high = more.iter().fold(0u64, |acc, &x| acc << 8 | u64::from(x));
                (high << 4) | u64::from(b & 0xF)
            }
        };
        if len == 0 || len > pixels - at {
            return Err("a run is empty or runs off the image".into());
        }
        push(&mut runs, len, grey);
        at += len;
    }
    push(&mut runs, pixels - at, 0);
    Ok(runs)
}

/// The grey bits' highest value and the conversions to and from 8 bits (`VufCodec`).
fn vuf_max(bits: u8) -> u32 {
    (1u32 << bits) - 1
}

fn vuf_quantize(grey: u8, max: u32) -> u8 {
    ((u32::from(grey) * max + 127) / 255) as u8
}

fn vuf_grey(v: u8, max: u32) -> u8 {
    (u32::from(v) * 255 + max / 2).checked_div(max).map_or(0, |g| g.min(255) as u8)
}

/// One panel's runs as a framed VUF block: the magic, the chunks, the checksum. Runs of one
/// quantised grey are merged; each new grey is a difference of at most 32 for one pixel, a short
/// grey chunk, or a grey with a run after it, as `VufCodec.EncodeChunk` chooses.
fn encode_vuf(runs: &[Run], bits: u8) -> Vec<u8> {
    let max = vuf_max(bits);
    let mut out = vec![LAYER_MAGIC];
    let run_chunk = |out: &mut Vec<u8>, mut size: u64| {
        while size > 0 {
            let n = size.min(0x1000_0000);
            let v = n - 1;
            match n {
                0..=0x10 => out.push(0x40 | v as u8),
                0x11..=0x1000 => out.extend_from_slice(&[0x50 | (v & 0xF) as u8, (v >> 4) as u8]),
                0x1001..=0x10_0000 => out.extend_from_slice(&[0x60 | (v & 0xF) as u8, (v >> 4) as u8, (v >> 12) as u8]),
                _ => out.extend_from_slice(&[0x70 | (v & 0xF) as u8, (v >> 4) as u8, (v >> 12) as u8, (v >> 20) as u8]),
            }
            size -= n;
        }
    };
    let diff_chunk = |out: &mut Vec<u8>, diff: i32| out.push(if diff == 32 { 0xA0 } else { 0x80 | (diff + 32) as u8 });
    let grey_chunk = |out: &mut Vec<u8>, run: u64, value: u8| {
        let run = run.min(8) as u8;
        if run <= 7 && value < 7 {
            out.push((run << 3) | value);
        } else if run <= 7 && u32::from(value) == max {
            out.push((run << 3) | 0x07);
        } else {
            out.extend_from_slice(&[run - 1, value]);
        }
    };
    let mut prev = 0u8;
    let mut chunk = |out: &mut Vec<u8>, run: u64, value: u8| {
        let diff = i32::from(value) - i32::from(prev);
        if diff == 0 {
            run_chunk(out, run);
        } else if run == 1 && (-32..=32).contains(&diff) {
            diff_chunk(out, diff);
        } else if run <= 7 && bits <= 3 {
            grey_chunk(out, run, value);
        } else if (-32..=32).contains(&diff) {
            diff_chunk(out, diff);
            run_chunk(out, run - 1);
        } else if (value == 0 || u32::from(value) == max) && run <= 7 {
            grey_chunk(out, run, value);
        } else if value == 0 || u32::from(value) == max {
            grey_chunk(out, 7, value);
            run_chunk(out, run - 7);
        } else {
            let head = run.min(8);
            grey_chunk(out, head, value);
            if run > head {
                run_chunk(out, run - head);
            }
        }
        prev = value;
    };
    let mut pending: Option<(u8, u64)> = None;
    for r in runs.iter().filter(|r| r.len > 0) {
        let q = vuf_quantize(r.grey, max);
        match &mut pending {
            Some((g, n)) if *g == q => *n += r.len,
            _ => {
                if let Some((g, n)) = pending {
                    chunk(&mut out, n, g);
                }
                pending = Some((q, r.len));
            }
        }
    }
    if let Some((g, n)) = pending {
        chunk(&mut out, n, g);
    }
    let sum = checksum(out.get(1..).unwrap_or_default());
    out.push(sum);
    out
}

/// A framed VUF block back to exactly `pixels` pixels of runs, greys back to 8 bits. At most one
/// run per byte.
fn decode_vuf(block: &[u8], pixels: u64, bits: u8) -> Result<Vec<Run>, String> {
    let (&last, body) = block.split_last().ok_or("an empty panel")?;
    if body.first() != Some(&LAYER_MAGIC) || block.len() < 3 {
        return Err("a panel does not start with its magic".into());
    }
    let body = body.get(1..).unwrap_or_default();
    if checksum(body) != last {
        return Err("a panel's checksum is wrong".into());
    }
    let max = vuf_max(bits);
    let truncated = || "a panel's data is cut short".to_string();
    let (mut runs, mut at, mut i, mut prev) = (Vec::new(), 0u64, 0usize, 0u8);
    while at < pixels {
        let Some(&tag) = body.get(i) else { break };
        i += 1;
        let (len, value) = match tag >> 6 {
            1 => {
                let extra = usize::from((tag >> 4) & 0x3);
                let more = body.get(i..i + extra).ok_or_else(truncated)?;
                i += extra;
                let count = more.iter().enumerate().fold(u64::from(tag & 0xF), |acc, (k, &b)| acc | u64::from(b) << (4 + 8 * k));
                (count + 1, prev)
            }
            2 => {
                let diff = if tag == 0xA0 { 32 } else { i32::from(tag & 0x3F) - 32 };
                let v = i32::from(prev) + diff;
                if v < 0 || v as u32 > max {
                    return Err("a difference gives a grey out of range".into());
                }
                (1, v as u8)
            }
            0 => {
                let count = (tag >> 3) & 0x7;
                if count != 0 {
                    (u64::from(count), if tag & 0x7 == 0x7 { max as u8 } else { tag & 0x7 })
                } else {
                    let v = *body.get(i).ok_or_else(truncated)?;
                    i += 1;
                    (u64::from(tag & 0x7) + 1, v)
                }
            }
            _ => return Err("an unknown chunk".into()),
        };
        if u32::from(value) > max {
            return Err("a grey out of range".into());
        }
        if len > pixels - at {
            return Err("a run runs off the panel".into());
        }
        push(&mut runs, len, vuf_grey(value, max));
        prev = value;
        at += len;
    }
    if at != pixels {
        return Err(format!("a panel holds {at} pixels, not {pixels}"));
    }
    Ok(runs)
}

/// The screen's runs, rows `width` wide, split into `parts` panels side by side, each its own
/// rows of `width / parts` in order. Run by run, with no whole image.
fn split_panels(runs: &[Run], width: u64, parts: u64) -> Vec<Vec<Run>> {
    let panel = width / parts;
    let mut out = vec![Vec::new(); parts as usize];
    let mut at = 0u64;
    for r in runs {
        let mut left = r.len;
        while left > 0 {
            let x = at % width;
            let n = left.min(panel - x % panel);
            if let Some(p) = out.get_mut((x / panel) as usize) {
                push(p, n, r.grey);
            }
            at += n;
            left -= n;
        }
    }
    out
}

/// Panels back to the screen's runs: each row takes `width / parts` pixels of each panel in turn.
/// None once there would be more than `budget` runs: panels that differ at their edge on every row
/// would otherwise let a few bytes ask for a run per row.
fn join_panels(panels: &[Vec<Run>], width: u64, height: u64, budget: usize) -> Option<Vec<Run>> {
    let parts = panels.len() as u64;
    let panel = width / parts.max(1);
    let mut cursors: Vec<(usize, u64)> = vec![(0, 0); panels.len()];
    let mut out = Vec::new();
    for _ in 0..height {
        for (p, (idx, used)) in panels.iter().zip(cursors.iter_mut()) {
            let mut need = panel;
            while need > 0 {
                let Some(r) = p.get(*idx) else {
                    push(&mut out, need, 0);
                    break;
                };
                let n = need.min(r.len - *used);
                push(&mut out, n, r.grey);
                if out.len() > budget {
                    return None;
                }
                need -= n;
                *used += n;
                if *used == r.len {
                    *idx += 1;
                    *used = 0;
                }
            }
        }
    }
    Some(out)
}

fn previews_of(previews: &Previews) -> Result<(&Preview, &Preview), IoError> {
    match previews.0.as_slice() {
        [small, big, ..] => Ok((small, big)),
        _ => Err(IoError::Format("a GOO file needs a small and a large preview".into())),
    }
}

/// `job` as a GOO file: V3.0 for `opts.version` 30, V5 for 50 to 52.
pub fn write_goo(job: &SlicedJob, previews: &Previews, opts: &GooOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    match opts.version {
        30 => write_v3(job, previews, opts, progress, cancel),
        50..=52 => write_v5(job, previews, opts, progress, cancel),
        v => Err(IoError::Format(format!("GOO version {v} is not written"))),
    }
}

fn pixels_of(job: &SlicedJob) -> u64 {
    u64::from(job.profile.resolution_x) * u64::from(job.profile.resolution_y)
}

fn write_v3(job: &SlicedJob, previews: &Previews, opts: &GooOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    if job.layers.is_empty() {
        return Err(IoError::Format("the job has no layers".into()));
    }
    let h = header(job, opts)?;
    let (small, big) = previews_of(previews)?;
    let mut o = Out { bytes: Vec::with_capacity(HEADER_SIZE), big: true };
    h.write(&mut o, &to_rgb565(small, PREVIEWS[0], true), &to_rgb565(big, PREVIEWS[1], true), false);
    let pixels = pixels_of(job);
    progress.begin(job.layers.len());
    for (i, layer) in (0u32..).zip(&job.layers) {
        if cancel.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        let data = encode_v3(&layer.runs, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        let len = u32::try_from(data.len()).map_err(|_| IoError::TooLarge(format!("layer {i} is over 4 GiB")))?;
        write_layer_def(&mut o, job, i, Some(len));
        o.bytes.extend_from_slice(&data);
        o.bytes.extend_from_slice(&DELIMITER);
        progress.advance();
    }
    o.bytes.extend_from_slice(&[0, 0, 0]);
    o.bytes.extend_from_slice(&MAGIC);
    Ok(o.bytes)
}

fn write_v5(job: &SlicedJob, previews: &Previews, opts: &GooOptions, progress: &Progress, cancel: &Cancel) -> Result<Vec<u8>, IoError> {
    let count = job.layers.len();
    if count == 0 {
        return Err(IoError::Format("the job has no layers".into()));
    }
    let (width, height) = (u64::from(job.profile.resolution_x), u64::from(job.profile.resolution_y));
    let parts = opts.partitions;
    if parts == 0 || parts > MAX_PARTITIONS || width % u64::from(parts) != 0 {
        return Err(IoError::Format(format!("{width} pixels do not split into {parts} panels")));
    }
    let images = count * usize::from(parts);
    let offset = |v: usize| u32::try_from(v).map_err(|_| IoError::TooLarge("a GOO V5 file is over 4 GiB".into()));
    let ldt_at = V5_HEADER_SIZE;
    let iedt_at = ldt_at + 1 + count * 8;
    let rdt_at = iedt_at + 1 + images * 8;
    let content_at = rdt_at + 1 + 4 + 8;
    let mut h = header(job, opts)?;
    h.partitions = parts;
    h.layer_table_offset = offset(ldt_at)?;
    h.image_table_offset = offset(iedt_at)?;
    h.resin_table_offset = offset(rdt_at)?;
    h.pixel_bits = V5_PIXEL_BITS;

    let mut o = Out { bytes: vec![0; content_at], big: false };
    let mut ldt = Vec::with_capacity(count);
    for i in 0..count as u32 {
        ldt.push((offset(o.bytes.len())?, V5_LAYER_DEF_SIZE as u32));
        write_layer_def(&mut o, job, i, None);
    }
    let mut iedt = Vec::with_capacity(images);
    progress.begin(count);
    for (i, layer) in job.layers.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        let total: u64 = layer.runs.iter().map(|r| r.len).sum();
        if total != width * height {
            return Err(IoError::Format(format!("layer {i}: the runs cover {total} pixels, not {}", width * height)));
        }
        for panel in split_panels(&layer.runs, width, u64::from(parts)) {
            let block = encode_vuf(&panel, V5_PIXEL_BITS);
            iedt.push((offset(o.bytes.len())?, offset(block.len() + 2)?));
            o.bytes.extend_from_slice(&block);
            o.bytes.extend_from_slice(&DELIMITER);
        }
        progress.advance();
    }
    let resin_at = offset(o.bytes.len())?;
    let density = job.settings.estimates.resin_density as f32;
    o.u8(RESIN_MAGIC);
    o.text("Unknown", 128);
    o.text("", 128);
    o.bytes.extend_from_slice(&[0x80; 3]);
    o.f32(density);
    o.f32(0.5);
    o.bytes.extend_from_slice(&DELIMITER);

    let mut head = Out { bytes: Vec::with_capacity(content_at), big: false };
    let (small, big) = previews_of(previews)?;
    h.write(&mut head, &to_rgb565(small, PREVIEWS[0], false), &to_rgb565(big, PREVIEWS[1], false), true);
    head.u8(LDT_MAGIC);
    for (at, size) in ldt {
        head.u32(at);
        head.u32(size);
    }
    head.u8(IEDT_MAGIC);
    for (at, size) in iedt {
        head.u32(at);
        head.u32(size);
    }
    head.u8(RDT_MAGIC);
    head.u32(1);
    head.u32(resin_at);
    head.u32(RESIN_SIZE as u32);
    if let Some(dst) = o.bytes.get_mut(..content_at) {
        dst.copy_from_slice(&head.bytes);
    }
    let digest = Md5::digest(&o.bytes);
    o.bytes.extend(digest.iter().flat_map(|b| format!("{b:02x}").into_bytes()));
    Ok(o.bytes)
}

/// Read a GOO file, V3.0 or V5, as hostile input.
pub fn read_goo(bytes: &[u8]) -> Result<GooFile, IoError> {
    match section(bytes, 0, 2)? {
        b"V5" => read_v5(bytes, MAX_JOIN_EXTRA),
        b"V3" => read_v3(bytes),
        _ => Err(IoError::Format("not a GOO file, or a GOO version that is not read".into())),
    }
}

fn check_size(h: &Header) -> Result<u64, IoError> {
    if h.resolution_x == 0 || h.resolution_y == 0 {
        return Err(IoError::Format("a GOO file with no screen".into()));
    }
    if h.layer_count > MAX_LAYERS {
        return Err(IoError::TooLarge(format!("{} layers", h.layer_count)));
    }
    Ok(u64::from(h.resolution_x) * u64::from(h.resolution_y))
}

fn read_v3(bytes: &[u8]) -> Result<GooFile, IoError> {
    let (header, small_preview, big_preview) = Header::read(&mut In::at(bytes, 0, HEADER_SIZE, true)?, false)?;
    let pixels = check_size(&header)?;
    if (header.layer_content_offset as usize) < HEADER_SIZE {
        return Err(IoError::Format("the layers start inside the header".into()));
    }
    let mut at = u64::from(header.layer_content_offset);
    let mut layers = Vec::with_capacity((header.layer_count as usize).min(bytes.len() / LAYER_DEF_SIZE));
    for i in 0..header.layer_count {
        let mut r = In::at(bytes, at, LAYER_DEF_SIZE, true)?;
        let mut layer = read_layer_def(&mut r)?;
        let len = r.u32()?;
        let data = section(bytes, at + LAYER_DEF_SIZE as u64, len.into())?;
        layer.runs = decode_v3(data, pixels).map_err(|why| IoError::Format(format!("layer {i}: {why}")))?;
        layers.push(layer);
        at += LAYER_DEF_SIZE as u64 + u64::from(len) + 2;
    }
    if section(bytes, at + 3, 8)? != MAGIC {
        return Err(IoError::Format("the GOO footer is missing".into()));
    }
    Ok(GooFile { header, small_preview, big_preview, layers, resin_density: None })
}

/// The `(offset, size)` entries of the table at `at`, after its magic: each inside the file.
fn read_table(bytes: &[u8], at: u32, magic: u8, count: usize) -> Result<Vec<(u32, u32)>, IoError> {
    if section(bytes, at.into(), 1)? != [magic] {
        return Err(IoError::Format(format!("the GOO table {magic:#x} is not where the header says")));
    }
    let len = count.checked_mul(8).ok_or_else(|| IoError::TooLarge("a GOO table".into()))?;
    let mut r = In::at(bytes, u64::from(at) + 1, len, false)?;
    let entries = (0..count).map(|_| Ok((r.u32()?, r.u32()?))).collect::<Result<Vec<_>, IoError>>()?;
    for &(offset, size) in &entries {
        section(bytes, offset.into(), size.into())?;
    }
    Ok(entries)
}

fn read_v5(bytes: &[u8], extra_runs: usize) -> Result<GooFile, IoError> {
    let content = bytes.len().checked_sub(MD5_HEX).ok_or_else(|| IoError::Format("a GOO V5 file without its checksum".into()))?;
    let digest: String = Md5::digest(bytes.get(..content).unwrap_or_default()).iter().map(|b| format!("{b:02x}")).collect();
    if !bytes.get(content..).unwrap_or_default().eq_ignore_ascii_case(digest.as_bytes()) {
        return Err(IoError::Format("the GOO V5 checksum is wrong".into()));
    }
    let bytes = bytes.get(..content).unwrap_or_default();
    let (header, small_preview, big_preview) = Header::read(&mut In::at(bytes, 0, V5_HEADER_SIZE, false)?, true)?;
    let pixels = check_size(&header)?;
    let parts = if header.partitions == 0 { DEFAULT_PARTITIONS } else { header.partitions };
    let bits = if header.pixel_bits == 0 { V5_PIXEL_BITS } else { header.pixel_bits };
    let (width, height) = (u64::from(header.resolution_x), u64::from(header.resolution_y));
    if parts > MAX_PARTITIONS || width % u64::from(parts) != 0 || bits > 8 {
        return Err(IoError::Format(format!("{parts} panels of {bits} bits do not fit a {width} pixels wide screen")));
    }
    let count = header.layer_count as usize;
    let ldt = read_table(bytes, header.layer_table_offset, LDT_MAGIC, count)?;
    let iedt = read_table(bytes, header.image_table_offset, IEDT_MAGIC, count * usize::from(parts))?;
    let panel_pixels = pixels / u64::from(parts);
    let mut read = 0u64;
    let mut budget = bytes.len().saturating_mul(2).saturating_add(extra_runs);
    let mut layers = Vec::with_capacity(count);
    for (i, &(at, size)) in ldt.iter().enumerate() {
        if (size as usize) < V5_LAYER_DEF_SIZE {
            return Err(IoError::Format(format!("layer {i}'s definition is too short")));
        }
        let mut layer = read_layer_def(&mut In::at(bytes, at.into(), V5_LAYER_DEF_SIZE, false)?)?;
        let mut panels = Vec::with_capacity(usize::from(parts));
        for p in 0..usize::from(parts) {
            let &(at, size) = iedt.get(i * usize::from(parts) + p).ok_or_else(|| IoError::Format("the image table is cut short".into()))?;
            read += u64::from(size);
            if read > bytes.len() as u64 {
                return Err(IoError::Format("the layers' images add up to more than the file".into()));
            }
            let mut block = section(bytes, at.into(), size.into())?;
            if let Some(b) = block.strip_suffix(&DELIMITER) {
                block = b;
            }
            panels.push(decode_vuf(block, panel_pixels, bits).map_err(|why| IoError::Format(format!("layer {i} panel {p}: {why}")))?);
        }
        layer.runs = join_panels(&panels, width, height, budget).ok_or_else(|| IoError::TooLarge("the layers join into too many runs".into()))?;
        budget -= layer.runs.len();
        layers.push(layer);
    }
    let mut resin_density = None;
    if header.resin_table_offset != 0 {
        let mut r = In::at(bytes, header.resin_table_offset.into(), 5, false)?;
        if r.u8()? != RDT_MAGIC {
            return Err(IoError::Format("the GOO resin table is not where the header says".into()));
        }
        let n = r.u32()?;
        if n > MAX_RESIN_ENTRIES {
            return Err(IoError::TooLarge(format!("{n} resins")));
        }
        if n > 0 {
            let mut e = In::at(bytes, u64::from(header.resin_table_offset) + 5, 8, false)?;
            let (at, size) = (e.u32()?, e.u32()?);
            if size as usize >= RESIN_SIZE {
                let mut r = In::at(bytes, at.into(), RESIN_SIZE, false)?;
                if r.u8()? == RESIN_MAGIC {
                    r.bytes(256 + 3)?;
                    resin_density = Some(r.f32()?);
                }
            }
        }
    }
    Ok(GooFile { header, small_preview, big_preview, layers, resin_density })
}

#[cfg(test)]
mod tests {
    use super::*;
    use resin_slice::{JobStats, Layer, PrinterProfile, Stamp};

    /// A small deterministic generator, so the random tests repeat.
    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// `count` layers of a `w` × `h` screen, layer `i` a square of grey `(i · 37) % 256` on black,
    /// with two phases each way that differ between bottom and regular layers, waits, transition
    /// layers and light powers of their own.
    fn job(w: u32, h: u32, count: u32) -> SlicedJob {
        let profile = PrinterProfile {
            name: "Elegoo Jupiter 2".into(),
            resolution_x: w,
            resolution_y: h,
            display_x: f64::from(w) / 10.0,
            display_y: f64::from(h) / 10.0,
            mirror_x: true,
            mirror_y: true,
            ..PrinterProfile::default()
        };
        let mut s = PrintSettings::default();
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
        let layers = (0..count)
            .map(|i| {
                let grey = (i * 37 % 256) as u8;
                let mut runs = Vec::new();
                for y in 0..h {
                    let inside = y >= h / 4 && y < 3 * h / 4;
                    if inside {
                        push(&mut runs, u64::from(w / 4), 0);
                        push(&mut runs, u64::from(w / 2), grey);
                        push(&mut runs, u64::from(w - w / 4 - w / 2), 0);
                    } else {
                        push(&mut runs, u64::from(w), 0);
                    }
                }
                Layer { runs, z: (i + 1) as f32 * 0.05, exposure: s.exposure_for(i), light_off: s.layer_motion(i).light_off as f32, lit: 0 }
            })
            .collect();
        let stats = JobStats { volume_ml: 1.25, print_time_s: 600.4, ..JobStats::default() };
        SlicedJob { layers, profile, settings: s, stats, stamp: Stamp::default() }
    }

    fn previews() -> Previews {
        let image = |(w, h): (u32, u32)| Preview { width: w, height: h, rgb: (0..w * h * 3).map(|i| (i * 7) as u8).collect() };
        Previews(PREVIEWS.iter().copied().map(image).collect())
    }

    fn write(job: &SlicedJob, version: u32) -> Vec<u8> {
        let opts = GooOptions { version, created_minutes: 29_000_000, ..GooOptions::default() };
        write_goo(job, &previews(), &opts, &Progress::default(), &Cancel::default()).unwrap()
    }

    /// With dynamic lift, a regular layer peeling a dark layer lifts the small-area 0.5 mm slowly
    /// and one peeling a lit layer the regular 2 mm: each layer's definition carries its own.
    #[test]
    fn dynamic_lift_writes_each_layers_own_lift() {
        let mut job = job(64, 32, 8);
        for (i, layer) in job.layers.iter_mut().enumerate() {
            layer.lit = if i % 2 == 0 { 0 } else { 5_000 };
        }
        let m = &mut job.settings.motion;
        (m.dynamic_lift, m.lift_area_small, m.lift_area_large, m.lift_distance_slow_small) = (true, 1.0, 40.0, 0.5);
        for version in [30, 52] {
            let f = read_goo(&write(&job, version)).unwrap();
            assert!(f.header.per_layer_settings, "v{version}");
            for (i, got) in (0u32..).zip(&f.layers) {
                assert_eq!(got.motion, Motion::from_travel(&job.layer_motion(i).travel), "v{version} layer {i}");
            }
            // Layer 6 peels layer 5, lit; layer 7 peels layer 6, dark.
            assert_eq!((job.layer_motion(6).travel.lift_distance_slow, job.layer_motion(7).travel.lift_distance_slow), (2.0, 0.5));
        }
    }

    /// `runs` as a reader gets them back: V5 keeps 8 greys.
    fn quantised(runs: &[Run], v5: bool) -> Vec<Run> {
        let mut out = Vec::new();
        for r in runs {
            let g = if v5 { vuf_grey(vuf_quantize(r.grey, 7), 7) } else { r.grey };
            push(&mut out, r.len, g);
        }
        out
    }

    #[test]
    fn a_job_reads_back_in_v3_and_v5() {
        let job = job(64, 32, 12);
        let (s, e) = (&job.settings, &job.settings.exposure);
        for version in [30, 50, 51, 52] {
            let v5 = version >= 50;
            let f = read_goo(&write(&job, version)).unwrap();
            let h = &f.header;
            assert_eq!(f.version(), version);
            assert_eq!((h.machine_name.as_str(), h.software.as_str(), h.machine_type.as_str()), ("Elegoo Jupiter 2", "ResinSupport", "DLP"));
            assert_eq!(h.created, "2025-02-19 21:20:00", "v{version}: 29 000 000 minutes after 1970");
            assert_eq!((h.layer_count, h.resolution_x, h.resolution_y, h.mirror_x, h.mirror_y), (12, 64, 32, true, true));
            assert_eq!((h.display, h.machine_z, h.layer_height), ([6.4, 3.2], job.profile.build_height as f32, s.layers.height as f32));
            assert_eq!((h.exposure, h.bottom_exposure, h.bottom_layers, h.transition_layers), (e.normal as f32, e.bottom as f32, 3, 2));
            assert_eq!((h.delay_mode, h.light_off_delay, h.wait_before_cure, h.bottom_wait_before_cure), (1, 0.0, 1.5, 2.5), "waits, not light-off");
            assert_eq!((h.wait_after_cure, h.wait_after_lift, h.bottom_wait_after_cure, h.bottom_wait_after_lift), (0.0, 0.0, 0.0, 0.0));
            assert_eq!(
                h.bottom_motion,
                Motion {
                    lift: 3.0,
                    lift_speed: 40.0,
                    lift_2: 5.0,
                    lift_speed_2: 120.0,
                    retract: 6.0,
                    retract_speed: 150.0,
                    retract_2: 2.0,
                    retract_speed_2: 30.0
                }
            );
            assert_eq!(
                h.motion,
                Motion {
                    lift: 2.0,
                    lift_speed: 60.0,
                    lift_2: 4.0,
                    lift_speed_2: 180.0,
                    retract: 4.5,
                    retract_speed: 210.0,
                    retract_2: 1.5,
                    retract_speed_2: 50.0
                }
            );
            assert_eq!((h.bottom_light_pwm, h.light_pwm, h.per_layer_settings), (240, 200, true));
            assert_eq!((h.print_time, h.volume, h.weight_g), (601, 1250.0, (1.25 * s.estimates.resin_density) as f32), "mm³ and grams");
            assert_eq!((h.layer_content_offset, h.grey_scale_level, h.currency.as_str()), (HEADER_SIZE as u32, 1, "$"));
            assert_eq!(h.partitions, if v5 { 2 } else { 0 });
            assert_eq!(f.resin_density, v5.then_some(s.estimates.resin_density as f32));
            for (i, (got, want)) in (0u32..).zip(f.layers.iter().zip(&job.layers)) {
                assert_eq!(
                    (got.z, got.exposure, got.wait_before_cure, got.light_off_delay),
                    (want.z, want.exposure, want.light_off, 0.0),
                    "layer {i}"
                );
                assert_eq!(got.motion, Motion::from_travel(&s.layer_motion(i).travel), "layer {i}");
                assert_eq!((got.light_pwm, got.pause, got.pause_z), (light_pwm(s, i), false, job.profile.build_height as f32));
                assert_eq!(got.runs, quantised(&want.runs, v5), "v{version} layer {i}");
            }
            let q = |p: &Preview| p.rgb.iter().map(|c| c & 0xF8).collect::<Vec<_>>();
            for (got, want) in [&f.small_preview, &f.big_preview].into_iter().zip(&previews().0) {
                assert_eq!((got.width, got.height), (want.width, want.height));
                assert_eq!(got.rgb.iter().map(|c| c & 0xF8).collect::<Vec<_>>(), q(want), "5 bits a channel kept, at least");
            }
        }
    }

    #[test]
    fn v3_sections_follow_one_another() {
        let job = job(64, 32, 4);
        let bytes = write(&job, 30);
        assert_eq!(&bytes[..4], b"V3.0");
        assert_eq!(&bytes[4..12], &MAGIC);
        let small_at = 4 + 8 + 32 + 24 + 24 + 32 * 3 + 6;
        assert_eq!(&bytes[small_at + PREVIEW_BYTES[0]..small_at + PREVIEW_BYTES[0] + 2], &DELIMITER);
        let big_end = small_at + PREVIEW_BYTES[0] + 2 + PREVIEW_BYTES[1];
        assert_eq!(&bytes[big_end..big_end + 2], &DELIMITER);
        assert_eq!(HEADER_SIZE, 0x2FB95, "mslicer's `Header::SIZE`");
        let mut at = HEADER_SIZE;
        for _ in 0..4 {
            assert_eq!(&bytes[at + 64..at + 66], &DELIMITER, "the definition ends with its delimiter, then the length");
            let len = u32::from_be_bytes(bytes[at + 66..at + 70].try_into().unwrap()) as usize;
            assert_eq!(bytes[at + LAYER_DEF_SIZE], LAYER_MAGIC);
            at += LAYER_DEF_SIZE + len;
            assert_eq!(&bytes[at..at + 2], &DELIMITER);
            at += 2;
        }
        assert_eq!(&bytes[at..], &[0, 0, 0, 0x07, 0x00, 0x00, 0x00, 0x44, 0x4C, 0x50, 0x00], "the footer ends the file");
    }

    #[test]
    fn v5_tables_point_at_their_blocks() {
        let job = job(64, 32, 4);
        let bytes = write(&job, 51);
        let content = bytes.len() - MD5_HEX;
        let digest: String = Md5::digest(&bytes[..content]).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(&bytes[content..], digest.as_bytes(), "the MD5 of the rest, in lower-case hex");
        let h = read_goo(&bytes).unwrap().header;
        assert_eq!((h.layer_table_offset as usize, h.pixel_bits, h.partitions), (V5_HEADER_SIZE, 3, 2));
        assert_eq!(h.image_table_offset as usize, V5_HEADER_SIZE + 1 + 4 * 8);
        assert_eq!(h.resin_table_offset as usize, h.image_table_offset as usize + 1 + 8 * 8);
        let ldt = read_table(&bytes, h.layer_table_offset, LDT_MAGIC, 4).unwrap();
        let iedt = read_table(&bytes, h.image_table_offset, IEDT_MAGIC, 8).unwrap();
        assert_eq!(ldt[0].0 as usize, h.resin_table_offset as usize + 1 + 4 + 8, "the definitions after the tables");
        assert!(ldt.windows(2).all(|w| w[1].0 == w[0].0 + V5_LAYER_DEF_SIZE as u32 && w[0].1 == 66));
        assert_eq!(iedt[0].0, ldt[3].0 + 66, "the images after the definitions");
        for w in iedt.windows(2) {
            assert_eq!(w[1].0, w[0].0 + w[0].1, "one image after the other, each ending with its delimiter");
        }
        for &(at, size) in &iedt {
            let block = &bytes[at as usize..(at + size) as usize];
            assert_eq!((block[0], &block[block.len() - 2..]), (LAYER_MAGIC, &DELIMITER[..]));
        }
        let resin_at = iedt[7].0 + iedt[7].1;
        assert_eq!(
            &bytes[h.resin_table_offset as usize..h.resin_table_offset as usize + 13],
            &[&[RDT_MAGIC][..], &1u32.to_le_bytes(), &resin_at.to_le_bytes(), &270u32.to_le_bytes()].concat()[..]
        );
        assert_eq!(bytes[resin_at as usize], RESIN_MAGIC);
        assert_eq!(resin_at as usize + RESIN_SIZE, content, "the resin, then the checksum");
    }

    #[test]
    fn v3_rle_round_trips_every_length_class() {
        for len in [1u64, 2, 15, 16, 255, 256, 0xFFF, 0x1000, 0xF_FFFF, 0x10_0000, 0x0FFF_FFFF, 0x1000_0000, 0x2345_6789] {
            for grey in [0u8, 1, 9, 128, 254, 255] {
                let runs = vec![Run { len: 3, grey: 100 }, Run { len, grey }, Run { len: 2, grey: 255 }];
                let pixels = len + 5;
                let data = encode_v3(&runs, pixels).unwrap();
                let mut want = Vec::new();
                runs.iter().for_each(|r| push(&mut want, r.len, r.grey));
                assert_eq!(decode_v3(&data, pixels).unwrap(), want, "{len} × {grey}");
            }
        }
        assert!(encode_v3(&[Run { len: 4, grey: 1 }], 5).is_err(), "the runs must cover the screen");
    }

    #[test]
    fn codecs_round_trip_random_runs() {
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        for _ in 0..500 {
            let runs: Vec<Run> = (0..1 + rng.next() % 50).map(|_| Run { len: 1 + rng.next() % 300, grey: rng.next() as u8 }).collect();
            let pixels: u64 = runs.iter().map(|r| r.len).sum();
            assert_eq!(decode_v3(&encode_v3(&runs, pixels).unwrap(), pixels).unwrap(), quantised(&runs, false));
            assert_eq!(decode_vuf(&encode_vuf(&runs, 3), pixels, 3).unwrap(), quantised(&runs, true));
        }
    }

    #[test]
    fn vuf_round_trips_every_chunk() {
        for len in [1u64, 2, 7, 8, 9, 16, 17, 0x1000, 0x1001, 0x10_0000, 0x10_0001, 0x1000_0000, 0x1000_0001] {
            for (a, b) in [(0u8, 255u8), (255, 0), (0, 36), (36, 73), (255, 219), (0, 0)] {
                let runs = [Run { len, grey: a }, Run { len: 1, grey: b }, Run { len, grey: b }, Run { len: 3, grey: a }];
                let pixels = 2 * len + 4;
                assert_eq!(decode_vuf(&encode_vuf(&runs, 3), pixels, 3).unwrap(), quantised(&runs, true), "{len} {a} {b}");
            }
        }
        assert!(decode_vuf(&encode_vuf(&[Run { len: 10, grey: 255 }], 3), 9, 3).is_err(), "more pixels than the panel");
        assert!(decode_vuf(&encode_vuf(&[Run { len: 10, grey: 255 }], 3), 11, 3).is_err(), "fewer");
    }

    #[test]
    fn panels_split_and_join_by_columns() {
        let (w, h) = (12u64, 3u64);
        let runs: Vec<Run> = (0..w * h).map(|i| Run { len: 1, grey: i as u8 }).collect();
        let panels = split_panels(&runs, w, 3);
        assert_eq!(panels[1].iter().map(|r| r.grey).collect::<Vec<_>>(), [4, 5, 6, 7, 16, 17, 18, 19, 28, 29, 30, 31]);
        let mut joined = Vec::new();
        runs.iter().for_each(|r| push(&mut joined, r.len, r.grey));
        assert_eq!(join_panels(&panels, w, h, usize::MAX), Some(joined));
        assert_eq!(join_panels(&panels, w, h, 10), None, "over the budget");
        let long = [Run { len: w * h, grey: 9 }];
        assert!(split_panels(&long, w, 2).iter().all(|p| p == &[Run { len: w * h / 2, grey: 9 }]));
    }

    #[test]
    fn a_screen_that_does_not_split_is_refused() {
        let job = job(63, 32, 2);
        let opts = GooOptions { version: 51, ..GooOptions::default() };
        assert!(write_goo(&job, &previews(), &opts, &Progress::default(), &Cancel::default()).is_err());
        assert!(read_goo(&write(&job, 30)).is_ok(), "V3.0 has no panels");
        for v in [0, 29, 31, 49, 53] {
            let opts = GooOptions { version: v, ..GooOptions::default() };
            assert!(write_goo(&job, &previews(), &opts, &Progress::default(), &Cancel::default()).is_err(), "V{v}");
        }
    }

    #[test]
    fn the_date_is_the_civil_one() {
        assert_eq!(date_time(0), "1970-01-01 00:00:00");
        assert_eq!(date_time(59), "1970-01-01 00:59:00");
        assert_eq!(date_time(29_000_000), "2025-02-19 21:20:00");
        assert_eq!(date_time(30_000_000 + 1440 * 30), "2027-02-14 08:00:00");
    }

    #[test]
    fn progress_counts_layers_and_cancel_stops() {
        let job = job(16, 8, 5);
        let (progress, cancel) = (Progress::default(), Cancel::default());
        for v in [30, 51] {
            let opts = GooOptions { version: v, ..GooOptions::default() };
            write_goo(&job, &previews(), &opts, &progress, &cancel).unwrap();
            assert_eq!(progress.get(), (5, 5));
        }
        cancel.cancel();
        for v in [30, 51] {
            let opts = GooOptions { version: v, ..GooOptions::default() };
            assert!(matches!(write_goo(&job, &previews(), &opts, &progress, &cancel), Err(IoError::Cancelled)));
        }
    }

    /// Every truncation, random bit flips and noise, and the header's counts and offsets set out of
    /// range: errors, never panics.
    fn hostile(good: &[u8], offsets: &[usize], big: bool) {
        assert!(read_goo(good).is_ok());
        let step = (good.len() / 3000).max(1);
        for len in (0..good.len()).step_by(step).chain(good.len() - 40..good.len()) {
            assert!(read_goo(&good[..len]).is_err(), "cut to {len} bytes");
        }
        let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
        for _ in 0..300 {
            let mut flipped = good.to_vec();
            for _ in 0..1 + rng.next() % 4 {
                // Past the previews, where a flip changes something read.
                let at = HEADER_SIZE - 200 + (rng.next() % (flipped.len() - HEADER_SIZE + 200) as u64) as usize;
                flipped[at] ^= 1 << (rng.next() % 8);
            }
            let _ = read_goo(&flipped);
        }
        let len = good.len() as u32;
        for &at in offsets {
            for v in [len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut bad = good.to_vec();
                bad[at..at + 4].copy_from_slice(&if big { v.to_be_bytes() } else { v.to_le_bytes() });
                assert!(read_goo(&bad).is_err(), "{v:#x} at {at}");
            }
        }
    }

    /// Where the header's layer count and the first layer's length are.
    const LAYER_COUNT_AT: usize = 4 + 8 + 32 + 24 + 24 + 96 + 6 + PREVIEW_BYTES[0] + 2 + PREVIEW_BYTES[1] + 2;

    #[test]
    fn hostile_v3_files_are_errors_not_panics() {
        let good = write(&job(16, 8, 3), 30);
        hostile(&good, &[LAYER_COUNT_AT, HEADER_SIZE - 7, HEADER_SIZE + 66], true);
    }

    #[test]
    fn hostile_v5_files_are_errors_not_panics() {
        let good = write(&job(16, 8, 3), 51);
        // A flip anywhere breaks the checksum: what is behind it is tried with the checksum redone.
        let resum = |b: &mut Vec<u8>| {
            let n = b.len() - MD5_HEX;
            let d: String = Md5::digest(&b[..n]).iter().map(|x| format!("{x:02x}")).collect();
            b[n..].copy_from_slice(d.as_bytes());
        };
        let mut rng = XorShift(0x1234_5678_9ABC_DEF1);
        for _ in 0..500 {
            let mut b = good.clone();
            let at = HEADER_SIZE - 200 + (rng.next() % (b.len() - MD5_HEX - HEADER_SIZE + 200) as u64) as usize;
            b[at] ^= 1 << (rng.next() % 8);
            let _ = read_goo(&b);
            resum(&mut b);
            let _ = read_goo(&b);
        }
        let len = (good.len() - MD5_HEX) as u32;
        let tables = [HEADER_SIZE + 1, HEADER_SIZE + 5, HEADER_SIZE + 9, V5_HEADER_SIZE + 1, V5_HEADER_SIZE + 33 + 1, LAYER_COUNT_AT];
        for at in tables {
            for v in [len, len + 1, 0x7FFF_FFFF, u32::MAX] {
                let mut b = good.clone();
                b[at..at + 4].copy_from_slice(&v.to_le_bytes());
                resum(&mut b);
                assert!(read_goo(&b).is_err(), "{v:#x} at {at}");
            }
        }
        let mut panels = good.clone();
        panels[HEADER_SIZE] = 65;
        resum(&mut panels);
        assert!(read_goo(&panels).is_err(), "more panels than 64");
        // Every image entry pointing at one block: each read counts.
        let mut shared = good.clone();
        let first = V5_HEADER_SIZE + 33 + 1;
        let entry = shared[first..first + 8].to_vec();
        for i in 1..6 {
            shared[first + 8 * i..first + 8 * i + 8].copy_from_slice(&entry);
        }
        resum(&mut shared);
        let _ = read_goo(&shared);
        let mut cut = good.clone();
        cut.truncate(cut.len() - 1);
        assert!(read_goo(&cut).is_err(), "the checksum cut");
    }

    /// One panel lit and one dark on a tall screen: a few bytes each that would join into two runs
    /// a row, every layer pointing at the same panels.
    #[test]
    fn v5_panels_that_differ_on_every_row_are_capped() {
        let (w, h) = (64u32, 60_000u32);
        let mut seam = job(w, h, 2);
        for l in &mut seam.layers {
            l.runs = (0..h).flat_map(|_| [Run { len: 32, grey: 255 }, Run { len: 32, grey: 0 }]).collect();
        }
        assert_eq!(read_goo(&write(&seam, 51)).unwrap().layers[1].runs.len(), 2 * h as usize, "a part's edge on the seam reads back");
        let mut job = job(w, h, 8);
        for l in &mut job.layers {
            l.runs = vec![Run { len: u64::from(w * h), grey: 0 }];
        }
        let good = write(&job, 51);
        assert!(read_v5(&good, 1000).is_ok());
        // Each panel one run: lit, then dark.
        let lit = encode_vuf(&[Run { len: 32 * u64::from(h), grey: 255 }], 3);
        let dark = encode_vuf(&[Run { len: 32 * u64::from(h), grey: 0 }], 3);
        let mut bad = good[..good.len() - MD5_HEX].to_vec();
        let (lit_at, dark_at) = (bad.len() as u32, bad.len() as u32 + lit.len() as u32 + 2);
        bad.extend_from_slice(&lit);
        bad.extend_from_slice(&DELIMITER);
        bad.extend_from_slice(&dark);
        bad.extend_from_slice(&DELIMITER);
        let iedt = V5_HEADER_SIZE + 1 + 8 * 8 + 1;
        for k in 0..16 {
            let (at, len) = if k % 2 == 0 { (lit_at, lit.len()) } else { (dark_at, dark.len()) };
            bad[iedt + 8 * k..iedt + 8 * k + 4].copy_from_slice(&at.to_le_bytes());
            bad[iedt + 8 * k + 4..iedt + 8 * k + 8].copy_from_slice(&(len as u32 + 2).to_le_bytes());
        }
        let d: String = Md5::digest(&bad).iter().map(|x| format!("{x:02x}")).collect();
        bad.extend_from_slice(d.as_bytes());
        // 8 layers of 120 000 runs from a file of a few hundred kilobytes.
        assert!(matches!(read_v5(&bad, 1000), Err(IoError::TooLarge(_))));
        assert!(read_goo(&bad).is_ok(), "within the real budget");
    }
}
