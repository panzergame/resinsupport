// The print settings' defaults are mslicer's (GPL-3.0), `common/src/slice/config.rs` at 355aca2
// (`SliceConfig::default`, `ExposureConfig::default`); see ATTRIBUTION.md. The two-phase lift and
// retract follow UVtools' model (`UVtools.Core/FileFormats/FileFormat.cs`, `RetractHeight2`, at
// 5fdcc53), written from its field definitions with no UVtools code. Dynamic lift follows UVtools'
// Dynamic lifts (`UVtools.Core/Operations/OperationDynamicLifts.cs`, at 940a9db): the slow lift and
// its speed go from one value to another as the area a lift peels grows, written from its
// description with no UVtools code, over absolute areas where UVtools takes the print's range.

//! The printer profile and the print settings, their defaults and their ranges. The ranges and
//! the cross-field rules are in one place, [`FIELDS`] and [`validate`]: the `print.*` commands
//! and the stored preferences go through them alike.

use serde::{Deserialize, Serialize};

/// What the machine is. Defaults: the Elegoo Saturn 2 (8K) as the engine bundles it, from UVtools'
/// printer profile (`Elegoo Saturn 2.ini`, v7.1.2), mirrored in X.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrinterProfile {
    /// Written to the CTB machine name.
    pub name: String,
    /// Pixels.
    pub resolution_x: u32,
    pub resolution_y: u32,
    /// The screen's size, mm; the pixel pitch is derived from it, never stored.
    pub display_x: f64,
    pub display_y: f64,
    /// mm.
    pub build_height: f64,
    /// Applied when rasterizing.
    pub mirror_x: bool,
    pub mirror_y: bool,
    /// The kind of CTB file the printer reads. Not a slicing input: changing it never makes a
    /// job stale.
    #[serde(default)]
    pub ctb_format: CtbFormat,
    /// The kind of file the printer reads; `ctb_format` says which CTB when it is
    /// [`FileFormat::CTB`]. Not a slicing input. Settings stored before it existed read CTB, the
    /// only file there was.
    #[serde(default)]
    pub file_format: FileFormat,
    /// The version of `file_format` the printer reads, as UVtools numbers it (CTB 3, GOO 51 for
    /// V5.1, Anycubic 516); none for the format's default. Not a slicing input. Settings stored
    /// before it existed read none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_version: Option<u32>,
}

/// Which CTB file [`PrinterProfile`]'s printer reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CtbFormat {
    /// Chitubox's encrypted CTB, version 5: what Elegoo's Saturn 2 and later printers read.
    #[default]
    Encrypted,
    /// Plain CTB, for older printers, in the profile's `file_version` (2 without one). Its id is
    /// `v2` from when version 2 was the only plain one written, and stays so for stored settings.
    V2,
}

impl CtbFormat {
    pub const ALL: [CtbFormat; 2] = [CtbFormat::Encrypted, CtbFormat::V2];

    /// Its name in `print.configure` and the stored settings.
    pub fn id(self) -> &'static str {
        match self {
            CtbFormat::Encrypted => "encrypted",
            CtbFormat::V2 => "v2",
        }
    }

    pub fn from_id(id: &str) -> Option<CtbFormat> {
        CtbFormat::ALL.into_iter().find(|f| f.id() == id)
    }
}

/// The kind of file a printer reads, by its extension without the first dot: UVtools' names
/// (its printer profiles' `FILEFORMAT_` keyword, lower case), with plain and encrypted CTB as one
/// ([`CtbFormat`] tells them apart), and `sl1` for Prusa's own. Which are written is `resin_io::printer_file`'s table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileFormat(&'static str);

/// Every [`FileFormat`]'s id, sorted.
pub const FILE_FORMATS: &[&str] = &[
    "ctb",
    "cws",
    "cxdlp",
    "cxdlpv4",
    "dl2p",
    "dlp",
    "fdg",
    "gktwo.ctb",
    "goo",
    "jxs",
    "lgs",
    "lgs120",
    "lgs30",
    "lgs4k",
    "m5sp",
    "n4",
    "n7",
    "nanodlp",
    "osf",
    "photon",
    "phz",
    "pm3",
    "pm3m",
    "pm3n",
    "pm3r",
    "pm4n",
    "pm4u",
    "pm5",
    "pm5s",
    "pm7",
    "pm7m",
    "pmsq",
    "pmx2",
    "pp1",
    "pp1m",
    "pw0",
    "pwma",
    "pwmb",
    "pwmo",
    "pwms",
    "pwmx",
    "pws",
    "pwsz",
    "pwx",
    "px6s",
    "qdt",
    "rgb.cws",
    "sl1",
    "svgx",
    "xml.cws",
    "zcode",
    "zcodex",
    "zip",
];

impl FileFormat {
    pub const CTB: FileFormat = FileFormat("ctb");

    pub fn id(self) -> &'static str {
        self.0
    }

    pub fn from_id(id: &str) -> Option<FileFormat> {
        FILE_FORMATS.iter().find(|i| **i == id).map(|i| FileFormat(i))
    }

    /// How the card names it: its extension, the same in every language.
    pub fn name(self) -> String {
        format!(".{}", self.0)
    }

    pub fn all() -> impl Iterator<Item = FileFormat> {
        FILE_FORMATS.iter().map(|i| FileFormat(i))
    }
}

impl Default for FileFormat {
    fn default() -> Self {
        FileFormat::CTB
    }
}

impl Serialize for FileFormat {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for FileFormat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        FileFormat::from_id(&id).ok_or_else(|| serde::de::Error::custom(format!("unknown file format `{id}`")))
    }
}

impl Default for PrinterProfile {
    fn default() -> Self {
        PrinterProfile {
            name: "Elegoo Saturn 2".into(),
            resolution_x: 7680,
            resolution_y: 4320,
            display_x: 218.88,
            display_y: 123.12,
            build_height: 250.0,
            mirror_x: true,
            mirror_y: false,
            ctb_format: CtbFormat::Encrypted,
            file_format: FileFormat::CTB,
            file_version: None,
        }
    }
}

impl PrinterProfile {
    /// One pixel's width and depth, mm.
    pub fn pixel_pitch(&self) -> (f64, f64) {
        (self.display_x / f64::from(self.resolution_x), self.display_y / f64::from(self.resolution_y))
    }

    /// From plate millimetres to pixel coordinates with `aa` sub-samples per pixel side, as
    /// `(scale, offset)` per axis, `px = mm · scale + offset`: the plate's centre is the image's,
    /// row 0 its +Y edge, then the mirrors.
    pub fn image_map(&self, aa: u32) -> ([f64; 2], [f64; 2]) {
        let size = [f64::from(self.resolution_x) * f64::from(aa), f64::from(self.resolution_y) * f64::from(aa)];
        let (kx, ky) = (size[0] / self.display_x, size[1] / self.display_y);
        let (mut sx, mut sy) = (kx, -ky);
        let (mut ox, mut oy) = (self.display_x / 2.0 * kx, self.display_y / 2.0 * ky);
        if self.mirror_x {
            (sx, ox) = (-sx, size[0] - ox);
        }
        if self.mirror_y {
            (sy, oy) = (-sy, size[1] - oy);
        }
        ([sx, sy], [ox, oy])
    }

    fn number(&self, key: &str) -> Option<f64> {
        Some(match key {
            "resolution_x" => self.resolution_x.into(),
            "resolution_y" => self.resolution_y.into(),
            "display_x" => self.display_x,
            "display_y" => self.display_y,
            "build_height" => self.build_height,
            _ => return None,
        })
    }

