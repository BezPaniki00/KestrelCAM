//! 3D viewport: orbit camera, grid, mesh rendering via wgpu render-to-texture.

use bytemuck::{Pod, Zeroable};
use eframe::egui;
use eframe::egui_wgpu;
use eframe::wgpu;
use eframe::wgpu::util::DeviceExt;

// ── Vertex ──────────────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
}

const VERTEX_ATTRS: [wgpu::VertexAttribute; 3] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 12,
        shader_location: 1,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 24,
        shader_location: 2,
    },
];

pub fn plan_tool_color(slot: usize) -> [f32; 3] {
    const COLORS: [[f32; 3]; 4] = [
        [0.98, 0.52, 0.12],
        [0.98, 0.82, 0.15],
        [0.29, 0.58, 0.96],
        [0.94, 0.28, 0.26],
    ];
    COLORS[slot % COLORS.len()]
}

fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &VERTEX_ATTRS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StockRenderMode {
    #[default]
    Auto,
    Solid,
    Translucent,
    Wireframe,
}

/// Map a material preset ID into a GPU shader material index.
/// 0 = Hardwood (Oak/Maple), 1 = Softwood (Pine), 2 = Aluminum,
/// 3 = Steel, 4 = Brass, 5 = Plastic (HDPE/Acetal), 6 = Wax/Foam.
pub fn material_kind_from_id(id: Option<&str>) -> f32 {
    match id.unwrap_or("hardwood") {
        "hardwood" => 0.0,
        "softwood" => 1.0,
        "al-6061" | "al-7075" => 2.0,
        "steel-1018" => 3.0,
        "brass-360" => 4.0,
        "hdpe" | "acetal" => 5.0,
        "wax" => 6.0,
        _ => 0.0,
    }
}

pub struct ViewportRenderParams<'a> {
    pub camera: &'a OrbitCamera,
    pub width: u32,
    pub height: u32,
    pub sim_progress: f32,
    pub show_full_path: bool,
    pub show_toolpath: bool,
    pub show_target_ghost: bool,
    pub show_mesh: bool,
    pub show_voxel: bool,
    pub show_envelope: bool,
    pub show_iso_surface: bool,
    pub show_spoilboard: bool,
    pub show_guides: bool,
    pub stock_render_mode: StockRenderMode,
    pub stock_opacity: f32,
    pub material_kind: f32,
}

// ── Uniforms ────────────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    /// xyz = key light direction, w = procedural stock material kind (0..=6)
    light_dir: [f32; 4],
    /// xyz = camera eye world position, w = translucent stock opacity (0..=1)
    camera_pos: [f32; 4],
    viewport: [f32; 4],
}

// ── WGSL shader ─────────────────────────────────────────────────────────────

const SHADER_SRC: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    camera_pos: vec4<f32>,
    viewport: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct BgOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_bg(@builtin(vertex_index) vid: u32) -> BgOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = pos[vid];
    var out: BgOut;
    out.clip_pos = vec4<f32>(p, 0.9999, 1.0);
    out.uv = p * 0.5 + vec2<f32>(0.5, 0.5);
    return out;
}

@fragment
fn fs_bg(in: BgOut) -> @location(0) vec4<f32> {
    let d = length(in.uv - vec2<f32>(0.5, 0.58));
    let glow = clamp(1.0 - d * 1.15, 0.0, 1.0);
    let center_col = vec3<f32>(0.090, 0.108, 0.135);
    let edge_col   = vec3<f32>(0.032, 0.040, 0.057);
    return vec4<f32>(mix(edge_col, center_col, glow), 1.0);
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4(position, 1.0);
    out.world_pos = position;
    out.normal = normal;
    out.color = color;
    return out;
}

@fragment
fn fs_lit(in: VsOut) -> @location(0) vec4<f32> {
    let n_len = length(in.normal);
    let n = select(vec3<f32>(0.0, 0.0, 1.0), in.normal / n_len, n_len > 1e-4);
    let l_key = normalize(u.light_dir.xyz);
    let l_fill = normalize(vec3<f32>(-0.65, -0.35, 0.45));
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let key_diff = max(dot(n, l_key), 0.0);
    let fill_diff = max(dot(n, l_fill), 0.0) * 0.28;
    let hemi = (n.z * 0.5 + 0.5) * 0.20 + 0.18;
    let h = normalize(l_key + v);
    let spec = pow(max(dot(n, h), 0.0), 28.0) * 0.18;
    let fresnel = pow(max(1.0 - clamp(dot(n, v), 0.0, 1.0), 0.0), 3.0) * 0.06;
    let col = in.color * (hemi + key_diff * 0.65 + fill_diff) + vec3<f32>(spec + fresnel);
    return vec4<f32>(col, 1.0);
}

fn procedural_stock_color(p: vec3<f32>, kind: i32) -> vec3<f32> {
    if (kind == 0 || kind == 1) {
        let warp = sin(p.x * 0.11 + p.z * 0.25) * 1.6 + sin(p.y * 0.05) * 0.9;
        let ring = sin((p.y * 0.65 + warp) * 1.45) * 0.5 + 0.5;
        let fine = sin(p.y * 5.2 + p.x * 0.35 + warp * 2.0) * 0.5 + 0.5;
        let t = ring * 0.72 + fine * 0.28;
        if (kind == 0) {
            return mix(vec3<f32>(0.45, 0.27, 0.13), vec3<f32>(0.71, 0.49, 0.26), t);
        } else {
            return mix(vec3<f32>(0.68, 0.49, 0.25), vec3<f32>(0.89, 0.74, 0.48), t);
        }
    }
    if (kind == 2) {
        let streak = sin(p.y * 3.8 + sin(p.x * 0.15) * 2.0) * 0.04;
        return vec3<f32>(0.68 + streak, 0.71 + streak, 0.75 + streak);
    }
    if (kind == 3) {
        let streak = sin(p.x * 3.2 + p.y * 1.4) * 0.03;
        return vec3<f32>(0.36 + streak, 0.39 + streak, 0.43 + streak);
    }
    if (kind == 4) {
        let streak = sin(p.y * 3.0) * 0.03;
        return vec3<f32>(0.80 + streak, 0.62 + streak, 0.24);
    }
    if (kind == 5) {
        return vec3<f32>(0.84, 0.85, 0.86);
    }
    return vec3<f32>(0.85, 0.64, 0.22);
}

@fragment
fn fs_stock(in: VsOut) -> @location(0) vec4<f32> {
    let n_len = length(in.normal);
    let n = select(vec3<f32>(0.0, 0.0, 1.0), in.normal / n_len, n_len > 1e-4);
    let l_key = normalize(u.light_dir.xyz);
    let l_fill = normalize(vec3<f32>(-0.65, -0.35, 0.45));
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let key_diff = max(dot(n, l_key), 0.0);
    let fill_diff = max(dot(n, l_fill), 0.0) * 0.30;
    let hemi = (n.z * 0.5 + 0.5) * 0.22 + 0.18;
    let kind = i32(round(u.light_dir.w));
    let base = procedural_stock_color(in.world_pos, kind);
    let h = normalize(l_key + v);
    let spec_pow = select(18.0, 52.0, kind >= 2 && kind <= 4);
    let spec_str = select(0.10, 0.32, kind >= 2 && kind <= 4);
    let spec = pow(max(dot(n, h), 0.0), spec_pow) * spec_str;
    let fresnel = pow(max(1.0 - clamp(dot(n, v), 0.0, 1.0), 0.0), 2.5);
    let lit = base * (hemi + key_diff * 0.66 + fill_diff) + vec3<f32>(spec) + vec3<f32>(0.98, 0.58, 0.16) * (fresnel * 0.09);
    let op = clamp(u.camera_pos.w, 0.08, 1.0);
    let alpha = select(clamp(op + fresnel * 0.22, 0.08, 0.94), 1.0, op >= 0.95);
    return vec4<f32>(lit, alpha);
}

@fragment
fn fs_flat(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}

// Draw a rounded stroke in framebuffer pixels. Use the existing pair of
// line vertices as a single instance. Draw all borders before the cores so
// that short segments and junctions do not get a row of dark seams.
struct PathOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(linear) local: vec2<f32>,
    @location(1) @interpolate(flat) extent: vec2<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
};

@vertex
fn vs_path(@builtin(vertex_index) vertex: u32,
           @location(0) start: vec3<f32>, @location(1) end: vec3<f32>,
           @location(2) color: vec3<f32>, @location(3) style: vec3<f32>) -> PathOut {
    var out: PathOut;
    if (u.viewport.z > 0. && style.y != u.viewport.z) || (u.viewport.w < 0.5 && style.z > 0.) {
        out.pos = vec4(0., 0., -1., 1.);
        return out;
    }
    var a = u.view_proj * vec4(start, 1.);
    var b = u.view_proj * vec4(end, 1.);
    // Clip at the near plane before expanding into a quad in screen space.
    if (a.z < 0. && b.z < 0.) {
        out.pos = vec4(0., 0., -1., 1.);
        return out;
    }
    if (a.z < 0.) { a = mix(a, b, -a.z / (b.z - a.z)); }
    if (b.z < 0.) { b = mix(b, a, -b.z / (a.z - b.z)); }
    let half_size = u.viewport.xy * 0.5;
    let delta = (b.xy / b.w - a.xy / a.w) * half_size;
    let span = length(delta);
    let axis = select(vec2(1., 0.), delta / max(0.00001, span), span > 0.00001);
    let n = vec2(-axis.y, axis.x);
    let i = vertex % 6u;
    let last = i == 1u || i == 2u || i == 4u;
    let side = select(-1., 1., i == 2u || i == 4u || i == 5u);
    let core = vertex >= 6u;
    let radius = style.x + select(0.85, 0., core);
    let pad = radius + 0.65;
    let base = select(a, b, last);
    let offset = vec2(select(-pad, pad, last), side * pad);
    let shift = (offset.x * axis + offset.y * n) / half_size;
    out.pos = base + vec4(shift * base.w, 0., 0.);
    out.local = offset + vec2(select(0., span, last), 0.);
    out.extent = vec2(span, radius);
    out.color = select(vec3(0.013, 0.018, 0.026), color, core);
    return out;
}

@fragment
fn fs_path(in: PathOut) -> @location(0) vec4<f32> {
    let point = vec2(clamp(in.local.x, 0., in.extent.x), 0.);
    let d = distance(in.local, point) - in.extent.y;
    return vec4(in.color, 1. - smoothstep(-0.55, 0.55, d));
}

// Ghost / X-ray mesh: a translucent always-visible silhouette of the part,
// used in Simulation view so the user can see where the tool is relative to
// the finished part shape even when stock material is between camera and part.
@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let l = normalize(u.light_dir.xyz);
    let facing = abs(dot(n, l)) * 0.5 + 0.5;
    let tint   = vec3<f32>(0.98, 0.35, 0.16);
    return vec4<f32>(tint * facing, 0.42);
}
"#;

// ── Orbit camera ────────────────────────────────────────────────────────────

pub struct OrbitCamera {
    pub target: [f32; 3],
    pub distance: f32,
    pub azimuth: f32,
    pub elevation: f32,
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: [0.0, 0.0, 0.0],
            distance: 150.0,
            azimuth: 0.8,   // ~45 deg
            elevation: 0.5, // ~30 deg
            fov_y: 0.8,     // ~45 deg
        }
    }
}

impl OrbitCamera {
    pub fn eye(&self) -> [f32; 3] {
        let ce = self.elevation.cos();
        [
            self.target[0] + self.distance * ce * self.azimuth.cos(),
            self.target[1] + self.distance * ce * self.azimuth.sin(),
            self.target[2] + self.distance * self.elevation.sin(),
        ]
    }

    pub fn view_proj(&self, aspect: f32) -> [[f32; 4]; 4] {
        let view = look_at(self.eye(), self.target, [0.0, 0.0, 1.0]);
        let proj = perspective(self.fov_y, aspect, 0.1, 50000.0);
        mat4_mul(proj, view)
    }

