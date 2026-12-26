//! The viewport's wgpu drawing: a background gradient, the models, the supports, the grid and axes,
//! then the joint handles over everything. The scene is drawn off screen, multisampled and with its
//! own depth buffer, while an egui paint callback is prepared, then copied into egui's render pass:
//! that pass has neither, and in the browser it can't. In Slice edition the solids are cut at the shown layer and the cut is capped with
//! the layer's image; the 2D layer view draws that image alone, from the same textures.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::epaint::ViewportInPixels;
use egui_wgpu::wgpu;
use resin_engine::geom::{Affine3, Mesh, Vec3, unit_sphere};
use resin_engine::io::ctb::Preview;
use resin_engine::render::{Line, PlateSurface};
use wgpu::util::DeviceExt;

use crate::layer_image::{ImageKey, LayerImage, TileRect};
use crate::support_routes::{Look, SupportMesh};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
/// The scene's samples per pixel, where the GPU can draw and resolve them: one elsewhere.
const MSAA_SAMPLES: u32 = 4;

/// Biggest vertex buffer created for a mesh; larger meshes are split. Kept under wgpu's default
/// `max_buffer_size` (256 MiB) so a big STL never trips a device limit.
const MAX_CHUNK_BYTES: u64 = 128 * 1024 * 1024;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    light: [f32; 4],
    back: [f32; 4],
    grid: [f32; 4],
    bg_top: [f32; 4],
    bg_bottom: [f32; 4],
    /// x, y: keep what lies between these heights; z: 1 when that applies; w: 1 dims the layer.
    clip: [f32; 4],
    /// The cap's fill (linear RGB), and its outline or the layer view's pixel grid.
    cap: [f32; 4],
    edge: [f32; 4],
    /// Faces looking down are tinted toward this (linear RGB).
    overhang: [f32; 4],
    /// The see-through lens: centre and radius in framebuffer pixels (radius 0: none), and how
    /// opaque the supports are inside it. From the scene's top-left corner.
    lens: [f32; 4],
}

/// A corner of a layer quad: where it is (scene mm for the cap, image mm for the 2D view), its
/// texture coordinates and its image pixel.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    px: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshVertex {
    pos: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SphereInstance {
    center_radius: [f32; 4],
    color: [f32; 4],
}

const INSTANCE_STRIDE: u64 = std::mem::size_of::<ModelInstance>() as u64;

/// Triangle subdivisions of the drawn sphere: smooth enough at the size a tip is looked at.
const SPHERE_DETAIL: u32 = 2;

/// The opacity of a joint handle where the scene is in front of it: there, so it can be grabbed,
/// and faded, so it doesn't read as in front.
const HIDDEN_HANDLE_ALPHA: f32 = 0.35;

/// Round the pointer while the user sees through the supports: the supports and their joints are
/// drawn see-through inside it, after everything opaque. In the window's pixels.
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    pub center: [f32; 2],
    pub radius: f32,
    pub alpha: f32,
}

/// A shaded sphere (a support tip), in linear RGBA.
#[derive(Clone, Copy, Debug)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

/// The build plate's surface and its front arrow, in linear RGBA: opaque from above, see-through
/// from below so the models stay in view.
#[derive(Clone, Copy, Debug)]
pub struct PlateDraw {
    pub surface: PlateSurface,
    pub color: [f32; 4],
    pub arrow: [f32; 4],
}

/// A model to draw: its mesh as imported (uploaded once per id), where it sits, its linear RGB
/// `color`, and whether its faces looking down are tinted in the frame's overhang colour.
pub struct ModelDraw {
    pub id: u64,
    pub mesh: Arc<Mesh>,
    pub transform: Affine3,
    pub color: [f32; 4],
    pub overhang: bool,
}

/// Per model, as an instance attribute: the placement's rows (3×4), the normals' rows (the
/// cofactor matrix, so a stretched model still shades right) and the colour, whose alpha is how
/// much faces looking down are tinted (the solids are opaque, so it is free).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ModelInstance {
    rows: [[f32; 4]; 3],
    normal_rows: [[f32; 4]; 3],
    color: [f32; 4],
}

impl ModelInstance {
    fn new(m: &ModelDraw) -> ModelInstance {
        let [r, g, b, _] = m.color;
        ModelInstance::placed(&m.transform, [r, g, b, f32::from(u8::from(m.overhang))])
    }
    fn placed(a: &Affine3, color: [f32; 4]) -> ModelInstance {
        let t: [f64; 3] = a.t.into();
        let rows = [0, 1, 2].map(|i| [a.m[i][0] as f32, a.m[i][1] as f32, a.m[i][2] as f32, t[i] as f32]);
        let normal_rows = a.normal_matrix().map(|r| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0]);
        ModelInstance { rows, normal_rows, color }
    }
}

/// The heights between which the solids are drawn, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub below: f32,
    pub above: f32,
}

/// The shown layer's image laid on the cut at height `z`: its lit pixels in `color` with an
/// `edge` outline, faded when `dim`.
pub struct Cap {
    pub image: Arc<LayerImage>,
    pub z: f32,
    pub color: [f32; 4],
    pub edge: [f32; 4],
    pub dim: bool,
}

