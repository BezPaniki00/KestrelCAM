//! Comprehensive multi-part, multi-tool, V-Carve, and special-bit hardware audit suite
//! with deterministic offscreen Vulkan 3D PNG screenshot rendering.
//!
//! Screenshots are written strictly to `OPENMILL_AUDIT_OUT_DIR` (default:
//! `target/audit/tool-suite-2026-12`) so binaries stay local and out of git.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use eframe::wgpu;
use nalgebra::{Point3, Vector3};

use openmill_core::geometry2d::Region2;
use openmill_core::kinematics::default_machines::default_trunnion_config;
use openmill_core::strategies::drilling::Hole;
use openmill_core::surface::contact::BottomProfile;
use openmill_core::{
    analyze_relief_tool_residual, curved_substrate_uv_patch,
    drape_heightfield_onto_curved_surface, import_stl, map_toolpath_uv, save_rgba_png,
    tool_tip_z_on_heightfield, Coolant, CurvedSubstrateKind, CycleType, DiamondDragEngrave,
    DiamondDragParams, Drilling5Axis, DrillingParams, FlatBottomParams, FlatClearingParams,
    Heightfield, InlayPart, Job, MachineConfig, MoveType, Operation, OutlineSurfaceProjection,
    OutlineVCarve, OutlineVCarveParams, Pocket2D, Pocket2DParams, Profile2D, Profile2DParams,
    Profile2DSource, ProfileSide, ProjectedVCarve, ProjectedVCarveParams, RasterImage,
    ReliefFinishing, ReliefFinishingParams, ReliefRoughing, ReliefRoughingParams,
    ReliefRoughingPattern, StockDef, StockShape, TabConfig, ThreadDirection, ThreadMilling,
    ThreadMillingParams, Tool, ToolShape, Toolpath, ToolpathStrategy, UvMapParams, VCarveInlay,
    VCarveInlayParams, WorkpieceModel,
};

use crate::viewport::OrbitCamera;
use crate::voxel::{VoxelUniforms, VoxelVolume};

const RENDER_W: u32 = 1280;
const RENDER_H: u32 = 720;

const ALL_POSTS: [&str; 7] = [
    "LinuxCNC", "GRBL", "FluidNC", "Fanuc", "Mach3", "Mach4", "Centroid",
];

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    struct Wake(std::thread::Thread);
    impl std::task::Wake for Wake {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(std::sync::Arc::new(Wake(std::thread::current())));
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => {
                std::thread::park_timeout(std::time::Duration::from_millis(5))
            }
        }
    }
}

fn out_dir() -> PathBuf {
    let dir = std::env::var_os("OPENMILL_AUDIT_OUT_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../target/audit/tool-suite-2026-12"));
    std::fs::create_dir_all(&dir).expect("create audit output dir");
    dir
}

fn create_gpu() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required for hardware audit");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
            .expect("request GPU device");
    device.on_uncaptured_error(Box::new(|err| {
        panic!("wgpu uncaptured error: {err}");
    }));
    (device, queue)
}

fn audit_machine() -> MachineConfig {
    let mut m = default_trunnion_config();
    m.travel_limits.x = (-300.0, 300.0);
    m.travel_limits.y = (-300.0, 300.0);
    m.travel_limits.z = (-250.0, 150.0);
    m.pivot_offset = Vector3::zeros();
    m
}

fn mk_tool(id: u32, name: &str, shape: ToolShape, shank: f64) -> Tool {
    let flute = shape.flute_length();
    Tool {
        id,
        name: name.into(),
        shape,
        overall_length: flute + 30.0,
        shank_diameter: shank,
        holder: None,
        flutes: 2,
        presets: Vec::new(),
        default_preset: None,
        tool_change_gcode: None,
        library: None,
    }
}

fn zero_uniforms(stock_min: [f32; 3], stock_max: [f32; 3]) -> VoxelUniforms {
    VoxelUniforms {
        stock_min: [stock_min[0], stock_min[1], stock_min[2], 0.0],
        stock_max: [stock_max[0], stock_max[1], stock_max[2], 0.0],
        tool_start: [0.0; 4],
        tool_end: [0.0; 4],
        tool_axis_start: [0.0, 0.0, 1.0, 0.0],
        tool_axis_end: [0.0, 0.0, 1.0, 0.0],
        tool_params: [0.0; 4],
        op_info: [0.0; 4],
        dispatch_origin: [0; 4],
        sdf_min: [0.0; 4],
        sdf_max: [0.0; 4],
        form_knots: [[0.0; 4]; 8],
    }
}

// ── Offscreen Vulkan 3D Renderer ────────────────────────────────────────────

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct ViewUniforms {
    view_proj: [[f32; 4]; 4],
    light_dir: [f32; 4],
    camera_pos: [f32; 4],
    viewport: [f32; 4],
}

#[derive(Clone, Copy)]
struct RenderOptions {
    material_kind: f32, // 0=oak, 1=pine, 2=alu, 3=steel, 4=brass, 5=hdpe, 6=wax
    op_colors: bool,
    use_v_surface: bool,
    azimuth: f32,
    elevation: f32,
    zoom: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            material_kind: 0.0,
            op_colors: false,
            use_v_surface: false,
            azimuth: -1.05,
            elevation: 0.85,
            zoom: 0.96,
        }
    }
}

struct OffscreenVoxelRenderer {
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    view_bgl: wgpu::BindGroupLayout,
    view_buf: wgpu::Buffer,
    view_bg: wgpu::BindGroup,
    width: u32,
    height: u32,
}

impl OffscreenVoxelRenderer {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        assert_eq!(width % 64, 0, "render width must be a multiple of 64");
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("audit_color_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("audit_depth_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let view_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("audit_view_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let view_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("audit_view_buf"),
            size: std::mem::size_of::<ViewUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("audit_view_bg"),
            layout: &view_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buf.as_entire_binding(),
            }],
        });
        Self {
            color_tex,
            color_view,
            depth_view,
            view_bgl,
            view_buf,
            view_bg,
            width,
            height,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_to_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        volume: &VoxelVolume,
        stock_min: [f32; 3],
        stock_max: [f32; 3],
        opts: RenderOptions,
        path: &Path,
    ) {
        let mut cam = OrbitCamera::default();
        cam.focus_on_aabb(stock_min, stock_max);
        cam.azimuth = opts.azimuth;
        cam.elevation = opts.elevation;
        cam.distance *= opts.zoom;
        let aspect = self.width as f32 / self.height as f32;
        let eye = cam.eye();
        let lnorm = (0.42_f32 * 0.42 + 0.55 * 0.55 + 0.72 * 0.72).sqrt();
        let vu = ViewUniforms {
            view_proj: cam.view_proj(aspect),
            light_dir: [0.42 / lnorm, 0.55 / lnorm, 0.72 / lnorm, opts.material_kind],
            camera_pos: [eye[0], eye[1], eye[2], 1.0],
            viewport: [self.width as f32, self.height as f32, 0.0, 0.0],
        };
        queue.write_buffer(&self.view_buf, 0, bytemuck::bytes_of(&vu));

        let mut u = zero_uniforms(stock_min, stock_max);
        if opts.use_v_surface && volume.v_samples > 0 && !opts.op_colors {
            u.stock_min[3] = 1.0;
            u.dispatch_origin[3] = volume.v_samples;
        }
        u.op_info[3] = if opts.op_colors { 1.0 } else { 0.0 };
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&u));

        let render_bg = volume.bind(device, false);
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("audit_render_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.055,
                            g: 0.068,
                            b: 0.092,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &render_bg, &[]);
            pass.set_bind_group(1, &self.view_bg, &[]);
            pass.set_pipeline(&volume.shadow_pipeline);
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&volume.render_pipeline);
            pass.draw(0..36, 0..1);
        }

        let bpr = self.width * 4;
        let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("audit_png_readback"),
            size: (bpr * self.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &self.color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &read_buf,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        read_buf
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let data = read_buf.slice(..).get_mapped_range();
        save_rgba_png(path, self.width, self.height, &data).expect("save audit PNG");
        drop(data);
        read_buf.unmap();
    }
}

fn read_tags(device: &wgpu::Device, queue: &wgpu::Queue, volume: &VoxelVolume) -> Vec<u32> {
    let [nx, ny, nz] = volume.resolution;
    assert_eq!(nx % 64, 0, "nx must be a multiple of 64");
    let bpr = nx * 4;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("audit_tag_readback"),
        size: (bpr * ny * nz) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::ImageCopyTexture {
            texture: &volume.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::ImageCopyBuffer {
            buffer: &buf,
            layout: wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(ny),
            },
        },
        wgpu::Extent3d {
            width: nx,
            height: ny,
            depth_or_array_layers: nz,
        },
    );
    queue.submit(Some(enc.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::Maintain::Wait);
    rx.recv().unwrap().unwrap();
    let data = buf.slice(..).get_mapped_range();
    let out: Vec<u32> = data
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    drop(data);
    buf.unmap();
    out
}

fn write_tags(queue: &wgpu::Queue, volume: &VoxelVolume, tags: &[u32]) {
    let [nx, ny, nz] = volume.resolution;
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &volume.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(tags),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(nx * 4),
            rows_per_image: Some(ny),
        },
        wgpu::Extent3d {
            width: nx,
            height: ny,
            depth_or_array_layers: nz,
        },
    );
    queue.submit([]);
}

fn slice_front_y_to_air(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    volume: &VoxelVolume,
    y_cut: u32,
) -> Vec<u32> {
    let [nx, ny, nz] = volume.resolution;
    let orig = read_tags(device, queue, volume);
    let mut sliced = orig.clone();
    for z in 0..nz {
        for y in 0..y_cut.min(ny) {
            let base = ((z * ny + y) * nx) as usize;
            for x in 0..nx as usize {
                sliced[base + x] = 1;
            }
        }
    }
    write_tags(queue, volume, &sliced);
    orig
}

fn count_removed(tags: &[u32]) -> usize {
    tags.iter().filter(|&&v| v >= 2).count()
}

fn count_tag(tags: &[u32], op_id: u32) -> usize {
    let want = op_id + 2;
    tags.iter().filter(|&&v| v == want).count()
}

fn count_reverted(prev: &[u32], next: &[u32]) -> usize {
    prev.iter()
        .zip(next.iter())
        .filter(|&(&a, &b)| a >= 2 && b == 0)
        .count()
}