    /// Build a world-space ray from a 2D point inside the viewport rect.
    /// `(rect_x, rect_y)` is the viewport size in pixels; `(px, py)` is the
    /// click position relative to the rect's top-left corner.
    /// Returns `(origin, direction)` with `direction` unit-length.
    pub fn ray_from_screen(
        &self,
        px: f32,
        py: f32,
        rect_w: f32,
        rect_h: f32,
    ) -> (nalgebra::Point3<f32>, nalgebra::Vector3<f32>) {
        let aspect = rect_w / rect_h.max(1.0);

        // Pull the same VP matrix as the GPU sees.
        let vp_arr = self.view_proj(aspect);
        let vp = nalgebra::Matrix4::from_columns(&[
            nalgebra::Vector4::new(vp_arr[0][0], vp_arr[0][1], vp_arr[0][2], vp_arr[0][3]),
            nalgebra::Vector4::new(vp_arr[1][0], vp_arr[1][1], vp_arr[1][2], vp_arr[1][3]),
            nalgebra::Vector4::new(vp_arr[2][0], vp_arr[2][1], vp_arr[2][2], vp_arr[2][3]),
            nalgebra::Vector4::new(vp_arr[3][0], vp_arr[3][1], vp_arr[3][2], vp_arr[3][3]),
        ]);
        let inv = vp.try_inverse().unwrap_or_else(nalgebra::Matrix4::identity);

        // Pixel → NDC. NDC y is flipped relative to screen y.
        let nx = (px / rect_w) * 2.0 - 1.0;
        let ny = -((py / rect_h) * 2.0 - 1.0);

        // Unproject near (z = 0 in NDC) and far (z = 1).
        let near_clip = nalgebra::Vector4::new(nx, ny, 0.0, 1.0);
        let far_clip = nalgebra::Vector4::new(nx, ny, 1.0, 1.0);
        let near_w = inv * near_clip;
        let far_w = inv * far_clip;
        let near = nalgebra::Point3::new(
            near_w.x / near_w.w,
            near_w.y / near_w.w,
            near_w.z / near_w.w,
        );
        let far = nalgebra::Point3::new(far_w.x / far_w.w, far_w.y / far_w.w, far_w.z / far_w.w);
        let dir = (far - near).normalize();
        (near, dir)
    }

    /// Handle mouse drag and scroll for orbit/pan/zoom.
    #[allow(dead_code)]
    pub fn handle_input(&mut self, response: &egui::Response, scroll: f32) {
        self.handle_input_with_orbit(response, scroll, true);
    }

    /// Handle mouse drag and scroll, optionally disabling primary-button orbit (e.g. during 3D sculpt strokes).
    pub fn handle_input_with_orbit(
        &mut self,
        response: &egui::Response,
        scroll: f32,
        allow_primary_orbit: bool,
    ) {
        // Left drag: orbit
        if allow_primary_orbit && response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta();
            self.azimuth -= d.x * 0.005;
            self.elevation = (self.elevation + d.y * 0.005).clamp(-1.5, 1.5);
        }
        // Middle drag or right drag: pan
        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            let d = response.drag_delta();
            let speed = self.distance * 0.0015;
            let right = [self.azimuth.sin(), -self.azimuth.cos(), 0.0];
            self.target[0] += right[0] * d.x * speed;
            self.target[1] += right[1] * d.x * speed;
            self.target[2] += d.y * speed;
        }
        // Scroll: zoom
        if scroll.abs() > 0.0 {
            self.distance *= 1.0 - scroll * 0.002;
            self.distance = self.distance.clamp(1.0, 50000.0);
        }
    }

    /// Centre the camera on a bounding box.
    pub fn focus_on_aabb(&mut self, mins: [f32; 3], maxs: [f32; 3]) {
        self.target = [
            (mins[0] + maxs[0]) * 0.5,
            (mins[1] + maxs[1]) * 0.5,
            (mins[2] + maxs[2]) * 0.5,
        ];
        let dx = maxs[0] - mins[0];
        let dy = maxs[1] - mins[1];
        let dz = maxs[2] - mins[2];
        let diag = (dx * dx + dy * dy + dz * dz).sqrt();
        self.distance = diag * 1.5;
    }

    // ── Camera presets ────────────────────────────────────────────────────
    //
    // Standard machinist views. The azimuth/elevation values lock the
    // camera to the principal planes; distance and target are left alone
    // so the user keeps whatever framing they had after orbiting.

    /// Top-down view (+Z toward camera). The default "WCS top" most
    /// CAM software opens with.
    pub fn view_top(&mut self) {
        self.azimuth = -std::f32::consts::FRAC_PI_2;
        self.elevation = std::f32::consts::FRAC_PI_2 - 0.001;
    }
    /// Bottom-up view (-Z toward camera).
    pub fn view_bottom(&mut self) {
        self.azimuth = -std::f32::consts::FRAC_PI_2;
        self.elevation = -(std::f32::consts::FRAC_PI_2 - 0.001);
    }
    /// Looking along +Y toward the part — front elevation.
    pub fn view_front(&mut self) {
        self.azimuth = -std::f32::consts::FRAC_PI_2;
        self.elevation = 0.0;
    }
    /// Looking along -Y toward the part — back elevation.
    pub fn view_back(&mut self) {
        self.azimuth = std::f32::consts::FRAC_PI_2;
        self.elevation = 0.0;
    }
    /// Looking along -X toward the part — right side.
    pub fn view_right(&mut self) {
        self.azimuth = 0.0;
        self.elevation = 0.0;
    }
    /// Looking along +X toward the part — left side.
    pub fn view_left(&mut self) {
        self.azimuth = std::f32::consts::PI;
        self.elevation = 0.0;
    }
    /// Three-quarter isometric — the same starting orientation as the
    /// default camera. Use this as "go back to a sensible angle".
    pub fn view_iso(&mut self) {
        self.azimuth = 0.8;
        self.elevation = 0.5;
    }

    pub fn frame_material(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.focus_on_aabb(min, max);
        self.azimuth = -1.05;
        self.elevation = 0.91;
        self.distance *= 0.93;
    }
    /// Project a 3D world point into 2D screen coordinates inside `rect`.
    /// Returns `None` if behind the camera or outside valid clip space.
    pub fn project_to_screen(&self, world: [f32; 3], rect: egui::Rect) -> Option<egui::Pos2> {
        let aspect = (rect.width() / rect.height().max(1.0)).max(0.01);
        let vp = self.view_proj(aspect);
        let clip_x = vp[0][0] * world[0] + vp[1][0] * world[1] + vp[2][0] * world[2] + vp[3][0];
        let clip_y = vp[0][1] * world[0] + vp[1][1] * world[1] + vp[2][1] * world[2] + vp[3][1];
        let clip_z = vp[0][2] * world[0] + vp[1][2] * world[1] + vp[2][2] * world[2] + vp[3][2];
        let clip_w = vp[0][3] * world[0] + vp[1][3] * world[1] + vp[2][3] * world[2] + vp[3][3];
        if clip_w <= 1e-4 {
            return None;
        }
        let ndc_x = clip_x / clip_w;
        let ndc_y = clip_y / clip_w;
        let ndc_z = clip_z / clip_w;
        if !(0.0..=1.0).contains(&ndc_z) {
            return None;
        }
        let sx = rect.left() + (ndc_x * 0.5 + 0.5) * rect.width();
        let sy = rect.top() + (0.5 - ndc_y * 0.5) * rect.height();
        Some(egui::pos2(sx, sy))
    }
}

// ── Viewport renderer ───────────────────────────────────────────────────────

pub struct Viewport {
    bg_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    stock_opaque_pipeline: wgpu::RenderPipeline,
    stock_translucent_pipeline: wgpu::RenderPipeline,
    /// Translucent always-on-top mesh pipeline used in Sim view to show the
    /// part silhouette through the stock — lets the user spot tool-mesh
    /// collisions even when the stock voxel still has material in front.
    ghost_mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    plan_path_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    bind_group_layout: wgpu::BindGroupLayout,

    bed_buffer: wgpu::Buffer,
    bed_count: u32,

    grid_buffer: wgpu::Buffer,
    grid_count: u32,

    mesh_buffer: Option<wgpu::Buffer>,
    mesh_count: u32,

    stock_solid_buffer: Option<wgpu::Buffer>,
    stock_solid_count: u32,

    stock_buffer: Option<wgpu::Buffer>,
    stock_count: u32,
    pub stock_bounds: Option<([f32; 3], [f32; 3])>,
    rectangular_stock: bool,

    fixtures: Vec<openmill_core::Fixture>,
    selected_fixture: Option<usize>,
    fixture_geometry: Option<(wgpu::Buffer, u32)>,
    machine_drawing: Option<MachineDrawing>,

    origin_buffer: Option<wgpu::Buffer>,
    origin_count: u32,

    /// Wireframe box representing the machine's linear travel envelope. Drawn
    /// in a dim red so it reads as a hard limit, not a normal scene element.
    envelope_buffer: Option<wgpu::Buffer>,
    envelope_count: u32,

    /// Triangle-list buffer for the currently picked face cluster (yellow
    /// highlight overlay). Always rendered on top.
    pick_buffer: Option<wgpu::Buffer>,
    pick_count: u32,

    tool_buffer: Option<wgpu::Buffer>,
    tool_count: u32,

    path_buffer: Option<wgpu::Buffer>,
    path_count: u32,
    path_total_points: usize,
    path_segment_points: Vec<usize>,
    pub plan_tools: Vec<u32>,
    pub plan_only_tool: Option<u32>,
    pub plan_links: bool,

    collision_buffer: Option<wgpu::Buffer>,
    collision_count: u32,

    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    tex_size: [u32; 2],
    pub texture_id: egui::TextureId,
    target_format: wgpu::TextureFormat,
    voxel_volume: Option<crate::voxel::VoxelVolume>,
    v_surface_eligible: bool,
    model_stock_cache: crate::stock_cache::StockMaskCache,
    voxel_compute_bg: Option<wgpu::BindGroup>,
    voxel_render_bg: Option<wgpu::BindGroup>,
    voxel_uniforms: crate::voxel::VoxelUniforms,
    /// GPU marching-cubes extractor. Lazily created on the first stock
    /// upload (it depends on the wgpu device). Renders a smooth
    /// iso-surface mesh of the carved stock alongside (or in place of)
    /// the voxel ray-march.
    mc: Option<crate::marching_cubes::MarchingCubes>,
}

struct ViewportPipelines {
    bind_group_layout: wgpu::BindGroupLayout,
    bg_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    stock_opaque_pipeline: wgpu::RenderPipeline,
    stock_translucent_pipeline: wgpu::RenderPipeline,
    ghost_mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    plan_path_pipeline: wgpu::RenderPipeline,
}

fn build_viewport_pipelines(
    device: &wgpu::Device,
    target_format: wgpu::TextureFormat,
) -> ViewportPipelines {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("viewport_shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_SRC.into()),
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("viewport_bgl"),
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

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("viewport_pl"),
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
    });

    let depth_stencil = wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth32Float,
        depth_write_enabled: true,
        depth_compare: wgpu::CompareFunction::Less,
        stencil: Default::default(),
        bias: Default::default(),
    };

    let bg_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bg_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_bg",
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_bg",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mesh_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[vertex_layout()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_lit",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(depth_stencil.clone()),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let stock_opaque_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stock_opaque_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[vertex_layout()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_stock",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(depth_stencil.clone()),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let stock_translucent_pipeline =
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stock_translucent_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[vertex_layout()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_stock",
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

    let ghost_mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ghost_mesh_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[vertex_layout()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_ghost",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let create_line_pipeline = |label, depth_stencil| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[vertex_layout()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_flat",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            ..Default::default()
        },
        depth_stencil: Some(depth_stencil),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    let stride = std::mem::size_of::<Vertex>() as u64;
    let plan_path_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("plan path overlay"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_path",
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: 2 * stride,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &[
                    VERTEX_ATTRS[0],
                    wgpu::VertexAttribute { offset: stride, shader_location: 1, ..VERTEX_ATTRS[0] },
                    // The second endpoint stores the plan colour. Both
                    // vertex colours remain move-based in playback.
                    wgpu::VertexAttribute { offset: stride + 12, shader_location: 2, ..VERTEX_ATTRS[1] },
                    wgpu::VertexAttribute { shader_location: 3, ..VERTEX_ATTRS[1] },
                ],
            }],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_path",
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            depth_compare: wgpu::CompareFunction::Always,
            depth_write_enabled: false,
            ..depth_stencil.clone()
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    let line_pipeline = create_line_pipeline("line_pipeline", depth_stencil);


    ViewportPipelines {
        bind_group_layout,
        bg_pipeline,
        mesh_pipeline,
        stock_opaque_pipeline,
        stock_translucent_pipeline,
        ghost_mesh_pipeline,
        line_pipeline,
        plan_path_pipeline,
    }
}

#[cfg(test)]
pub(crate) fn validate_viewport_shaders(device: &wgpu::Device) {
    let _ = build_viewport_pipelines(device, wgpu::TextureFormat::Rgba8Unorm);
}

impl Viewport {
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let target_format = render_state.target_format;

        let ViewportPipelines {
            bind_group_layout,
            bg_pipeline,
            mesh_pipeline,
            stock_opaque_pipeline,
            stock_translucent_pipeline,
            ghost_mesh_pipeline,
            line_pipeline,
        plan_path_pipeline,
        } = build_viewport_pipelines(device, target_format);

        // Uniform buffer + bind group
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport_uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // Spoilboard T-slot machine bed + two-tier metric grid
        let bed_verts = build_spoilboard(250.0, 25.0);
        let bed_count = bed_verts.len() as u32;
        let bed_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bed_buffer"),
            contents: bytemuck::cast_slice(&bed_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let grid_verts = build_grid(250.0, 10.0);
        let grid_count = grid_verts.len() as u32;
        let grid_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grid_buffer"),
            contents: bytemuck::cast_slice(&grid_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });

        // Initial render target (1x1, will resize)
        let (color_tex, color_view, depth_tex, depth_view) =
            create_render_targets(device, target_format, 1, 1);