    /// Set number `key` to `x`, which [`Field::accepts`] already took. Whether there is one.
    fn set_number(&mut self, key: &str, x: f64) -> bool {
        match key {
            "resolution_x" => self.resolution_x = x as u32,
            "resolution_y" => self.resolution_y = x as u32,
            "display_x" => self.display_x = x,
            "display_y" => self.display_y = x,
            "build_height" => self.build_height = x,
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layers {
    /// The regular layers' height, mm.
    pub height: f64,
    /// The bottom layers' height, mm. Settings stored before it existed read it as `height`.
    pub bottom_height: f64,
    pub bottom_count: u32,
    /// Layers after the bottom ones whose exposure and height go linearly from bottom to regular.
    pub transition_count: u32,
}

impl Layers {
    /// Whether every layer is `height` high: the layer table is then `i · height`, worked out as
    /// it always was, so a job sliced before the two heights is sliced the same.
    fn uniform(&self) -> bool {
        self.bottom_height == self.height
    }

    /// Layer `layer`'s height, mm: the bottom height, the regular one from the end of the
    /// transition on, and in the transition a linear step between them, as the exposure steps
    /// ([`PrintSettings::exposure_for`]).
    pub fn layer_height(&self, layer: u32) -> f64 {
        if self.uniform() {
            return self.height;
        }
        let (b, t) = (self.bottom_count, self.transition_count);
        if layer < b {
            self.bottom_height
        } else if layer < b.saturating_add(t) {
            self.bottom_height + (self.height - self.bottom_height) * f64::from(layer - b + 1) / (f64::from(t) + 1.0)
        } else {
            self.height
        }
    }

    /// Where layer `layer` starts, mm above the plate: the heights of the layers under it.
    pub fn layer_bottom(&self, layer: u32) -> f64 {
        if self.uniform() {
            return f64::from(layer) * self.height;
        }
        let (b, t) = (self.bottom_count, self.transition_count);
        let bottoms = f64::from(layer.min(b)) * self.bottom_height;
        // Transition layer k (from 0) is bottom + step · (k + 1) high: m of them sum to
        // m · bottom + step · m (m + 1) / 2.
        let m = f64::from(layer.saturating_sub(b).min(t));
        let step = (self.height - self.bottom_height) / (f64::from(t) + 1.0);
        let transitions = m * self.bottom_height + step * m * (m + 1.0) / 2.0;
        let regulars = f64::from(layer.saturating_sub(b.saturating_add(t))) * self.height;
        bottoms + transitions + regulars
    }

    /// Layer `layer`'s plane `fraction` of the way up it (0 its bottom, 1 its top), mm.
    pub fn plane(&self, layer: u32, fraction: f64) -> f64 {
        if self.uniform() {
            return (f64::from(layer) + fraction) * self.height;
        }
        self.layer_bottom(layer) + fraction * self.layer_height(layer)
    }

    /// Layer `layer`'s top, mm: what the printer moves the plate to.
    pub fn layer_top(&self, layer: u32) -> f64 {
        if self.uniform() {
            return f64::from(layer.saturating_add(1)) * self.height;
        }
        self.layer_bottom(layer) + self.layer_height(layer)
    }

    /// How many layers fit in `build_height` mm, each one's top within it.
    pub fn fit(&self, build_height: f64) -> u32 {
        // The small allowance keeps an exact fit (250 mm of 0.05 mm layers) from rounding down.
        if self.uniform() {
            return (build_height / self.height + 1e-6).floor().clamp(0.0, f64::from(u32::MAX)) as u32;
        }
        self.first(|i| self.layer_top(i) > build_height + 1e-6 * self.height)
    }

    /// How many layers, of at most `fit`, have their plane `fraction` of the way up under `top`.
    pub fn count_under(&self, top: f64, fraction: f64, fit: u32) -> u32 {
        if self.uniform() {
            return (top / self.height - fraction - 1e-9).ceil().clamp(0.0, f64::from(fit)) as u32;
        }
        self.first(|i| self.plane(i, fraction) >= top - 1e-9 * self.height).min(fit)
    }

    /// The first layer for which `past` holds, `past` false and then true as layers go up.
    fn first(&self, past: impl Fn(u32) -> bool) -> u32 {
        let thinnest = self.height.min(self.bottom_height).max(1e-9);
        // Past every layer a build height of at most 1000 mm can hold.
        let mut hi = (2000.0 / thinnest).ceil().min(f64::from(u32::MAX)) as u32;
        let mut lo = 0;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if past(mid) { hi = mid } else { lo = mid + 1 }
        }
        lo
    }
}

/// Seconds, and the light's PWM power (1 to 255).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Exposure {
    pub normal: f64,
    pub bottom: f64,
    pub light_off: f64,
    pub bottom_light_off: f64,
    pub power: u8,
    pub bottom_power: u8,
}

/// How the plate moves after a layer, for the regular layers and the bottom ones: [`Travel`]'s
/// values, flat so each is one setting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub lift_distance_fast: f64,
    pub lift_distance_slow: f64,
    pub lift_speed_fast: f64,
    pub lift_speed_slow: f64,
    pub retract_distance_slow: f64,
    pub retract_speed_fast: f64,
    pub retract_speed_slow: f64,
    pub bottom_lift_distance_fast: f64,
    pub bottom_lift_distance_slow: f64,
    pub bottom_lift_speed_fast: f64,
    pub bottom_lift_speed_slow: f64,
    pub bottom_retract_distance_slow: f64,
    pub bottom_retract_speed_fast: f64,
    pub bottom_retract_speed_slow: f64,
    /// Whether the regular layers' slow lift follows the area each lift peels
    /// ([`Motion::regular_peeling`]). Off, every regular layer lifts as [`Motion::regular`] says.
    #[serde(default)]
    pub dynamic_lift: bool,
    /// mm²: a lift peeling at most this much takes the small-area slow phase.
    #[serde(default = "small_area")]
    pub lift_area_small: f64,
    /// mm²: a lift peeling at least this much takes the regular slow phase.
    #[serde(default = "large_area")]
    pub lift_area_large: f64,
    /// The small-area slow lift's distance, mm, and speed, mm/min.
    #[serde(default = "small_lift")]
    pub lift_distance_slow_small: f64,
    #[serde(default = "small_lift_speed")]
    pub lift_speed_slow_small: f64,
}

fn small_area() -> f64 {
    PrintSettings::default().motion.lift_area_small
}

fn large_area() -> f64 {
    PrintSettings::default().motion.lift_area_large
}

fn small_lift() -> f64 {
    PrintSettings::default().motion.lift_distance_slow_small
}

fn small_lift_speed() -> f64 {
    PrintSettings::default().motion.lift_speed_slow_small
}

impl Motion {
    /// The regular layers' travel.
    pub fn regular(&self) -> Travel {
        Travel {
            lift_distance_fast: self.lift_distance_fast,
            lift_distance_slow: self.lift_distance_slow,
            lift_speed_fast: self.lift_speed_fast,
            lift_speed_slow: self.lift_speed_slow,
            retract_distance_slow: self.retract_distance_slow,
            retract_speed_fast: self.retract_speed_fast,
            retract_speed_slow: self.retract_speed_slow,
        }
    }

    /// The regular layers' travel for a lift peeling `area` mm²: with dynamic lift, the slow
    /// phase's distance and speed go linearly from their small-area values at `lift_area_small`
    /// to [`Motion::regular`]'s at `lift_area_large`, held outside them; the slow retract is kept
    /// within the shorter lift. An area that is not a number takes the regular lift, the longer.
    pub fn regular_peeling(&self, area: f64) -> Travel {
        let mut t = self.regular();
        if !self.dynamic_lift {
            return t;
        }
        let (small, large) = (self.lift_area_small, self.lift_area_large);
        if !area.is_finite() || area >= large {
            return t;
        }
        let w = if area <= small { 0.0 } else { (area - small) / (large - small) };
        let mix = |at_small: f64, regular: f64| at_small + (regular - at_small) * w;
        t.lift_distance_slow = mix(self.lift_distance_slow_small, t.lift_distance_slow);
        t.lift_speed_slow = mix(self.lift_speed_slow_small, t.lift_speed_slow);
        t.retract_distance_slow = t.retract_distance_slow.min(t.lift_distance());
        t
    }

    /// The bottom layers' travel.
    pub fn bottom(&self) -> Travel {
        Travel {
            lift_distance_fast: self.bottom_lift_distance_fast,
            lift_distance_slow: self.bottom_lift_distance_slow,
            lift_speed_fast: self.bottom_lift_speed_fast,
            lift_speed_slow: self.bottom_lift_speed_slow,
            retract_distance_slow: self.bottom_retract_distance_slow,
            retract_speed_fast: self.bottom_retract_speed_fast,
            retract_speed_slow: self.bottom_retract_speed_slow,
        }
    }