#[allow(clippy::too_many_arguments)]
fn carve_tp(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    volume: &VoxelVolume,
    compute_bg: &wgpu::BindGroup,
    stock_min: [f32; 3],
    stock_max: [f32; 3],
    tp: &Toolpath,
    tool: &Tool,
    op_id: u32,
    use_v_surface: bool,
) -> usize {
    let mut dispatches = 0usize;
    let mut batch_encoder = device.create_command_encoder(&Default::default());
    let mut in_batch = 0usize;
    for w in tp.points.windows(2) {
        if !w[1].move_type.is_cutting() {
            continue;
        }
        let s = w[0].position;
        let e = w[1].position;
        let ax = w[0].orientation.into_inner();
        let ae = w[1].orientation.into_inner();
        let mut u = zero_uniforms(stock_min, stock_max);
        u.tool_start = [s.x as f32, s.y as f32, s.z as f32, 0.0];
        u.tool_end = [e.x as f32, e.y as f32, e.z as f32, 0.0];
        u.tool_axis_start = [ax.x as f32, ax.y as f32, ax.z as f32, 0.0];
        u.tool_axis_end = [ae.x as f32, ae.y as f32, ae.z as f32, 0.0];
        u.set_cutter(&tool.shape, op_id);
        if use_v_surface && volume.v_samples > 0 && u.supports_v_surface() {
            u.dispatch_origin[3] = volume.v_samples;
        }
        let Some([sx, sy, sz]) = u.swept_region(volume.resolution) else {
            continue;
        };
        if sx == 0 || sy == 0 || sz == 0 {
            continue;
        }
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&u));
        {
            let mut pass = batch_encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&volume.compute_pipeline);
            pass.set_bind_group(0, compute_bg, &[]);
            pass.dispatch_workgroups(sx.div_ceil(4), sy.div_ceil(4), sz.div_ceil(4));
        }
        queue.submit(Some(batch_encoder.finish()));
        batch_encoder = device.create_command_encoder(&Default::default());
        in_batch += 1;
        dispatches += 1;
        if in_batch % 512 == 0 {
            device.poll(wgpu::Maintain::Poll);
        }
    }
    let _ = batch_encoder;
    device.poll(wgpu::Maintain::Wait);
    dispatches
}

fn tp_stats(tp: &Toolpath) -> (usize, usize, f64, f64) {
    let mut retracts = 0usize;
    let mut cuts = 0usize;
    let mut rapid_mm = 0.0_f64;
    let mut cut_mm = 0.0_f64;
    for w in tp.points.windows(2) {
        let d = (w[1].position - w[0].position).norm();
        if w[1].move_type == MoveType::Rapid || w[1].move_type == MoveType::Retract {
            rapid_mm += d;
            if w[0].move_type.is_cutting() {
                retracts += 1;
            }
        } else {
            cut_mm += d;
            cuts += 1;
        }
    }
    (retracts, cuts, rapid_mm, cut_mm)
}

fn count_gouges_on_hf(hf: &Heightfield, tool: &Tool, tp: &Toolpath, stock: f64) -> usize {
    let prof = BottomProfile::from_tool(tool).unwrap();
    let mut gouges = 0usize;
    for pt in &tp.points {
        if pt.move_type == MoveType::Linear {
            if let Some(min_z) = tool_tip_z_on_heightfield(hf, prof, pt.position.x, pt.position.y, stock) {
                if pt.position.z < min_z - 1e-4 {
                    gouges += 1;
                }
            }
        }
    }
    gouges
}

/// Crop a high-resolution `Heightfield` directly from a `WorkpieceModel` over `[x0..x1, y0..y1]`.
fn crop_heightfield_from_model(
    model: &WorkpieceModel,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    pixel_size_mm: f64,
) -> Heightfield {
    let cols = (((x1 - x0) / pixel_size_mm).floor() as usize + 1).max(2);
    let rows = (((y1 - y0) / pixel_size_mm).floor() as usize + 1).max(2);
    let zmin = model.aabb.mins.z as f64;
    let mut z = vec![zmin; cols * rows];

    let verts = model.mesh.vertices();
    for tri in model.mesh.indices() {
        let a = verts[tri[0] as usize];
        let b = verts[tri[1] as usize];
        let c = verts[tri[2] as usize];
        let tmin_x = a.x.min(b.x).min(c.x) as f64;
        let tmax_x = a.x.max(b.x).max(c.x) as f64;
        let tmin_y = a.y.min(b.y).min(c.y) as f64;
        let tmax_y = a.y.max(b.y).max(c.y) as f64;
        if tmax_x < x0 || tmin_x > x1 || tmax_y < y0 || tmin_y > y1 {
            continue;
        }
        let c0 = ((tmin_x - x0) / pixel_size_mm).floor().max(0.0) as isize;
        let c1 = ((tmax_x - x0) / pixel_size_mm).ceil().min((cols - 1) as f64) as isize;
        let r0 = ((tmin_y - y0) / pixel_size_mm).floor().max(0.0) as isize;
        let r1 = ((tmax_y - y0) / pixel_size_mm).ceil().min((rows - 1) as f64) as isize;
        let (ax, ay, az) = (a.x as f64, a.y as f64, a.z as f64);
        let (bx, by, bz) = (b.x as f64, b.y as f64, b.z as f64);
        let (cx, cy, cz) = (c.x as f64, c.y as f64, c.z as f64);
        let denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        if denom.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / denom;
        for r in r0..=r1 {
            let py = y0 + r as f64 * pixel_size_mm;
            for col in c0..=c1 {
                let px = x0 + col as f64 * pixel_size_mm;
                let w0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) * inv;
                let w1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -1e-6 && w1 >= -1e-6 && w2 >= -1e-6 {
                    let h = w0 * az + w1 * bz + w2 * cz;
                    let slot = &mut z[r as usize * cols + col as usize];
                    if h > *slot {
                        *slot = h;
                    }
                }
            }
        }
    }
    Heightfield {
        cols,
        rows,
        origin: [x0, y0],
        pixel_size_mm,
        z,
    }
}

fn export_posts_ok(tp: &Toolpath, machine: &MachineConfig, posts: &[&str]) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for &p in posts {
        let lines = openmill_post::get_post(p)
            .process_toolpath(tp, machine)
            .unwrap_or_else(|e| panic!("post {p} failed: {e:#}"));
        assert!(!lines.is_empty(), "post {p} emitted empty NC");
        map.insert(p.to_string(), lines.len());
    }
    map
}

// ── Vector Geometry Generators (Deterministic, CI-safe) ─────────────────────