        let texture_id = render_state.renderer.write().register_native_texture(
            device,
            &color_view,
            wgpu::FilterMode::Linear,
        );

        Self {
            bg_pipeline,
            mesh_pipeline,
            stock_opaque_pipeline,
            stock_translucent_pipeline,
            ghost_mesh_pipeline,
            line_pipeline,
        plan_path_pipeline,
            uniform_buffer,
            bind_group,
            bind_group_layout,
            bed_buffer,
            bed_count,
            grid_buffer,
            grid_count,
            mesh_buffer: None,
            mesh_count: 0,
            stock_solid_buffer: None,
            stock_solid_count: 0,
            stock_buffer: None,
            stock_count: 0,
            stock_bounds: None,
            rectangular_stock: false,
            fixtures: Vec::new(),
            selected_fixture: None,
            fixture_geometry: None,
            machine_drawing: None,
            origin_buffer: None,
            origin_count: 0,
            envelope_buffer: None,
            envelope_count: 0,
            pick_buffer: None,
            pick_count: 0,
            tool_buffer: None,
            tool_count: 0,
            path_buffer: None,
            path_count: 0,
            path_total_points: 0,
            path_segment_points: Vec::new(),
            plan_tools: Vec::new(),
            plan_only_tool: None,
            plan_links: true,
            collision_buffer: None,
            collision_count: 0,
            color_tex,
            color_view,
            depth_tex,
            depth_view,
            tex_size: [1, 1],
            texture_id,
            target_format,
            voxel_volume: None,
            v_surface_eligible: false,
            model_stock_cache: Default::default(),
            voxel_compute_bg: None,
            voxel_render_bg: None,
            voxel_uniforms: crate::voxel::VoxelUniforms {
                stock_min: [0.0; 4],
                stock_max: [0.0; 4],
                tool_start: [0.0; 4],
                tool_end: [0.0; 4],
                tool_axis_start: [0.0, 0.0, 1.0, 0.0],
                tool_axis_end: [0.0, 0.0, 1.0, 0.0],
                tool_params: [0.0; 4],
                op_info: [0.0; 4],
                dispatch_origin: [0; 4],
                sdf_min: [0.; 4],
                sdf_max: [0.; 4],
                form_knots: [[0.0; 4]; 8],
            },
            mc: None,
        }
    }

    pub fn clear_model(&mut self) {
        self.mesh_buffer = None;
        self.mesh_count = 0;
        self.stock_solid_buffer = None;
        self.stock_solid_count = 0;
        self.stock_buffer = None;
        self.stock_count = 0;
        self.stock_bounds = None;
        self.rectangular_stock = false;
        self.voxel_volume = None;
        self.voxel_compute_bg = None;
        self.voxel_render_bg = None;
        self.clear_pick();
    }

    /// Upload a parry3d TriMesh as the model to render.
    pub fn upload_mesh(&mut self, device: &wgpu::Device, mesh: &parry3d::shape::TriMesh) {
        let verts = mesh_to_vertices(mesh);
        self.mesh_count = verts.len() as u32;
        if verts.is_empty() {
            self.mesh_buffer = None;
            return;
        }
        self.mesh_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh_buffer"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    pub fn upload_fixtures(
        &mut self,
        device: &wgpu::Device,
        fixtures: &[openmill_core::Fixture],
        selected: Option<usize>,
    ) {
        if self.fixtures == fixtures && self.selected_fixture == selected {
            return;
        }
        self.fixtures.clear();
        self.fixtures.extend_from_slice(fixtures);
        self.selected_fixture = selected;
        let vertices: Vec<_> = fixtures
            .iter()
            .enumerate()
            .flat_map(|(i, fixture)| fixture_vertices(fixture, selected == Some(i)))
            .collect();
        self.fixture_geometry = (!vertices.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fixture_meshes"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            (buffer, vertices.len() as u32)
        });
    }

    pub fn upload_machine(
        &mut self,
        device: &wgpu::Device,
        machine: Option<&openmill_core::MachineConfig>,
        angles: [f64; 2],
        highlighted: [Option<usize>; 2],
    ) {
        let Some(machine) = machine.filter(|machine| !machine.geometry.bodies.is_empty()) else {
            self.machine_drawing = None;
            return;
        };
        if self.machine_drawing.as_ref().is_some_and(|drawing|
            drawing.geometry == machine.geometry && drawing.pivot == machine.pivot_offset
                && drawing.angles == angles && drawing.highlighted == highlighted
        ) {
            return;
        }
        let Ok(table) = openmill_core::TableTable::new(machine.clone()) else {
            self.machine_drawing = None;
            return;
        };
        let vertices: Vec<_> = machine.geometry.bodies.iter().enumerate().flat_map(|(index, body)| {
            let color = match highlighted {
                [Some(first), _] if index == first => [0.81, 0.26, 0.18],
                [_, Some(second)] if index == second => [0.96, 0.65, 0.14],
                _ => [0.29, 0.33, 0.40],
            };
            solid_vertices(&body.solid, body.project_pose(&table, angles), color)
        }).collect();
        self.machine_drawing = (!vertices.is_empty()).then(|| {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("machine_body_meshes"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            MachineDrawing { geometry: machine.geometry.clone(), pivot: machine.pivot_offset,
                angles, highlighted, buffer, count: vertices.len() as u32 }
        });
    }

    /// Upload stock geometry as a wireframe.
    /// Build a wireframe box for the machine's linear travel limits. Drawn
    /// in a dim red so it reads as a hard boundary distinct from the
    /// orange stock outline.
    pub fn upload_envelope(&mut self, device: &wgpu::Device, limits: &openmill_core::AxisLimits) {
        let (xn, xp) = (limits.x.0 as f32, limits.x.1 as f32);
        let (yn, yp) = (limits.y.0 as f32, limits.y.1 as f32);
        let (zn, zp) = (limits.z.0 as f32, limits.z.1 as f32);
        let color = [0.85, 0.25, 0.25]; // dim red
        let zero_n = [0.0; 3];
        let p = [
            [xn, yn, zn],
            [xp, yn, zn],
            [xp, yp, zn],
            [xn, yp, zn],
            [xn, yn, zp],
            [xp, yn, zp],
            [xp, yp, zp],
            [xn, yp, zp],
        ];
        let mut v: Vec<Vertex> = Vec::with_capacity(24);
        let mut line = |a: [f32; 3], b: [f32; 3]| {
            v.push(Vertex {
                position: a,
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: b,
                normal: zero_n,
                color,
            });
        };
        // bottom rectangle
        line(p[0], p[1]);
        line(p[1], p[2]);
        line(p[2], p[3]);
        line(p[3], p[0]);
        // top rectangle
        line(p[4], p[5]);
        line(p[5], p[6]);
        line(p[6], p[7]);
        line(p[7], p[4]);
        // verticals
        line(p[0], p[4]);
        line(p[1], p[5]);
        line(p[2], p[6]);
        line(p[3], p[7]);

        self.envelope_count = v.len() as u32;
        self.envelope_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("envelope_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    #[allow(dead_code)]
    pub fn upload_stock(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
        mesh: &parry3d::shape::TriMesh,
    ) {
        let _ = self.upload_stock_impl(device, queue, aabb, stock, Some(mesh), false);
    }

    pub fn upload_stock_or_spawn(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
        mesh: &parry3d::shape::TriMesh,
    ) -> Option<crate::stock_cache::StockMaskTask> {
        self.upload_stock_impl(device, queue, aabb, stock, Some(mesh), true)
    }

    pub fn upload_blank_stock(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
    ) {
        self.upload_stock_impl(device, queue, aabb, stock, None, false);
    }

    pub fn apply_model_stock_mask(
        &mut self,
        queue: &wgpu::Queue,
        mesh: &parry3d::shape::TriMesh,
        spec: openmill_core::stock_grid::GridSpec,
        cells: std::sync::Arc<[u32]>,
    ) -> anyhow::Result<()> {
        self.model_stock_cache.insert(mesh, spec, cells.clone())?;
        if let Some(ref mut vol) = self.voxel_volume {
            vol.set_initial_cells(cells)?;
            vol.reset(queue);
        }
        if let Some(mc) = self.mc.as_mut() {
            mc.has_geometry = false;
        }
        Ok(())
    }

    /// Update solid + wireframe stock preview (useful before a 3D model is imported).
    pub fn upload_stock_wireframe_only(
        &mut self,
        device: &wgpu::Device,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
    ) {
        self.upload_stock_visual_buffers(device, aabb, stock);
    }

    /// Build a solid-shaded 3D XYZ Work Coordinate (G54) triad gizmo at `origin`.
    pub fn upload_origin_gizmo(&mut self, device: &wgpu::Device, origin: [f32; 3], scale: f32) {
        let s = scale.clamp(1.0, 48.0);
        let shaft_r = (s * 0.042).max(0.08);
        let tip_r = shaft_r * 2.3;
        let shaft_len = s * 0.78;
        let tip_len = s * 0.28;
        let mut v: Vec<Vertex> = Vec::new();

        // Bright signal yellow sphere at G54 zero
        sphere_at(&mut v, origin, shaft_r * 2.1, [0.98, 0.80, 0.08]);

        // +X Red axis
        oriented_arrow(
            &mut v,
            origin,
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            shaft_len,
            tip_len,
            shaft_r,
            tip_r,
            [0.95, 0.25, 0.22],
        );
        // +Y Warm Gold / Amber axis
        oriented_arrow(
            &mut v,
            origin,
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            shaft_len,
            tip_len,
            shaft_r,
            tip_r,
            [0.96, 0.73, 0.15],
        );
        // +Z Steel Blue axis
        oriented_arrow(
            &mut v,
            origin,
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            shaft_len,
            tip_len,
            shaft_r,
            tip_r,
            [0.32, 0.58, 0.96],
        );

        self.origin_count = v.len() as u32;
        self.origin_buffer = if v.is_empty() {
            None
        } else {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("origin_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }))
        };
    }

    fn upload_stock_visual_buffers(
        &mut self,
        device: &wgpu::Device,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
    ) -> ([f32; 3], [f32; 3]) {
        let (min_pt, max_pt) = compute_stock_bounds(aabb, stock);
        self.stock_bounds = Some((min_pt, max_pt));
        self.rectangular_stock = matches!(
            stock,
            openmill_core::StockShape::FixedBox { .. } | openmill_core::StockShape::BoundingBox { .. }
        );

        let wf = build_stock_wireframe_vertices(aabb, stock);
        self.stock_count = wf.len() as u32;
        self.stock_buffer = if wf.is_empty() {
            None
        } else {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("stock_buffer"),
                contents: bytemuck::cast_slice(&wf),
                usage: wgpu::BufferUsages::VERTEX,
            }))
        };

        let solid = match stock {
            openmill_core::model::StockShape::Mesh { mesh } => {
                mesh_to_vertices_colored(mesh, [0.75, 0.58, 0.38])
            }
            _ => build_solid_vertices(
                min_pt,
                max_pt,
                matches!(stock, openmill_core::model::StockShape::Cylinder { .. }),
                [0.75, 0.58, 0.38],
            ),
        };
        self.stock_solid_count = solid.len() as u32;
        self.stock_solid_buffer = if solid.is_empty() {
            None
        } else {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("stock_solid_buffer"),
                contents: bytemuck::cast_slice(&solid),
                usage: wgpu::BufferUsages::VERTEX,
            }))
        };
        (min_pt, max_pt)
    }

    fn upload_stock_impl(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        aabb: &parry3d::bounding_volume::Aabb,
        stock: &openmill_core::model::StockShape,
        mesh: Option<&parry3d::shape::TriMesh>,
        async_model_mask: bool,
    ) -> Option<crate::stock_cache::StockMaskTask> {
        let (bmin, bmax) = self.upload_stock_visual_buffers(device, aabb, stock);
        let extent = std::array::from_fn(|axis| bmax[axis] - bmin[axis]);
        if self.stock_count == 0 || !extent.iter().all(|length| length.is_finite() && *length > 0.0) {
            self.voxel_volume = None;
            self.voxel_compute_bg = None;
            self.voxel_render_bg = None;
            return None;
        }
        // Only a box may use the cutter surface as the full stock geometry.
        // On shaped stock it supplies normals at verified voxel contacts.
        let stock_min = [bmin[0], bmin[1], bmin[2], if self.rectangular_stock { 1. } else { 0. }];
        let stock_max = [bmax[0], bmax[1], bmax[2], 1.0];

        let res = if self.rectangular_stock {
            crate::voxel::detail_resolution(extent, device.limits().max_texture_dimension_3d)
        } else {
            [256, 256, 256]
        };
        let mut voxel_volume = crate::voxel::VoxelVolume::new(
            device,
            res,
            &self.bind_group_layout,
            self.target_format,
        );

        self.voxel_compute_bg = Some(voxel_volume.bind(device, true));
        self.voxel_render_bg = Some(voxel_volume.bind(device, false));
        self.v_surface_eligible = true;

        let stock_grid = || {
            openmill_core::stock_grid::GridSpec::new(bmin.map(f64::from), bmax.map(f64::from), res)
        };
        if let openmill_core::model::StockShape::Cylinder { diameter, height } = stock {
            let result = (|| -> anyhow::Result<()> {
                let base = openmill_core::stock_grid::InitialStockGrid::from_cylinder(
                    stock_grid()?,
                    [
                        (aabb.mins.x as f64 + aabb.maxs.x as f64) * 0.5,
                        (aabb.mins.y as f64 + aabb.maxs.y as f64) * 0.5,
                    ],
                    diameter * 0.5,
                    aabb.mins.z as f64,
                    aabb.mins.z as f64 + height,
                )?;
                voxel_volume.set_initial_cells(base.base_cells())?;
                Ok(())
            })();
            if let Err(error) = result {
                crate::errors::global()
                    .push(format!("Cannot initialize cylinder stock: {error:#}"));
                self.voxel_volume = None;
                return None;
            }
        }
        let mut pending_task = None;
        let mask_mesh = match stock {
            openmill_core::model::StockShape::ImportedModel => mesh,
            openmill_core::model::StockShape::Mesh { mesh: stock_mesh } => Some(stock_mesh.as_ref()),
            _ => None,
        };
        if let Some(target_mesh) = mask_mesh {
            let result = (|| -> anyhow::Result<Option<crate::stock_cache::StockMaskTask>> {
                let grid = stock_grid()?;
                if async_model_mask {
                    if let Some(base) = self.model_stock_cache.lookup(target_mesh, grid) {
                        voxel_volume.set_initial_cells(base)?;
                        Ok(None)
                    } else {
                        Ok(Some(crate::stock_cache::StockMaskTask::spawn(
                            target_mesh.clone(),
                            grid,
                        )))
                    }
                } else {
                    let base = self.model_stock_cache.model_mask(target_mesh, grid)?;
                    voxel_volume.set_initial_cells(base)?;
                    Ok(None)
                }
            })();
            match result {
                Ok(task) => pending_task = task,
                Err(error) => {
                    crate::errors::global()
                        .push(format!("Cannot initialize model stock: {error:#}"));
                    self.voxel_volume = None;
                    return None;
                }
            }
        }
        voxel_volume.reset(queue);

        // Initial uniform update
        self.voxel_uniforms = crate::voxel::VoxelUniforms {
            stock_min,
            stock_max,
            tool_start: [0.0; 4],
            tool_end: [0.0; 4],
            tool_axis_start: [0.0, 0.0, 1.0, 0.0],
            tool_axis_end: [0.0, 0.0, 1.0, 0.0],
            tool_params: [0.0; 4],
            op_info: [0.0; 4],
            dispatch_origin: [0; 4],
            sdf_min: [0.; 4],
            sdf_max: [0.; 4],
            form_knots: [[0.0; 4]; 8],
        };
        self.voxel_volume = Some(voxel_volume);

        // The marching-cubes extractor is built lazily — see
        // `extract_iso_surface` — so model import only pays for it
        // when the user actually toggles Smooth on. If a stock was
        // previously bound, drop its bind group; the new voxel
        // texture will get re-bound on the next extraction request.
        if let Some(mc) = self.mc.as_mut() {
            mc.bind_group = None;
            mc.has_geometry = false;
        }
        pending_task
    }

    pub fn reset_voxel(&mut self, queue: &wgpu::Queue) {
        self.v_surface_eligible = true;
        self.voxel_uniforms.dispatch_origin[3] = 0;
        if let Some(ref vol) = self.voxel_volume {
            vol.reset(queue);
        }
        // After a stock reset the cached iso-surface no longer
        // describes the new voxel state.
        if let Some(mc) = self.mc.as_mut() {
            mc.has_geometry = false;
        }
    }

    /// Re-extract the iso-surface mesh from the current voxel state.
    /// Builds the MC pipeline + buffers on first call so unimported /
    /// non-Smooth sessions never allocate it. Cheap on 128³ (~few ms
    /// per dispatch); 256³ may run 15–25 ms on a typical desktop GPU.
    pub fn extract_iso_surface(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if let Some((mc, resolution)) = self.prepare_iso_surface(device, queue) {
            mc.extract(device, queue, resolution);
        }
    }

    fn prepare_iso_surface(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<(&mut crate::marching_cubes::MarchingCubes, [u32; 3])> {
        let Some(vol) = self.voxel_volume.as_ref() else {
            log::warn!("extract_iso_surface: no voxel volume");
            if let Some(mc) = self.mc.as_mut() {
                mc.has_geometry = false;
            }
            return None;
        };
        if self.mc.is_none() {
            log::info!("extract_iso_surface: building MarchingCubes (first call)…");
            // Install a sync error handler so wgpu validation errors
            // get captured instead of taking down the process. The
            // collector also feeds the post-exit dialog so the user
            // has something concrete to copy when reporting a bug.
            let collector = crate::errors::global();
            device.on_uncaptured_error(Box::new(move |err| {
                collector.push(format!("wgpu uncaptured error: {err}"));
            }));
            self.mc = Some(crate::marching_cubes::MarchingCubes::new(device));
            log::info!("extract_iso_surface: MarchingCubes built.");
        }
        let mc = self.mc.as_mut().expect("mc just initialised");
        if mc.bind_group.is_none() {
            log::info!("extract_iso_surface: binding voxel texture to MC.");
            mc.bind_voxel(device, &vol.view, &vol.uniform_buffer);
        }
        queue.write_buffer(&vol.uniform_buffer, 0, bytemuck::bytes_of(&self.voxel_uniforms));
        Some((mc, vol.resolution))
    }

    #[allow(dead_code)]
    pub fn iso_surface_ready(&self) -> bool {
        self.mc.as_ref().map(|m| m.has_geometry).unwrap_or(false)
    }

    pub fn for_each_stock_surface_batch(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        emit: impl FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let (mc, resolution) = self
            .prepare_iso_surface(device, queue)
            .ok_or_else(|| anyhow::anyhow!("Stock volume unavailable"))?;
        mc.for_each_export_batch(device, queue, resolution, emit)
    }

    /// Native regression tests can inspect the same depths that drive the
    /// material preview without inferring geometry from shaded pixel colours.
    pub fn snapshot_preview_depths(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> anyhow::Result<([u32; 2], Vec<f32>)> {
        let vol = self.voxel_volume.as_ref()
            .ok_or_else(|| anyhow::anyhow!("No simulation volume"))?;
        let samples = self.voxel_uniforms.dispatch_origin[3];
        anyhow::ensure!(samples > 0 && self.v_surface_eligible && self.rectangular_stock,
            "The cutter height field is a complete stock surface only on a rectangular blank");
        let size = vol.v_depth.size();
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Preview depth readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&vol.v_depth, 0, &output, 0, size);
        let submitted = queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        output.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
        receive.recv_timeout(std::time::Duration::from_secs(30))??;
        let data = output.slice(..).get_mapped_range();
        Ok((
            [vol.resolution[0] * samples, vol.resolution[1] * samples],
            bytemuck::cast_slice(&data).to_vec(),
        ))
    }

    pub fn snapshot_stock(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<crate::voxel::StockReadback> {
        let (min, max) = self.stock_bounds?;
        Some(self.voxel_volume.as_ref()?.snapshot(device, queue, min, max))
    }

    /// Replace the SDF texture sampled by Verify mode. The render bind
    /// group is rebuilt to point at the new texture view.
    pub fn upload_sdf(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        field: &openmill_core::sdf::DistanceField,
    ) {
        let Some(vol) = self.voxel_volume.as_mut() else {
            return;
        };
        vol.upload_sdf(device, queue, &field.distances_mm, field.grid.resolution());
        let [xmin, ymin, zmin] = field.grid.min().map(|value| value as f32);
        let [xmax, ymax, zmax] = field.grid.max().map(|value| value as f32);
        self.voxel_uniforms.sdf_min = [xmin, ymin, zmin, 0.];
        self.voxel_uniforms.sdf_max = [xmax, ymax, zmax, 0.];
        // Rebuild the render bind group so the SDF view in slot 2 points
        // at the new texture rather than the placeholder.
        self.voxel_render_bg = Some(vol.bind(device, false));
        self.voxel_compute_bg = Some(vol.bind(device, true));
    }

    /// Update display controls after the current frame's cutter sweeps.
    pub fn set_preview_shading(
        &mut self,
        queue: &wgpu::Queue,
        verify_mode: bool,
        tolerance_mm: f32,
        color_operations: bool,
    ) {
        // op_info: [op_id, verify_mode, tolerance_mm, color_operations]
        // op_id (x) belongs to the most recent carve and is preserved.
        self.voxel_uniforms.op_info[1] = if verify_mode { 1.0 } else { 0.0 };
        self.voxel_uniforms.op_info[2] = tolerance_mm;
        self.voxel_uniforms.op_info[3] = if color_operations { 1.0 } else { 0.0 };
        if let Some(ref vol) = self.voxel_volume {
            queue.write_buffer(
                &vol.uniform_buffer,
                0,
                bytemuck::cast_slice(&[self.voxel_uniforms]),
            );
        }
    }

    pub fn carve_voxel(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        start: &nalgebra::Isometry3<f32>,
        end: &nalgebra::Isometry3<f32>,
        tool: &openmill_core::Tool,
        op_id: u32,
    ) {
        let Some(ref vol) = self.voxel_volume else {
            return;
        };
        let Some(ref bg) = self.voxel_compute_bg else {
            return;
        };

        // Tip positions
        let start_pos = start.translation.vector;
        let end_pos = end.translation.vector;

        // Tool axis at each pose: pose rotation applied to local +Z. The
        // toolpath builder sets each pose so that local +Z aligns with the
        // tool body (pointing from the tip toward the spindle).
        let axis_start = start.rotation * nalgebra::Vector3::z();
        let axis_end = end.rotation * nalgebra::Vector3::z();

        self.voxel_uniforms.tool_start = [start_pos.x, start_pos.y, start_pos.z, 1.0];
        self.voxel_uniforms.tool_end = [end_pos.x, end_pos.y, end_pos.z, 1.0];
        self.voxel_uniforms.tool_axis_start = [axis_start.x, axis_start.y, axis_start.z, 0.0];
        self.voxel_uniforms.tool_axis_end = [axis_end.x, axis_end.y, axis_end.z, 0.0];
        self.voxel_uniforms.set_cutter(&tool.shape, op_id);
        // Keep all earlier cuts. One incompatible tool or pose permanently
        // selects the 3D surface until the next complete replay.
        self.v_surface_eligible &= matches!(
            tool.shape,
            openmill_core::ToolShape::ChamferMill { .. } | openmill_core::ToolShape::FlatEnd { .. }
        )
            && self.voxel_uniforms.supports_v_surface();
        self.voxel_uniforms.dispatch_origin[3] =
            if self.v_surface_eligible { vol.v_samples } else { 0 };

        let Some([x, y, z]) = self.voxel_uniforms.swept_region(vol.resolution) else {
            return;
        };
        queue.write_buffer(
            &vol.uniform_buffer,
            0,
            bytemuck::cast_slice(&[self.voxel_uniforms]),
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("voxel_carve_encoder"),
        });
        {
            let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("voxel_carve_pass"),
                timestamp_writes: None,
            });
            compute_pass.set_pipeline(&vol.compute_pipeline);
            compute_pass.set_bind_group(0, bg, &[]);

            compute_pass.dispatch_workgroups(x.div_ceil(4), y.div_ceil(4), z.div_ceil(4));
        }
        queue.submit(std::iter::once(encoder.finish()));
    }

    /// Upload a **solid-shaded** tool + holder mesh for the current pose.
    ///
    /// Emits a triangle-list with per-vertex normals so the lit mesh
    /// pipeline (Lambertian via [`fs_lit`]) renders it like Fusion's
    /// rendered tool — flutes in cyan-ish steel, shank/holder in darker
    /// graphite. The cutter geometry is approximated per [`ToolShape`]
    /// (ball-end uses a UV-sphere hemisphere, drill uses a cone tip, etc.);
    /// every variant falls back to a flat-end cylinder if no specialised
    /// path matches.
    pub fn upload_tool(
        &mut self,
        device: &wgpu::Device,
        pose: Option<&nalgebra::Isometry3<f32>>,
        tool: Option<&openmill_core::Tool>,
    ) {
        if pose.is_none() || tool.is_none() {
            self.tool_buffer = None;
            self.tool_count = 0;
            return;
        }
        let pose = pose.unwrap();
        let tool = tool.unwrap();

        let mut v: Vec<Vertex> = Vec::new();
        let cutter_color = [0.78, 0.86, 0.95]; // brushed steel / cobalt
        let shank_color = [0.42, 0.44, 0.50]; // graphite shank
        let holder_color = [0.30, 0.31, 0.36]; // collet / holder body

        build_tool_mesh(&mut v, tool, cutter_color, shank_color, holder_color);

        // Transform every vertex by the pose. Doing it CPU-side keeps the
        // mesh pipeline shader unchanged — no per-object model matrix.
        for vert in &mut v {
            let p = nalgebra::Point3::new(vert.position[0], vert.position[1], vert.position[2]);
            let n = nalgebra::Vector3::new(vert.normal[0], vert.normal[1], vert.normal[2]);
            let tp = pose * p;
            let tn = pose.rotation * n;
            vert.position = [tp.x, tp.y, tp.z];
            vert.normal = [tn.x, tn.y, tn.z];
        }

        self.tool_count = v.len() as u32;
        if v.is_empty() {
            self.tool_buffer = None;
            return;
        }
        self.tool_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("tool_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    /// Upload toolpath geometry for line-strip rendering.
    ///
    /// Each segment is colored by its `MoveType`. When `stock_aabb` is
    /// supplied, cutting segments whose endpoints sit outside the stock
    /// envelope (above the top face or beyond the side faces by more than
    /// the tool radius) are flagged as **air cuts** and dimmed — the tool
    /// is moving but not engaged with material. This is purely geometric
    /// (no voxel sampling) so prior material removal doesn't influence the
    /// classification, but it's enough to catch the common case of
    /// over-shooting raster patterns and dwell-above-stock segments.
    pub fn upload_toolpath(
        &mut self,
        device: &wgpu::Device,
        paths: &[openmill_core::Toolpath],
        stock_aabb: Option<&parry3d::bounding_volume::Aabb>,
        tools: &[openmill_core::Tool],
    ) {
        let mut v = Vec::new();
        let mut seg_points = Vec::new();
        let mut offset = 0usize;
        // Test whether a tool-tip point lies within (or just outside) the
        // stock envelope. Tip above the stock top counts as definitely
        // not cutting; tip outside the XY footprint by more than the tool
        // radius likewise.
        let in_stock = |p: &nalgebra::Point3<f64>, r: f32| -> bool {
            let Some(aabb) = stock_aabb else { return true };
            let px = p.x as f32;
            let py = p.y as f32;
            let pz = p.z as f32;
            pz <= aabb.maxs.z + 1e-3
                && px >= aabb.mins.x - r
                && px <= aabb.maxs.x + r
                && py >= aabb.mins.y - r
                && py <= aabb.maxs.y + r
        };

        let mut plan_tools = Vec::new();
        let mut linear_tools = std::collections::BTreeSet::new();
        for tp in paths {
            let slot = plan_tools.iter().position(|id| *id == tp.tool_id).unwrap_or_else(|| {
                plan_tools.push(tp.tool_id);
                plan_tools.len() - 1
            });
            let radius = tools
                .iter()
                .find(|t| t.id == tp.tool_id)
                .map(|t| (t.shape.diameter() * 0.5) as f32)
                .unwrap_or(0.);
            for i in 0..tp.points.len().saturating_sub(1) {
                let p1 = tp.points[i].position;
                let p2 = tp.points[i + 1].position;
                let mtype = tp.points[i + 1].move_type;
                let is_cut = mtype.is_cutting();
                let air_cut = is_cut && !in_stock(&p1, radius) && !in_stock(&p2, radius);

                // Base color by move type, then desaturate when the
                // segment is "air cutting" so the user instantly sees
                // wasted motion.
                let mut color = match mtype {
                    openmill_core::toolpath::MoveType::Rapid => [0.95, 0.28, 0.24],
                    openmill_core::toolpath::MoveType::Linear => {
                        linear_tools.insert(tp.tool_id);
                        plan_tool_color(0)
                    },
                    openmill_core::toolpath::MoveType::LeadIn
                    | openmill_core::toolpath::MoveType::LeadOut => [0.98, 0.82, 0.15],
                    openmill_core::toolpath::MoveType::Retract => [0.82, 0.60, 0.25],
                    openmill_core::toolpath::MoveType::Dwell { .. } => continue,
                };
                if air_cut {
                    for c in &mut color {
                        *c *= 0.35;
                    }
                }

                // Path vertices store stroke radius, a compact tool slot,
                // and the optional approach/retract layer in the normal.
                let width = if mtype == openmill_core::MoveType::Linear && !air_cut { 1.55 } else { 0.72 };
                let link = !is_cut || (mtype != openmill_core::MoveType::Linear && p1.xy() == p2.xy());
                v.push(Vertex {
                    position: [p1.x as f32, p1.y as f32, p1.z as f32],
                    normal: [width, (slot+1) as f32, if link { 1. } else { 0. }],
                    color,
                });
                v.push(Vertex {
                    position: [p2.x as f32, p2.y as f32, p2.z as f32],
                    normal: if mtype == openmill_core::MoveType::Linear && !air_cut {
                        plan_tool_color(slot)
                    } else { color },
                    color,
                });
                seg_points.push(offset + i + 1);
            }
            offset += tp.points.len();
        }

        if self.plan_tools != plan_tools || self.path_count != v.len() as u32 {
            self.plan_only_tool = None;
            self.plan_links = plan_tools.len() < 2 || linear_tools.len() < plan_tools.len();
        }
        self.plan_tools = plan_tools;
        self.path_count = v.len() as u32;
        self.path_total_points = offset;
        self.path_segment_points = seg_points;
        if v.is_empty() {
            self.path_buffer = None;
            return;
        }

        self.path_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("path_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    /// Upload triangles for the currently picked face cluster. The triangles
    /// are rendered as a yellow opaque overlay on top of everything else so
    /// the user can see exactly which faces they've selected. Pass an empty
    /// slice (or call `clear_pick`) to remove the highlight.
    pub fn upload_pick_triangles(
        &mut self,
        device: &wgpu::Device,
        triangles: &[[nalgebra::Point3<f32>; 3]],
    ) {
        self.upload_highlight(device, triangles, [1.0, 0.85, 0.1]);
    }

    pub fn upload_projection_triangles(
        &mut self,
        device: &wgpu::Device,
        triangles: &[[nalgebra::Point3<f32>; 3]],
    ) {
        self.upload_highlight(device, triangles, [0.025, 0.18, 0.33]);
    }

    fn upload_highlight(
        &mut self, device: &wgpu::Device,
        triangles: &[[nalgebra::Point3<f32>; 3]], color: [f32; 3],
    ) {
        let mut v = Vec::with_capacity(triangles.len() * 3);
        for tri in triangles {
            let p0 = tri[0];
            let p1 = tri[1];
            let p2 = tri[2];
            let n = (p1 - p0).cross(&(p2 - p0));
            let n_unit = if n.norm() > 1e-8 {
                n.normalize()
            } else {
                nalgebra::Vector3::z()
            };
            let normal = [n_unit.x, n_unit.y, n_unit.z];
            for p in [p0, p1, p2] {
                v.push(Vertex {
                    position: [p.x, p.y, p.z],
                    normal,
                    color,
                });
            }
        }
        self.pick_count = v.len() as u32;
        if v.is_empty() {
            self.pick_buffer = None;
            return;
        }
        self.pick_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pick_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
    }

    pub fn clear_pick(&mut self) {
        self.pick_buffer = None;
        self.pick_count = 0;
    }

    pub fn upload_collisions(&mut self, device: &wgpu::Device, points: &[nalgebra::Point3<f32>]) {
        let mut v = Vec::new();
        let color = [1.0, 0.0, 0.0]; // Bright Red for collisions
        let zero_n = [0.0; 3];
        let size = 1.0f32; // Size of the collision X

        for p in points {
            // Draw a small 3D cross at each collision point
            v.push(Vertex {
                position: [p.x - size, p.y, p.z],
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: [p.x + size, p.y, p.z],
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: [p.x, p.y - size, p.z],
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: [p.x, p.y + size, p.z],
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: [p.x, p.y, p.z - size],
                normal: zero_n,
                color,
            });
            v.push(Vertex {
                position: [p.x, p.y, p.z + size],
                normal: zero_n,
                color,
            });
        }

        self.collision_count = v.len() as u32;
        if v.is_empty() {
            self.collision_buffer = None;
            return;
        }

        self.collision_buffer = Some(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("collision_buffer"),
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            },
        ));
    }

    /// Render the scene to the offscreen texture.
    pub fn render(&mut self, render_state: &egui_wgpu::RenderState, params: ViewportRenderParams<'_>) {
        let device = &render_state.device;
        let queue = &render_state.queue;
        let w = params.width.max(1);
        let h = params.height.max(1);

        // Resize render targets if needed.
        if self.tex_size != [w, h] {
            let (ct, cv, dt, dv) = create_render_targets(device, self.target_format, w, h);
            self.color_tex = ct;
            self.color_view = cv;
            self.depth_tex = dt;
            self.depth_view = dv;
            self.tex_size = [w, h];

            render_state
                .renderer
                .write()
                .update_egui_texture_from_wgpu_texture(
                    device,
                    &self.color_view,
                    wgpu::FilterMode::Linear,
                    self.texture_id,
                );
        }

        let has_model = params.show_mesh && self.mesh_buffer.is_some();
        let (draw_solid_stock, translucent_stock, eff_opacity) = match params.stock_render_mode {
            StockRenderMode::Auto => {
                if has_model {
                    (true, true, params.stock_opacity.clamp(0.10, 0.90))
                } else {
                    (true, false, 1.0)
                }
            }
            StockRenderMode::Solid => (true, false, 1.0),
            StockRenderMode::Translucent => (true, true, params.stock_opacity.clamp(0.10, 0.92)),
            StockRenderMode::Wireframe => (false, false, 0.0),
        };

        // Update uniforms (keeping exact 96-byte layout for voxel.rs).
        let aspect = w as f32 / h as f32;
        let dir = if params.show_voxel {
            [-0.62, -0.37, 0.68]
        } else {
            [0.42, 0.55, 0.85]
        };
        let light_dir = [dir[0], dir[1], dir[2], params.material_kind];
        let cam_pos = params.camera.eye();
        let camera_pos = [cam_pos[0], cam_pos[1], cam_pos[2], eff_opacity];

        queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&Uniforms {
                view_proj: params.camera.view_proj(aspect),
                light_dir,
                camera_pos,
                viewport: [
                    params.width.max(1) as f32,
                    params.height.max(1) as f32,
                    self.plan_tools.iter().position(|&id| Some(id) == self.plan_only_tool)
                        .map_or(0., |i| (i+1) as f32),
                    if self.plan_links { 1. } else { 0. },
                ],
            }),
        );

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewport_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.018,
                            g: 0.022,
                            b: 0.030,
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
                ..Default::default()
            });

            pass.set_bind_group(0, &self.bind_group, &[]);

            // 1. Studio gradient backdrop.
            pass.set_pipeline(&self.bg_pipeline);
            pass.draw(0..3, 0..1);

            if params.show_voxel && self.rectangular_stock && cam_pos[2] > self.voxel_uniforms.stock_min[2] {
                if let (Some(vol), Some(bg)) = (&self.voxel_volume, &self.voxel_render_bg) {
                    pass.set_pipeline(&vol.shadow_pipeline);
                    pass.set_bind_group(0, bg, &[]);
                    pass.set_bind_group(1, &self.bind_group, &[]);
                    pass.draw(0..6, 0..1);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                }
            }

            // 2. Spoilboard T-slot machine table.
            if params.show_spoilboard {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, self.bed_buffer.slice(..));
                pass.draw(0..self.bed_count, 0..1);
            }

            // 3. Two-tier metric grid.
            if params.show_guides {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_vertex_buffer(0, self.grid_buffer.slice(..));
                pass.draw(0..self.grid_count, 0..1);
            }

            // 4. Opaque 3D CAD/STL mesh (Plan view).
            if params.show_mesh {
                // The mesh pipeline uses Less. Draw the coincident highlight
                // first so it wins equal depth, but never covers nearer faces.
                if let Some(ref buf) = self.pick_buffer {
                    pass.set_pipeline(&self.mesh_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..self.pick_count, 0..1);
                }
                if let Some(ref buf) = self.mesh_buffer {
                    pass.set_pipeline(&self.mesh_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..self.mesh_count, 0..1);
                }
            }

            // 5. Opaque solid stock block (before edges/gizmos, Plan view).
            if params.show_mesh && draw_solid_stock && !translucent_stock {
                if let Some(ref buf) = self.stock_solid_buffer {
                    pass.set_pipeline(&self.stock_opaque_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..self.stock_solid_count, 0..1);
                }
            }

            if let Some((buffer, count)) = &self.fixture_geometry {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..*count, 0..1);
            }
            if let Some(drawing) = &self.machine_drawing {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, drawing.buffer.slice(..));
                pass.draw(0..drawing.count, 0..1);
            }

            // 6. Stock edge outline wireframe.
            if let Some(buf) = self.stock_buffer.as_ref().filter(|_| params.show_guides) {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.stock_count, 0..1);
            }

            // 7. G54 Work Origin 3D triad gizmo.
            if let Some(buf) = self.origin_buffer.as_ref().filter(|_| params.show_guides) {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.origin_count, 0..1);
            }

            // 8. Machine travel envelope.
            if params.show_envelope {
                if let Some(ref buf) = self.envelope_buffer {
                    pass.set_pipeline(&self.line_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..self.envelope_count, 0..1);
                }
            }

            // 9. Solid-shaded tool + holder.
            if let Some(ref buf) = self.tool_buffer {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.tool_count, 0..1);
            }

            // 11. Translucent procedural stock block (after opaque model so part shows through clearly).
            if params.show_mesh && draw_solid_stock && translucent_stock {
                if let Some(ref buf) = self.stock_solid_buffer {
                    pass.set_pipeline(&self.stock_translucent_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..self.stock_solid_count, 0..1);
                }
            }

            // 12. Simulation voxel/iso stock + ghost mesh.
            if params.show_voxel {
                let drew_iso = if params.show_iso_surface {
                    if let Some(mc) = self.mc.as_ref() {
                        if mc.has_geometry {
                            pass.set_pipeline(&self.mesh_pipeline);
                            pass.set_bind_group(0, &self.bind_group, &[]);
                            mc.draw(&mut pass);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !drew_iso {
                    if let (Some(ref vol), Some(ref bg)) =
                        (&self.voxel_volume, &self.voxel_render_bg)
                    {
                        pass.set_pipeline(&vol.render_pipeline);
                        pass.set_bind_group(0, bg, &[]);
                        pass.set_bind_group(1, &self.bind_group, &[]);
                        pass.draw(0..36, 0..1);
                        pass.set_bind_group(0, &self.bind_group, &[]);
                    }
                }

                if params.show_target_ghost {
                    if let Some(ref buf) = self.mesh_buffer {
                        pass.set_pipeline(&self.ghost_mesh_pipeline);
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..self.mesh_count, 0..1);
                    }
                }
            }

            // CAM paths are an overlay so the stock cannot hide cutting passes.
            if let Some(buf) = self.path_buffer.as_ref().filter(|_| params.show_toolpath) {
                pass.set_pipeline(if params.show_mesh { &self.plan_path_pipeline } else { &self.line_pipeline });
                pass.set_vertex_buffer(0, buf.slice(..));

                let draw_count = if params.show_full_path {
                    self.path_count
                } else {
                    toolpath_draw_vertex_count(
                        &self.path_segment_points,
                        self.path_total_points,
                        params.sim_progress,
                    )
                    .min(self.path_count)
                };

                if params.show_mesh && draw_count > 0 {
                    pass.draw(0..6, 0..draw_count / 2);
                    pass.draw(6..12, 0..draw_count / 2);
                } else if draw_count > 0 {
                    pass.draw(0..draw_count, 0..1);
                }
            }

            // 14. Collision markers.
            if let Some(ref buf) = self.collision_buffer {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..self.collision_count, 0..1);
            }
        }

        queue.submit(std::iter::once(encoder.finish()));
    }
}