    /// Shorten the regular (`bottom` false) or bottom slow retract to the lift it comes back
    /// from, as a shorter lift leaves it no more room.
    pub fn fit_retract(&mut self, bottom: bool) {
        if bottom {
            self.bottom_retract_distance_slow = self.bottom_retract_distance_slow.min(self.bottom().lift_distance());
        } else {
            self.retract_distance_slow = self.retract_distance_slow.min(self.regular().lift_distance());
        }
    }
}

/// One layer's plate travel, in two phases each way: distances in mm, speeds in mm/min. The lift
/// goes slow (peeling the layer off the film) then fast; the retract comes back the whole lift,
/// fast then slow over its last `retract_distance_slow`, so its fast distance is what the slow one
/// leaves ([`Travel::retract_distance_fast`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    pub lift_distance_fast: f64,
    pub lift_distance_slow: f64,
    pub lift_speed_fast: f64,
    pub lift_speed_slow: f64,
    pub retract_distance_slow: f64,
    pub retract_speed_fast: f64,
    pub retract_speed_slow: f64,
}

impl Travel {
    /// How far the plate rises, both phases.
    pub fn lift_distance(&self) -> f64 {
        self.lift_distance_fast + self.lift_distance_slow
    }

    /// What the slow retract leaves of the lift.
    pub fn retract_distance_fast(&self) -> f64 {
        (self.lift_distance() - self.retract_distance_slow).max(0.0)
    }

    /// Seconds up and back down, the speeds being per minute.
    pub fn seconds(&self) -> f64 {
        let leg = |distance: f64, speed: f64| if speed > 0.0 { distance / speed * 60.0 } else { 0.0 };
        leg(self.lift_distance_slow, self.lift_speed_slow)
            + leg(self.lift_distance_fast, self.lift_speed_fast)
            + leg(self.retract_distance_fast(), self.retract_speed_fast)
            + leg(self.retract_distance_slow, self.retract_speed_slow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slicing {
    /// Sub-samples per pixel side, one of [`ANTI_ALIASING`]; 1 is off. Unused when `exact`.
    pub anti_aliasing: u8,
    /// Planes cut through each layer's height, evenly spaced, their greys averaged: one of
    /// [`ANTI_ALIASING`]; 1 cuts the layer's middle only.
    #[serde(default = "one")]
    pub anti_aliasing_z: u8,
    /// Each pixel's grey is the share of it the layer covers, worked out from the edges, in place
    /// of `anti_aliasing`'s sub-samples.
    #[serde(default)]
    pub exact: bool,
    /// Greys become `255 · (grey / 255)^gamma`; 0 lights the pixels at least half covered and
    /// darkens the rest. 1 leaves them as rasterized.
    #[serde(default = "no_gamma")]
    pub gamma: f64,
    /// A box blur after the anti-aliasing and before the gamma: pixels taken in on each side.
    #[serde(default = "one_px")]
    pub blur_radius: u32,
    /// Times the blur runs, 0 for none; three come close to a Gaussian.
    #[serde(default)]
    pub blur_passes: u8,
    /// After the blur and before the gamma, greys printing under `dither_floor` are lit at it on
    /// their share of the layers and left dark on the others.
    #[serde(default)]
    pub dither_z: bool,
    /// Each pixel dithers from its own starting point, so neighbours along an edge switch on at
    /// different layers.
    #[serde(default)]
    pub dither_xy: bool,
    /// The lowest grey sent to the printer that the resin cures reliably, in percent of full
    /// light: with `dither_z` or `dither_xy`, the greys printing under it are dithered between it
    /// and dark. 100 dithers between lit and dark only.
    #[serde(default = "half")]
    pub dither_floor: u8,
    /// With `dither_z` or `dither_xy`, how far from vertical a surface may lean, in degrees, and
    /// still be dithered: flatter ones keep their greys. Read from how much a pixel's grey changes
    /// across the layer's Z anti-aliasing cuts, so ignored with one cut. 90 dithers everywhere.
    #[serde(default = "twenty_degrees")]
    pub dither_max_angle: f64,
}

impl Slicing {
    /// `dither_floor` as a grey, 1 to 255.
    pub fn dither_floor_grey(&self) -> u8 {
        let grey = (u32::from(self.dither_floor.min(100)) * 255 + 50) / 100;
        u8::try_from(grey).unwrap_or(u8::MAX).max(1)
    }

    /// What each grey becomes through `gamma`, as the slicer applies it.
    pub fn gamma_table(&self) -> [u8; 256] {
        crate::raster::gamma_table(self.gamma)
    }
}

/// The [`Slicing`] settings one model may set for itself, in place of the plate's: every one of
/// them, by key. A model's supports go with it.
pub const SLICING_KEYS: [&str; 10] =
    ["anti_aliasing", "anti_aliasing_z", "blur_passes", "blur_radius", "dither_floor", "dither_max_angle", "dither_xy", "dither_z", "exact", "gamma"];

/// The [`Slicing`] settings a model sets for itself; `None` takes the plate's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SlicingOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anti_aliasing: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anti_aliasing_z: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exact: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gamma: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_radius: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_passes: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither_z: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither_xy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither_floor: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither_max_angle: Option<f64>,
}

impl SlicingOverride {
    /// `plate` with these settings in place of its own.
    pub fn apply(&self, plate: &Slicing) -> Slicing {
        Slicing {
            anti_aliasing: self.anti_aliasing.unwrap_or(plate.anti_aliasing),
            anti_aliasing_z: self.anti_aliasing_z.unwrap_or(plate.anti_aliasing_z),
            exact: self.exact.unwrap_or(plate.exact),
            gamma: self.gamma.unwrap_or(plate.gamma),
            blur_radius: self.blur_radius.unwrap_or(plate.blur_radius),
            blur_passes: self.blur_passes.unwrap_or(plate.blur_passes),
            dither_z: self.dither_z.unwrap_or(plate.dither_z),
            dither_xy: self.dither_xy.unwrap_or(plate.dither_xy),
            dither_floor: self.dither_floor.unwrap_or(plate.dither_floor),
            dither_max_angle: self.dither_max_angle.unwrap_or(plate.dither_max_angle),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == SlicingOverride::default()
    }

    /// Whether it sets `key`, one of [`SLICING_KEYS`].
    pub fn has(&self, key: &str) -> bool {
        match key {
            "anti_aliasing" => self.anti_aliasing.is_some(),
            "anti_aliasing_z" => self.anti_aliasing_z.is_some(),
            "exact" => self.exact.is_some(),
            "gamma" => self.gamma.is_some(),
            "blur_radius" => self.blur_radius.is_some(),
            "blur_passes" => self.blur_passes.is_some(),
            "dither_z" => self.dither_z.is_some(),
            "dither_xy" => self.dither_xy.is_some(),
            "dither_floor" => self.dither_floor.is_some(),
            "dither_max_angle" => self.dither_max_angle.is_some(),
            _ => false,
        }
    }

    /// The keys it sets, in [`SLICING_KEYS`]' order.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> + '_ {
        SLICING_KEYS.into_iter().filter(|k| self.has(k))
    }

    /// Set number `key` to `x` if [`Field::accepts`] it. Whether it was set.
    pub fn set_number(&mut self, key: &str, x: f64) -> bool {
        if !field("slicing", key).is_some_and(|f| f.accepts(x)) {
            return false;
        }
        match key {
            "anti_aliasing" => self.anti_aliasing = Some(x as u8),
            "anti_aliasing_z" => self.anti_aliasing_z = Some(x as u8),
            "gamma" => self.gamma = Some(x),
            "blur_radius" => self.blur_radius = Some(x as u32),
            "blur_passes" => self.blur_passes = Some(x as u8),
            "dither_floor" => self.dither_floor = Some(x as u8),
            "dither_max_angle" => self.dither_max_angle = Some(x),
            _ => return false,
        }
        true
    }

    /// Set switch `key` (`exact`, `dither_z`, `dither_xy`). Whether there is one.
    pub fn set_switch(&mut self, key: &str, on: bool) -> bool {
        match key {
            "exact" => self.exact = Some(on),
            "dither_z" => self.dither_z = Some(on),
            "dither_xy" => self.dither_xy = Some(on),
            _ => return false,
        }
        true
    }

    /// Take the plate's `key` again. Whether there is one.
    pub fn clear(&mut self, key: &str) -> bool {
        match key {
            "anti_aliasing" => self.anti_aliasing = None,
            "anti_aliasing_z" => self.anti_aliasing_z = None,
            "exact" => self.exact = None,
            "gamma" => self.gamma = None,
            "blur_radius" => self.blur_radius = None,
            "blur_passes" => self.blur_passes = None,
            "dither_z" => self.dither_z = None,
            "dither_xy" => self.dither_xy = None,
            "dither_floor" => self.dither_floor = None,
            "dither_max_angle" => self.dither_max_angle = None,
            _ => return false,
        }
        true
    }

    /// Every number it sets in its [`FIELDS`] range: the error names the first that is not.
    pub fn validate(&self) -> Result<(), String> {
        // Over any plate: each number it sets replaces the plate's.
        let s = PrintSettings { slicing: self.apply(&PrintSettings::default().slicing), ..PrintSettings::default() };
        for f in FIELDS.iter().filter(|f| f.group == "slicing" && self.has(f.key)) {
            if !s.number(f.group, f.key).is_some_and(|x| f.accepts(x)) {
                return Err(f.describe());
            }
        }
        Ok(())
    }
}

fn one_px() -> u32 {
    1
}

fn no_gamma() -> f64 {
    1.0
}

fn one() -> u8 {
    1
}

fn half() -> u8 {
    50
}

fn twenty_degrees() -> f64 {
    20.0
}

/// For the resin and cost estimates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimates {
    /// g/ml.
    pub resin_density: f64,
    /// ml.
    pub bottle_volume: f64,
    /// In the user's currency.
    pub bottle_cost: f64,
}

/// How a resin is exposed and how the plate moves. The defaults are a starting point, to be tuned
/// for each resin.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintSettings {
    pub layers: Layers,
    pub exposure: Exposure,
    pub motion: Motion,
    pub slicing: Slicing,
    pub estimates: Estimates,
}

