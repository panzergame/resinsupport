struct Frame {
    view_proj: mat4x4<f32>,
    // xyz: unit direction toward the light; w: 1 when the target wants sRGB-encoded output.
    light: vec4<f32>,
    // xyz: unit direction from the target toward the eye.
    back: vec4<f32>,
    // xy: grid centre, z: grid radius (lines fade toward it).
    grid: vec4<f32>,
    bg_top: vec4<f32>,
    bg_bottom: vec4<f32>,
    // xy: the solids are drawn between these heights; z: 1 when that applies; w: 1 dims the layer.
    clip: vec4<f32>,
    // The cut's fill (linear RGB), and its outline or the layer view's pixel grid.
    cap: vec4<f32>,
    edge: vec4<f32>,
    // Faces looking down are tinted toward this, on instances whose colour alpha asks for it.
    overhang: vec4<f32>,
    // xy: the see-through lens's centre, z: its radius (0: none), in the scene's pixels; w: how
    // opaque the supports are inside it.
    lens: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
// The shown layer's grey levels: one tile of them.
@group(1) @binding(0) var layer_tex: texture_2d<f32>;
@group(1) @binding(1) var layer_sampler: sampler;

// Above the shown layer, or under the lowest one shown.
fn clipped(z: f32) -> bool {
    return frame.clip.z > 0.5 && (z > frame.clip.y || z < frame.clip.x);
}

// Inside the see-through lens; `pos` is a fragment's framebuffer position.
fn in_lens(pos: vec4<f32>) -> bool {
    return frame.lens.z > 0.0 && distance(pos.xy, frame.lens.xy) < frame.lens.z;
}

// How opaque the supports are at `pos` inside the lens: `frame.lens.w` over its inner half, then
// rising with the square of the distance past it to fully opaque at the edge, so the lens has no
// seam.
fn lens_alpha(pos: vec4<f32>) -> f32 {
    let t = max(2.0 * distance(pos.xy, frame.lens.xy) / frame.lens.z - 1.0, 0.0);
    return mix(frame.lens.w, 1.0, t * t);
}

// How opaque a support's fragment is: its part's opacity `a` (a faded body), lowered in the lens.
fn support_alpha(a: f32, pos: vec4<f32>) -> f32 {
    if in_lens(pos) {
        return min(a, lens_alpha(pos));
    }
    return a;
}

// Fainter see-through fragments are left out: unseen, they must not write depth either.
const FADED_OUT: f32 = 0.02;

fn decode_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    if frame.light.w > 0.5 {
        return c;
    }
    // The target stores what it gets: encode to sRGB here.
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

// ---- background: one triangle covering the viewport ----

struct BgOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) t: f32,
    // From the top-left corner, 0 to 1 over the viewport.
    @location(1) uv: vec2<f32>,
};

@vertex
fn bg_vs(@builtin(vertex_index) i: u32) -> BgOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: BgOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 1.0, 1.0);
    out.t = uv.y * 0.5;
    out.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    return out;
}

@fragment
fn bg_fs(in: BgOut) -> @location(0) vec4<f32> {
    let c = mix(frame.bg_bottom.rgb, frame.bg_top.rgb, clamp(in.t * 2.0, 0.0, 1.0));
    return vec4<f32>(encode(c), 1.0);
}

// ---- the drawn scene, copied into egui's pass over a viewport of its size ----

@fragment
fn copy_fs(in: BgOut) -> @location(0) vec4<f32> {
    let size = textureDimensions(layer_tex);
    return textureLoad(layer_tex, vec2<i32>(in.uv * vec2<f32>(size)), 0);
}

// ---- model ----

struct MeshIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // Per model (instance step): the placement's rows (xyz linear, w translation), the
    // normals' rows, the colour.
    @location(2) row0: vec4<f32>,
    @location(3) row1: vec4<f32>,
    @location(4) row2: vec4<f32>,
    @location(5) nrow0: vec4<f32>,
    @location(6) nrow1: vec4<f32>,
    @location(7) nrow2: vec4<f32>,
    @location(8) color: vec4<f32>,
};