// ── Render target creation ──────────────────────────────────────────────────

fn create_render_targets(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    w: u32,
    h: u32,
) -> (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };

    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vp_color"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });

    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vp_depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    (color, cv, depth, dv)
}

// ── CNC Spoilboard & Two-Tier Metric Grid ──────────────────────────────────

fn build_spoilboard(extent: f32, slat_step: f32) -> Vec<Vertex> {
    let mut v = Vec::new();
    let z_top = -0.15_f32;
    let z_bot = -6.0_f32;
    let z_slot = -0.65_f32;
    let slat_col = [0.045, 0.052, 0.066];
    let slot_col = [0.029, 0.033, 0.044];
    let side_col = [0.033, 0.039, 0.050];

    let mut push_quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], n: [f32; 3], c: [f32; 3]| {
        push_tri(&mut v, p0, p1, p2, n, n, n, c);
        push_tri(&mut v, p0, p2, p3, n, n, n, c);
    };

    // Slatted MDF / T-slot spoilboard strips running along X
    let slot_half = 1.6_f32;
    let mut y = -extent;
    while y < extent - 0.1 {
        let y_next = (y + slat_step).min(extent);
        let slat_y0 = y + slot_half;
        let slat_y1 = y_next - slot_half;
        if slat_y1 > slat_y0 + 0.5 {
            push_quad(
                [-extent, slat_y0, z_top],
                [extent, slat_y0, z_top],
                [extent, slat_y1, z_top],
                [-extent, slat_y1, z_top],
                [0.0, 0.0, 1.0],
                slat_col,
            );
        }
        // Subtle darker T-slot groove strip along the seam
        push_quad(
            [-extent, y, z_slot],
            [extent, y, z_slot],
            [extent, (y + slot_half).min(extent), z_slot],
            [-extent, (y + slot_half).min(extent), z_slot],
            [0.0, 0.0, 1.0],
            slot_col,
        );
        y = y_next;
    }

    // Perimeter rim thickness so the spoilboard looks like a real solid CNC plate
    push_quad([-extent, -extent, z_bot], [extent, -extent, z_bot], [extent, -extent, z_top], [-extent, -extent, z_top], [0.0, -1.0, 0.0], side_col);
    push_quad([extent, extent, z_bot], [-extent, extent, z_bot], [-extent, extent, z_top], [extent, extent, z_top], [0.0, 1.0, 0.0], side_col);
    push_quad([extent, -extent, z_bot], [extent, extent, z_bot], [extent, extent, z_top], [extent, -extent, z_top], [1.0, 0.0, 0.0], side_col);
    push_quad([-extent, extent, z_bot], [-extent, -extent, z_bot], [-extent, -extent, z_top], [-extent, extent, z_top], [-1.0, 0.0, 0.0], side_col);
    v
}