impl Default for PrintSettings {
    fn default() -> Self {
        PrintSettings {
            // mslicer's 0.5 mm of bottom layers and 0.2 mm of transition, at 0.05 mm.
            layers: Layers { height: 0.05, bottom_height: 0.05, bottom_count: 10, transition_count: 4 },
            exposure: Exposure { normal: 3.0, bottom: 30.0, light_off: 1.0, bottom_light_off: 1.0, power: 255, bottom_power: 255 },
            // mslicer's single-phase 5 mm at 330 mm/min both ways: the second phases are off.
            motion: Motion {
                lift_distance_fast: 0.0,
                lift_distance_slow: 5.0,
                lift_speed_fast: 330.0,
                lift_speed_slow: 330.0,
                retract_distance_slow: 0.0,
                retract_speed_fast: 330.0,
                retract_speed_slow: 330.0,
                bottom_lift_distance_fast: 0.0,
                bottom_lift_distance_slow: 5.0,
                bottom_lift_speed_fast: 330.0,
                bottom_lift_speed_slow: 330.0,
                bottom_retract_distance_slow: 0.0,
                bottom_retract_speed_fast: 330.0,
                bottom_retract_speed_slow: 330.0,
                // Off; on, a lift peeling up to 20 mm² rises 2 mm slowly, one peeling 400 mm² or
                // more the regular 5 mm, at the regular speed throughout.
                dynamic_lift: false,
                lift_area_small: 20.0,
                lift_area_large: 400.0,
                lift_distance_slow_small: 2.0,
                lift_speed_slow_small: 330.0,
            },
            slicing: Slicing {
                anti_aliasing: 1,
                anti_aliasing_z: 1,
                exact: false,
                gamma: 1.0,
                blur_radius: 1,
                blur_passes: 0,
                dither_z: false,
                dither_xy: false,
                dither_floor: 50,
                dither_max_angle: 20.0,
            },
            estimates: Estimates { resin_density: 1.1, bottle_volume: 1000.0, bottle_cost: 0.0 },
        }
    }
}

impl PrintSettings {
    /// Layer `layer`'s exposure, s: bottom for the bottom layers, normal from the end of the
    /// transition on, and in the transition a linear step between them that reaches neither
    /// (transition layer `k` of `n` takes `k + 1` steps of `(bottom − normal) / (n + 1)`), so the
    /// first transition layer is already less than a bottom one.
    pub fn exposure_for(&self, layer: u32) -> f32 {
        self.layer_motion(layer).exposure as f32
    }

    /// Layer `layer`'s light power, 0 to 255: the bottom layers' for them, the regular one for the others.
    pub fn light_power(&self, layer: u32) -> u8 {
        if layer < self.layers.bottom_count { self.exposure.bottom_power } else { self.exposure.power }
    }

    /// Whether layer `layer` is exposed as a bottom layer, steps between, or is a normal one.
    pub fn exposure_kind(&self, layer: u32) -> ExposureKind {
        let (bottom, transition) = (self.layers.bottom_count, self.layers.transition_count);
        if layer < bottom {
            ExposureKind::Bottom
        } else if layer < bottom.saturating_add(transition) {
            ExposureKind::Transition
        } else {
            ExposureKind::Normal
        }
    }

    /// How far layer `layer` is from a bottom layer (0) to a normal one (1): the transition
    /// layers step between them as [`PrintSettings::exposure_for`] says.
    fn normal_weight(&self, layer: u32) -> f64 {
        let (bottom, transition) = (self.layers.bottom_count, self.layers.transition_count);
        if layer < bottom {
            0.0
        } else if layer < bottom.saturating_add(transition) {
            f64::from(layer - bottom + 1) / (f64::from(transition) + 1.0)
        } else {
            1.0
        }
    }

    /// Everything layer `layer` does, the transition layers stepping each bottom value towards
    /// its normal one as the exposure does. The regular travel is the one for the largest area
    /// ([`Motion::regular`]): a sliced layer's own, with dynamic lift, is
    /// [`crate::SlicedJob::layer_motion`]'s.
    pub fn layer_motion(&self, layer: u32) -> LayerMotion {
        self.layer_motion_peeling(layer, f64::INFINITY)
    }

    /// [`PrintSettings::layer_motion`] for a layer whose lift peels `area` mm²
    /// ([`Motion::regular_peeling`]).
    pub fn layer_motion_peeling(&self, layer: u32, area: f64) -> LayerMotion {
        let t = self.normal_weight(layer);
        let step = |bottom: f64, normal: f64| {
            if t == 0.0 {
                bottom
            } else if t == 1.0 {
                normal
            } else {
                bottom + (normal - bottom) * t
            }
        };
        let e = &self.exposure;
        let (b, r) = (self.motion.bottom(), self.motion.regular_peeling(area));
        LayerMotion {
            exposure: step(e.bottom, e.normal),
            light_off: step(e.bottom_light_off, e.light_off),
            // Stepping both ends alike keeps the slow retract within the lift.
            travel: Travel {
                lift_distance_fast: step(b.lift_distance_fast, r.lift_distance_fast),
                lift_distance_slow: step(b.lift_distance_slow, r.lift_distance_slow),
                lift_speed_fast: step(b.lift_speed_fast, r.lift_speed_fast),
                lift_speed_slow: step(b.lift_speed_slow, r.lift_speed_slow),
                retract_distance_slow: step(b.retract_distance_slow, r.retract_distance_slow),
                retract_speed_fast: step(b.retract_speed_fast, r.retract_speed_fast),
                retract_speed_slow: step(b.retract_speed_slow, r.retract_speed_slow),
            },
        }
    }