/// One frame of the viewport, handed from the UI to the GPU.
pub struct ViewFrame {
    pub view_proj: [[f32; 4]; 4],
    /// Unit vectors: toward the key light, and toward the eye.
    pub light: Vec3,
    pub back: Vec3,
    pub bg_top: [f32; 4],
    pub bg_bottom: [f32; 4],
    pub grid_center: Vec3,
    pub grid_radius: f64,
    pub lines: Vec<Line>,
    pub plate: Option<PlateDraw>,
    pub spheres: Vec<Sphere>,
    /// The supports' round joints: cut by the lens, as the supports are, and as opaque as their
    /// colour's alpha.
    pub joints: Vec<Sphere>,
    /// Joint handles: drawn after everything, faded where the scene hides them.
    pub handles: Vec<Sphere>,
    /// Every model, hidden ones too: a hidden model's mesh stays uploaded, ready to show again.
    pub models: Vec<ModelDraw>,
    /// The hidden models: neither they, their supports nor their rafts are drawn.
    pub hidden: BTreeSet<u64>,
    /// The models whose supports and rafts are not drawn: the hidden ones and those being moved.
    pub supports_hidden: BTreeSet<u64>,
    /// The supports' solids, already in the scene, and the colour of each [`Look`].
    pub supports: Option<Arc<SupportMesh>>,
    pub support_colors: [[f32; 4]; 3],
    /// How opaque the supports' pillars, bases and braces are: below 1, drawn see-through after
    /// everything opaque, as in the lens. Their round joints carry it in their colour's alpha.
    pub pillar_alpha: f32,
    pub lens: Option<Lens>,
    /// The tint of the models' faces looking down, for those drawn with [`ModelDraw::overhang`].
    pub overhang: [f32; 4],
    /// In Slice edition with a job: what is kept of the solids, and the cap on the cut.
    pub clip: Option<Clip>,
    pub cap: Option<Cap>,
}

/// One frame of the 2D layer view: the image, `view_proj` from image millimetres (from its
/// top-left corner, Y down) to the view, the background, the pixel grid's colour.
pub struct LayerFrame {
    pub image: Arc<LayerImage>,
    pub view_proj: [[f32; 4]; 4],
    pub bg_top: [f32; 4],
    pub bg_bottom: [f32; 4],
    pub grid: [f32; 4],
    pub dim: bool,
}

/// Draws `frame` over `rect` (points), the rectangle its paint callback is given.
pub struct ViewportCallback {
    pub rect: egui::Rect,
    pub frame: ViewFrame,
}

impl egui_wgpu::CallbackTrait for ViewportCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get_mut::<Renderer>() {
            let at = pixels(self.rect, screen);
            r.prepare(device, queue, &self.frame, [at.left_px as f32, at.top_px as f32]);
            r.draw_scene(device, encoder, &at, |r, pass| r.paint(pass, &self.frame));
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        if let Some(r) = resources.get::<Renderer>() {
            r.copy_scene(pass);
        }
    }
}

/// Draws `frame` over `rect` (points), the rectangle its paint callback is given.
pub struct LayerViewCallback {
    pub rect: egui::Rect,
    pub frame: LayerFrame,
}

impl egui_wgpu::CallbackTrait for LayerViewCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get_mut::<Renderer>() {
            r.prepare_layer_view(device, queue, &self.frame);
            r.draw_scene(device, encoder, &pixels(self.rect, screen), |r, pass| r.paint_layer_view(pass));
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        if let Some(r) = resources.get::<Renderer>() {
            r.copy_scene(pass);
        }
    }
}

/// `rect` in the window's pixels, as egui-wgpu sets the viewport for its paint callback.
fn pixels(rect: egui::Rect, screen: &egui_wgpu::ScreenDescriptor) -> ViewportInPixels {
    ViewportInPixels::from_points(&rect, screen.pixels_per_point, screen.size_in_pixels)
}

/// What the scene is drawn into: multisampled where the GPU can, resolved into `color`.
struct SceneTarget {
    size: [u32; 2],
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    msaa_view: Option<wgpu::TextureView>,
    depth_view: wgpu::TextureView,
    /// `color`, for the copy into egui's pass.
    group: wgpu::BindGroup,
}

impl SceneTarget {
    fn begin(&self, encoder: &mut wgpu::CommandEncoder) -> wgpu::RenderPass<'static> {
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let (view, resolve_target, store) = match &self.msaa_view {
            Some(msaa) => (msaa, Some(&self.color_view), wgpu::StoreOp::Discard),
            None => (&self.color_view, None, wgpu::StoreOp::Store),
        };
        encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations { load: clear, store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime()
    }
}

/// Start drawing `frame` off screen at `width × height`, to be read back as RGB: the scene for a
/// file's preview. None when the renderer is missing or the window's format is not 8-bit RGBA or
/// BGRA; the caller then draws a plain preview.
pub fn render_offscreen(rs: &egui_wgpu::RenderState, frame: &ViewFrame, width: u32, height: u32) -> Option<PendingPreview> {
    let format = rs.target_format;
    let bgra = match format {
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
        _ => return None,
    };
    if width == 0 || height == 0 {
        return None;
    }
    let mut resources = rs.renderer.write();
    let renderer = resources.callback_resources.get_mut::<Renderer>()?;
    renderer.prepare(&rs.device, &rs.queue, frame, [0.0; 2]);
    let target = renderer.new_target(&rs.device, [width, height]);
    let mut encoder = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("preview") });
    renderer.paint(&mut target.begin(&mut encoder), frame);
    drop(resources);
    Some(PendingPreview { pixels: Readback::start(&rs.device, &rs.queue, encoder, &target.color), bgra })
}

/// A preview the GPU is drawing.
pub struct PendingPreview {
    pixels: Readback,
    bgra: bool,
}

impl PendingPreview {
    /// The preview once it is drawn, `Err` when the GPU failed. Natively this waits for it; a browser
    /// page can't, so there it is `None` until a later frame.
    pub fn take(&self) -> Option<Result<Preview, GpuFailed>> {
        let rgba = match self.pixels.take()? {
            Ok(rgba) => rgba,
            Err(e) => return Some(Err(e)),
        };
        let rgb = rgba.as_chunks::<4>().0.iter().flat_map(|&[a, b, c, _]| if self.bgra { [c, b, a] } else { [a, b, c] }).collect();
        Some(Ok(Preview { width: self.pixels.width, height: self.pixels.height, rgb }))
    }
}

/// The GPU did not give back what it drew.
#[derive(Debug)]
pub struct GpuFailed;