fn build_grid(extent: f32, step: f32) -> Vec<Vertex> {
    let mut v = Vec::new();
    let n = (extent / step) as i32;
    let zero_n = [0.0f32; 3];
    let z = 0.02_f32;

    let minor = [0.20, 0.22, 0.26];
    let major = [0.33, 0.36, 0.42];
    let border = [0.68, 0.42, 0.14];

    for i in -n..=n {
        let t = i as f32 * step;
        let col = if i.abs() == n {
            border
        } else if i % 5 == 0 {
            major
        } else {
            minor
        };
        v.push(Vertex { position: [-extent, t, z], normal: zero_n, color: col });
        v.push(Vertex { position: [extent, t, z], normal: zero_n, color: col });
        v.push(Vertex { position: [t, -extent, z], normal: zero_n, color: col });
        v.push(Vertex { position: [t, extent, z], normal: zero_n, color: col });
    }

    // Subtle machine-origin cross at (0, 0)
    let cross_len = 20.0_f32;
    v.push(Vertex { position: [0.0, 0.0, z + 0.03], normal: zero_n, color: [0.95, 0.30, 0.22] });
    v.push(Vertex { position: [cross_len, 0.0, z + 0.03], normal: zero_n, color: [0.95, 0.30, 0.22] });
    v.push(Vertex { position: [0.0, 0.0, z + 0.03], normal: zero_n, color: [0.96, 0.73, 0.15] });
    v.push(Vertex { position: [0.0, cross_len, z + 0.03], normal: zero_n, color: [0.96, 0.73, 0.15] });
    v.push(Vertex { position: [0.0, 0.0, z + 0.03], normal: zero_n, color: [0.35, 0.60, 0.96] });
    v.push(Vertex { position: [0.0, 0.0, cross_len * 0.7], normal: zero_n, color: [0.35, 0.60, 0.96] });

    v
}