    fn number(&self, group: &str, key: &str) -> Option<f64> {
        let (l, e, m, s, x) = (&self.layers, &self.exposure, &self.motion, &self.slicing, &self.estimates);
        Some(match (group, key) {
            ("layers", "height") => l.height,
            ("layers", "bottom_height") => l.bottom_height,
            ("layers", "bottom_count") => l.bottom_count.into(),
            ("layers", "transition_count") => l.transition_count.into(),
            ("exposure", "normal") => e.normal,
            ("exposure", "bottom") => e.bottom,
            ("exposure", "light_off") => e.light_off,
            ("exposure", "bottom_light_off") => e.bottom_light_off,
            ("exposure", "power") => e.power.into(),
            ("exposure", "bottom_power") => e.bottom_power.into(),
            ("motion", "lift_distance_fast") => m.lift_distance_fast,
            ("motion", "lift_distance_slow") => m.lift_distance_slow,
            ("motion", "lift_speed_fast") => m.lift_speed_fast,
            ("motion", "lift_speed_slow") => m.lift_speed_slow,
            ("motion", "retract_distance_slow") => m.retract_distance_slow,
            ("motion", "retract_speed_fast") => m.retract_speed_fast,
            ("motion", "retract_speed_slow") => m.retract_speed_slow,
            ("motion", "bottom_lift_distance_fast") => m.bottom_lift_distance_fast,
            ("motion", "bottom_lift_distance_slow") => m.bottom_lift_distance_slow,
            ("motion", "bottom_lift_speed_fast") => m.bottom_lift_speed_fast,
            ("motion", "bottom_lift_speed_slow") => m.bottom_lift_speed_slow,
            ("motion", "bottom_retract_distance_slow") => m.bottom_retract_distance_slow,
            ("motion", "bottom_retract_speed_fast") => m.bottom_retract_speed_fast,
            ("motion", "bottom_retract_speed_slow") => m.bottom_retract_speed_slow,
            ("motion", "lift_area_small") => m.lift_area_small,
            ("motion", "lift_area_large") => m.lift_area_large,
            ("motion", "lift_distance_slow_small") => m.lift_distance_slow_small,
            ("motion", "lift_speed_slow_small") => m.lift_speed_slow_small,
            ("slicing", "anti_aliasing") => s.anti_aliasing.into(),
            ("slicing", "anti_aliasing_z") => s.anti_aliasing_z.into(),
            ("slicing", "blur_radius") => s.blur_radius.into(),
            ("slicing", "blur_passes") => s.blur_passes.into(),
            ("slicing", "dither_floor") => s.dither_floor.into(),
            ("slicing", "dither_max_angle") => s.dither_max_angle,
            ("slicing", "gamma") => s.gamma,
            ("estimates", "resin_density") => x.resin_density,
            ("estimates", "bottle_volume") => x.bottle_volume,
            ("estimates", "bottle_cost") => x.bottle_cost,
            _ => return None,
        })
    }

    /// Set number `group.key` to `x`, which [`Field::accepts`] already took. Whether there is one.
    fn set_number(&mut self, group: &str, key: &str, x: f64) -> bool {
        let (l, e, m) = (&mut self.layers, &mut self.exposure, &mut self.motion);
        match (group, key) {
            ("layers", "height") => l.height = x,
            ("layers", "bottom_height") => l.bottom_height = x,
            ("layers", "bottom_count") => l.bottom_count = x as u32,
            ("layers", "transition_count") => l.transition_count = x as u32,
            ("exposure", "normal") => e.normal = x,
            ("exposure", "bottom") => e.bottom = x,
            ("exposure", "light_off") => e.light_off = x,
            ("exposure", "bottom_light_off") => e.bottom_light_off = x,
            ("exposure", "power") => e.power = x as u8,
            ("exposure", "bottom_power") => e.bottom_power = x as u8,
            ("motion", "lift_distance_fast") => m.lift_distance_fast = x,
            ("motion", "lift_distance_slow") => m.lift_distance_slow = x,
            ("motion", "lift_speed_fast") => m.lift_speed_fast = x,
            ("motion", "lift_speed_slow") => m.lift_speed_slow = x,
            ("motion", "retract_distance_slow") => m.retract_distance_slow = x,
            ("motion", "retract_speed_fast") => m.retract_speed_fast = x,
            ("motion", "retract_speed_slow") => m.retract_speed_slow = x,
            ("motion", "bottom_lift_distance_fast") => m.bottom_lift_distance_fast = x,
            ("motion", "bottom_lift_distance_slow") => m.bottom_lift_distance_slow = x,
            ("motion", "bottom_lift_speed_fast") => m.bottom_lift_speed_fast = x,
            ("motion", "bottom_lift_speed_slow") => m.bottom_lift_speed_slow = x,
            ("motion", "bottom_retract_distance_slow") => m.bottom_retract_distance_slow = x,
            ("motion", "bottom_retract_speed_fast") => m.bottom_retract_speed_fast = x,
            ("motion", "bottom_retract_speed_slow") => m.bottom_retract_speed_slow = x,
            ("motion", "lift_area_small") => m.lift_area_small = x,
            ("motion", "lift_area_large") => m.lift_area_large = x,
            ("motion", "lift_distance_slow_small") => m.lift_distance_slow_small = x,
            ("motion", "lift_speed_slow_small") => m.lift_speed_slow_small = x,
            ("slicing", "anti_aliasing") => self.slicing.anti_aliasing = x as u8,
            ("slicing", "anti_aliasing_z") => self.slicing.anti_aliasing_z = x as u8,
            ("slicing", "blur_radius") => self.slicing.blur_radius = x as u32,
            ("slicing", "blur_passes") => self.slicing.blur_passes = x as u8,
            ("slicing", "dither_floor") => self.slicing.dither_floor = x as u8,
            ("slicing", "dither_max_angle") => self.slicing.dither_max_angle = x,
            ("slicing", "gamma") => self.slicing.gamma = x,
            ("estimates", "resin_density") => self.estimates.resin_density = x,
            ("estimates", "bottle_volume") => self.estimates.bottle_volume = x,
            ("estimates", "bottle_cost") => self.estimates.bottle_cost = x,
            _ => return false,
        }
        true
    }
}

/// How a layer is exposed: see [`PrintSettings::exposure_kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExposureKind {
    Bottom,
    Transition,
    Normal,
}

/// One layer's exposure (seconds) and plate travel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerMotion {
    pub exposure: f64,
    pub light_off: f64,
    pub travel: Travel,
}

impl LayerMotion {
    /// Seconds the layer takes: exposed, dark, lifted and lowered back (mslicer's
    /// `ExposureConfig::print_time`, each phase of the travel at its own speed).
    pub fn seconds(&self) -> f64 {
        self.exposure + self.light_off + self.travel.seconds()
    }
}

/// The groups, as named in parameters and stored settings: the printer profile's, then the
/// print settings'.
pub const GROUPS: [&str; 6] = ["printer", "layers", "exposure", "motion", "slicing", "estimates"];

/// The anti-aliasing levels: sub-samples per pixel side.
pub const ANTI_ALIASING: [u8; 4] = [1, 2, 4, 8];

/// The printer name's longest length, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// The smallest pixel, mm: below it the profile is a typo.
pub const MIN_PIXEL_PITCH: f64 = 0.001;

/// One number setting and the values it takes: beyond them a value is a typo, not an intent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub group: &'static str,
    pub key: &'static str,
    pub min: f64,
    pub max: f64,
    pub integer: bool,
}

const fn real(group: &'static str, key: &'static str, min: f64, max: f64) -> Field {
    Field { group, key, min, max, integer: false }
}

const fn int(group: &'static str, key: &'static str, min: f64, max: f64) -> Field {
    Field { group, key, min, max, integer: true }
}

/// "finite, ≥ 0".
const ANY: f64 = f64::MAX;