struct MeshOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    // rgb: the colour; a: how much faces looking down are tinted, or how opaque a support is.
    // Flat: a perspective-correct interpolation of the instance's constant comes back a hair
    // under 1.0 here and there, and `support_fs` would punch those fragments out.
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) world_z: f32,
};

@vertex
fn mesh_vs(v: MeshIn) -> MeshOut {
    var out: MeshOut;
    let p = vec4<f32>(v.pos, 1.0);
    let world = vec3<f32>(dot(v.row0, p), dot(v.row1, p), dot(v.row2, p));
    out.pos = frame.view_proj * vec4<f32>(world, 1.0);
    out.world_z = world.z;
    out.normal = vec3<f32>(dot(v.nrow0.xyz, v.normal), dot(v.nrow1.xyz, v.normal), dot(v.nrow2.xyz, v.normal));
    out.color = v.color;
    return out;
}

// Normals this far below horizontal start to tint (sin 30°), and straight down is fully tinted.
const OVERHANG_START: f32 = 0.5;
const OVERHANG_FULL: f32 = 0.95;
// Faces this close to the plate rest on it and need no support, mm.
const ON_PLATE: f32 = 0.05;

// `tint`: how much faces looking down are tinted.
fn mesh_shade(in: MeshOut, front: bool, tint: f32) -> vec3<f32> {
    var n = normalize(in.normal);
    // Faces wound the wrong way (an inside-out STL) show as a darker red-tinted shade.
    var base = in.color.rgb;
    if !front {
        n = -n;
        base = mix(base, vec3<f32>(0.55, 0.12, 0.12), 0.7);
    }
    let down = smoothstep(OVERHANG_START, OVERHANG_FULL, -n.z) * step(ON_PLATE, in.world_z);
    base = mix(base, frame.overhang.rgb, 0.85 * down * tint);
    let key = max(dot(n, frame.light.xyz), 0.0);
    let fill = max(dot(n, frame.back.xyz), 0.0);
    return encode(base * (0.18 + 0.62 * key + 0.25 * fill));
}

@fragment
fn mesh_fs(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if clipped(in.world_z) {
        discard;
    }
    return vec4<f32>(mesh_shade(in, front, in.color.a), 1.0);
}

// Supports, whose instance alpha is how opaque they are: a hole where they are see-through,
// which `support_faded_fs` fills.
@fragment
fn support_fs(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if clipped(in.world_z) || support_alpha(in.color.a, in.pos) < 1.0 {
        discard;
    }
    return vec4<f32>(mesh_shade(in, front, 0.0), 1.0);
}

// Only the near side, so a see-through support doesn't show its far side through itself.
@fragment
fn support_faded_fs(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let a = support_alpha(in.color.a, in.pos);
    if !front || clipped(in.world_z) || a >= 1.0 || a < FADED_OUT {
        discard;
    }
    return vec4<f32>(mesh_shade(in, front, 0.0), a);
}

// ---- support tips: a unit sphere, instanced ----

struct SphereIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // xyz: centre, w: radius.
    @location(2) center_radius: vec4<f32>,
    @location(3) color: vec4<f32>,
};

struct SphereOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    // Flat, as `MeshOut`'s: `joint_fs` compares its alpha with 1.0.
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) world_z: f32,
};

@vertex
fn sphere_vs(v: SphereIn) -> SphereOut {
    var out: SphereOut;
    let world = v.center_radius.xyz + v.pos * v.center_radius.w;
    out.pos = frame.view_proj * vec4<f32>(world, 1.0);
    out.world_z = world.z;
    out.normal = v.normal;
    out.color = v.color;
    return out;
}

fn sphere_shade(in: SphereOut) -> vec3<f32> {
    let n = normalize(in.normal);
    let key = max(dot(n, frame.light.xyz), 0.0);
    let fill = max(dot(n, frame.back.xyz), 0.0);
    return encode(in.color.rgb * (0.25 + 0.55 * key + 0.3 * fill));
}

@fragment
fn sphere_fs(in: SphereOut) -> @location(0) vec4<f32> {
    if clipped(in.world_z) {
        discard;
    }
    return vec4<f32>(sphere_shade(in), 1.0);
}