// ── Mesh conversion ─────────────────────────────────────────────────────────

fn mesh_to_vertices(mesh: &parry3d::shape::TriMesh) -> Vec<Vertex> {
    mesh_to_vertices_colored(mesh, [0.70, 0.74, 0.80])
}

fn mesh_to_vertices_colored(mesh: &parry3d::shape::TriMesh, color: [f32; 3]) -> Vec<Vertex> {
    let verts = mesh.vertices();
    let indices = mesh.indices();
    let mut out = Vec::with_capacity(indices.len() * 3);

    for tri in indices {
        let p0 = verts[tri[0] as usize];
        let p1 = verts[tri[1] as usize];
        let p2 = verts[tri[2] as usize];

        let e1 = [p1.x - p0.x, p1.y - p0.y, p1.z - p0.z];
        let e2 = [p2.x - p0.x, p2.y - p0.y, p2.z - p0.z];
        let normal = normalize3(cross3(e1, e2));

        out.push(Vertex {
            position: [p0.x, p0.y, p0.z],
            normal,
            color,
        });
        out.push(Vertex {
            position: [p1.x, p1.y, p1.z],
            normal,
            color,
        });
        out.push(Vertex {
            position: [p2.x, p2.y, p2.z],
            normal,
            color,
        });
    }
    out
}

// ── Math helpers (column-major 4x4 matrices, Z-up) ──────────────────────────

fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = normalize3(sub3(target, eye));
    let s = normalize3(cross3(f, up));
    let u = cross3(s, f);
    // Column-major for WGSL mat4x4
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot3(s, eye), -dot3(u, eye), dot3(f, eye), 1.0],
    ]
}

fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y * 0.5).tan();
    // wgpu clip Z: 0..1, right-handed
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut r = [[0.0f32; 4]; 4];
    for j in 0..4 {
        for i in 0..4 {
            for k in 0..4 {
                r[j][i] += a[k][i] * b[j][k];
            }
        }
    }
    r
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = dot3(v, v).sqrt();
    if len < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

// ── Solid tool / holder mesh builder ────────────────────────────────────────
//
// Emits a triangle list (CCW from outside) with per-vertex normals so the
// existing lit mesh pipeline shades the tool like a rendered Fusion tool.
// The whole mesh sits in **local tool space**: tip at the origin, +Z along
// the body toward the shank. Callers transform every vertex by the active
// tool pose before uploading.

const TOOL_SEGMENTS: usize = 32;

fn build_tool_mesh(
    v: &mut Vec<Vertex>,
    tool: &openmill_core::Tool,
    cutter_color: [f32; 3],
    shank_color: [f32; 3],
    holder_color: [f32; 3],
) {
    use openmill_core::ToolShape::*;
    let fl = tool.shape.flute_length() as f32;
    let ol = tool.overall_length.max(tool.shape.flute_length()) as f32;
    let shank_r = (tool.shank_diameter * 0.5).max(0.1) as f32;
    let cutter_r = (tool.shape.diameter() * 0.5).max(0.1) as f32;

    // ── Cutter body ─────────────────────────────────────────────────────
    match &tool.shape {
        FlatEnd { .. } => {
            cylinder_side(v, 0.0, fl, cutter_r, cutter_r, cutter_color);
            disc_cap(v, 0.0, cutter_r, [0.0, 0.0, -1.0], cutter_color);
        }
        BallEnd { .. } => {
            let r = cutter_r;
            cylinder_side(v, r, fl, r, r, cutter_color);
            hemisphere(v, r, r, cutter_color);
        }
        BullNose { corner_radius, .. } => {
            let cr = (*corner_radius as f32).min(cutter_r).max(0.0);
            cylinder_side(v, cr, fl, cutter_r, cutter_r, cutter_color);
            torus_quarter(v, cr, cutter_r, cutter_color);
        }
        Drill { .. } => {
            let tip_h = tool.shape.drill_point().map_or(0.0, |point| point.height());
            let tip_top_r = tool.shape.cutter_radius_at(tip_h) as f32;
            let tip_h = tip_h as f32;
            cylinder_side(v, tip_h, fl, tip_top_r, tip_top_r, cutter_color);
            if tip_h > 0.0 {
                cone_tip(v, 0.0, tip_h, tip_top_r, cutter_color);
            } else {
                disc_cap(v, 0.0, tip_top_r, [0.0, 0.0, -1.0], cutter_color);
            }
        }
        ChamferMill {
            tip_diameter,
            diameter,
            taper_angle,
            ..
        } => {
            let r_tip = *tip_diameter as f32 * 0.5;
            let r_maj = (*diameter as f32 * 0.5).max(r_tip);
            let cone_h = ((r_maj - r_tip)
                / (*taper_angle as f32 * 0.5).to_radians().tan().max(0.001))
            .min(fl);
            let top_r = tool.shape.cutter_radius_at(cone_h as f64) as f32;
            cone_frustum_side(v, 0.0, cone_h, r_tip, top_r, cutter_color);
            if fl > cone_h {
                cylinder_side(v, cone_h, fl, top_r, top_r, cutter_color);
            }
            disc_cap(v, 0.0, r_tip, [0.0, 0.0, -1.0], cutter_color);
        }
        TaperedMill { tip_diameter, .. } => {
            let r_tip = *tip_diameter as f32 * 0.5;
            cone_frustum_side(v, 0.0, fl, r_tip, cutter_r, cutter_color);
            disc_cap(v, 0.0, r_tip, [0.0, 0.0, -1.0], cutter_color);
        }
        TaperedBallNose {
            tip_radius,
            side_angle_deg,
            ..
        } => {
            let r_tip = (*tip_radius as f32).max(0.05);
            let alpha = (*side_angle_deg as f32).to_radians();
            let h_tan = r_tip * (1.0 - alpha.sin());
            let r_tan = r_tip * alpha.cos();
            hemisphere(v, r_tip, r_tip, cutter_color);
            cone_frustum_side(v, h_tan, fl, r_tan, cutter_r, cutter_color);
        }
        Lollipop {
            diameter,
            neck_diameter,
            ..
        } => {
            let r_head = (*diameter as f32 * 0.5).max(0.1);
            let r_neck = (*neck_diameter as f32 * 0.5).max(0.05);
            // Sphere head centered at z = r_head, neck above.
            sphere(v, r_head, r_head, cutter_color);
            cylinder_side(v, r_head, fl, r_neck, r_neck, shank_color);
        }
        Dovetail { width, .. } => {
            let h = width.min(tool.shape.flute_length());
            let neck = tool.shape.cutter_radius_at(h) as f32;
            cone_frustum_side(v, 0., h as f32, cutter_r, neck, cutter_color);
            disc_cap(v, 0., cutter_r, [0., 0., -1.], cutter_color);
            cylinder_side(v, h as f32, fl, neck, neck, shank_color);
        }
        _ => {
            cylinder_side(v, 0.0, fl, cutter_r, cutter_r, cutter_color);
            disc_cap(v, 0.0, cutter_r, [0.0, 0.0, -1.0], cutter_color);
        }
    }

    // ── Shank above the flutes ──────────────────────────────────────────
    if ol > fl + 0.1 {
        cylinder_side(v, fl, ol, shank_r, shank_r, shank_color);
        disc_cap(v, ol, shank_r, [0.0, 0.0, 1.0], shank_color);
    }

    // Match the explicit origin used by the collision checks, including old OMP files.
    if let Some(holder) = &tool.holder {
        holder_swept(v, &holder.profile, tool.holder_base_z(holder.origin) as f32, holder_color);
    }
}