fn rect_ring(x: f64, y: f64, w: f64, h: f64) -> Vec<[f64; 2]> {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn circle_ring(cx: f64, cy: f64, r: f64, n: usize, cw: bool) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let a = (if cw { -1.0 } else { 1.0 }) * 2.0 * PI * (i as f64) / (n as f64);
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

fn star_ring(cx: f64, cy: f64, r_out: f64, r_in: f64, points: usize) -> Vec<[f64; 2]> {
    (0..points * 2)
        .map(|i| {
            let a = PI * (i as f64) / (points as f64);
            let r = if i % 2 == 0 { r_out } else { r_in };
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

/// Serif-style monogram bars ("K" + "A" stylized crisp variable-width strokes) for B1.
fn monogram_regions() -> Vec<Region2> {
    let mut regs = Vec::new();
    // Stylized "K" vertical stem with serifs (variable width 1.5..6 mm)
    regs.push(
        Region2::new(
            vec![vec![
                [-26.0, -14.0], [-19.0, -14.0], [-19.0, -12.0], [-21.0, -11.0],
                [-21.0, 11.0], [-19.0, 12.0], [-19.0, 14.0], [-26.0, 14.0],
                [-26.0, 12.0], [-24.0, 11.0], [-24.0, -11.0], [-26.0, -12.0],
            ]],
            0.01,
        )
        .unwrap(),
    );
    // "K" upper diagonal bar
    regs.push(
        Region2::new(
            vec![vec![
                [-20.5, 0.5], [-10.0, 13.5], [-6.5, 13.5], [-17.5, -0.5],
            ]],
            0.01,
        )
        .unwrap(),
    );
    // "K" lower diagonal bar
    regs.push(
        Region2::new(
            vec![vec![
                [-20.0, -1.0], [-16.8, -1.0], [-5.5, -13.5], [-9.5, -13.5],
            ]],
            0.01,
        )
        .unwrap(),
    );
    // "A" left leg + right leg + crossbar
    regs.push(
        Region2::new(
            vec![vec![
                [2.0, -14.0], [6.5, -14.0], [14.5, 13.5], [10.5, 13.5],
            ]],
            0.01,
        )
        .unwrap(),
    );
    regs.push(
        Region2::new(
            vec![vec![
                [12.0, 13.5], [16.0, 13.5], [24.0, -14.0], [19.5, -14.0],
            ]],
            0.01,
        )
        .unwrap(),
    );
    regs.push(
        Region2::new(vec![rect_ring(6.5, -4.5, 13.0, 3.0)], 0.01).unwrap(),
    );
    // Thin decorative underline accent (1.2 mm wide)
    regs.push(
        Region2::new(vec![rect_ring(-26.0, -18.5, 50.0, 1.4)], 0.01).unwrap(),
    );
    regs
}

// ── BLOCK A: Relief Roughing + Micro BallNose / TaperedBallNose Combinations ─

#[test]
#[ignore = "requires OPENMILL_AUDIT_STL and a Vulkan GPU"]
fn audit_block_a_relief_tool_combinations() {
    let stl_path = std::env::var("OPENMILL_AUDIT_STL")
        .expect("Set OPENMILL_AUDIT_STL to the STL model path");
    let out = out_dir();
    let (device, queue) = create_gpu();
    let renderer = OffscreenVoxelRenderer::new(&device, RENDER_W, RENDER_H);
    let machine = default_trunnion_config();

    let t0 = Instant::now();
    let model = import_stl(Path::new(&stl_path)).expect("import STL");
    let import_ms = t0.elapsed().as_millis();
    let ext = model.aabb.maxs - model.aabb.mins;
    let (mmin, mmax) = (model.aabb.mins, model.aabb.maxs);

    // Full relief heightfield (1.0 mm) & high-res central detail crop (0.25 mm on 70x55 mm)
    let hf_full = Heightfield::from_model_top(&model, 1.0).unwrap();
    let cx = 0.5 * (mmin.x + mmax.x) as f64;
    let cy = 0.5 * (mmin.y + mmax.y) as f64;
    let roi = ([cx - 35.0, cy - 27.5], [cx + 35.0, cy + 27.5]);
    let hf_roi = crop_heightfield_from_model(&model, roi.0[0], roi.0[1], roi.1[0], roi.1[1], 0.25);

    // Tools
    let t_flat6 = Tool::flat_end(1, "6mm Flat", 6.0, 25.0);
    let t_bull6 = mk_tool(
        2,
        "6mm BullNose R1",
        ToolShape::BullNose {
            diameter: 6.0,
            corner_radius: 1.0,
            flute_length: 25.0,
        },
        6.0,
    );
    let t_ball3 = Tool::ball_end(3, "3mm Ball", 3.0, 20.0);
    let t_ball2 = Tool::ball_end(4, "2mm Ball", 2.0, 20.0);
    let t_ball15 = Tool::ball_end(5, "1.5mm Ball", 1.5, 20.0);
    let t_ball1 = Tool::ball_end(6, "1mm Ball", 1.0, 15.0);
    let t_ball05 = Tool::ball_end(7, "0.5mm Ball", 0.5, 10.0);
    let t_tbn05 = Tool::tapered_ball_nose(8, "TaperedBall R0.5", 0.5, 5.4, 20.0);
    let t_tbn025 = Tool::tapered_ball_nose(9, "TaperedBall R0.25", 0.25, 5.4, 20.0);

    // Residual analysis on high-res detail ROI (proves micro BallNose beats larger BallNose!)
    let mut residuals = serde_json::Map::new();
    let res_tools = [
        ("ball_2.0", &t_ball2),
        ("ball_1.0", &t_ball1),
        ("ball_0.5", &t_ball05),
        ("tbn_r0.5", &t_tbn05),
        ("tbn_r0.25", &t_tbn025),
    ];
    let mut res_means = Vec::new();
    for (label, tool) in res_tools {
        let rep = analyze_relief_tool_residual(&hf_roi, tool, 0.0, 0.35, None).unwrap();
        println!(
            "RESIDUAL ROI {label}: mean={:.4} mm | p95={:.4} mm | max={:.4} mm | samples={}",
            rep.mean_error_mm, rep.p95_error_mm, rep.max_error_mm, rep.sample_count
        );
        residuals.insert(label.into(), serde_json::to_value(rep).unwrap());
        res_means.push((label, rep.mean_error_mm));
    }
    let m20 = res_means[0].1;
    let m10 = res_means[1].1;
    let m05 = res_means[2].1;
    assert!(m10 < m20 && m05 < m10, "monotonic residual reduction failed: 2.0={m20}, 1.0={m10}, 0.5={m05}");

    let (roi_zmin, roi_zmax) = hf_roi.z_range();
    let roi_smin = [roi.0[0] as f32, roi.0[1] as f32, roi_zmin as f32 - 2.0];
    let roi_smax = [roi.1[0] as f32, roi.1[1] as f32, roi_zmax as f32 + 1.0];

    let vol_roi = VoxelVolume::new(
        &device,
        [192, 160, 48],
        &renderer.view_bgl,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let bg_roi = vol_roi.bind(&device, true);

    let mut results = serde_json::Map::new();
    let mut run_combo = |id: &str,
                         hf: &Heightfield,
                         vol: &VoxelVolume,
                         bg: &wgpu::BindGroup,
                         smin: [f32; 3],
                         smax: [f32; 3],
                         stages: Vec<(&str, &Tool, Toolpath, f64)>,
                         mat_kind: f32,
                         az: f32,
                         el: f32,
                         zoom: f32| {
        vol.reset(&queue);
        let mut prev = read_tags(&device, &queue, vol);
        let mut stage_reports = Vec::new();
        for (op_idx, (sname, tool, tp, stock_left)) in stages.iter().enumerate() {
            let gouges = count_gouges_on_hf(hf, tool, tp, *stock_left);
            assert_eq!(gouges, 0, "{id} stage {sname} gouged!");
            let (retracts, cuts, rapid_mm, cut_mm) = tp_stats(tp);
            let posts = export_posts_ok(tp, &machine, &["GRBL", "LinuxCNC", "FluidNC"]);
            carve_tp(&device, &queue, vol, bg, smin, smax, tp, tool, op_idx as u32, false);
            let cur = read_tags(&device, &queue, vol);
            let rev = count_reverted(&prev, &cur);
            assert_eq!(rev, 0, "{id} stage {sname} reverted {rev} voxels!");
            let removed = count_removed(&cur);
            let op_voxels = count_tag(&cur, op_idx as u32);
            stage_reports.push(serde_json::json!({
                "stage": sname,
                "tool": tool.name,
                "points": tp.points.len(),
                "retracts": retracts,
                "cuts": cuts,
                "rapid_mm": rapid_mm,
                "cut_mm": cut_mm,
                "gouges": gouges,
                "removed_voxels": removed,
                "stage_tag_voxels": op_voxels,
                "reverted": rev,
                "posts": posts,
            }));
            prev = cur;
        }
        let png_wood = out.join(format!("{id}_wood.png"));
        let png_ops = out.join(format!("{id}_ops.png"));
        renderer.render_to_png(
            &device,
            &queue,
            vol,
            smin,
            smax,
            RenderOptions {
                material_kind: mat_kind,
                op_colors: false,
                use_v_surface: false,
                azimuth: az,
                elevation: el,
                zoom,
            },
            &png_wood,
        );
        renderer.render_to_png(
            &device,
            &queue,
            vol,
            smin,
            smax,
            RenderOptions {
                material_kind: mat_kind,
                op_colors: true,
                use_v_surface: false,
                azimuth: az,
                elevation: el,
                zoom,
            },
            &png_ops,
        );
        println!("BLOCK A [{id}] complete -> {} stages rendered", stages.len());
        results.insert(id.into(), serde_json::json!(stage_reports));
    };

    let gen_rough = |hf: &Heightfield, tool: &Tool, step_over: f64, step_down: f64, stock: f64, sample: f64| {
        ReliefRoughing { heightfield: hf.clone(), boundary: None }
            .generate(&model, tool, &machine, &ReliefRoughingParams {
                step_over,
                step_down,
                stock_to_leave: stock,
                pattern: ReliefRoughingPattern::ZLevelOffset,
                ramp_length_mm: 5.0,
                sample_step_mm: sample,
                ..Default::default()
            })
            .unwrap()
            .remove(0)
    };
    let gen_fin = |hf: &Heightfield, tool: &Tool, step_over: f64, sample: f64, angle: f64| {
        ReliefFinishing { heightfield: hf.clone(), boundary: None, previous_tool: None }
            .generate(&model, tool, &machine, &ReliefFinishingParams {
                step_over,
                sample_step_mm: sample,
                raster_angle_deg: angle,
                stock_to_leave: 0.0,
                ..Default::default()
            })
            .unwrap()
            .remove(0)
    };

    // Detail ROI combos (consistent camera framing for side-by-side comparison!)
    let (az_d, el_d, zm_d) = (-1.15, 0.92, 0.92);
    // A1: Flat6 -> Ball2
    let a1_r = gen_rough(&hf_roi, &t_flat6, 2.5, 2.5, 0.6, 0.5);
    let a1_f = gen_fin(&hf_roi, &t_ball2, 0.6, 0.4, 0.0);
    run_combo("a1_flat6_ball2", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_flat6, a1_r, 0.6), ("finish", &t_ball2, a1_f, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A2: Flat6 -> Ball3 -> Ball1
    let a2_r = gen_rough(&hf_roi, &t_flat6, 2.5, 2.5, 0.8, 0.5);
    let a2_s = gen_fin(&hf_roi, &t_ball3, 1.0, 0.5, 0.0);
    let a2_f = gen_fin(&hf_roi, &t_ball1, 0.35, 0.35, 0.0);
    run_combo("a2_flat6_ball3_ball1", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_flat6, a2_r, 0.8), ("semi", &t_ball3, a2_s, 0.0), ("finish", &t_ball1, a2_f, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A3: Flat6 -> Ball2 -> Micro Ball 0.5
    let a3_r = gen_rough(&hf_roi, &t_flat6, 2.5, 2.5, 0.8, 0.5);
    let a3_s = gen_fin(&hf_roi, &t_ball2, 0.8, 0.5, 0.0);
    let a3_f = gen_fin(&hf_roi, &t_ball05, 0.25, 0.30, 0.0);
    run_combo("a3_flat6_ball2_ball05", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_flat6, a3_r, 0.8), ("semi", &t_ball2, a3_s, 0.0), ("finish", &t_ball05, a3_f, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A4: BullNose6 R1 -> TaperedBallNose R0.5 / 5.4°
    let a4_r = gen_rough(&hf_roi, &t_bull6, 2.5, 2.5, 0.5, 0.5);
    let a4_f = gen_fin(&hf_roi, &t_tbn05, 0.35, 0.35, 0.0);
    run_combo("a4_bull6_tbn05", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_bull6, a4_r, 0.5), ("finish", &t_tbn05, a4_f, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A5: Flat6 -> Ball2 -> TaperedBallNose R0.25 / 5.4°
    let a5_r = gen_rough(&hf_roi, &t_flat6, 2.5, 2.5, 0.8, 0.5);
    let a5_s = gen_fin(&hf_roi, &t_ball2, 0.8, 0.5, 0.0);
    let a5_f = gen_fin(&hf_roi, &t_tbn025, 0.25, 0.30, 0.0);
    run_combo("a5_flat6_ball2_tbn025", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_flat6, a5_r, 0.8), ("semi", &t_ball2, a5_s, 0.0), ("finish", &t_tbn025, a5_f, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A6: Flat6 -> Ball1.5 (0°) -> Ball1.0 (90°) cross-hatch
    let a6_r = gen_rough(&hf_roi, &t_flat6, 2.5, 2.5, 0.6, 0.5);
    let a6_f0 = gen_fin(&hf_roi, &t_ball15, 0.6, 0.45, 0.0);
    let a6_f90 = gen_fin(&hf_roi, &t_ball1, 0.45, 0.40, 90.0);
    run_combo("a6_cross_0_90", &hf_roi, &vol_roi, &bg_roi, roi_smin, roi_smax,
        vec![("rough", &t_flat6, a6_r, 0.6), ("finish_0deg", &t_ball15, a6_f0, 0.0), ("finish_90deg", &t_ball1, a6_f90, 0.0)],
        0.0, az_d, el_d, zm_d);

    // A7: Curved ArchX R=350 mm full relief (3-op + 5-axis UV map)
    let substrate = CurvedSubstrateKind::ArchX { radius_mm: 350.0 };
    let (hmin, hmax) = hf_full.bounds_xy();
    let rise = substrate
        .crown_rise_mm((hmax[0] - hmin[0]) * 0.5, (hmax[1] - hmin[1]) * 0.5)
        .unwrap();
    let curved_hf = drape_heightfield_onto_curved_surface(&hf_full, substrate).unwrap();
    let (czmin, czmax) = curved_hf.z_range();
    let c_smin = [hmin[0] as f32, hmin[1] as f32, czmin as f32 - 2.0];
    let c_smax = [hmax[0] as f32, hmax[1] as f32, czmax as f32 + 1.0];
    let vol_full = VoxelVolume::new(
        &device,
        [192, 96, 64],
        &renderer.view_bgl,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let bg_full = vol_full.bind(&device, true);
    let a7_r = gen_rough(&curved_hf, &t_flat6, 4.0, 5.0, 0.5, 2.0);
    let a7_s = gen_fin(&curved_hf, &t_ball2, 2.5, 1.5, 0.0);
    let a7_f = gen_fin(&curved_hf, &t_tbn05, 1.8, 1.5, 0.0);
    let patch = curved_substrate_uv_patch(&hf_full, substrate, 32, 16).unwrap();
    let (_, uv_rep) = map_toolpath_uv(
        &a7_f,
        &patch,
        &UvMapParams {
            xy_origin: hmin,
            xy_size: [hmax[0] - hmin[0], hmax[1] - hmin[1]],
            align_to_normal: true,
            max_stretch_ratio: 6.0,
            max_anisotropy: 6.0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(uv_rep.out_of_chart_points, 0);
    run_combo("a7_curved_arch_3op", &curved_hf, &vol_full, &bg_full, c_smin, c_smax,
        vec![("rough", &t_flat6, a7_r, 0.5), ("semi", &t_ball2, a7_s, 0.0), ("finish", &t_tbn05, a7_f, 0.0)],
        1.0, -0.95, 0.62, 1.05);

    let summary = serde_json::json!({
        "import_ms": import_ms,
        "tris": model.mesh.indices().len(),
        "dims_mm": [ext.x, ext.y, ext.z],
        "curved_crown_rise_mm": rise,
        "uv_out_of_chart": uv_rep.out_of_chart_points,
        "uv_max_stretch": uv_rep.max_stretch,
        "uv_max_anisotropy": uv_rep.max_anisotropy,
        "residuals_roi": residuals,
        "combos": results,
    });
    std::fs::write(
        out.join("block_a_summary.json"),
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .unwrap();
}

// ── BLOCK B: V-Carve Patterns (B1–B5) ───────────────────────────────────────

#[test]
#[ignore = "requires a Vulkan GPU"]
fn audit_block_b_vcarve_patterns() {
    let out = out_dir();
    let (device, queue) = create_gpu();
    let renderer = OffscreenVoxelRenderer::new(&device, RENDER_W, RENDER_H);
    let machine = default_trunnion_config();
    let mut summary = serde_json::Map::new();

    let v30 = mk_tool(10, "V-bit 30deg", ToolShape::ChamferMill { tip_diameter: 0.0, diameter: 12.0, taper_angle: 30.0, flute_length: 20.0 }, 6.0);
    let v60 = mk_tool(11, "V-bit 60deg", ToolShape::ChamferMill { tip_diameter: 0.0, diameter: 12.0, taper_angle: 60.0, flute_length: 14.0 }, 6.0);
    let v60_flat = mk_tool(12, "V-bit 60deg tip0.4", ToolShape::ChamferMill { tip_diameter: 0.4, diameter: 12.0, taper_angle: 60.0, flute_length: 14.0 }, 6.0);
    let v90 = mk_tool(13, "V-bit 90deg", ToolShape::ChamferMill { tip_diameter: 0.0, diameter: 16.0, taper_angle: 90.0, flute_length: 12.0 }, 6.0);
    let flat4 = Tool::flat_end(14, "4mm Flat", 4.0, 18.0);

    // B1: Serif monogram — compare 30°, 60°, 90° V-bits
    let smin = [-34.0_f32, -24.0, -10.0];
    let smax = [34.0_f32, 24.0, 0.0];
    let stock_model = WorkpieceModel::new(
        parry3d::shape::TriMesh::from(parry3d::shape::Cuboid::new(Vector3::new(34.0, 24.0, 5.0))),
        StockShape::FixedBox { width: 68.0, depth: 48.0, height: 10.0 },
    );
    let vol_b = VoxelVolume::new(&device, [192, 128, 32], &renderer.view_bgl, wgpu::TextureFormat::Rgba8Unorm);
    let bg_b = vol_b.bind(&device, true);
    let mono = monogram_regions();
    let mut b1 = Vec::new();
    for (label, tool) in [("b1_v30", &v30), ("b1_v60", &v60), ("b1_v90", &v90)] {
        vol_b.reset(&queue);
        let mut min_z = 0.0_f64;
        let mut total_pts = 0usize;
        let mut all_tps = Vec::new();
        for reg in &mono {
            let tps = OutlineVCarve { region: reg.clone() }
                .generate(&stock_model, tool, &machine, &OutlineVCarveParams {
                    reference_z: 0.0,
                    max_depth: 9.0,
                    step_down: 2.0,
                    sample_step_mm: 0.4,
                    ..Default::default()
                })
                .unwrap();
            for tp in tps {
                for pt in &tp.points {
                    if pt.move_type.is_cutting() {
                        min_z = min_z.min(pt.position.z);
                    }
                }
                total_pts += tp.points.len();
                carve_tp(&device, &queue, &vol_b, &bg_b, smin, smax, &tp, tool, 0, true);
                all_tps.push(tp);
            }
        }
        renderer.render_to_png(&device, &queue, &vol_b, smin, smax, RenderOptions {
            material_kind: 0.0,
            op_colors: false,
            use_v_surface: true,
            azimuth: -1.15,
            elevation: 1.05,
            zoom: 0.90,
        }, &out.join(format!("{label}.png")));
        println!("BLOCK B [{label}]: pts={total_pts} | max_depth={:.3} mm", -min_z);
        b1.push(serde_json::json!({"tool": tool.name, "points": total_pts, "max_depth_mm": -min_z, "paths": all_tps.len()}));
    }
    summary.insert("b1_monogram".into(), serde_json::json!(b1));

    // B2: Geometric rosette / star with islands — sharp 60° vs blunt tip 0.4 mm
    let rosette = Region2::new(
        vec![
            circle_ring(0.0, 0.0, 19.0, 48, false),
            star_ring(0.0, 0.0, 16.0, 11.5, 8).into_iter().rev().collect(),
        ],
        0.01,
    )
    .unwrap();
    let mut b2 = Vec::new();
    for (label, tool, partial) in [("b2_rosette_sharp", &v60, false), ("b2_rosette_flattip", &v60_flat, true)] {
        vol_b.reset(&queue);
        let tps = OutlineVCarve { region: rosette.clone() }
            .generate(&stock_model, tool, &machine, &OutlineVCarveParams {
                reference_z: 0.0,
                max_depth: 7.5,
                step_down: 1.5,
                sample_step_mm: 0.4,
                allow_partial_outline: partial,
                ..Default::default()
            })
            .unwrap();
        let pts: usize = tps.iter().map(|t| t.points.len()).sum();
        let min_z = tps.iter().flat_map(|t| &t.points).filter(|p| p.move_type.is_cutting()).map(|p| p.position.z).fold(0.0_f64, f64::min);
        for tp in &tps {
            carve_tp(&device, &queue, &vol_b, &bg_b, smin, smax, tp, tool, 0, true);
        }
        renderer.render_to_png(&device, &queue, &vol_b, smin, smax, RenderOptions {
            material_kind: 1.0,
            op_colors: false,
            use_v_surface: true,
            azimuth: -1.10,
            elevation: 1.08,
            zoom: 0.88,
        }, &out.join(format!("{label}.png")));
        println!("BLOCK B [{label}]: pts={pts} | max_depth={:.3} mm", -min_z);
        b2.push(serde_json::json!({"tool": tool.name, "points": pts, "max_depth_mm": -min_z, "allow_partial": partial}));
    }
    summary.insert("b2_rosette".into(), serde_json::json!(b2));

    // B3: Flat-bottom V-Carve (2 tools: Ø4 Flat clearing + V-bit 90° walls)
    let fb_reg = Region2::new(
        vec![
            rect_ring(-24.0, -14.0, 48.0, 28.0),
            rect_ring(-8.0, -5.0, 16.0, 10.0).into_iter().rev().collect(),
        ],
        0.01,
    )
    .unwrap();
    let fb_tps = OutlineVCarve { region: fb_reg }
        .generate_with_clearing_tool(
            &stock_model,
            &v90,
            Some(&flat4),
            &machine,
            &OutlineVCarveParams {
                reference_z: 0.0,
                max_depth: 5.0,
                step_down: 1.5,
                sample_step_mm: 0.5,
                flat_bottom: Some(FlatBottomParams {
                    depth_mm: 3.0,
                    floor_tolerance_mm: 0.02,
                    clearing: Some(FlatClearingParams {
                        tool_id: flat4.id,
                        step_down_mm: 1.5,
                        stepover_ratio: 0.45,
                        feed_rate: 700.0,
                        plunge_rate: 200.0,
                        spindle_speed: 12000.0,
                        coolant: Coolant::None,
                    }),
                }),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(fb_tps.len() >= 2, "flat-bottom V-carve must emit clearing + V toolpaths");
    vol_b.reset(&queue);
    let mut b3_prev = read_tags(&device, &queue, &vol_b);
    for tp in &fb_tps {
        let (tool, color_id) = if tp.tool_id == flat4.id { (&flat4, 0u32) } else { (&v90, 1u32) };
        carve_tp(&device, &queue, &vol_b, &bg_b, smin, smax, tp, tool, color_id, false);
        let cur = read_tags(&device, &queue, &vol_b);
        assert_eq!(count_reverted(&b3_prev, &cur), 0);
        b3_prev = cur;
    }
    renderer.render_to_png(&device, &queue, &vol_b, smin, smax, RenderOptions {
        material_kind: 0.0,
        op_colors: true,
        use_v_surface: false,
        azimuth: -1.15,
        elevation: 0.92,
        zoom: 0.92,
    }, &out.join("b3_flat_bottom_vcarve.png"));
    summary.insert("b3_flat_bottom".into(), serde_json::json!({"toolpaths": fb_tps.len(), "points": fb_tps.iter().map(|t| t.points.len()).sum::<usize>()}));

    // B4: V-Carve Inlay (Female Socket + Male Plug)
    let inlay_reg = Region2::new(vec![star_ring(0.0, 0.0, 14.0, 6.5, 5)], 0.01).unwrap();
    let in_fem = VCarveInlay { region: inlay_reg.clone() }
        .generate_with_clearing_tool(&stock_model, &v60, Some(&flat4), &machine, &VCarveInlayParams {
            part: InlayPart::FemaleSocket,
            inlay_depth_mm: 3.0,
            glue_gap_mm: 1.0,
            surface_gap_mm: 1.5,
            plug_margin_mm: 4.0,
            step_down: 1.5,
            clearing: Some(FlatClearingParams { tool_id: flat4.id, step_down_mm: 1.5, ..Default::default() }),
            ..Default::default()
        })
        .unwrap();
    let in_male = VCarveInlay { region: inlay_reg }
        .generate_with_clearing_tool(&stock_model, &v60, Some(&flat4), &machine, &VCarveInlayParams {
            part: InlayPart::MalePlug,
            inlay_depth_mm: 3.0,
            glue_gap_mm: 1.0,
            surface_gap_mm: 1.5,
            plug_margin_mm: 4.0,
            step_down: 1.5,
            clearing: Some(FlatClearingParams { tool_id: flat4.id, step_down_mm: 1.5, ..Default::default() }),
            ..Default::default()
        })
        .unwrap();
    for (label, tps) in [("b4_inlay_female", &in_fem), ("b4_inlay_male", &in_male)] {
        vol_b.reset(&queue);
        for tp in tps {
            let (tool, color_id) = if tp.tool_id == flat4.id { (&flat4, 0u32) } else { (&v60, 1u32) };
            carve_tp(&device, &queue, &vol_b, &bg_b, smin, smax, tp, tool, color_id, false);
        }
        renderer.render_to_png(&device, &queue, &vol_b, smin, smax, RenderOptions {
            material_kind: if label.contains("female") { 0.0 } else { 1.0 },
            op_colors: true,
            use_v_surface: false,
            azimuth: -1.10,
            elevation: 0.90,
            zoom: 0.92,
        }, &out.join(format!("{label}.png")));
    }
    summary.insert("b4_inlay".into(), serde_json::json!({
        "female_paths": in_fem.len(),
        "female_pts": in_fem.iter().map(|t| t.points.len()).sum::<usize>(),
        "male_paths": in_male.len(),
        "male_pts": in_male.iter().map(|t| t.points.len()).sum::<usize>(),
    }));

    // B5: Curved-surface V-Carve (ProjectedVCarve + OutlineVCarve projection on convex arch)
    let mut arch_z = vec![0.0_f64; 31 * 21];
    for r in 0..21 {
        for c in 0..31 {
            let x = (c as f64 - 15.0) * 2.0;
            let y = (r as f64 - 10.0) * 2.0;
            arch_z[r * 31 + c] = 8.0 * (1.0 - (x * x) / (45.0 * 45.0) - (y * y) / (65.0 * 65.0)).max(0.0);
        }
    }
    let arch_hf = Heightfield { cols: 31, rows: 21, origin: [-30.0, -20.0], pixel_size_mm: 2.0, z: arch_z };
    let arch_model = WorkpieceModel::new(
        arch_hf.to_tri_mesh(-2.0).unwrap(),
        StockShape::FixedBox { width: 60.0, depth: 40.0, height: 10.0 },
    );
    let mut img_px = vec![255u8; 48 * 32];
    for y in 6..26 {
        for x in 10..38 {
            let border = y < 9 || y > 22 || x < 13 || x > 34;
            let diag = ((x as i32 - 24).abs() - (y as i32 - 16).abs()).abs() <= 1;
            if border || diag {
                img_px[y * 48 + x] = 0;
            }
        }
    }
    let pv_tps = ProjectedVCarve
        .generate(&arch_model, &v90, &machine, &ProjectedVCarveParams {
            image: Some(RasterImage { width: 48, height: 32, pixels: img_px }),
            width_mm: 36.0,
            origin_x: -18.0,
            origin_y: -12.0,
            max_depth: 1.8,
            step_down: 0.9,
            row_step: 1,
            project_on_model: true,
            reference_z: 8.5,
            sample_step_mm: 0.4,
            ..Default::default()
        })
        .unwrap();
    let ov_curved = OutlineVCarve { region: Region2::new(vec![circle_ring(0.0, 0.0, 3.5, 16, false)], 0.01).unwrap() }
        .generate(&arch_model, &v90, &machine, &OutlineVCarveParams {
            reference_z: 8.5,
            max_depth: 4.5,
            step_down: 1.5,
            sample_step_mm: 0.6,
            surface_projection: Some(OutlineSurfaceProjection {
                enabled: true,
                contact_tolerance_mm: 0.08,
                allowed_gouge_mm: 0.08,
                lift_margin_mm: 0.12,
                ..Default::default()
            }),
            ..Default::default()
        })
        .unwrap();
    let a_smin = [-30.0_f32, -20.0, -2.0];
    let a_smax = [30.0_f32, 20.0, 8.5];
    vol_b.reset(&queue);
    for tp in pv_tps.iter().chain(ov_curved.iter()) {
        carve_tp(&device, &queue, &vol_b, &bg_b, a_smin, a_smax, tp, &v90, 0, false);
    }
    renderer.render_to_png(&device, &queue, &vol_b, a_smin, a_smax, RenderOptions {
        material_kind: 0.0,
        op_colors: true,
        use_v_surface: false,
        azimuth: -0.95,
        elevation: 0.68,
        zoom: 1.0,
    }, &out.join("b5_curved_vcarve.png"));
    summary.insert("b5_curved_vcarve".into(), serde_json::json!({
        "projected_pts": pv_tps.iter().map(|t| t.points.len()).sum::<usize>(),
        "outline_curved_pts": ov_curved.iter().map(|t| t.points.len()).sum::<usize>(),
    }));

    std::fs::write(out.join("block_b_summary.json"), serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
}

// ── BLOCK C: Special Bits (C1–C8) ───────────────────────────────────────────

#[test]
#[ignore = "requires a Vulkan GPU"]
fn audit_block_c_special_bits() {
    let out = out_dir();
    let (device, queue) = create_gpu();
    let renderer = OffscreenVoxelRenderer::new(&device, RENDER_W, RENDER_H);
    let machine = audit_machine();
    let mut summary = serde_json::Map::new();

    let vol = VoxelVolume::new(&device, [128, 96, 64], &renderer.view_bgl, wgpu::TextureFormat::Rgba8Unorm);
    let bg = vol.bind(&device, true);
    let box_model = WorkpieceModel::new(
        parry3d::shape::TriMesh::from(parry3d::shape::Cuboid::new(Vector3::new(25.0, 20.0, 10.0))),
        StockShape::FixedBox { width: 50.0, depth: 40.0, height: 20.0 },
    );

    // C1: TaperedMill (tip Ø1, 5°/side)
    let t_taper = mk_tool(20, "Tapered Ø1 5deg", ToolShape::TaperedMill { tip_diameter: 1.0, taper_angle: 5.0, flute_length: 18.0 }, 6.0);
    let mut c1_z = vec![0.0_f64; 41 * 41];
    for r in 0..41 {
        for c in 0..41 {
            let d = (c as f64 - 20.0).hypot(r as f64 - 20.0);
            c1_z[r * 41 + c] = (8.0 - (d - 4.0).max(0.0) * 0.7).clamp(0.0, 8.0);
        }
    }
    let c1_hf = Heightfield { cols: 41, rows: 41, origin: [-20.0, -20.0], pixel_size_mm: 1.0, z: c1_z };
    let c1_tp = ReliefFinishing { heightfield: c1_hf.clone(), boundary: None, previous_tool: None }
        .generate(&box_model, &t_taper, &machine, &ReliefFinishingParams { step_over: 1.0, sample_step_mm: 0.75, ..Default::default() })
        .unwrap().remove(0);
    assert_eq!(count_gouges_on_hf(&c1_hf, &t_taper, &c1_tp, 0.0), 0);
    let c1_min = [-20.0_f32, -20.0, -2.0];
    let c1_max = [20.0_f32, 20.0, 9.0];
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c1_min, c1_max, &c1_tp, &t_taper, 0, false);
    renderer.render_to_png(&device, &queue, &vol, c1_min, c1_max, RenderOptions { material_kind: 2.0, op_colors: true, ..Default::default() }, &out.join("c1_tapered_mill.png"));
    summary.insert("c1_tapered_mill".into(), serde_json::json!({"points": c1_tp.points.len(), "posts": export_posts_ok(&c1_tp, &machine, &["GRBL", "LinuxCNC"])}));

    // C2: BullNose (Ø8, R2)
    let t_bull = mk_tool(21, "BullNose Ø8 R2", ToolShape::BullNose { diameter: 8.0, corner_radius: 2.0, flute_length: 20.0 }, 8.0);
    let c2_tp = ReliefFinishing { heightfield: c1_hf.clone(), boundary: None, previous_tool: None }
        .generate(&box_model, &t_bull, &machine, &ReliefFinishingParams { step_over: 1.5, sample_step_mm: 0.8, ..Default::default() })
        .unwrap().remove(0);
    assert_eq!(count_gouges_on_hf(&c1_hf, &t_bull, &c2_tp, 0.0), 0);
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c1_min, c1_max, &c2_tp, &t_bull, 0, false);
    renderer.render_to_png(&device, &queue, &vol, c1_min, c1_max, RenderOptions { material_kind: 2.0, op_colors: true, ..Default::default() }, &out.join("c2_bullnose.png"));
    summary.insert("c2_bullnose".into(), serde_json::json!({"points": c2_tp.points.len(), "posts": export_posts_ok(&c2_tp, &machine, &["GRBL", "LinuxCNC"])}));

    // C3: Lollipop undercut (Ø6 head, Ø3 neck) — cross-section confirms intact upper overhang!
    let t_flat4 = Tool::flat_end(22, "4mm Flat", 4.0, 20.0);
    let t_lolli = mk_tool(23, "Lollipop Ø6/Ø3", ToolShape::Lollipop { diameter: 6.0, neck_diameter: 3.0, flute_length: 18.0 }, 3.0);
    let c3_min = [-16.0_f32, -16.0, -14.0];
    let c3_max = [16.0_f32, 16.0, 0.0];
    let mut slot_tp = Toolpath::new(t_flat4.id, openmill_core::OperationType::Roughing, "Pre-slot");
    for z in [-4.0, -8.0, -11.0] {
        slot_tp.points.push(openmill_core::ToolpathPoint::rapid(Point3::new(0.0, -20.0, 4.0)));
        slot_tp.points.push(openmill_core::ToolpathPoint { position: Point3::new(0.0, -20.0, z), orientation: Vector3::z_axis(), feed_rate: 300.0, move_type: MoveType::Linear });
        slot_tp.points.push(openmill_core::ToolpathPoint { position: Point3::new(0.0, 20.0, z), orientation: Vector3::z_axis(), feed_rate: 600.0, move_type: MoveType::Linear });
    }
    let mut lolli_tp = Toolpath::new(t_lolli.id, openmill_core::OperationType::Finishing, "Lollipop undercut");
    for x in [-1.8, 1.8] {
        lolli_tp.points.push(openmill_core::ToolpathPoint::rapid(Point3::new(0.0, -20.0, -11.0)));
        lolli_tp.points.push(openmill_core::ToolpathPoint { position: Point3::new(x, -20.0, -11.0), orientation: Vector3::z_axis(), feed_rate: 400.0, move_type: MoveType::Linear });
        lolli_tp.points.push(openmill_core::ToolpathPoint { position: Point3::new(x, 20.0, -11.0), orientation: Vector3::z_axis(), feed_rate: 400.0, move_type: MoveType::Linear });
    }
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c3_min, c3_max, &slot_tp, &t_flat4, 0, false);
    carve_tp(&device, &queue, &vol, &bg, c3_min, c3_max, &lolli_tp, &t_lolli, 1, false);
    let c3_tags = read_tags(&device, &queue, &vol);
    // Verify overhang intact at x ≈ +3.6 mm, z ≈ -2 mm (solid=0), undercut carved at x ≈ +3.6 mm, z ≈ -8 mm (tag>=2)
    let [nx, ny, nz] = vol.resolution;
    let idx_of = |x: f32, y: f32, z: f32| -> usize {
        let ix = (((x - c3_min[0]) / (c3_max[0] - c3_min[0]) * nx as f32) as usize).min(nx as usize - 1);
        let iy = (((y - c3_min[1]) / (c3_max[1] - c3_min[1]) * ny as f32) as usize).min(ny as usize - 1);
        let iz = (((z - c3_min[2]) / (c3_max[2] - c3_min[2]) * nz as f32) as usize).min(nz as usize - 1);
        (iz * ny as usize + iy) * nx as usize + ix
    };
    let overhang_solid = c3_tags[idx_of(3.6, 0.0, -2.0)] == 0;
    let chamber_carved = c3_tags[idx_of(3.6, 0.0, -8.0)] >= 2;
    assert!(overhang_solid && chamber_carved, "Lollipop undercut check failed: overhang={overhang_solid}, chamber={chamber_carved}");
    slice_front_y_to_air(&device, &queue, &vol, ny / 2);
    renderer.render_to_png(&device, &queue, &vol, c3_min, c3_max, RenderOptions { material_kind: 2.0, op_colors: true, azimuth: -1.45, elevation: 0.35, zoom: 1.0, ..Default::default() }, &out.join("c3_lollipop_undercut.png"));
    summary.insert("c3_lollipop".into(), serde_json::json!({"overhang_intact": overhang_solid, "chamber_carved": chamber_carved}));

    // C4: Dovetail slot (Ø12, width 6, 15°) — side entry, intact upper lip, trapezoidal chamber
    let t_flat6 = Tool::flat_end(24, "6mm Flat", 6.0, 20.0);
    let t_dove = mk_tool(25, "Dovetail Ø12/15deg", ToolShape::Dovetail { diameter: 12.0, width: 6.0, angle: 15.0, flute_length: 18.0 }, 8.0);
    let mut d_slot = Toolpath::new(t_flat6.id, openmill_core::OperationType::Roughing, "Relief slot");
    for z in [-4.0, -9.0] {
        d_slot.points.push(openmill_core::ToolpathPoint::rapid(Point3::new(0.0, -22.0, 5.0)));
        d_slot.points.push(openmill_core::ToolpathPoint { position: Point3::new(0.0, -22.0, z), orientation: Vector3::z_axis(), feed_rate: 300.0, move_type: MoveType::Linear });
        d_slot.points.push(openmill_core::ToolpathPoint { position: Point3::new(0.0, 22.0, z), orientation: Vector3::z_axis(), feed_rate: 600.0, move_type: MoveType::Linear });
    }
    let mut d_pass = Toolpath::new(t_dove.id, openmill_core::OperationType::Finishing, "Dovetail pass");
    d_pass.points.push(openmill_core::ToolpathPoint::rapid(Point3::new(0.0, -24.0, -9.0)));
    d_pass.points.push(openmill_core::ToolpathPoint { position: Point3::new(0.0, 24.0, -9.0), orientation: Vector3::z_axis(), feed_rate: 450.0, move_type: MoveType::Linear });
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c3_min, c3_max, &d_slot, &t_flat6, 0, false);
    carve_tp(&device, &queue, &vol, &bg, c3_min, c3_max, &d_pass, &t_dove, 1, false);
    let c4_tags = read_tags(&device, &queue, &vol);
    let dt_lip_solid = c4_tags[idx_of(5.0, 0.0, -2.0)] == 0;
    let dt_bottom_carved = c4_tags[idx_of(5.0, 0.0, -8.2)] >= 2;
    assert!(dt_lip_solid && dt_bottom_carved, "Dovetail undercut check failed: lip={dt_lip_solid}, bottom={dt_bottom_carved}");
    slice_front_y_to_air(&device, &queue, &vol, ny / 2);
    renderer.render_to_png(&device, &queue, &vol, c3_min, c3_max, RenderOptions { material_kind: 0.0, op_colors: true, azimuth: -1.45, elevation: 0.35, zoom: 1.0, ..Default::default() }, &out.join("c4_dovetail_slot.png"));
    summary.insert("c4_dovetail".into(), serde_json::json!({"lip_intact": dt_lip_solid, "bottom_carved": dt_bottom_carved}));

    // C5: ThreadMill M10×1.5 (pilot Drill Ø8.5 118° + internal RH climb helix)
    let t_drill85 = mk_tool(26, "Drill Ø8.5", ToolShape::Drill { diameter: 8.5, point_angle: 118.0, flute_length: 25.0 }, 8.5);
    let t_thread = mk_tool(27, "ThreadMill Ø6 P1.5", ToolShape::ThreadMill { diameter: 6.0, pitch: 1.5, num_teeth: 3, flute_length: 16.0 }, 6.0);
    let hole_m10 = Hole { position: Point3::new(0.0, 0.0, 0.0), axis: Vector3::z(), depth: 11.0 };
    let c5_drill = Drilling5Axis.generate(&box_model, &t_drill85, &machine, &DrillingParams {
        holes: vec![hole_m10.clone()], cycle: CycleType::Peck, peck_depth: 3.0, feed_rate: 180.0, ..Default::default()
    }).unwrap().remove(0);
    let c5_tm = ThreadMilling.generate(&box_model, &t_thread, &machine, &ThreadMillingParams {
        holes: vec![Hole { position: Point3::new(0.0, 0.0, 0.0), axis: -Vector3::z(), depth: 11.0 }],
        thread_diameter: 10.0,
        pilot_diameter_mm: 8.5,
        thread_pitch: 1.5,
        thread_depth: 9.0,
        feed_rate: 250.0,
        climb: true,
        segments_per_rev: 36,
        thread_direction: ThreadDirection::RightHand,
        internal: true,
        ..Default::default()
    }).unwrap().remove(0);
    // Check helix pitch (ΔZ over 36 consecutive segments)
    let helix_pts: Vec<_> = c5_tm.points.iter().filter(|p| p.move_type == MoveType::Linear).collect();
    let dz_rev = if helix_pts.len() >= 37 { (helix_pts[36].position.z - helix_pts[0].position.z).abs() } else { 0.0 };
    let tm_posts = export_posts_ok(&c5_tm, &machine, &["LinuxCNC", "Fanuc", "GRBL", "FluidNC"]);
    let c5_min = [-10.0_f32, -10.0, -14.0];
    let c5_max = [10.0_f32, 10.0, 0.0];
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c5_min, c5_max, &c5_drill, &t_drill85, 0, false);
    carve_tp(&device, &queue, &vol, &bg, c5_min, c5_max, &c5_tm, &t_thread, 1, false);
    slice_front_y_to_air(&device, &queue, &vol, ny / 2);
    renderer.render_to_png(&device, &queue, &vol, c5_min, c5_max, RenderOptions { material_kind: 2.0, op_colors: true, azimuth: -1.40, elevation: 0.42, zoom: 1.0, ..Default::default() }, &out.join("c5_thread_mill.png"));
    summary.insert("c5_thread_mill".into(), serde_json::json!({"measured_dz_per_36_segs": dz_rev, "points": c5_tm.points.len(), "posts": tm_posts}));

    // C6: Drill cycles matrix (G81/G82/G83/G73/G85 + 2-stage pilot Ø3 -> Ø8 118°)
    let t_d3 = mk_tool(28, "Drill Ø3 118°", ToolShape::Drill { diameter: 3.0, point_angle: 118.0, flute_length: 18.0 }, 3.0);
    let t_d8 = mk_tool(29, "Drill Ø8 118°", ToolShape::Drill { diameter: 8.0, point_angle: 118.0, flute_length: 25.0 }, 8.0);
    let t_d6_flat = mk_tool(30, "Drill Ø6 180°", ToolShape::Drill { diameter: 6.0, point_angle: 180.0, flute_length: 20.0 }, 6.0);
    let c6_min = [-28.0_f32, -12.0, -14.0];
    let c6_max = [28.0_f32, 12.0, 0.0];
    vol.reset(&queue);
    let holes_c6 = [
        (-20.0, CycleType::Drill, &t_d8, 0u32),
        (-10.0, CycleType::CounterBore, &t_d6_flat, 1u32),
        (0.0, CycleType::Peck, &t_d8, 2u32),
        (10.0, CycleType::ChipBreak, &t_d8, 3u32),
        (20.0, CycleType::Bore, &t_d3, 4u32),
    ];
    for &(hx, cyc, tool, op_i) in &holes_c6 {
        let tp = Drilling5Axis.generate(&box_model, tool, &machine, &DrillingParams {
            holes: vec![Hole { position: Point3::new(hx, 0.0, 0.0), axis: Vector3::z(), depth: 9.0 }],
            cycle: cyc,
            dwell: if cyc == CycleType::CounterBore { 1.5 } else { 0.0 },
            peck_depth: 3.0,
            chipbreak_retract: 1.0,
            feed_rate: 160.0,
            ..Default::default()
        }).unwrap().remove(0);
        carve_tp(&device, &queue, &vol, &bg, c6_min, c6_max, &tp, tool, op_i, false);
    }
    let c6_tags = read_tags(&device, &queue, &vol);
    let c6_vol_mm3 = count_removed(&c6_tags) as f64
        * ((c6_max[0] - c6_min[0]) / nx as f32) as f64
        * ((c6_max[1] - c6_min[1]) / ny as f32) as f64
        * ((c6_max[2] - c6_min[2]) / nz as f32) as f64;
    slice_front_y_to_air(&device, &queue, &vol, ny / 2);
    renderer.render_to_png(&device, &queue, &vol, c6_min, c6_max, RenderOptions { material_kind: 2.0, op_colors: true, azimuth: -1.52, elevation: 0.30, zoom: 1.02, ..Default::default() }, &out.join("c6_drill_cycles.png"));
    summary.insert("c6_drill_cycles".into(), serde_json::json!({"gpu_removed_mm3": c6_vol_mm3}));

    // C7: DiamondDrag 90° & 120° — hard zero M3/M4 check across ALL 7 posts!
    let t_dd90 = mk_tool(31, "DiamondDrag 90°", ToolShape::DiamondDrag { included_angle_deg: 90.0, tip_radius_mm: 0.1, spring_preload_mm: 2.0, flute_length: 4.0 }, 6.0);
    let dd_tp = DiamondDragEngrave {
        paths: vec![
            (star_ring(0.0, 0.0, 14.0, 6.0, 8), true),
            (rect_ring(-18.0, -14.0, 36.0, 28.0), true),
        ],
    }
    .generate(&box_model, &t_dd90, &machine, &DiamondDragParams {
        surface_z: 0.0,
        spring_compression_mm: 0.8,
        safe_z: 4.0,
        feed_rate: 1200.0,
        plunge_rate: 300.0,
        ..Default::default()
    })
    .unwrap()
    .remove(0);
    for &post_name in &ALL_POSTS {
        let mut m = machine.clone();
        m.post_processor = post_name.into();
        let nc = openmill_post::get_post(post_name).process_toolpath(&dd_tp, &m).unwrap();
        let has_spindle = nc.iter().any(|(l, _)| l.contains("M3") || l.contains("M4") || l.contains("M03") || l.contains("M04"));
        assert!(!has_spindle, "DiamondDrag MUST NOT start spindle on {post_name}!");
    }
    let c7_min = [-22.0_f32, -18.0, -4.0];
    let c7_max = [22.0_f32, 18.0, 0.0];
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c7_min, c7_max, &dd_tp, &t_dd90, 0, true);
    renderer.render_to_png(&device, &queue, &vol, c7_min, c7_max, RenderOptions { material_kind: 4.0, op_colors: false, use_v_surface: true, azimuth: -1.15, elevation: 1.05, zoom: 0.90 }, &out.join("c7_diamond_drag.png"));
    summary.insert("c7_diamond_drag".into(), serde_json::json!({"points": dd_tp.points.len(), "spindle_blocked_all_7_posts": true}));

    // C8: FormTool (Ogee & Roundover R4) — GPU shape_id=7 cross-section!
    let t_ogee = mk_tool(32, "Ogee FormTool", ToolShape::FormTool {
        name: "Ogee".into(),
        profile: vec![(0.0, 1.0), (1.5, 3.2), (3.0, 2.0), (4.5, 4.2), (6.0, 5.0)],
        flute_length: 6.0,
    }, 6.0);
    let t_round = mk_tool(33, "Roundover R4", ToolShape::FormTool {
        name: "Roundover R4".into(),
        profile: vec![(0.0, 1.0), (1.0, 2.6), (2.0, 3.7), (3.0, 4.4), (4.0, 5.0)],
        flute_length: 5.0,
    }, 6.0);
    t_ogee.shape.validate_profile().unwrap();
    t_round.shape.validate_profile().unwrap();
    let frame_ogee = Profile2D { source: Profile2DSource::Paths(vec![(vec![[-18.0, -8.0], [18.0, -8.0]], false)]) }
        .generate(&box_model, &t_ogee, &machine, &Profile2DParams { side: ProfileSide::OnLine, cut_depth_mm: 5.5, step_down_mm: 5.5, ..Default::default() })
        .unwrap().remove(0);
    let frame_round = Profile2D { source: Profile2DSource::Paths(vec![(vec![[-18.0, 8.0], [18.0, 8.0]], false)]) }
        .generate(&box_model, &t_round, &machine, &Profile2DParams { side: ProfileSide::OnLine, cut_depth_mm: 4.5, step_down_mm: 4.5, ..Default::default() })
        .unwrap().remove(0);
    let c8_min = [-22.0_f32, -16.0, -10.0];
    let c8_max = [22.0_f32, 16.0, 0.0];
    vol.reset(&queue);
    carve_tp(&device, &queue, &vol, &bg, c8_min, c8_max, &frame_ogee, &t_ogee, 0, false);
    carve_tp(&device, &queue, &vol, &bg, c8_min, c8_max, &frame_round, &t_round, 1, false);
    slice_front_y_to_air(&device, &queue, &vol, ny / 4);
    renderer.render_to_png(&device, &queue, &vol, c8_min, c8_max, RenderOptions { material_kind: 0.0, op_colors: true, azimuth: -1.45, elevation: 0.42, zoom: 0.98, ..Default::default() }, &out.join("c8_formtool_ogee_roundover.png"));
    summary.insert("c8_formtool".into(), serde_json::json!({
        "ogee_pts": frame_ogee.points.len(),
        "roundover_pts": frame_round.points.len(),
        "ogee_posts": export_posts_ok(&frame_ogee, &machine, &["GRBL", "LinuxCNC"]),
    }));

    std::fs::write(out.join("block_c_summary.json"), serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
}

// ── BLOCK D: Multi-Op Plaque (D1) & Multi-Part Nested Sheet (D2) ────────────

#[test]
#[ignore = "requires a Vulkan GPU"]
fn audit_block_d_multipart_and_multiop() {
    let out = out_dir();
    let (device, queue) = create_gpu();
    let renderer = OffscreenVoxelRenderer::new(&device, RENDER_W, RENDER_H);
    let machine = audit_machine();
    let mut summary = serde_json::Map::new();

    // ── D1: 5-operation complete plaque (120×70×14 mm) ──
    let cols = 81usize;
    let rows = 51usize;
    let mut d1_z = vec![0.0_f64; cols * rows];
    for r in 0..rows {
        let y = -25.0 + r as f64;
        for c in 0..cols {
            let x = -40.0 + c as f64;
            let dist = ((x + 18.0) / 14.0).hypot(y / 14.0);
            d1_z[r * cols + c] = if dist < 1.0 { 5.0 * (1.0 - dist * dist).sqrt() } else { 0.0 };
        }
    }
    let d1_hf = Heightfield { cols, rows, origin: [-40.0, -25.0], pixel_size_mm: 1.0, z: d1_z };
    let d1_model = WorkpieceModel::new(
        d1_hf.to_tri_mesh(-9.0).unwrap(),
        StockShape::FixedBox { width: 120.0, depth: 70.0, height: 14.0 },
    );
    let t_flat6 = Tool::flat_end(1, "6mm Flat", 6.0, 22.0);
    let t_ball1 = Tool::ball_end(2, "1mm Ball", 1.0, 15.0);
    let t_v60 = mk_tool(3, "V-bit 60°", ToolShape::ChamferMill { tip_diameter: 0.0, diameter: 12.0, taper_angle: 60.0, flute_length: 14.0 }, 6.0);
    let t_drill5 = mk_tool(4, "Drill Ø5", ToolShape::Drill { diameter: 5.0, point_angle: 118.0, flute_length: 20.0 }, 5.0);
    let t_flat4 = Tool::flat_end(5, "4mm Flat", 4.0, 20.0);

    let op0 = ReliefRoughing { heightfield: d1_hf.clone(), boundary: Some(Region2::new(vec![rect_ring(-36.0, -18.0, 36.0, 36.0)], 0.01).unwrap()) }
        .generate(&d1_model, &t_flat6, &machine, &ReliefRoughingParams { step_over: 2.5, step_down: 2.5, stock_to_leave: 0.5, pattern: ReliefRoughingPattern::ZLevelOffset, ..Default::default() })
        .unwrap();
    let op1 = ReliefFinishing { heightfield: d1_hf.clone(), boundary: Some(Region2::new(vec![rect_ring(-36.0, -18.0, 36.0, 36.0)], 0.01).unwrap()), previous_tool: None }
        .generate(&d1_model, &t_ball1, &machine, &ReliefFinishingParams { step_over: 0.9, sample_step_mm: 0.75, ..Default::default() })
        .unwrap();
    let op2 = OutlineVCarve { region: Region2::new(vec![star_ring(22.0, 0.0, 14.0, 6.0, 6)], 0.01).unwrap() }
        .generate(&d1_model, &t_v60, &machine, &OutlineVCarveParams {
            reference_z: 5.0,
            max_depth: 5.0,
            step_down: 1.5,
            flat_bottom: Some(FlatBottomParams { depth_mm: 3.5, ..Default::default() }),
            ..Default::default()
        })
        .unwrap();
    let corner_holes = vec![
        Hole { position: Point3::new(-48.0, -25.0, 5.0), axis: Vector3::z(), depth: 12.0 },
        Hole { position: Point3::new(48.0, -25.0, 5.0), axis: Vector3::z(), depth: 12.0 },
        Hole { position: Point3::new(-48.0, 25.0, 5.0), axis: Vector3::z(), depth: 12.0 },
        Hole { position: Point3::new(48.0, 25.0, 5.0), axis: Vector3::z(), depth: 12.0 },
    ];
    let op3 = Drilling5Axis.generate(&d1_model, &t_drill5, &machine, &DrillingParams { holes: corner_holes, cycle: CycleType::Peck, peck_depth: 4.0, feed_rate: 180.0, ..Default::default() })
        .unwrap();
    let op4 = Profile2D { source: Profile2DSource::Region(Region2::new(vec![rect_ring(-54.0, -30.0, 108.0, 60.0)], 0.01).unwrap()) }
        .generate(&d1_model, &t_flat4, &machine, &Profile2DParams {
            side: ProfileSide::Outside,
            start_z: 5.0,
            cut_depth_mm: 13.5,
            step_down_mm: 4.5,
            tabs: Some(TabConfig { count: 4, width_mm: 5.0, height_mm: 2.0, three_d_tabs: false }),
            ..Default::default()
        })
        .unwrap();

    let d1_min = [-60.0_f32, -35.0, -9.0];
    let d1_max = [60.0_f32, 35.0, 5.0];
    let vol_d1 = VoxelVolume::new(&device, [192, 112, 40], &renderer.view_bgl, wgpu::TextureFormat::Rgba8Unorm);
    let bg_d1 = vol_d1.bind(&device, true);
    vol_d1.reset(&queue);
    let mut prev = read_tags(&device, &queue, &vol_d1);
    let d1_ops: [(&str, &Tool, &[Toolpath]); 5] = [
        ("d1_stage1_rough", &t_flat6, &op0),
        ("d1_stage2_finish", &t_ball1, &op1),
        ("d1_stage3_vcarve", &t_v60, &op2),
        ("d1_stage4_drill", &t_drill5, &op3),
        ("d1_stage5_cutout", &t_flat4, &op4),
    ];
    let mut d1_stage_metrics = Vec::new();
    for (i, (label, tool, tps)) in d1_ops.iter().enumerate() {
        let mut pts = 0usize;
        for tp in *tps {
            pts += tp.points.len();
            carve_tp(&device, &queue, &vol_d1, &bg_d1, d1_min, d1_max, tp, tool, i as u32, false);
        }
        let cur = read_tags(&device, &queue, &vol_d1);
        let rev = count_reverted(&prev, &cur);
        assert_eq!(rev, 0, "D1 stage {label} reverted {rev} voxels!");
        renderer.render_to_png(&device, &queue, &vol_d1, d1_min, d1_max, RenderOptions {
            material_kind: 0.0,
            op_colors: true,
            use_v_surface: false,
            azimuth: -1.10,
            elevation: 0.88,
            zoom: 0.94,
        }, &out.join(format!("{label}.png")));
        d1_stage_metrics.push(serde_json::json!({
            "stage": label,
            "toolpaths": tps.len(),
            "removed": count_removed(&cur),
            "reverted": rev,
            "points": pts,
        }));
        prev = cur;
    }

    // Verify Job save/load .omp round-trip + HTML setup sheet
    let mut job = Job {
        name: "Plaque 5-Op Audit".into(),
        machine: machine.clone(),
        stock: StockDef::FixedBox { width: 120.0, depth: 70.0, height: 14.0 },
        tools: vec![t_flat6.clone(), t_ball1.clone(), t_v60.clone(), t_drill5.clone(), t_flat4.clone()],
        ..Default::default()
    };
    for (idx, (label, tool, _)) in d1_ops.iter().enumerate() {
        let op: Operation = serde_json::from_value(serde_json::json!({
            "id": format!("op_{idx}"),
            "name": *label,
            "tool_id": tool.id,
            "strategy": "Custom",
            "params": {},
            "spindle_speed": 12000.0,
            "enabled": true
        })).unwrap();
        job.operations.push(op);
    }
    let tmp = tempfile::tempdir().unwrap();
    let omp_path = tmp.path().join("plaque_5op.omp");
    crate::bundle::save_bundle(&omp_path, &job, None).unwrap();
    let reloaded = crate::bundle::load_bundle(&omp_path).unwrap();
    assert_eq!(reloaded.job.operations.len(), 5);
    assert_eq!(reloaded.job.tools.len(), 5);
    let all_tps = vec![op0.clone(), op1.clone(), op2.clone(), op3.clone(), op4.clone()];
    let timing = crate::setup_sheet::JobTiming::default();
    let html = crate::setup_sheet::render_html(&job, &all_tps, &timing);
    assert!(html.contains("Plaque 5-Op Audit"));

    // Multi-op NC check (full toolpath list per operation)
    let mut m6_counts = serde_json::Map::new();
    for post_name in ["LinuxCNC", "GRBL", "FluidNC", "Fanuc"] {
        let mut lines = 0usize;
        for (_, _tool, tps) in &d1_ops {
            let mut m = machine.clone();
            m.post_processor = post_name.into();
            for tp in *tps {
                lines += openmill_post::get_post(post_name).process_toolpath(tp, &m).unwrap().len();
            }
        }
        m6_counts.insert(post_name.into(), serde_json::json!(lines));
    }
    summary.insert("d1_plaque_5op".into(), serde_json::json!({
        "stages": d1_stage_metrics,
        "nc_total_lines": m6_counts,
        "omp_roundtrip": true,
        "setup_sheet_bytes": html.len(),
    }));

    // ── D2: Multi-part nested sheet (3 parts on 160×80×12 mm blank) ──
    let d2_min = [-80.0_f32, -40.0, -12.0];
    let d2_max = [80.0_f32, 40.0, 0.0];
    let d2_model = WorkpieceModel::new(
        parry3d::shape::TriMesh::from(parry3d::shape::Cuboid::new(Vector3::new(80.0, 40.0, 6.0))),
        StockShape::FixedBox { width: 160.0, depth: 80.0, height: 12.0 },
    );
    let mut med_z = vec![-3.0_f64; 41 * 41];
    for r in 0..41 {
        for c in 0..41 {
            let x = c as f64 - 20.0;
            let y = r as f64 - 20.0;
            let d = x.hypot(y);
            if d < 16.0 {
                med_z[r * 41 + c] = -3.0 + 3.0 * (1.0 - (d / 16.0).powi(2)).sqrt();
            }
        }
    }
    let med_hf = Heightfield { cols: 41, rows: 41, origin: [-70.0, -20.0], pixel_size_mm: 1.0, z: med_z };
    let p1_rough = ReliefRoughing { heightfield: med_hf.clone(), boundary: None }
        .generate(&d2_model, &t_flat4, &machine, &ReliefRoughingParams { step_over: 2.0, step_down: 2.0, stock_to_leave: 0.4, ..Default::default() })
        .unwrap();
    let p1_fin = ReliefFinishing { heightfield: med_hf, boundary: None, previous_tool: None }
        .generate(&d2_model, &t_ball1, &machine, &ReliefFinishingParams { step_over: 1.2, sample_step_mm: 1.0, ..Default::default() })
        .unwrap();
    let p2_vcarve = OutlineVCarve { region: Region2::new(vec![star_ring(0.0, 0.0, 20.0, 9.0, 8)], 0.01).unwrap() }
        .generate(&d2_model, &t_v60, &machine, &OutlineVCarveParams {
            reference_z: 0.0,
            max_depth: 5.0,
            step_down: 1.5,
            flat_bottom: Some(FlatBottomParams { depth_mm: 3.0, ..Default::default() }),
            ..Default::default()
        })
        .unwrap();
    let p3_pocket = Pocket2D { region: Region2::new(vec![rect_ring(36.0, -14.0, 28.0, 28.0)], 0.01).unwrap() }
        .generate(&d2_model, &t_flat4, &machine, &Pocket2DParams { cut_depth_mm: 4.0, step_down_mm: 2.0, ..Default::default() })
        .unwrap();
    let p3_drill = Drilling5Axis.generate(&d2_model, &t_drill5, &machine, &DrillingParams {
        holes: vec![
            Hole { position: Point3::new(50.0, -24.0, 0.0), axis: Vector3::z(), depth: 11.0 },
            Hole { position: Point3::new(50.0, 24.0, 0.0), axis: Vector3::z(), depth: 11.0 },
        ],
        cycle: CycleType::Peck, peck_depth: 4.0, feed_rate: 180.0, ..Default::default()
    }).unwrap();
    let p3_cut = Profile2D { source: Profile2DSource::Region(Region2::new(vec![rect_ring(30.0, -32.0, 40.0, 64.0)], 0.01).unwrap()) }
        .generate(&d2_model, &t_flat4, &machine, &Profile2DParams {
            side: ProfileSide::Outside, cut_depth_mm: 11.5, step_down_mm: 4.0,
            tabs: Some(TabConfig { count: 4, width_mm: 4.0, height_mm: 1.5, three_d_tabs: false }), ..Default::default()
        })
        .unwrap();

    let vol_d2 = VoxelVolume::new(&device, [192, 96, 32], &renderer.view_bgl, wgpu::TextureFormat::Rgba8Unorm);
    let bg_d2 = vol_d2.bind(&device, true);
    vol_d2.reset(&queue);
    let mut prev2 = read_tags(&device, &queue, &vol_d2);
    for (i, (tool, tps)) in [
        (&t_flat4, p1_rough.as_slice()),
        (&t_ball1, p1_fin.as_slice()),
        (&t_v60, p2_vcarve.as_slice()),
        (&t_flat4, p3_pocket.as_slice()),
        (&t_drill5, p3_drill.as_slice()),
        (&t_flat4, p3_cut.as_slice()),
    ].into_iter().enumerate() {
        for tp in tps {
            carve_tp(&device, &queue, &vol_d2, &bg_d2, d2_min, d2_max, tp, tool, i as u32, false);
        }
        let cur = read_tags(&device, &queue, &vol_d2);
        assert_eq!(count_reverted(&prev2, &cur), 0);
        prev2 = cur;
    }
    renderer.render_to_png(&device, &queue, &vol_d2, d2_min, d2_max, RenderOptions {
        material_kind: 1.0,
        op_colors: true,
        use_v_surface: false,
        azimuth: -1.12,
        elevation: 0.90,
        zoom: 0.95,
    }, &out.join("d2_multipart_sheet.png"));
    summary.insert("d2_multipart_sheet".into(), serde_json::json!({
        "removed_voxels": count_removed(&prev2),
        "parts": 3,
        "ops": 6,
    }));

    std::fs::write(out.join("block_d_summary.json"), serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
}