/// Every number setting. Text, switches and choices (`printer.name`, `printer.mirror_x`,
/// `printer.mirror_y`, `printer.ctb_format`, `printer.file_format`, `printer.file_version`, `slicing.exact`, `slicing.dither_z`, `slicing.dither_xy`, `motion.dynamic_lift`) are not here.
pub const FIELDS: &[Field] = &[
    int("printer", "resolution_x", 1.0, 32768.0),
    int("printer", "resolution_y", 1.0, 32768.0),
    real("printer", "display_x", 1.0, 1000.0),
    real("printer", "display_y", 1.0, 1000.0),
    real("printer", "build_height", 1.0, 1000.0),
    real("layers", "height", 0.01, 0.3),
    real("layers", "bottom_height", 0.01, 0.3),
    int("layers", "bottom_count", 0.0, 200.0),
    int("layers", "transition_count", 0.0, 200.0),
    real("exposure", "normal", 0.1, 300.0),
    real("exposure", "bottom", 0.1, 600.0),
    real("exposure", "light_off", 0.0, 120.0),
    real("exposure", "bottom_light_off", 0.0, 120.0),
    int("exposure", "power", 1.0, 255.0),
    int("exposure", "bottom_power", 1.0, 255.0),
    real("motion", "lift_distance_fast", 0.0, 50.0),
    real("motion", "lift_distance_slow", 0.0, 50.0),
    real("motion", "lift_speed_fast", 1.0, 1000.0),
    real("motion", "lift_speed_slow", 1.0, 1000.0),
    real("motion", "retract_distance_slow", 0.0, 50.0),
    real("motion", "retract_speed_fast", 1.0, 1000.0),
    real("motion", "retract_speed_slow", 1.0, 1000.0),
    real("motion", "bottom_lift_distance_fast", 0.0, 50.0),
    real("motion", "bottom_lift_distance_slow", 0.0, 50.0),
    real("motion", "bottom_lift_speed_fast", 1.0, 1000.0),
    real("motion", "bottom_lift_speed_slow", 1.0, 1000.0),
    real("motion", "bottom_retract_distance_slow", 0.0, 50.0),
    real("motion", "bottom_retract_speed_fast", 1.0, 1000.0),
    real("motion", "bottom_retract_speed_slow", 1.0, 1000.0),
    real("motion", "lift_area_small", 0.0, 1.0e6),
    real("motion", "lift_area_large", 0.0, 1.0e6),
    real("motion", "lift_distance_slow_small", 0.0, 50.0),
    real("motion", "lift_speed_slow_small", 1.0, 1000.0),
    int("slicing", "anti_aliasing", 1.0, 8.0),
    int("slicing", "anti_aliasing_z", 1.0, 8.0),
    int("slicing", "blur_radius", 1.0, 16.0),
    int("slicing", "blur_passes", 0.0, 4.0),
    int("slicing", "dither_floor", 1.0, 100.0),
    real("slicing", "dither_max_angle", 0.0, 90.0),
    real("slicing", "gamma", 0.0, 1.0),
    real("estimates", "resin_density", 0.0, ANY),
    real("estimates", "bottle_volume", 0.0, ANY),
    real("estimates", "bottle_cost", 0.0, ANY),
];

/// Number setting `group.key`.
pub fn field(group: &str, key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.group == group && f.key == key)
}

impl Field {
    /// Whether `x` is a value of this setting.
    pub fn accepts(&self, x: f64) -> bool {
        let in_range = x.is_finite() && x >= self.min && x <= self.max && (!self.integer || x.fract() == 0.0);
        in_range && (!self.is_level() || ANTI_ALIASING.iter().any(|a| f64::from(*a) == x))
    }

    /// Whether it takes only the [`ANTI_ALIASING`] levels.
    fn is_level(&self) -> bool {
        self.group == "slicing" && (self.key == "anti_aliasing" || self.key == "anti_aliasing_z")
    }

    /// What it must be, for an error message.
    pub fn describe(&self) -> String {
        let (g, k) = (self.group, self.key);
        if self.is_level() {
            format!("`{g}.{k}` must be 1, 2, 4 or 8")
        } else if self.integer {
            format!("`{g}.{k}` must be an integer from {} to {}", self.min, self.max)
        } else if self.max == ANY {
            format!("`{g}.{k}` must be a finite number from {}", self.min)
        } else {
            format!("`{g}.{k}` must be a number from {} to {}", self.min, self.max)
        }
    }

    /// Its value in `printer` and `settings`.
    pub fn get(&self, printer: &PrinterProfile, settings: &PrintSettings) -> Option<f64> {
        if self.group == "printer" { printer.number(self.key) } else { settings.number(self.group, self.key) }
    }

    /// Set it to `x`, if [`Field::accepts`] it. Whether it was set.
    pub fn set(&self, printer: &mut PrinterProfile, settings: &mut PrintSettings, x: f64) -> bool {
        if !self.accepts(x) {
            return false;
        }
        if self.group == "printer" { printer.set_number(self.key, x) } else { settings.set_number(self.group, self.key, x) }
    }
}