#[test]
fn rendered_holder_matches_collision_origin_and_dovetail_neck() {
    use openmill_core::{HolderOrigin, Tool, ToolHolder, ToolShape};
    let mut tool = Tool::flat_end(1, "Dovetail", 10., 8.);
    tool.shape = ToolShape::Dovetail { diameter: 10., width: 3., angle: 45., flute_length: 8. };
    tool.overall_length = 24.;
    for (origin, expected) in [(HolderOrigin::LegacyHolderAtFluteEnd, 8.),
                               (HolderOrigin::HolderFaceAtOverallLength, 24.)] {
        tool.holder = Some(ToolHolder { origin, name: "ER".into(), profile: vec![(0., 7.), (12., 9.)] });
        let mut mesh = Vec::new();
        build_tool_mesh(&mut mesh, &tool, [1.; 3], [2.; 3], [3.; 3]);
        let base = mesh.iter().filter(|v| v.color == [3.; 3])
            .map(|v| v.position[2]).fold(f32::INFINITY, f32::min);
        assert_eq!(base, expected);
        assert!(mesh.iter().any(|v| v.position[2] == 3.
            && (v.position[0].hypot(v.position[1]) - 2.).abs() < 1e-5));
    }
}

/// Side wall of a cylinder/frustum from `z0` to `z1`, radius `r0` at `z0`
/// and `r1` at `z1`. Normals point radially outward.
fn cylinder_side(v: &mut Vec<Vertex>, z0: f32, z1: f32, r0: f32, r1: f32, color: [f32; 3]) {
    if z1 <= z0 + 1e-6 {
        return;
    }
    let n_seg = TOOL_SEGMENTS;
    for i in 0..n_seg {
        let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
        let (c0, s0) = (a0.cos(), a0.sin());
        let (c1, s1) = (a1.cos(), a1.sin());
        let p00 = [r0 * c0, r0 * s0, z0];
        let p10 = [r0 * c1, r0 * s1, z0];
        let p01 = [r1 * c0, r1 * s0, z1];
        let p11 = [r1 * c1, r1 * s1, z1];
        // Outward radial normals; for tapered frustums add a vertical
        // component so the lighting reads the slope. Keep it simple — use
        // the midpoint surface normal for the whole quad.
        let dz = z1 - z0;
        let dr = r1 - r0;
        let slope_len = (dz * dz + dr * dr).sqrt().max(1e-6);
        let nz = -dr / slope_len;
        let nrad = dz / slope_len;
        let n0 = normalize3([c0 * nrad, s0 * nrad, nz]);
        let n1 = normalize3([c1 * nrad, s1 * nrad, nz]);
        push_tri(v, p00, p10, p11, n0, n1, n1, color);
        push_tri(v, p00, p11, p01, n0, n1, n0, color);
    }
}

fn cone_frustum_side(v: &mut Vec<Vertex>, z0: f32, z1: f32, r0: f32, r1: f32, color: [f32; 3]) {
    cylinder_side(v, z0, z1, r0, r1, color);
}

/// Solid cone tip from `z_tip` (point) up to `z_base` (radius `r_base`).
fn cone_tip(v: &mut Vec<Vertex>, z_tip: f32, z_base: f32, r_base: f32, color: [f32; 3]) {
    let n_seg = TOOL_SEGMENTS;
    let tip = [0.0, 0.0, z_tip];
    let dz = z_base - z_tip;
    let slope = (dz * dz + r_base * r_base).sqrt().max(1e-6);
    for i in 0..n_seg {
        let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
        let (c0, s0) = (a0.cos(), a0.sin());
        let (c1, s1) = (a1.cos(), a1.sin());
        let p0 = [r_base * c0, r_base * s0, z_base];
        let p1 = [r_base * c1, r_base * s1, z_base];
        let n_tip = normalize3([
            (c0 + c1) * 0.5 * dz / slope,
            (s0 + s1) * 0.5 * dz / slope,
            r_base / slope,
        ]);
        let n0 = normalize3([c0 * dz / slope, s0 * dz / slope, r_base / slope]);
        let n1 = normalize3([c1 * dz / slope, s1 * dz / slope, r_base / slope]);
        push_tri(v, tip, p0, p1, n_tip, n0, n1, color);
    }
}

/// Tip-down hemisphere of radius `r` centred at `z_center`. Used for
/// ball-end cutters; bottom half (z ≤ z_center) faces outward / downward.
fn hemisphere(v: &mut Vec<Vertex>, z_center: f32, r: f32, color: [f32; 3]) {
    let n_seg = TOOL_SEGMENTS;
    let n_lat = TOOL_SEGMENTS / 2;
    for j in 0..n_lat {
        let t0 = j as f32 / n_lat as f32; // 0..1 from bottom to equator
        let t1 = (j + 1) as f32 / n_lat as f32;
        // Latitude angle measured from the south pole (tip) upward.
        let p0 = (t0 * std::f32::consts::FRAC_PI_2).sin();
        let p1 = (t1 * std::f32::consts::FRAC_PI_2).sin();
        let z0 = z_center - r * (1.0 - t0 * std::f32::consts::FRAC_PI_2).cos().abs(); // simpler form below
                                                                                      // Recompute using spherical lat angle for accuracy:
        let lat0 = t0 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_2; // pi/2..pi
        let lat1 = t1 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_2;
        let _ = z0;
        let _ = p0;
        let _ = p1;
        let r0 = r * lat0.sin();
        let r1 = r * lat1.sin();
        let z0 = z_center + r * lat0.cos(); // cos is negative in this range → below center
        let z1 = z_center + r * lat1.cos();
        for i in 0..n_seg {
            let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
            let (c0, s0) = (a0.cos(), a0.sin());
            let (c1, s1) = (a1.cos(), a1.sin());
            let p00 = [r0 * c0, r0 * s0, z0];
            let p10 = [r0 * c1, r0 * s1, z0];
            let p01 = [r1 * c0, r1 * s0, z1];
            let p11 = [r1 * c1, r1 * s1, z1];
            let n00 = normalize3([p00[0], p00[1], p00[2] - z_center]);
            let n10 = normalize3([p10[0], p10[1], p10[2] - z_center]);
            let n01 = normalize3([p01[0], p01[1], p01[2] - z_center]);
            let n11 = normalize3([p11[0], p11[1], p11[2] - z_center]);
            push_tri(v, p00, p10, p11, n00, n10, n11, color);
            push_tri(v, p00, p11, p01, n00, n11, n01, color);
        }
    }
}

/// Full sphere of radius `r` centred at `z_center` — used for lollipop heads.
fn sphere(v: &mut Vec<Vertex>, z_center: f32, r: f32, color: [f32; 3]) {
    let n_seg = TOOL_SEGMENTS;
    let n_lat = TOOL_SEGMENTS / 2;
    for j in 0..n_lat {
        let lat0 = (j as f32 / n_lat as f32) * std::f32::consts::PI;
        let lat1 = ((j + 1) as f32 / n_lat as f32) * std::f32::consts::PI;
        let r0 = r * lat0.sin();
        let r1 = r * lat1.sin();
        let z0 = z_center + r * lat0.cos();
        let z1 = z_center + r * lat1.cos();
        for i in 0..n_seg {
            let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
            let (c0, s0) = (a0.cos(), a0.sin());
            let (c1, s1) = (a1.cos(), a1.sin());
            let p00 = [r0 * c0, r0 * s0, z0];
            let p10 = [r0 * c1, r0 * s1, z0];
            let p01 = [r1 * c0, r1 * s0, z1];
            let p11 = [r1 * c1, r1 * s1, z1];
            let n00 = normalize3([p00[0], p00[1], p00[2] - z_center]);
            let n10 = normalize3([p10[0], p10[1], p10[2] - z_center]);
            let n01 = normalize3([p01[0], p01[1], p01[2] - z_center]);
            let n11 = normalize3([p11[0], p11[1], p11[2] - z_center]);
            push_tri(v, p00, p10, p11, n00, n10, n11, color);
            push_tri(v, p00, p11, p01, n00, n11, n01, color);
        }
    }
}

/// Quarter-torus filling the corner radius on a bull-nose cutter. Centre
/// of the tube ring lies on a circle of radius `cutter_r - cr` at z = cr.
fn torus_quarter(v: &mut Vec<Vertex>, cr: f32, cutter_r: f32, color: [f32; 3]) {
    if cr <= 1e-6 {
        return;
    }
    let n_seg = TOOL_SEGMENTS;
    let n_tube = (TOOL_SEGMENTS / 4).max(4);
    let ring_r = (cutter_r - cr).max(0.0);
    for j in 0..n_tube {
        // Tube angle: 0 = bottom of corner (z=0, r=cutter_r-cr... no, r=cutter_r when below center)
        // We want sweep from theta=-pi/2 (pointing -Z, tube point at z=0)
        // up to theta=0 (pointing +X, tube point at z=cr).
        let t0 = j as f32 / n_tube as f32;
        let t1 = (j + 1) as f32 / n_tube as f32;
        let th0 = -std::f32::consts::FRAC_PI_2 + t0 * std::f32::consts::FRAC_PI_2;
        let th1 = -std::f32::consts::FRAC_PI_2 + t1 * std::f32::consts::FRAC_PI_2;
        let cr0_z = cr + cr * th0.sin();
        let cr1_z = cr + cr * th1.sin();
        let cr0_r = ring_r + cr * th0.cos();
        let cr1_r = ring_r + cr * th1.cos();
        for i in 0..n_seg {
            let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
            let (c0, s0) = (a0.cos(), a0.sin());
            let (c1, s1) = (a1.cos(), a1.sin());
            let p00 = [cr0_r * c0, cr0_r * s0, cr0_z];
            let p10 = [cr0_r * c1, cr0_r * s1, cr0_z];
            let p01 = [cr1_r * c0, cr1_r * s0, cr1_z];
            let p11 = [cr1_r * c1, cr1_r * s1, cr1_z];
            // Outward normal: from ring centre at (ring_r*c, ring_r*s, cr)
            let ring_c0 = [ring_r * c0, ring_r * s0, cr];
            let ring_c1 = [ring_r * c1, ring_r * s1, cr];
            let n00 = normalize3(sub3(p00, ring_c0));
            let n10 = normalize3(sub3(p10, ring_c1));
            let n01 = normalize3(sub3(p01, ring_c0));
            let n11 = normalize3(sub3(p11, ring_c1));
            push_tri(v, p00, p10, p11, n00, n10, n11, color);
            push_tri(v, p00, p11, p01, n00, n11, n01, color);
        }
    }
}

/// Flat disc cap at height `z`, radius `r`. `n_dir` is `[0,0,-1]` for the
/// bottom face (cutter tip) or `[0,0,1]` for the top of the shank.
fn disc_cap(v: &mut Vec<Vertex>, z: f32, r: f32, n_dir: [f32; 3], color: [f32; 3]) {
    if r <= 1e-6 {
        return;
    }
    let n_seg = TOOL_SEGMENTS;
    let centre = [0.0, 0.0, z];
    let outward = n_dir[2];
    for i in 0..n_seg {
        let a0 = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / n_seg as f32) * std::f32::consts::TAU;
        let p0 = [r * a0.cos(), r * a0.sin(), z];
        let p1 = [r * a1.cos(), r * a1.sin(), z];
        // Wind the triangle so the surface normal matches `n_dir`.
        if outward > 0.0 {
            push_tri(v, centre, p0, p1, n_dir, n_dir, n_dir, color);
        } else {
            push_tri(v, centre, p1, p0, n_dir, n_dir, n_dir, color);
        }
    }
}