// The supports' joints, see-through as the supports are; the instance alpha is how opaque.
@fragment
fn joint_fs(in: SphereOut) -> @location(0) vec4<f32> {
    if clipped(in.world_z) || support_alpha(in.color.a, in.pos) < 1.0 {
        discard;
    }
    return vec4<f32>(sphere_shade(in), 1.0);
}

@fragment
fn joint_faded_fs(in: SphereOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let a = support_alpha(in.color.a, in.pos);
    if !front || clipped(in.world_z) || a >= 1.0 || a < FADED_OUT {
        discard;
    }
    return vec4<f32>(sphere_shade(in), a);
}

// Joint handles, drawn over everything: only the near side, so a handle without depth writes
// doesn't show its far side through itself; the instance's alpha fades the part behind the scene.
// Drawn over everything, they would cover the lens: none inside it.
@fragment
fn handle_fs(in: SphereOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if !front || in_lens(in.pos) {
        discard;
    }
    return vec4<f32>(sphere_shade(in), in.color.a);
}

// ---- lines: grid and axes ----

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
};

@vertex
fn line_vs(v: LineIn) -> LineOut {
    var out: LineOut;
    out.pos = frame.view_proj * vec4<f32>(v.pos, 1.0);
    out.color = v.color;
    out.world = v.pos;
    return out;
}

@fragment
fn line_fs(in: LineOut) -> @location(0) vec4<f32> {
    let r = max(frame.grid.z, 1e-6);
    let d = length(in.world.xy - frame.grid.xy) / r;
    let fade = 1.0 - smoothstep(0.55, 1.0, d);
    return vec4<f32>(encode(in.color.rgb), in.color.a * fade);
}

// ---- the build plate: a surface under the grid, with the lines' vertices ----

// How opaque the plate is seen from below: the models and supports on it show through.
const PLATE_FROM_BELOW: f32 = 0.2;

// Its triangles face up: seen from above, the plate hides the ground; from below, it is a veil.
@fragment
fn plate_fs(in: LineOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(in.color.rgb), in.color.a * select(PLATE_FROM_BELOW, 1.0, front));
}

// ---- the shown layer: the cap on the cut, and the 2D layer view ----

struct LayerIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) px: vec2<f32>,
};

struct LayerOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) px: vec2<f32>,
};

@vertex
fn layer_vs(v: LayerIn) -> LayerOut {
    var out: LayerOut;
    out.pos = frame.view_proj * vec4<f32>(v.pos, 1.0);
    out.uv = v.uv;
    out.px = v.px;
    return out;
}

// Lit pixels in the cap colour, lit as a face looking up, with an outline a pixel or two wide on
// screen where they meet dark ones; dark pixels are left out, so the cut shows through.
@fragment
fn cap_fs(in: LayerOut) -> @location(0) vec4<f32> {
    let v = textureSample(layer_tex, layer_sampler, in.uv).r;
    // How far inside the lit area, in screen pixels.
    let d = (v - 0.5) / max(fwidth(v), 1e-4);
    if d < 0.0 {
        discard;
    }
    let key = abs(frame.light.z);
    let fill = abs(frame.back.z);
    let lit = frame.cap.rgb * (0.18 + 0.62 * key + 0.25 * fill);
    let c = mix(lit, frame.edge.rgb, 1.0 - smoothstep(1.0, 2.0, d));
    return vec4<f32>(encode(c * (1.0 - 0.45 * frame.clip.w)), 1.0);
}

// The grey levels as the printer shows them, with a pixel grid fading in once a pixel is big on
// screen.
@fragment
fn flat_fs(in: LayerOut) -> @location(0) vec4<f32> {
    let v = textureSample(layer_tex, layer_sampler, in.uv).r * (1.0 - 0.5 * frame.clip.w);
    var c = decode_srgb(vec3<f32>(v));
    // Screen pixels per image pixel, and the distance to the nearest pixel edge in screen pixels.
    let size = 1.0 / max(fwidth(in.px), vec2<f32>(1e-6));
    let edge = abs(fract(in.px + 0.5) - 0.5) * size;
    let line = 1.0 - smoothstep(0.0, 1.0, min(edge.x, edge.y));
    let fade = smoothstep(6.0, 16.0, min(size.x, size.y));
    c = mix(c, frame.edge.rgb, line * fade * frame.edge.a);
    return vec4<f32>(encode(c), 1.0);
}