/// The pixels of a texture, 4 bytes each, on their way back from the GPU.
struct Readback {
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    mapped: Receiver<Result<(), wgpu::BufferAsyncError>>,
    width: u32,
    height: u32,
}

impl Readback {
    /// Submit `encoder` and ask for the pixels it leaves in `texture`.
    fn start(device: &wgpu::Device, queue: &wgpu::Queue, mut encoder: wgpu::CommandEncoder, texture: &wgpu::Texture) -> Readback {
        let (width, height) = (texture.width(), texture.height());
        let padded = Readback::padded_row(width);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let (tx, mapped) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        Readback { device: device.clone(), buffer, mapped, width, height }
    }

    /// Rows of a texture copy are padded to 256 bytes.
    fn padded_row(width: u32) -> u32 {
        (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    /// See [`PendingPreview::take`].
    fn take(&self) -> Option<Result<Vec<u8>, GpuFailed>> {
        let wait = if cfg!(target_arch = "wasm32") { wgpu::PollType::Poll } else { wgpu::PollType::wait_indefinitely() };
        if self.device.poll(wait).is_err() {
            return Some(Err(GpuFailed));
        }
        match self.mapped.try_recv() {
            Err(TryRecvError::Empty) => None,
            Ok(Ok(())) => Some(self.pixels().ok_or(GpuFailed)),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => Some(Err(GpuFailed)),
        }
    }

    fn pixels(&self) -> Option<Vec<u8>> {
        let (row, padded) = (self.width as usize * 4, Readback::padded_row(self.width) as usize);
        let data = self.buffer.slice(..).get_mapped_range().ok()?;
        let mut pixels = Vec::with_capacity(row * self.height as usize);
        for y in 0..self.height as usize {
            pixels.extend_from_slice(data.get(y * padded..y * padded + row)?);
        }
        Some(pixels)
    }
}

struct GpuMesh {
    chunks: Vec<(wgpu::Buffer, u32)>,
}

/// One tile of the shown layer on the GPU, with a bind group for each way it is sampled.
struct GpuTile {
    rect: TileRect,
    texture: wgpu::Texture,
    cap_group: wgpu::BindGroup,
    flat_group: wgpu::BindGroup,
}

/// The layer whose tiles are uploaded.
struct GpuLayer {
    key: ImageKey,
    tiles: Vec<GpuTile>,
}

pub struct Renderer {
    /// The window's format, the scene's too, so its copy is exact.
    format: wgpu::TextureFormat,
    samples: u32,
    /// Where the window's scene is drawn, made anew when the view's size changes. The 3D view and
    /// the 2D layer view share it: a frame shows one or the other.
    target: Option<SceneTarget>,
    /// Copies the target into egui's pass.
    copy: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    background: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    line_buffer: Option<(wgpu::Buffer, u64)>,
    line_count: u32,
    /// The build plate, after the opaque scene: tested against its depth without writing any,
    /// so the grid lies on it and, from below, what stands on it shows through.
    plate: wgpu::RenderPipeline,
    plate_buffer: Option<(wgpu::Buffer, u64)>,
    plate_count: u32,
    sphere: wgpu::RenderPipeline,
    /// The unit sphere's vertices, and how many.
    sphere_mesh: (wgpu::Buffer, u32),
    sphere_buffer: Option<(wgpu::Buffer, u64)>,
    sphere_count: u32,
    /// The supports and their joints: what is opaque, then what the lens or a faded pillar makes
    /// see-through, blended. The blended pass writes depth: where they are almost opaque, a far
    /// support drawn after a near one must not show over it.
    support: wgpu::RenderPipeline,
    support_faded: wgpu::RenderPipeline,
    joint: wgpu::RenderPipeline,
    joint_faded: wgpu::RenderPipeline,
    joint_buffer: Option<(wgpu::Buffer, u64)>,
    joint_count: u32,
    /// Handles where the scene hides them, then where it doesn't.
    handle_hidden: wgpu::RenderPipeline,
    handle_visible: wgpu::RenderPipeline,
    handle_buffer: Option<(wgpu::Buffer, u64)>,
    handle_count: u32,
    /// Uploaded meshes by model id (a model's mesh never changes).
    meshes: HashMap<u64, GpuMesh>,
    /// One [`ModelInstance`] per model this frame, in `ViewFrame::models` order, then one per
    /// support [`Look`].
    model_instances: Option<(wgpu::Buffer, u64)>,
    /// The supports' solids, and the ones uploaded there: uploaded again only when they change.
    support_buffer: Option<(wgpu::Buffer, u64)>,
    supports_uploaded: Option<Arc<SupportMesh>>,
    layer_layout: wgpu::BindGroupLayout,
    /// The cap blends between texels; the 2D view shows each pixel as a square up close.
    cap_sampler: wgpu::Sampler,
    flat_sampler: wgpu::Sampler,
    cap: wgpu::RenderPipeline,
    flat: wgpu::RenderPipeline,
    layer: Option<GpuLayer>,
    /// This frame's cap quads (one per tile; none without a cap), and the 2D view's.
    cap_quads: Option<(wgpu::Buffer, u64)>,
    cap_count: u32,
    flat_quads: Option<(wgpu::Buffer, u64)>,
    /// The 2D view's own frame uniform, so it never shares one with the 3D view.
    flat_uniform: wgpu::Buffer,
    flat_bind_group: wgpu::BindGroup,
}

impl Renderer {
    /// Build the pipelines and store them where the paint callback finds them.
    pub fn install(rs: &egui_wgpu::RenderState) {
        let flags = rs.adapter.get_texture_format_features(rs.target_format).flags;
        let multisampled = flags.sample_count_supported(MSAA_SAMPLES) && flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
        let r = Renderer::new(&rs.device, rs.target_format, if multisampled { MSAA_SAMPLES } else { 1 });
        rs.renderer.write().callback_resources.insert(r);
    }

    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) -> Renderer {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport"),
            source: wgpu::ShaderSource::Wgsl(include_str!("viewport.wgsl").into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport_frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport_frame"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport_frame"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let flat_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer_view_frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let flat_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layer_view_frame"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: flat_uniform.as_entire_binding() }],
        });
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer_tile"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layer_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("layer"),
            bind_group_layouts: &[Some(&layout), Some(&layer_layout)],
            immediate_size: 0,
        });
        let sampler = |label: &str, mag: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: mag,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let cap_sampler = sampler("layer_cap", wgpu::FilterMode::Linear);
        let flat_sampler = sampler("layer_flat", wgpu::FilterMode::Nearest);
        let multisample = wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false };

        let pipeline = |label: &str,
                        layout: &wgpu::PipelineLayout,
                        vs: &str,
                        fs: &str,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        topology: wgpu::PrimitiveTopology,
                        depth_write: bool,
                        depth_compare: wgpu::CompareFunction,
                        blend: Option<wgpu::BlendState>,
                        bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
                    stencil: wgpu::StencilState::default(),
                    bias,
                }),
                multisample,
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let background = pipeline(
            "viewport_background",
            &pipeline_layout,
            "bg_vs",
            "bg_fs",
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Always,
            None,
            wgpu::DepthBiasState::default(),
        );
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let model_layouts = [
            Some(mesh_layout.clone()),
            Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4],
            }),
        ];
        let mesh = pipeline(
            "viewport_mesh",
            &pipeline_layout,
            "mesh_vs",
            "mesh_fs",
            &model_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            None,
            wgpu::DepthBiasState::default(),
        );
        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
        };
        let lines = pipeline(
            "viewport_lines",
            &pipeline_layout,
            "line_vs",
            "line_fs",
            &[Some(line_layout.clone())],
            wgpu::PrimitiveTopology::LineList,
            false,
            wgpu::CompareFunction::LessEqual,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            wgpu::DepthBiasState::default(),
        );
        let plate = pipeline(
            "viewport_plate",
            &pipeline_layout,
            "line_vs",
            "plate_fs",
            &[Some(line_layout)],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            // A raft or a model's foot lies at z = 0 too, triangulated differently: without a
            // bias toward the eye, rounding picks the winner per pixel and the veil from below
            // shows in triangles. The plate wins, so what stands on it is always veiled alike.
            wgpu::DepthBiasState { constant: -2, slope_scale: -1.0, clamp: 0.0 },
        );
        let sphere_layouts = [
            Some(mesh_layout.clone()),
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SphereInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4],
            }),
        ];
        let sphere = pipeline(
            "viewport_sphere",
            &pipeline_layout,
            "sphere_vs",
            "sphere_fs",
            &sphere_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            None,
            wgpu::DepthBiasState::default(),
        );
        let support = pipeline(
            "viewport_support",
            &pipeline_layout,
            "mesh_vs",
            "support_fs",
            &model_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            None,
            wgpu::DepthBiasState::default(),
        );
        let support_faded = pipeline(
            "viewport_support_faded",
            &pipeline_layout,
            "mesh_vs",
            "support_faded_fs",
            &model_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            wgpu::DepthBiasState::default(),
        );
        let joint = pipeline(
            "viewport_joint",
            &pipeline_layout,
            "sphere_vs",
            "joint_fs",
            &sphere_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            None,
            wgpu::DepthBiasState::default(),
        );
        let joint_faded = pipeline(
            "viewport_joint_faded",
            &pipeline_layout,
            "sphere_vs",
            "joint_faded_fs",
            &sphere_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            wgpu::DepthBiasState::default(),
        );
        // Hidden first: once the visible pass writes its depth, the far test would pass on it too.
        let handle_hidden = pipeline(
            "viewport_handle_hidden",
            &pipeline_layout,
            "sphere_vs",
            "handle_fs",
            &sphere_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Greater,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            wgpu::DepthBiasState::default(),
        );
        let handle_visible = pipeline(
            "viewport_handle_visible",
            &pipeline_layout,
            "sphere_vs",
            "handle_fs",
            &sphere_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::LessEqual,
            None,
            wgpu::DepthBiasState::default(),
        );
        let layer_layouts = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LayerVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2],
        })];
        let cap = pipeline(
            "layer_cap",
            &layer_pipeline_layout,
            "layer_vs",
            "cap_fs",
            &layer_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            None,
            wgpu::DepthBiasState::default(),
        );
        let flat = pipeline(
            "layer_flat",
            &layer_pipeline_layout,
            "layer_vs",
            "flat_fs",
            &layer_layouts,
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Always,
            None,
            wgpu::DepthBiasState::default(),
        );
        // Into egui's pass: one sample, no depth buffer.
        let copy = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene_copy"),
            layout: Some(&layer_pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("bg_vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("copy_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        // Smooth shading: on a unit sphere the normal is the position.
        let sphere_verts: Vec<MeshVertex> = unit_sphere(SPHERE_DETAIL).iter().flatten().map(|&p| MeshVertex { pos: p, normal: p }).collect();
        let sphere_mesh = (
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("viewport_sphere_mesh"),
                contents: bytemuck::cast_slice(&sphere_verts),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            sphere_verts.len() as u32,
        );
        Renderer {
            format,
            samples,
            target: None,
            copy,
            uniform,
            bind_group,
            background,
            mesh,
            lines,
            line_buffer: None,
            line_count: 0,
            plate,
            plate_buffer: None,
            plate_count: 0,
            sphere,
            sphere_mesh,
            sphere_buffer: None,
            sphere_count: 0,
            support,
            support_faded,
            joint,
            joint_faded,
            joint_buffer: None,
            joint_count: 0,
            handle_hidden,
            handle_visible,
            handle_buffer: None,
            handle_count: 0,
            meshes: HashMap::new(),
            model_instances: None,
            support_buffer: None,
            supports_uploaded: None,
            layer_layout,
            cap_sampler,
            flat_sampler,
            cap,
            flat,
            layer: None,
            cap_quads: None,
            cap_count: 0,
            flat_quads: None,
            flat_uniform,
            flat_bind_group,
        }
    }

    fn new_target(&self, device: &wgpu::Device, size: [u32; 2]) -> SceneTarget {
        let [width, height] = size;
        let texture = |label: &str, format: wgpu::TextureFormat, sample_count: u32, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let color = texture("scene", self.format, 1, attachment | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        let color_view = view(&color);
        let group = self.sampled(device, &color_view, &self.flat_sampler);
        SceneTarget {
            size,
            msaa_view: (self.samples > 1).then(|| view(&texture("scene_msaa", self.format, self.samples, attachment))),
            depth_view: view(&texture("scene_depth", DEPTH_FORMAT, self.samples, attachment)),
            color,
            color_view,
            group,
        }
    }

    /// Draw the window's scene with `paint`, for [`Renderer::copy_scene`] to put `at` its place.
    fn draw_scene(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        at: &ViewportInPixels,
        paint: impl FnOnce(&Renderer, &mut wgpu::RenderPass<'static>),
    ) {
        let size = [at.width_px, at.height_px].map(|n| u32::try_from(n).unwrap_or(0));
        // Nothing to see: egui-wgpu doesn't call the paint callback either.
        if size.contains(&0) {
            return;
        }
        let target = self.target.take().filter(|t| t.size == size).unwrap_or_else(|| self.new_target(device, size));
        paint(self, &mut target.begin(encoder));
        self.target = Some(target);
    }

    /// Copy the scene into egui's pass, pixel for pixel: the viewport there is the target's size.
    fn copy_scene(&self, pass: &mut wgpu::RenderPass<'static>) {
        let Some(target) = &self.target else { return };
        pass.set_pipeline(&self.copy);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_bind_group(1, &target.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Upload `image`'s tiles and mipmaps unless they are there; textures of the same sizes are
    /// written again rather than made anew, as the slider steps through a job.
    fn upload_layer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: &LayerImage) {
        if self.layer.as_ref().is_some_and(|l| l.key == image.key) {
            return;
        }
        let same_shape = self.layer.as_ref().is_some_and(|l| {
            l.tiles.len() == image.tiles.len()
                && l.tiles.iter().zip(&image.tiles).all(|(g, t)| g.rect == t.rect && g.texture.mip_level_count() as usize == t.mips.len() + 1)
        });
        if !same_shape {
            let tiles = image.tiles.iter().map(|t| self.new_tile(device, t.rect, t.mips.len() as u32 + 1)).collect();
            self.layer = Some(GpuLayer { key: image.key, tiles });
        }
        let Some(layer) = &mut self.layer else { return };
        layer.key = image.key;
        let stride = image.plate.width;
        for (gpu, tile) in layer.tiles.iter().zip(&image.tiles) {
            let r = tile.rect;
            let start = r.y as usize * stride as usize + r.x as usize;
            let Some(first) = image.pixels.get(start..) else { continue };
            write_level(queue, &gpu.texture, 0, first, stride, r.width, r.height);
            for (level, (w, h, data)) in tile.mips.iter().enumerate() {
                write_level(queue, &gpu.texture, level as u32 + 1, data, *w, *w, *h);
            }
        }
    }

    fn new_tile(&self, device: &wgpu::Device, rect: TileRect, levels: u32) -> GpuTile {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("layer_tile"),
            size: wgpu::Extent3d { width: rect.width.max(1), height: rect.height.max(1), depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = |sampler: &wgpu::Sampler| self.sampled(device, &view, sampler);
        GpuTile { rect, cap_group: group(&self.cap_sampler), flat_group: group(&self.flat_sampler), texture }
    }

    fn sampled(&self, device: &wgpu::Device, view: &wgpu::TextureView, sampler: &wgpu::Sampler) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sampled"),
            layout: &self.layer_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    }

    fn prepare_layer_view(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &LayerFrame) {
        let u = FrameUniform {
            view_proj: f.view_proj,
            light: [0.0, 0.0, 1.0, if self.format.is_srgb() { 1.0 } else { 0.0 }],
            back: [0.0, 0.0, 1.0, 0.0],
            grid: [0.0; 4],
            bg_top: f.bg_top,
            bg_bottom: f.bg_bottom,
            clip: [0.0, 0.0, 0.0, if f.dim { 1.0 } else { 0.0 }],
            cap: [0.0; 4],
            edge: f.grid,
            overhang: [0.0; 4],
            lens: [0.0; 4],
        };
        queue.write_buffer(&self.flat_uniform, 0, bytemuck::bytes_of(&u));
        self.upload_layer(device, queue, &f.image);
        let (kx, ky) = f.image.plate.pitch();
        let verts = layer_quads(&f.image, |px, py| [(px * kx) as f32, (py * ky) as f32, 0.0]);
        write_growing(device, queue, &mut self.flat_quads, "layer_flat_quads", bytemuck::cast_slice(&verts));
    }

    fn paint_layer_view(&self, pass: &mut wgpu::RenderPass<'static>) {
        pass.set_bind_group(0, &self.flat_bind_group, &[]);
        pass.set_pipeline(&self.background);
        pass.draw(0..3, 0..1);
        let (Some(layer), Some((quads, _))) = (&self.layer, &self.flat_quads) else { return };
        pass.set_pipeline(&self.flat);
        pass.set_vertex_buffer(0, quads.slice(..));
        for (i, tile) in layer.tiles.iter().enumerate() {
            let first = i as u32 * 6;
            pass.set_bind_group(1, &tile.flat_group, &[]);
            pass.draw(first..first + 6, 0..1);
        }
    }

    /// `origin`: the scene's top-left corner in the window, pixels.
    fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &ViewFrame, origin: [f32; 2]) {
        let v4 = |v: Vec3, w: f32| [v.x as f32, v.y as f32, v.z as f32, w];
        let u = FrameUniform {
            view_proj: f.view_proj,
            light: v4(f.light, if self.format.is_srgb() { 1.0 } else { 0.0 }),
            back: v4(f.back, 0.0),
            grid: [f.grid_center.x as f32, f.grid_center.y as f32, f.grid_radius as f32, 0.0],
            bg_top: f.bg_top,
            bg_bottom: f.bg_bottom,
            clip: match f.clip {
                Some(c) => [c.below, c.above, 1.0, f32::from(u8::from(f.cap.as_ref().is_some_and(|c| c.dim)))],
                None => [0.0; 4],
            },
            cap: f.cap.as_ref().map_or([0.0; 4], |c| c.color),
            edge: f.cap.as_ref().map_or([0.0; 4], |c| c.edge),
            overhang: f.overhang,
            lens: f.lens.map_or([0.0; 4], |l| [l.center[0] - origin[0], l.center[1] - origin[1], l.radius, l.alpha]),
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.cap_count = 0;
        if let Some(cap) = &f.cap {
            self.upload_layer(device, queue, &cap.image);
            let plate = cap.image.plate;
            let verts = layer_quads(&cap.image, |px, py| {
                let (x, y) = plate.to_plate(px, py);
                [x as f32, y as f32, cap.z]
            });
            write_growing(device, queue, &mut self.cap_quads, "layer_cap_quads", bytemuck::cast_slice(&verts));
            self.cap_count = cap.image.tiles.len() as u32;
        }

        self.meshes.retain(|id, _| f.models.iter().any(|m| m.id == *id));
        for m in &f.models {
            self.meshes.entry(m.id).or_insert_with(|| upload_mesh(device, &m.mesh));
        }
        let mut instances: Vec<ModelInstance> = f.models.iter().map(ModelInstance::new).collect();
        // Per look, its tips then its pillars: the alpha is how opaque they are.
        instances.extend(f.support_colors.map(|[r, g, b, _]| ModelInstance::placed(&Affine3::IDENTITY, [r, g, b, 1.0])));
        instances.extend(f.support_colors.map(|[r, g, b, _]| ModelInstance::placed(&Affine3::IDENTITY, [r, g, b, f.pillar_alpha])));
        write_growing(device, queue, &mut self.model_instances, "viewport_model_instances", bytemuck::cast_slice(&instances));

        let fresh = match (&f.supports, &self.supports_uploaded) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (a, b) => a.is_some() != b.is_some(),
        };
        if fresh {
            let verts: Vec<MeshVertex> =
                f.supports.iter().flat_map(|m| m.vertices.iter()).map(|v| MeshVertex { pos: v.pos, normal: v.normal }).collect();
            write_growing(device, queue, &mut self.support_buffer, "viewport_supports", bytemuck::cast_slice(&verts));
            self.supports_uploaded = f.supports.clone();
        }

        let verts: Vec<LineVertex> = f
            .lines
            .iter()
            .flat_map(|l| [LineVertex { pos: l.a.to_f32(), color: l.color }, LineVertex { pos: l.b.to_f32(), color: l.color }])
            .collect();
        write_growing(device, queue, &mut self.line_buffer, "viewport_lines", bytemuck::cast_slice(&verts));
        self.line_count = verts.len() as u32;

        let verts: Vec<LineVertex> = f
            .plate
            .iter()
            .flat_map(|p| {
                let plate = p.surface.plate.into_iter().map(|t| (t, p.color));
                plate.chain(p.surface.arrow.into_iter().map(|t| (t, p.arrow)))
            })
            .flat_map(|(t, color)| t.map(|v| LineVertex { pos: v.to_f32(), color }))
            .collect();
        write_growing(device, queue, &mut self.plate_buffer, "viewport_plate", bytemuck::cast_slice(&verts));
        self.plate_count = verts.len() as u32;

        let instances = sphere_instances(&f.spheres, None);
        write_growing(device, queue, &mut self.sphere_buffer, "viewport_spheres", bytemuck::cast_slice(&instances));
        self.sphere_count = instances.len() as u32;
        let instances = sphere_instances(&f.joints, None);
        write_growing(device, queue, &mut self.joint_buffer, "viewport_joints", bytemuck::cast_slice(&instances));
        self.joint_count = instances.len() as u32;
        // The visible pass draws without blending, so the alpha only fades the hidden one.
        let instances = sphere_instances(&f.handles, Some(HIDDEN_HANDLE_ALPHA));
        write_growing(device, queue, &mut self.handle_buffer, "viewport_handles", bytemuck::cast_slice(&instances));
        self.handle_count = instances.len() as u32;
    }

    fn paint(&self, pass: &mut wgpu::RenderPass<'static>, f: &ViewFrame) {
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_pipeline(&self.background);
        pass.draw(0..3, 0..1);
        if let Some((instances, _)) = &self.model_instances {
            pass.set_pipeline(&self.mesh);
            for (i, m) in f.models.iter().enumerate().filter(|(_, m)| !f.hidden.contains(&m.id)) {
                let Some(gpu) = self.meshes.get(&m.id) else { continue };
                let at = i as u64 * INSTANCE_STRIDE;
                pass.set_vertex_buffer(1, instances.slice(at..at + INSTANCE_STRIDE));
                for (buffer, count) in &gpu.chunks {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
            self.draw_supports(pass, f, &self.support);
        }
        if let (Some(layer), Some((quads, _))) = (&self.layer, &self.cap_quads)
            && self.cap_count > 0
        {
            pass.set_pipeline(&self.cap);
            pass.set_vertex_buffer(0, quads.slice(..));
            for (i, tile) in layer.tiles.iter().enumerate().take(self.cap_count as usize) {
                let first = i as u32 * 6;
                pass.set_bind_group(1, &tile.cap_group, &[]);
                pass.draw(first..first + 6, 0..1);
            }
        }
        if let Some((buffer, _)) = &self.sphere_buffer
            && self.sphere_count > 0
        {
            pass.set_pipeline(&self.sphere);
            pass.set_vertex_buffer(0, self.sphere_mesh.0.slice(..));
            pass.set_vertex_buffer(1, buffer.slice(..));
            pass.draw(0..self.sphere_mesh.1, 0..self.sphere_count);
        }
        self.draw_joints(pass, &self.joint);
        if let Some((buffer, _)) = &self.plate_buffer
            && self.plate_count > 0
        {
            pass.set_pipeline(&self.plate);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..self.plate_count, 0..1);
        }
        if let Some((buffer, _)) = &self.line_buffer
            && self.line_count > 0
        {
            pass.set_pipeline(&self.lines);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..self.line_count, 0..1);
        }
        // See-through after everything opaque, the grid too, so what they stand in front of shows.
        if f.lens.is_some() || f.pillar_alpha < 1.0 {
            self.draw_supports(pass, f, &self.support_faded);
            self.draw_joints(pass, &self.joint_faded);
        }
        if let Some((buffer, _)) = &self.handle_buffer
            && self.handle_count > 0
        {
            for pipeline in [&self.handle_hidden, &self.handle_visible] {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, self.sphere_mesh.0.slice(..));
                pass.set_vertex_buffer(1, buffer.slice(..));
                pass.draw(0..self.sphere_mesh.1, 0..self.handle_count);
            }
        }
    }
}

impl Renderer {
    /// The supports' solids, each look in its colour, with `pipeline`.
    fn draw_supports(&self, pass: &mut wgpu::RenderPass<'static>, f: &ViewFrame, pipeline: &wgpu::RenderPipeline) {
        let (Some((instances, _)), Some(mesh), Some((buffer, _))) = (&self.model_instances, &self.supports_uploaded, &self.support_buffer) else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        // Per look, its tips then its pillars: neighbouring runs of one colour go in one draw.
        let mut draws: Vec<(std::ops::Range<u32>, usize)> = Vec::new();
        for run in mesh.runs.iter().filter(|r| r.shown(&f.supports_hidden)) {
            let instance = if run.tip { run.look.index() } else { Look::ALL.len() + run.look.index() };
            match draws.last_mut() {
                Some((range, i)) if *i == instance && range.end == run.range.start => range.end = run.range.end,
                _ => draws.push((run.range.clone(), instance)),
            }
        }
        for (range, instance) in draws {
            let at = (f.models.len() + instance) as u64 * INSTANCE_STRIDE;
            pass.set_vertex_buffer(1, instances.slice(at..at + INSTANCE_STRIDE));
            pass.draw(range, 0..1);
        }
    }

    /// The supports' round joints with `pipeline`.
    fn draw_joints(&self, pass: &mut wgpu::RenderPass<'static>, pipeline: &wgpu::RenderPipeline) {
        let Some((buffer, _)) = &self.joint_buffer else { return };
        if self.joint_count == 0 {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.sphere_mesh.0.slice(..));
        pass.set_vertex_buffer(1, buffer.slice(..));
        pass.draw(0..self.sphere_mesh.1, 0..self.joint_count);
    }
}

/// Two triangles per tile of `image`, each corner placed by `at` from its image pixel position.
fn layer_quads(image: &LayerImage, at: impl Fn(f64, f64) -> [f32; 3]) -> Vec<LayerVertex> {
    image
        .tiles
        .iter()
        .flat_map(|t| {
            let r = t.rect;
            let (x0, y0) = (f64::from(r.x), f64::from(r.y));
            let (x1, y1) = (x0 + f64::from(r.width), y0 + f64::from(r.height));
            let corner = |x: f64, y: f64, u: f32, v: f32| LayerVertex { pos: at(x, y), uv: [u, v], px: [x as f32, y as f32] };
            let (a, b, c, d) = (corner(x0, y0, 0.0, 0.0), corner(x1, y0, 1.0, 0.0), corner(x1, y1, 1.0, 1.0), corner(x0, y1, 0.0, 1.0));
            [a, b, c, a, c, d]
        })
        .collect()
}

/// Write one mip `level` of `texture`, `width × height` texels read from `data` in rows of
/// `stride` bytes.
fn write_level(queue: &wgpu::Queue, texture: &wgpu::Texture, level: u32, data: &[u8], stride: u32, width: u32, height: u32) {
    if width == 0 || height == 0 {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
}

/// The drawable spheres as instances, their alpha replaced by `alpha` if given.
fn sphere_instances(spheres: &[Sphere], alpha: Option<f32>) -> Vec<SphereInstance> {
    spheres
        .iter()
        .filter(|s| s.center.is_finite() && s.radius.is_finite() && s.radius > 0.0)
        .map(|s| {
            let [x, y, z] = s.center.to_f32();
            let [r, g, b, a] = s.color;
            SphereInstance { center_radius: [x, y, z, s.radius], color: [r, g, b, alpha.unwrap_or(a)] }
        })
        .collect()
}

/// Write `bytes` to a per-frame vertex buffer, replacing it with a bigger one when they don't fit.
fn write_growing(device: &wgpu::Device, queue: &wgpu::Queue, slot: &mut Option<(wgpu::Buffer, u64)>, label: &str, bytes: &[u8]) {
    let needed = bytes.len() as u64;
    if slot.as_ref().is_none_or(|(_, cap)| *cap < needed) {
        let cap = needed.next_power_of_two().max(4096);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: cap,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *slot = Some((buffer, cap));
    }
    if let Some((buffer, _)) = slot
        && needed > 0
    {
        queue.write_buffer(buffer, 0, bytes);
    }
}

/// Flat-shaded vertices (each corner carries its face's normal), split into buffers under
/// [`MAX_CHUNK_BYTES`] and the device's own limit.
fn upload_mesh(device: &wgpu::Device, mesh: &Mesh) -> GpuMesh {
    let per_triangle = 3 * std::mem::size_of::<MeshVertex>() as u64;
    let limit = MAX_CHUNK_BYTES.min(device.limits().max_buffer_size);
    let tris_per_chunk = (limit / per_triangle).max(1) as usize;
    let chunks = mesh
        .triangles
        .chunks(tris_per_chunk)
        .map(|chunk| {
            let verts: Vec<MeshVertex> = chunk
                .iter()
                .flat_map(|t| {
                    let n = Mesh::face_normal(t).unwrap_or(Vec3::Z).to_f32();
                    t.map(|pos| MeshVertex { pos, normal: n })
                })
                .collect();
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("viewport_mesh"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, verts.len() as u32)
        })
        .collect();
    GpuMesh { chunks }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// Native wgpu's futures are done when first polled.
    fn ready<T>(f: impl Future<Output = T>) -> T {
        match std::pin::pin!(f).poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Ready(t) => t,
            std::task::Poll::Pending => panic!("the GPU request is not ready"),
        }
    }

    /// A GPU, or a software one (Mesa's lavapipe, as on CI).
    fn gpu() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::default();
        let adapter = ready(instance.request_adapter(&Default::default())).expect("a GPU or a software Vulkan driver");
        ready(adapter.request_device(&Default::default())).unwrap()
    }

    /// A ball and two joints, seen from the front, 20 mm across the view's height.
    fn frame(lens: Option<Lens>) -> ViewFrame {
        let ball = |x: f64, y: f64, color| Sphere { center: Vec3::new(x, y, 0.0), radius: 4.0, color };
        ViewFrame {
            view_proj: [[0.1, 0.0, 0.0, 0.0], [0.0, 0.1, 0.0, 0.0], [0.0, 0.0, -0.05, 0.0], [0.0, 0.0, 0.5, 1.0]],
            light: Vec3::Z,
            back: Vec3::Z,
            bg_top: [0.1, 0.2, 0.4, 1.0],
            bg_bottom: [0.02, 0.03, 0.05, 1.0],
            grid_center: Vec3::ZERO,
            grid_radius: 0.0,
            lines: Vec::new(),
            plate: None,
            spheres: vec![ball(-5.0, 5.0, [0.8, 0.1, 0.1, 1.0])],
            joints: vec![ball(4.0, -4.0, [0.1, 0.8, 0.1, 1.0]), ball(-4.0, -5.0, [0.1, 0.8, 0.1, 1.0])],
            handles: Vec::new(),
            models: Vec::new(),
            hidden: BTreeSet::new(),
            supports_hidden: BTreeSet::new(),
            supports: None,
            support_colors: [[0.0; 4]; 3],
            pillar_alpha: 1.0,
            lens,
            overhang: [0.0; 4],
            clip: None,
            cap: None,
        }
    }

    /// The window has no depth buffer and one sample per pixel, as eframe's always is in the
    /// browser. The scene lands there pixel for pixel, where the view is and nowhere else, and the
    /// lens where the window's pointer is.
    #[test]
    fn the_window_shows_the_scene_as_drawn_off_screen() {
        let (device, queue) = gpu();
        let (window, size, corner) = ([160u32, 120u32], [96u32, 64u32], [40u32, 30u32]);
        for samples in [MSAA_SAMPLES, 1] {
            let offscreen = |lens| {
                let mut r = Renderer::new(&device, FORMAT, samples);
                let f = frame(lens);
                r.prepare(&device, &queue, &f, [0.0; 2]);
                let target = r.new_target(&device, size);
                let mut encoder = device.create_command_encoder(&Default::default());
                r.paint(&mut target.begin(&mut encoder), &f);
                Readback::start(&device, &queue, encoder, &target.color).take().unwrap().unwrap()
            };
            let lens = |at: [f32; 2]| Lens { center: at, radius: 14.0, alpha: 0.0 };
            // On the right joint, 4 mm right of and below the middle.
            let (x, y) = (67.0, 45.0);
            let expected = offscreen(Some(lens([x, y])));
            assert_ne!(expected, offscreen(None), "the lens shows");

            let mut egui = egui_wgpu::Renderer::new(&device, FORMAT, Default::default());
            egui.callback_resources.insert(Renderer::new(&device, FORMAT, samples));
            // Two pixels per point: the view is placed in pixels.
            let rect = egui::Rect::from_min_size(egui::pos2(20.0, 15.0), egui::vec2(48.0, 32.0));
            let frame = frame(Some(lens([corner[0] as f32 + x, corner[1] as f32 + y])));
            let callback = egui_wgpu::Callback::new_paint_callback(rect, ViewportCallback { rect, frame });
            let jobs = [egui::ClippedPrimitive { clip_rect: rect, primitive: egui::epaint::Primitive::Callback(callback) }];
            let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: window, pixels_per_point: 2.0 };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: window[0], height: window[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            egui.update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
            let view = texture.create_view(&Default::default());
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            egui.render(&mut pass, &jobs, &screen);
            drop(pass);
            let shown = Readback::start(&device, &queue, encoder, &texture).take().unwrap().unwrap();
            let expected = expected.as_chunks::<4>().0;
            for (i, pixel) in shown.as_chunks::<4>().0.iter().enumerate() {
                let (px, py) = (i as u32 % window[0], i as u32 / window[0]);
                let inside = (corner[0]..corner[0] + size[0]).contains(&px) && (corner[1]..corner[1] + size[1]).contains(&py);
                let want = if inside { expected[((py - corner[1]) * size[0] + px - corner[0]) as usize] } else { [255; 4] };
                assert_eq!(*pixel, want, "at {px}, {py} with {samples} samples");
            }
        }
    }
}