/// Sweep an axisymmetric `(z, r)` profile around +Z to produce the holder
/// silhouette. The profile is in **holder coordinates** (z=0 at the
/// spindle-nose face). `z_offset` is where the spindle-nose face sits in
/// tool-local coords — typically the shank top.
fn holder_swept(v: &mut Vec<Vertex>, profile: &[(f64, f64)], z_offset: f32, color: [f32; 3]) {
    if profile.len() < 2 {
        return;
    }
    for k in 0..profile.len() - 1 {
        let (z0, r0) = (profile[k].0 as f32 + z_offset, profile[k].1 as f32);
        let (z1, r1) = (profile[k + 1].0 as f32 + z_offset, profile[k + 1].1 as f32);
        if r0.max(r1) < 0.01 {
            continue;
        }
        cylinder_side(v, z0, z1, r0, r1, color);
    }
}

fn push_tri(
    v: &mut Vec<Vertex>,
    p0: [f32; 3],
    p1: [f32; 3],
    p2: [f32; 3],
    n0: [f32; 3],
    n1: [f32; 3],
    n2: [f32; 3],
    color: [f32; 3],
) {
    v.push(Vertex {
        position: p0,
        normal: n0,
        color,
    });
    v.push(Vertex {
        position: p1,
        normal: n1,
        color,
    });
    v.push(Vertex {
        position: p2,
        normal: n2,
        color,
    });
}

fn compute_stock_bounds(
    aabb: &parry3d::bounding_volume::Aabb,
    stock: &openmill_core::model::StockShape,
) -> ([f32; 3], [f32; 3]) {
    match stock {
        openmill_core::model::StockShape::FixedBox {
            width,
            depth,
            height,
        } => {
            let cx = (aabb.mins.x + aabb.maxs.x) * 0.5;
            let cy = (aabb.mins.y + aabb.maxs.y) * 0.5;
            let hx = (*width * 0.5) as f32;
            let hy = (*depth * 0.5) as f32;
            let z0 = aabb.mins.z;
            (
                [cx - hx, cy - hy, z0],
                [cx + hx, cy + hy, z0 + *height as f32],
            )
        }
        openmill_core::model::StockShape::BoundingBox { margin } => (
            [
                aabb.mins.x - margin.x as f32,
                aabb.mins.y - margin.y as f32,
                aabb.mins.z - margin.z as f32,
            ],
            [
                aabb.maxs.x + margin.x as f32,
                aabb.maxs.y + margin.y as f32,
                aabb.maxs.z + margin.z as f32,
            ],
        ),
        openmill_core::model::StockShape::ImportedModel => (
            [aabb.mins.x, aabb.mins.y, aabb.mins.z],
            [aabb.maxs.x, aabb.maxs.y, aabb.maxs.z],
        ),
        openmill_core::model::StockShape::Cylinder { diameter, height } => {
            let cx = (aabb.mins.x + aabb.maxs.x) * 0.5;
            let cy = (aabb.mins.y + aabb.maxs.y) * 0.5;
            let r = (*diameter * 0.5) as f32;
            let z0 = aabb.mins.z;
            ([cx - r, cy - r, z0], [cx + r, cy + r, z0 + *height as f32])
        }
        openmill_core::model::StockShape::Mesh { mesh } => {
            let b = mesh.local_aabb();
            ([b.mins.x, b.mins.y, b.mins.z], [b.maxs.x, b.maxs.y, b.maxs.z])
        }
    }
}

struct MachineDrawing {
    geometry: openmill_core::MachineGeometry,
    pivot: nalgebra::Vector3<f64>,
    angles: [f64; 2],
    highlighted: [Option<usize>; 2],
    buffer: wgpu::Buffer,
    count: u32,
}

fn fixture_vertices(fixture: &openmill_core::Fixture, selected: bool) -> Vec<Vertex> {
    let color = if selected { [0.22, 0.63, 0.85] } else { [0.21, 0.40, 0.60] };
    solid_vertices(fixture, fixture.transform(), color)
}

fn solid_vertices(
    fixture: &openmill_core::Fixture,
    pose: nalgebra::Isometry3<f64>,
    color: [f32; 3],
) -> Vec<Vertex> {
    use openmill_core::FixtureShape;
    if fixture.validate().is_err() {
        return Vec::new();
    }
    let (half, round) = match fixture.shape {
        FixtureShape::Box { half_extents } => (half_extents, false),
        FixtureShape::Cylinder { radius, height } => ([radius, radius, height * 0.5], true),
    };
    let mut vertices = build_solid_vertices(half.map(|v| -v as f32), half.map(|v| v as f32), round, color);
    for vertex in &mut vertices {
        let point = pose * nalgebra::Point3::from(vertex.position.map(f64::from));
        let normal = pose.rotation * nalgebra::Vector3::from(vertex.normal.map(f64::from));
        vertex.position = point.cast::<f32>().into();
        vertex.normal = normal.cast::<f32>().into();
    }
    vertices
}

fn build_solid_vertices(
    bmin: [f32; 3],
    bmax: [f32; 3],
    round: bool,
    color: [f32; 3],
) -> Vec<Vertex> {
    let mut v = Vec::new();

    if round {
        let cx = (bmin[0] + bmax[0]) * 0.5;
        let cy = (bmin[1] + bmax[1]) * 0.5;
        let z0 = bmin[2];
        let z1 = bmax[2];
        let r = (bmax[0] - bmin[0]) * 0.5;
        let segs = 48usize;
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let (c0, s0) = (a0.cos(), a0.sin());
            let (c1, s1) = (a1.cos(), a1.sin());
            let p00 = [cx + r * c0, cy + r * s0, z0];
            let p10 = [cx + r * c1, cy + r * s1, z0];
            let p01 = [cx + r * c0, cy + r * s0, z1];
            let p11 = [cx + r * c1, cy + r * s1, z1];
            let n0 = [c0, s0, 0.0];
            let n1 = [c1, s1, 0.0];
            push_tri(&mut v, p00, p10, p11, n0, n1, n1, color);
            push_tri(&mut v, p00, p11, p01, n0, n1, n0, color);
            push_tri(&mut v, [cx, cy, z1], p01, p11, [0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0], color);
            push_tri(&mut v, [cx, cy, z0], p10, p00, [0.0, 0.0, -1.0], [0.0, 0.0, -1.0], [0.0, 0.0, -1.0], color);
        }
    } else {
        let [x0, y0, z0] = bmin;
        let [x1, y1, z1] = bmax;
        let mut quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], n: [f32; 3]| {
            push_tri(&mut v, a, b, c, n, n, n, color);
            push_tri(&mut v, a, c, d, n, n, n, color);
        };
        // Top (+Z) & Bottom (-Z)
        quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], [0.0, 0.0, 1.0]);
        quad([x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [0.0, 0.0, -1.0]);
        // Front (-Y) & Back (+Y)
        quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], [0.0, -1.0, 0.0]);
        quad([x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [0.0, 1.0, 0.0]);
        // Right (+X) & Left (-X)
        quad([x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1], [1.0, 0.0, 0.0]);
        quad([x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [-1.0, 0.0, 0.0]);
    }
    v
}

fn sphere_at(v: &mut Vec<Vertex>, origin: [f32; 3], r: f32, color: [f32; 3]) {
    let start = v.len();
    sphere(v, 0.0, r, color);
    for vert in &mut v[start..] {
        vert.position[0] += origin[0];
        vert.position[1] += origin[1];
        vert.position[2] += origin[2];
    }
}

#[allow(clippy::too_many_arguments)]
fn oriented_arrow(
    v: &mut Vec<Vertex>,
    origin: [f32; 3],
    axis_z: [f32; 3],
    axis_x: [f32; 3],
    axis_y: [f32; 3],
    shaft_len: f32,
    tip_len: f32,
    shaft_r: f32,
    tip_r: f32,
    color: [f32; 3],
) {
    let start = v.len();
    cylinder_side(v, 0.0, shaft_len, shaft_r, shaft_r, color);
    cylinder_side(v, shaft_len, shaft_len + tip_len, tip_r, 0.01, color);
    for vert in &mut v[start..] {
        let lx = vert.position[0];
        let ly = vert.position[1];
        let lz = vert.position[2];
        vert.position = [
            origin[0] + axis_x[0] * lx + axis_y[0] * ly + axis_z[0] * lz,
            origin[1] + axis_x[1] * lx + axis_y[1] * ly + axis_z[1] * lz,
            origin[2] + axis_x[2] * lx + axis_y[2] * ly + axis_z[2] * lz,
        ];
        let nx = vert.normal[0];
        let ny = vert.normal[1];
        let nz = vert.normal[2];
        vert.normal = normalize3([
            axis_x[0] * nx + axis_y[0] * ny + axis_z[0] * nz,
            axis_x[1] * nx + axis_y[1] * ny + axis_z[1] * nz,
            axis_x[2] * nx + axis_y[2] * ny + axis_z[2] * nz,
        ]);
    }
}

fn build_stock_wireframe_vertices(
    aabb: &parry3d::bounding_volume::Aabb,
    stock: &openmill_core::model::StockShape,
) -> Vec<Vertex> {
    let mut v = Vec::new();
    let color = [0.98, 0.56, 0.14]; // Crisp safety-orange wireframe edge highlight
    let zero_n = [0.0; 3];
    let mut add_box = |min_x: f32, min_y: f32, min_z: f32, max_x: f32, max_y: f32, max_z: f32| {
        let p = [
            [min_x, min_y, min_z],
            [max_x, min_y, min_z],
            [max_x, max_y, min_z],
            [min_x, max_y, min_z],
            [min_x, min_y, max_z],
            [max_x, min_y, max_z],
            [max_x, max_y, max_z],
            [min_x, max_y, max_z],
        ];
        for (a, b) in [
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ] {
            v.push(Vertex { position: p[a], normal: zero_n, color });
            v.push(Vertex { position: p[b], normal: zero_n, color });
        }
    };

    match stock {
        openmill_core::model::StockShape::Cylinder { diameter, height } => {
            let cx = (aabb.mins.x + aabb.maxs.x) * 0.5;
            let cy = (aabb.mins.y + aabb.maxs.y) * 0.5;
            let min_z = aabb.mins.z;
            let max_z = min_z + *height as f32;
            let r = (*diameter * 0.5) as f32;
            let segments = 48;
            let mut prev_x = cx + r;
            let mut prev_y = cy;
            for i in 1..=segments {
                let angle = (i as f32 / segments as f32) * std::f32::consts::TAU;
                let x = cx + r * angle.cos();
                let y = cy + r * angle.sin();
                v.push(Vertex { position: [prev_x, prev_y, min_z], normal: zero_n, color });
                v.push(Vertex { position: [x, y, min_z], normal: zero_n, color });
                v.push(Vertex { position: [prev_x, prev_y, max_z], normal: zero_n, color });
                v.push(Vertex { position: [x, y, max_z], normal: zero_n, color });
                if i % 12 == 0 {
                    v.push(Vertex { position: [x, y, min_z], normal: zero_n, color });
                    v.push(Vertex { position: [x, y, max_z], normal: zero_n, color });
                }
                prev_x = x;
                prev_y = y;
            }
        }
        _ => {
            let (bmin, bmax) = compute_stock_bounds(aabb, stock);
            add_box(bmin[0], bmin[1], bmin[2], bmax[0], bmax[1], bmax[2]);
        }
    }
    v
}

fn toolpath_draw_vertex_count(
    segment_end_points: &[usize],
    total_points: usize,
    sim_progress: f32,
) -> u32 {
    if segment_end_points.is_empty() || total_points < 2 || !sim_progress.is_finite() {
        return 0;
    }
    let current_point =
        (f64::from(sim_progress.clamp(0.0, 1.0)) * (total_points - 1) as f64 + 1e-6).floor()
            as usize;
    let segments = segment_end_points.partition_point(|&end_pt| end_pt <= current_point);
    (segments * 2) as u32
}

#[cfg(test)]
mod path_sync_tests {
    use super::toolpath_draw_vertex_count;

    #[test]
    fn toolpath_draw_vertex_count_stays_aligned_across_multiple_paths_and_dwells() {
        // Two paths:
        //   path 0: points 0, 1, 2 (dwell at 2), 3 => emitted ends: [1, 3]
        //   path 1: points 4, 5, 6                 => emitted ends: [5, 6]
        // Total points = 7 (max index = 6). No segment across boundary 3->4 or dwell 1->2.
        let ends = [1usize, 3, 5, 6];
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 0.0), 0);
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 1.0 / 6.0), 2);
        // At dwell point 2, still only the first segment (0->1) is drawn.
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 2.0 / 6.0), 2);
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 3.0 / 6.0), 4);
        // At start of second path (point 4), no cross-path chord is drawn.
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 4.0 / 6.0), 4);
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 5.0 / 6.0), 6);
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, 1.0), 8);
        assert_eq!(toolpath_draw_vertex_count(&ends, 7, f32::NAN), 0);
        assert_eq!(toolpath_draw_vertex_count(&[], 0, 0.5), 0);
    }
}