/// Every field in its range, and the fields that depend on each other agreeing: the bottom and
/// transition layers fit in the build height, a pixel is at least [`MIN_PIXEL_PITCH`] wide, and
/// a slow retract is no longer than its lift, and dynamic lift's small area is no larger than its
/// large one. The error names the field (`layers.height`).
pub fn validate(printer: &PrinterProfile, settings: &PrintSettings) -> Result<(), String> {
    if printer.name.chars().count() > MAX_NAME_CHARS || printer.name.chars().any(char::is_control) {
        return Err(format!("`printer.name` must be at most {MAX_NAME_CHARS} characters, without control characters"));
    }
    for f in FIELDS {
        if !f.get(printer, settings).is_some_and(|x| f.accepts(x)) {
            return Err(f.describe());
        }
    }
    let (px, py) = printer.pixel_pitch();
    if !(px >= MIN_PIXEL_PITCH && py >= MIN_PIXEL_PITCH) {
        return Err(format!("a pixel must be at least {} µm wide: make the display larger or the resolution smaller", MIN_PIXEL_PITCH * 1000.0));
    }
    let l = &settings.layers;
    let fit = l.fit(printer.build_height);
    if l.bottom_count.saturating_add(l.transition_count) > fit {
        return Err(format!(
            "the bottom and transition layers ({}) must fit in the build height ({fit} layers)",
            l.bottom_count + l.transition_count
        ));
    }
    let m = &settings.motion;
    for (key, travel) in [("retract_distance_slow", m.regular()), ("bottom_retract_distance_slow", m.bottom())] {
        // The allowance keeps a slow retract typed as the whole lift (0.8 of 0.7 + 0.1) in.
        if travel.retract_distance_slow > travel.lift_distance() + 1e-9 {
            let lift = (travel.lift_distance() * 1000.0).round() / 1000.0;
            return Err(format!("`motion.{key}` must be at most the lift distance ({lift} mm)"));
        }
    }
    if m.lift_area_small > m.lift_area_large {
        return Err(format!("`motion.lift_area_small` must be at most `motion.lift_area_large` ({} mm²)", m.lift_area_large));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two bottom layers of 0.1 mm, one transition layer of 0.1 + (0.05 − 0.1) / 2 = 0.075 mm,
    /// then 0.05 mm: they start at 0, 0.1, 0.2, 0.275, 0.325, … In 1 mm, the tops 0.325 + 0.05 k
    /// fit while k ≤ 13: 4 + 13 = 17 layers.
    #[test]
    fn the_layer_table_stacks_the_bottom_transition_and_regular_heights() {
        let l = Layers { height: 0.05, bottom_height: 0.1, bottom_count: 2, transition_count: 1 };
        let heights: Vec<f64> = (0..5).map(|i| l.layer_height(i)).collect();
        let bottoms: Vec<f64> = (0..5).map(|i| l.layer_bottom(i)).collect();
        for (got, want) in heights.iter().zip([0.1, 0.1, 0.075, 0.05, 0.05]).chain(bottoms.iter().zip([0.0, 0.1, 0.2, 0.275, 0.325])) {
            assert!((got - want).abs() < 1e-12, "{got} not {want}");
        }
        for i in 0..40 {
            assert!((l.layer_top(i) - l.layer_bottom(i + 1)).abs() < 1e-12, "layer {i}");
        }
        assert_eq!(l.fit(1.0), 17);
        // Planes half way up: layer 3's (0.275 to 0.325) is at 0.3, under a top of 0.31, not 0.3.
        assert_eq!((l.count_under(0.31, 0.5, 100), l.count_under(0.3, 0.5, 100)), (4, 3));
        assert_eq!(l.count_under(0.31, 0.5, 2), 2, "at most the fit");
        // One height: the table is i · height, as it always was.
        let one = Layers { bottom_height: 0.05, ..l };
        assert_eq!((one.layer_bottom(7), one.layer_top(7), one.fit(250.0)), (7.0 * 0.05, 8.0 * 0.05, 5000));
    }

    #[test]
    fn the_defaults_pass_and_every_field_is_reachable() {
        let (p, s) = (PrinterProfile::default(), PrintSettings::default());
        assert_eq!(validate(&p, &s), Ok(()));
        for f in FIELDS {
            assert!(f.get(&p, &s).is_some(), "{}.{}", f.group, f.key);
            assert!(GROUPS.contains(&f.group));
            let (mut p2, mut s2) = (p.clone(), s);
            assert!(f.set(&mut p2, &mut s2, f.min), "{}.{} takes its minimum", f.group, f.key);
            assert_eq!(f.get(&p2, &s2), Some(f.min));
        }
        let (px, py) = p.pixel_pitch();
        assert!((px - 0.0285).abs() < 1e-6 && (py - 0.0285).abs() < 1e-6);
    }

    #[test]
    fn validate_rejects_every_out_of_range_field_and_non_finite_numbers() {
        let (p, s) = (PrinterProfile::default(), PrintSettings::default());
        for f in FIELDS {
            let mut bad = vec![f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f.min - 1.0];
            if f.max != ANY {
                bad.push(f.max + 1.0);
            }
            if f.integer {
                bad.push(f.min + 0.5);
            }
            for x in bad {
                // `set` refuses it, and so does `validate` when it is forced in.
                let (mut p2, mut s2) = (p.clone(), s);
                assert!(!f.set(&mut p2, &mut s2, x), "{}.{} = {x}", f.group, f.key);
                let forced = if f.group == "printer" { p2.set_number(f.key, x) } else { s2.set_number(f.group, f.key, x) };
                assert!(forced);
                // An integer field casts NaN to 0 and saturates; only a cast that lands outside
                // its range is left for `validate` to find.
                if f.get(&p2, &s2).is_some_and(|v| f.accepts(v)) {
                    continue;
                }
                let why = validate(&p2, &s2).expect_err(&format!("{}.{} = {x}", f.group, f.key));
                assert!(why.contains(&format!("{}.{}", f.group, f.key)), "{why}");
            }
        }
        // Every real field forced to NaN is caught.
        for f in FIELDS.iter().filter(|f| !f.integer) {
            let (mut p2, mut s2) = (p.clone(), s);
            if f.group == "printer" {
                p2.set_number(f.key, f64::NAN)
            } else {
                s2.set_number(f.group, f.key, f64::NAN)
            };
            assert!(validate(&p2, &s2).is_err(), "{}.{}", f.group, f.key);
        }
        for aa in [0.0, 3.0, 5.0, 16.0] {
            assert!(!field("slicing", "anti_aliasing").is_some_and(|f| f.accepts(aa)), "{aa}");
            assert!(!field("slicing", "anti_aliasing_z").is_some_and(|f| f.accepts(aa)), "{aa}");
        }
    }

    #[test]
    fn validate_checks_the_fields_together() {
        let s = PrintSettings::default();
        let long = PrinterProfile { name: "x".repeat(MAX_NAME_CHARS + 1), ..PrinterProfile::default() };
        assert!(validate(&long, &s).unwrap_err().contains("printer.name"));
        assert!(validate(&PrinterProfile { name: "a\nb".into(), ..PrinterProfile::default() }, &s).is_err());
        assert!(validate(&PrinterProfile { name: "é".repeat(MAX_NAME_CHARS), ..PrinterProfile::default() }, &s).is_ok());

        // 1 mm across 32768 pixels: 0.03 µm.
        let tiny = PrinterProfile { display_x: 1.0, resolution_x: 32768, ..PrinterProfile::default() };
        assert!(validate(&tiny, &s).unwrap_err().contains("µm"));

        // 2 mm of build height holds 40 layers of 0.05 mm: 40 fit, 41 don't.
        let short = PrinterProfile { build_height: 2.0, ..PrinterProfile::default() };
        let mut fits = s;
        fits.layers.bottom_count = 36;
        assert_eq!(validate(&short, &fits), Ok(()));
        fits.layers.bottom_count = 37;
        assert!(validate(&short, &fits).unwrap_err().contains("build height"));
    }

    #[test]
    fn exposure_goes_from_bottom_through_the_transition_to_normal() {
        let s = PrintSettings::default();
        let (bottom, transition) = (s.layers.bottom_count, s.layers.transition_count);
        for i in 0..bottom {
            assert_eq!(s.exposure_for(i), 30.0);
            assert_eq!(s.exposure_kind(i), ExposureKind::Bottom);
        }
        assert_eq!(s.exposure_kind(bottom), ExposureKind::Transition);
        assert_eq!(s.exposure_kind(bottom + transition - 1), ExposureKind::Transition);
        assert_eq!(s.exposure_kind(bottom + transition), ExposureKind::Normal);
        let mut last = 30.0;
        for i in bottom..bottom + transition {
            let e = s.exposure_for(i);
            assert!(e > 3.0 && e < 30.0, "layer {i}: {e}");
            assert!(e < last, "layer {i} decreases");
            last = e;
        }
        // Even steps of (30 − 3) / 5.
        assert!((s.exposure_for(bottom) - 24.6).abs() < 1e-4);
        assert!((s.exposure_for(bottom + transition - 1) - 8.4).abs() < 1e-4);
        for i in [bottom + transition, bottom + transition + 1, 4999, u32::MAX] {
            assert_eq!(s.exposure_for(i), 3.0);
        }
        // No transition: straight from bottom to normal; no bottom layers: the transition first.
        let mut none = s;
        none.layers.transition_count = 0;
        assert_eq!((none.exposure_for(bottom - 1), none.exposure_for(bottom)), (30.0, 3.0));
        none.layers.bottom_count = 0;
        none.layers.transition_count = 2;
        assert!((none.exposure_for(0) - 21.0).abs() < 1e-4);
        assert_eq!(none.exposure_for(2), 3.0);
    }

    #[test]
    fn travel_times_each_phase_and_the_retract_comes_back_the_whole_lift() {
        let s = PrintSettings::default();
        // The defaults are one phase each way: 5 mm up and down at 330 mm/min.
        for t in [s.motion.regular(), s.motion.bottom()] {
            assert_eq!((t.lift_distance(), t.retract_distance_fast()), (5.0, 5.0));
            assert!((t.seconds() - 2.0 * 5.0 / 330.0 * 60.0).abs() < 1e-12);
        }
        let t = Travel {
            lift_distance_fast: 4.0,
            lift_distance_slow: 2.0,
            lift_speed_fast: 240.0,
            lift_speed_slow: 60.0,
            retract_distance_slow: 1.5,
            retract_speed_fast: 300.0,
            retract_speed_slow: 90.0,
        };
        assert_eq!(t.retract_distance_fast(), 4.5);
        // 2 s slow up, 1 s fast up, 0.9 s fast down, 1 s slow down.
        assert!((t.seconds() - 4.9).abs() < 1e-12, "{}", t.seconds());

        let mut m = s.motion;
        m.lift_distance_fast = 3.0;
        m.lift_distance_slow = 1.0;
        m.retract_distance_slow = 3.0;
        m.bottom_retract_distance_slow = 2.0;
        m.fit_retract(false);
        assert_eq!((m.retract_distance_slow, m.regular().retract_distance_fast()), (3.0, 1.0), "within the lift: kept");
        m.lift_distance_fast = 1.5;
        m.fit_retract(false);
        assert_eq!((m.retract_distance_slow, m.regular().retract_distance_fast()), (2.5, 0.0));
        assert_eq!(m.bottom_retract_distance_slow, 2.0, "the bottom's is its own");
    }

    /// The default areas, 20 and 400 mm², the small-area slow lift at 2 mm and 300 mm/min, the
    /// regular one at 5 mm and 330: 210 mm² is (210 − 20) / 380 = ½ of the way, 3.5 mm at 315.
    #[test]
    fn dynamic_lift_goes_from_the_small_area_lift_to_the_regular_one() {
        let mut m = PrintSettings::default().motion;
        m.lift_speed_slow_small = 300.0;
        assert_eq!(m.regular_peeling(0.0), m.regular(), "off, every area lifts as the regular layers do");
        m.dynamic_lift = true;
        let at = |m: &Motion, area: f64| {
            let t = m.regular_peeling(area);
            (t.lift_distance_slow, t.lift_speed_slow)
        };
        for (area, want) in [(0.0, (2.0, 300.0)), (20.0, (2.0, 300.0)), (210.0, (3.5, 315.0)), (400.0, (5.0, 330.0)), (1e9, (5.0, 330.0))] {
            assert_eq!(at(&m, area), want, "{area} mm²");
        }
        assert_eq!(m.regular_peeling(f64::NAN), m.regular(), "not a number: the longer lift");
        let small = m.regular_peeling(0.0);
        assert_eq!((small.lift_distance_fast, small.lift_speed_fast), (m.lift_distance_fast, m.lift_speed_fast), "the fast phase stays");
        // A slow retract of 4 mm comes back no further than the 2 mm lift.
        m.retract_distance_slow = 4.0;
        assert_eq!((m.regular_peeling(0.0).retract_distance_slow, m.regular_peeling(400.0).retract_distance_slow), (2.0, 4.0));
        // One area for both: a step at it.
        (m.lift_area_small, m.lift_area_large) = (100.0, 100.0);
        assert_eq!((at(&m, 99.9), at(&m, 100.0)), ((2.0, 300.0), (5.0, 330.0)));
    }

    /// One bottom layer lifting 5 mm and one transition layer half way to the regular layers:
    /// with dynamic lift peeling nothing, (5 + 2) / 2 = 3.5 mm; the bottom layer keeps its own.
    #[test]
    fn the_transition_steps_towards_the_dynamic_lift() {
        let mut s = PrintSettings::default();
        (s.layers.bottom_count, s.layers.transition_count) = (1, 1);
        s.motion.dynamic_lift = true;
        let slow = |layer: u32, area: f64| s.layer_motion_peeling(layer, area).travel.lift_distance_slow;
        assert_eq!((slow(0, 0.0), slow(1, 0.0), slow(2, 0.0), slow(2, 400.0)), (5.0, 3.5, 2.0, 5.0));
        assert_eq!(s.layer_motion(2).travel, s.motion.regular(), "without an area, the regular lift");
    }

    #[test]
    fn validate_keeps_the_small_area_within_the_large_and_old_settings_read_dynamic_lift_off() {
        let p = PrinterProfile::default();
        let mut s = PrintSettings::default();
        s.motion.lift_area_small = s.motion.lift_area_large;
        assert_eq!(validate(&p, &s), Ok(()));
        s.motion.lift_area_small += 1.0;
        assert!(validate(&p, &s).is_err_and(|e| e.contains("motion.lift_area_small")));
        // Motion stored before dynamic lift: the defaults, off.
        let mut stored = serde_json::to_value(PrintSettings::default().motion).unwrap();
        for key in ["dynamic_lift", "lift_area_small", "lift_area_large", "lift_distance_slow_small", "lift_speed_slow_small"] {
            stored.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(serde_json::from_value::<Motion>(stored).unwrap(), PrintSettings::default().motion);
    }

    #[test]
    fn validate_keeps_each_slow_retract_within_its_lift() {
        let p = PrinterProfile::default();
        let mut s = PrintSettings::default();
        s.motion.retract_distance_slow = 5.0;
        s.motion.bottom_retract_distance_slow = 5.0;
        assert_eq!(validate(&p, &s), Ok(()), "the whole lift");
        let mut sum = s;
        (sum.motion.lift_distance_slow, sum.motion.lift_distance_fast, sum.motion.retract_distance_slow) = (0.7, 0.1, 0.8);
        assert_eq!(validate(&p, &sum), Ok(()), "0.7 + 0.1 is 0.8, rounding aside");
        sum.motion.retract_distance_slow = 0.81;
        assert!(validate(&p, &sum).unwrap_err().contains("(0.8 mm)"));
        s.motion.lift_distance_slow = 4.0;
        assert!(validate(&p, &s).unwrap_err().contains("motion.retract_distance_slow"));
        s.motion.fit_retract(false);
        assert_eq!(validate(&p, &s), Ok(()));
        s.motion.bottom_lift_distance_fast = 0.0;
        s.motion.bottom_lift_distance_slow = 2.0;
        assert!(validate(&p, &s).unwrap_err().contains("motion.bottom_retract_distance_slow"));
    }

    #[test]
    fn the_transition_steps_the_travel_from_bottom_to_regular() {
        let mut s = PrintSettings::default();
        s.layers.transition_count = 1;
        s.motion.bottom_lift_distance_slow = 8.0;
        s.motion.bottom_retract_distance_slow = 8.0;
        s.motion.lift_distance_slow = 2.0;
        s.motion.lift_distance_fast = 4.0;
        s.motion.retract_speed_slow = 30.0;
        let bottom = s.layers.bottom_count;
        assert_eq!(s.layer_motion(bottom - 1).travel, s.motion.bottom());
        let t = s.layer_motion(bottom).travel;
        assert_eq!((t.lift_distance_slow, t.lift_distance_fast, t.retract_distance_slow), (5.0, 2.0, 4.0));
        assert_eq!((t.retract_speed_slow, t.retract_distance_fast()), (180.0, 3.0));
        assert_eq!(s.layer_motion(bottom + 1).travel, s.motion.regular());
    }

    #[test]
    fn an_override_replaces_only_what_it_sets_and_keeps_to_the_ranges() {
        let plate = PrintSettings::default().slicing;
        let mut o = SlicingOverride::default();
        assert!(o.is_empty() && o.apply(&plate) == plate);
        assert!(o.set_number("blur_passes", 2.0) && o.set_switch("dither_xy", true));
        assert!(!o.set_number("anti_aliasing", 3.0) && !o.set_number("gamma", f64::NAN) && !o.set_number("dither_xy", 1.0));
        assert!(!o.set_switch("gamma", true) && !o.clear("height"));
        let s = o.apply(&plate);
        assert_eq!((s.blur_passes, s.dither_xy, s.gamma), (2, true, plate.gamma));
        assert_eq!(o.keys().collect::<Vec<_>>(), ["blur_passes", "dither_xy"]);
        assert_eq!(o.validate(), Ok(()));
        assert_eq!(serde_json::to_value(o).unwrap(), serde_json::json!({ "blur_passes": 2, "dither_xy": true }));
        o.blur_radius = Some(99);
        assert!(o.validate().unwrap_err().contains("slicing.blur_radius"));
        for k in SLICING_KEYS {
            assert!(o.clear(k), "{k}");
        }
        assert!(o.is_empty());
        // Every key is a slicing setting the plate has.
        for k in SLICING_KEYS {
            assert!(field("slicing", k).is_some() || o.set_switch(k, true), "{k}");
        }
    }

    #[test]
    fn settings_serialize_in_their_groups() {
        let v = serde_json::to_value(PrintSettings::default()).unwrap();
        assert_eq!(v["layers"]["bottom_count"], 10);
        assert_eq!(v["exposure"]["normal"], 3.0);
        assert_eq!(v["slicing"]["anti_aliasing"], 1);
        let p = serde_json::to_value(PrinterProfile::default()).unwrap();
        assert_eq!(p["display_x"], 218.88);
        assert_eq!((&p["name"], &p["mirror_x"]), (&serde_json::json!("Elegoo Saturn 2"), &serde_json::json!(true)));
    }
}
