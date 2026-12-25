use anyhow::Context;
use bytemuck::{Pod, Zeroable};
use eframe::wgpu;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct VoxelUniforms {
    pub stock_min: [f32; 4],
    pub stock_max: [f32; 4],
    /// Tool **tip** position at the start of the swept move.
    pub tool_start: [f32; 4],
    /// Tool **tip** position at the end of the swept move.
    pub tool_end: [f32; 4],
    /// Unit vector along the tool body, pointing from tip toward shank, at the
    /// start pose (xyz; w unused).
    pub tool_axis_start: [f32; 4],
    /// Same at the end pose.
    pub tool_axis_end: [f32; 4],
    /// `x = cutter_radius` (nominal radius),
    /// `y = cutting_length` (flute length),
    /// `z = tip_radius` (0 for a ball end or drill point,
    ///                   `tip_diameter/2` for tapered/chamfer, `max_r` for flat),
    /// `w = taper_tan` (per-mm radius growth along the flute — 0 for
    ///                  flat/ball, tan(taper_angle) for cones).
    pub tool_params: [f32; 4],
    /// `x = op_id` (0-based, cast to u32 in shader). Carved voxels are
    /// stamped with `op_id + 2` so the render shader can color the
    /// surface by which operation removed the adjacent material.
    /// `y = verify_mode` (0 = op-color render, 1 = deviation heatmap).
    /// `z = tolerance_mm` (verify mode green band).
    /// `w = tool_shape_id` (0 = flat/cylinder, 1 = ball, 2 = capped cone,
    ///                      3 = bull-nose, 4 = tapered ball-nose,
    ///                      5 = lollipop (z = neck radius),
    ///                      6 = dovetail (z = axial width, w = inward slope)).
    pub op_info: [f32; 4],
    /// XYZ are the first voxel in the current sweep. W is the number of
    /// continuous-depth samples per axis, or zero for general 3D machining.
    pub dispatch_origin: [u32; 4],
    pub sdf_min: [f32; 4],
    pub sdf_max: [f32; 4],
    /// Up to 16 `(height_mm, radius_mm)` knots for `FormTool` (`shape_id == 7`),
    /// packed two knots per `vec4`: `[h0, r0, h1, r1]`. Unused tail repeats the final knot.
    pub form_knots: [[f32; 4]; 8],
}

impl VoxelUniforms {
    /// Vertical blind cuts with a flat mill or the conical portion of a
    /// V-bit can share a single-valued height surface.
    pub fn supports_v_surface(&self) -> bool {
        let [radius, length, tip, slope] = self.tool_params;
        let z = self.tool_start[2].min(self.tool_end[2]);
        let depth = (self.stock_max[2] - z).max(0.);
        let flat = self.op_info[3] == 0. && tip == radius && slope == 0.;
        let cone =
            self.op_info[3] == 2. && slope > 0. && tip >= 0. && tip + depth * slope <= radius;
        (flat || cone)
            && radius > 0.
            && length > 0.
            && self.tool_axis_start[..3] == [0., 0., 1.]
            && self.tool_axis_end[..3] == [0., 0., 1.]
            && z > self.stock_min[2]
            && depth <= length
    }

    /// Describe the cutting body sent to the stock-carving shader.
    pub fn set_cutter(&mut self, shape: &openmill_core::ToolShape, op_id: u32) {
        use openmill_core::ToolShape::*;

        let mut cutting_len = shape.flute_length() as f32;
        let mut max_r = shape.diameter() as f32 * 0.5;
        self.form_knots = [[0.0; 4]; 8];
        let (tip_r, taper_tan, shape_id): (f32, f32, f32) = match *shape {
            BallEnd { .. } => (0.0, 0.0, 1.0),
            Drill { .. } => match shape.drill_point() {
                Some(point) if point.slope() > 0.0 => (0.0, point.slope() as f32, 2.0),
                Some(_) => (max_r, 0.0, 0.0),
                None => {
                    cutting_len = 0.0;
                    (0.0, 0.0, 0.0)
                }
            },
            ChamferMill {
                tip_diameter,
                taper_angle,
                ..
            } => (
                tip_diameter as f32 * 0.5,
                (taper_angle as f32 * 0.5).to_radians().tan(),
                2.0,
            ),
            TaperedMill {
                tip_diameter,
                taper_angle,
                ..
            } => (
                tip_diameter as f32 * 0.5,
                (taper_angle as f32).to_radians().tan(),
                2.0,
            ),
            TaperedBallNose {
                tip_radius,
                side_angle_deg,
                ..
            } => (
                tip_radius as f32,
                (side_angle_deg as f32).to_radians().tan(),
                4.0,
            ),
            BullNose { corner_radius, .. } => {
                // Shader re-uses tip_r as the corner radius for bull-nose.
                (corner_radius as f32, 0.0, 3.0)
            }
            Lollipop { neck_diameter, .. } => (neck_diameter as f32 * 0.5, 0., 5.),
            Dovetail { width, angle, .. } => (width as f32, angle.to_radians().tan() as f32, 6.),
            DiamondDrag {
                included_angle_deg,
                tip_radius_mm,
                flute_length,
                ..
            } => {
                let half_angle = (included_angle_deg * 0.5).clamp(5.0, 85.0).to_radians();
                max_r = shape.cutter_radius_at(flute_length) as f32;
                (tip_radius_mm as f32, half_angle.tan() as f32, 2.0)
            }
            FormTool { ref profile, .. } => {
                let mut knots: Vec<(f32, f32)> = if profile.len() <= 16 {
                    profile.iter().map(|&(h, r)| (h as f32, r as f32)).collect()
                } else {
                    (0..16)
                        .map(|i| {
                            let idx = (i * (profile.len() - 1)) / 15;
                            let (h, r) = profile[idx];
                            (h as f32, r as f32)
                        })
                        .collect()
                };
                if knots.is_empty() {
                    knots.push((0.0, max_r));
                    knots.push((cutting_len, max_r));
                }
                let knot_count = knots.len().min(16);
                let last_knot = knots[knot_count - 1];
                for i in 0..8 {
                    let k0 = knots.get(2 * i).copied().unwrap_or(last_knot);
                    let k1 = knots.get(2 * i + 1).copied().unwrap_or(last_knot);
                    self.form_knots[i] = [k0.0, k0.1, k1.0, k1.1];
                }
                (knot_count as f32, 0.0, 7.0)
            }
            _ => (max_r, 0.0, 0.0),
        };
        self.tool_params = [max_r, cutting_len, tip_r, taper_tan];
        // op_info: x = op_id, y = verify mode flag (set elsewhere when
        // rendering), z = tolerance, w = tool shape id used by the
        // carve shader to pick the right end-cap / radius model.
        self.op_info = [op_id as f32, 0.0, 0.0, shape_id];
    }

    pub fn swept_region(&mut self, resolution: [u32; 3]) -> Option<[u32; 3]> {
        use nalgebra::Vector3;

        let start = Vector3::from_column_slice(&self.tool_start[..3]);
        let end = Vector3::from_column_slice(&self.tool_end[..3]);
        let axis = Vector3::from_column_slice(&self.tool_axis_start[..3]);
        let end_axis = Vector3::from_column_slice(&self.tool_axis_end[..3]);
        let mut radius = self.tool_params[0];
        let length = self.tool_params[1];
        if !length.is_finite() || length <= 0.0 || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        if self.supports_v_surface() {
            // No point in the stock touches the wider part above the top face.
            let depth = (self.stock_max[2] - start.z.min(end.z)).max(0.);
            radius = self.tool_params[2] + depth * self.tool_params[3];
        }
        let (min, max) = if (axis - end_axis).norm_squared() < 1e-12 {
            let radial =
                axis.map(|component| radius * (1.0 - component * component).max(0.0).sqrt());
            let axial = axis * length;
            (
                start.inf(&end) + axial.inf(&Vector3::zeros()) - radial,
                start.sup(&end) + axial.sup(&Vector3::zeros()) + radial,
            )
        } else {
            // The intermediate tool orientation can extend beyond both ends.
            let reach = Vector3::repeat(length.hypot(radius));
            (start.inf(&end) - reach, start.sup(&end) + reach)
        };
        let mut size = [0; 3];
        for i in 0..3 {
            let cells = resolution[i] as f32;
            let pitch = (self.stock_max[i] - self.stock_min[i]) / cells;
            let low = ((min[i] - self.stock_min[i]) / pitch).floor() - 1.0;
            let high = ((max[i] - self.stock_min[i]) / pitch).ceil() + 2.0;
            let first = low.clamp(0.0, cells) as u32;
            let last = high.clamp(0.0, cells) as u32;
            if last <= first {
                return None;
            }
            self.dispatch_origin[i] = first;
            size[i] = last - first;
        }
        Some(size)
    }
}

/// Keep approximately equal physical pitch across a rectangular stock's axes.
/// The cap limits the live texture and its reset buffer to 96 MiB each.
pub fn detail_resolution(extent: [f32; 3], device_limit: u32) -> [u32; 3] {
    const CELL_BUDGET: u64 = openmill_core::stock_grid::MAX_VOXEL_READBACK_CELLS as u64;
    let limit = device_limit.min(768);
    let extent = extent.map(f64::from);
    let volume: f64 = extent.iter().product();
    let mut pitch = (volume / CELL_BUDGET as f64).cbrt();
    loop {
        let dims = extent.map(|length| ((length / pitch) as u32).clamp(8, limit));
        if dims.iter().map(|&dim| u64::from(dim)).product::<u64>() <= CELL_BUDGET {
            return dims;
        }
        pitch *= 1.05;
    }
}

pub struct VoxelVolume {
    pub v_depth: wgpu::Buffer,
    pub v_samples: u32,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub compute_pipeline: wgpu::ComputePipeline,
    pub render_pipeline: wgpu::RenderPipeline,
    pub shadow_pipeline: wgpu::RenderPipeline,
    pub compute_bgl: wgpu::BindGroupLayout,
    pub render_bgl: wgpu::BindGroupLayout,
    pub uniform_buffer: wgpu::Buffer,
    pub resolution: [u32; 3],
    initial_cells: Option<std::sync::Arc<[u32]>>,
    // The carve texture is write-only. Keep one bit per original air cell
    // so a sweep in air cannot label it as material removed by the tool.
    initial_air: wgpu::Buffer,
    air_bits: Vec<u32>,

    /// SDF of the target part mesh, sampled on a regular grid spanning
    /// the same world-space AABB as the voxel volume. `None`-ish state is
    /// represented by a 1×1×1 zero-filled texture so the render bind
    /// group never needs to be rebuilt as the SDF appears/disappears.
    pub sdf_texture: wgpu::Texture,
    pub sdf_view: wgpu::TextureView,
}

pub struct StockReadback {
    buffer: wgpu::Buffer,
    submitted: wgpu::SubmissionIndex,
    dimensions: [u32; 3],
    row_bytes: u32,
    min: [f64; 3],
    max: [f64; 3],
}

pub struct SampledStock {
    pub(crate) cells: Vec<u8>,
    pub(crate) grid: openmill_core::stock_grid::GridSpec,
}

impl StockReadback {
    pub fn read(self, device: &wgpu::Device) -> anyhow::Result<SampledStock> {
        let slice = self.buffer.slice(..);
        let (send, receive) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device.poll(wgpu::Maintain::WaitForSubmissionIndex(self.submitted));
        receive
            .recv_timeout(std::time::Duration::from_secs(30))
            .context("Waiting for the stock snapshot")??;
        let bytes = slice.get_mapped_range();
        let width_bytes = self.dimensions[0] as usize * 4;
        let cells = bytes
            .chunks_exact(self.row_bytes as usize)
            .flat_map(|row| {
                row[..width_bytes]
                    .chunks_exact(4)
                    .map(|tag| u8::from(tag == [0; 4]))
            })
            .collect();
        drop(bytes);
        self.buffer.unmap();
        Ok(SampledStock {
            cells,
            grid: openmill_core::stock_grid::GridSpec::from_voxel_readback(
                self.min,
                self.max,
                self.dimensions,
            )?,
        })
    }
}

impl VoxelVolume {
    const COMPUTE_SHADER: &'static str = r#"
        // Voxel encoding (r32uint):
        //   0u       — filled, original uncut stock material
        //   1u       — empty, untagged background (outside stock AABB, or
        //              pre-initialised by reset())
        //   2u + N   — empty, removed by op N (0-based op index)
        //
        // The render shader uses the per-voxel op tag to color the surface
        // by which operation cut the adjacent material.

        struct Uniforms {
            stock_min:       vec4<f32>,
            stock_max:       vec4<f32>,
            tool_start:      vec4<f32>,
            tool_end:        vec4<f32>,
            tool_axis_start: vec4<f32>,
            tool_axis_end:   vec4<f32>,
            tool_params:     vec4<f32>, // x = max_r, y = cut_len, z = tip_r, w = taper_tan
            op_info:         vec4<f32>, // x = operation ID, w = cutter shape
            dispatch_origin: vec4<u32>,
            sdf_min:         vec4<f32>,
            sdf_max:         vec4<f32>,
            form_knots:      array<vec4<f32>, 8>,
        };

        @group(0) @binding(0) var voxels: texture_storage_3d<r32uint, write>;
        @group(0) @binding(1) var<uniform> u: Uniforms;
        // Retained for bind-group compatibility with the deviation renderer.
        // Target geometry must never mask removal by an erroneous toolpath.
        @group(0) @binding(2) var sdf_tex: texture_3d<f32>;
        @group(0) @binding(3) var<storage, read_write> v_depth: array<atomic<u32>>;
        @group(0) @binding(4) var<storage, read> initial_air: array<u32>;

        // Minimise tip_z(t) + max(0, radial_distance(t) - tip_radius)/slope.
        // On a descending move the contact lies ahead of the projection of
        // the sample onto the segment. The flat tip adds a second candidate.
        fn groove_depth(p: vec2<f32>) -> f32 {
            let delta = u.tool_end.xyz - u.tool_start.xyz;
            let rel = p - u.tool_start.xy;
            let len = length(delta.xy);
            let tip = u.tool_params.z;
            let slope = u.tool_params.w;
            var t = select(0.0, 1.0, delta.z < 0.0);
            if u.op_info.w == 0.0 {
                // A flat mill cuts a sample only during its disk's contact
                // interval. Use the deeper endpoint, including on ramps.
                if len == 0.0 {
                    if length(rel) >= tip { return 0.0; }
                } else {
                    let tangent = delta.xy / len;
                    let across = dot(rel, vec2(-tangent.y, tangent.x));
                    if abs(across) >= tip { return 0.0; }
                    let reach = sqrt(max(tip*tip - across*across, 0.0));
                    let along = dot(rel, tangent);
                    let first = max(0.0, (along - reach) / len);
                    let last = min(1.0, (along + reach) / len);
                    if first >= last { return 0.0; }
                    t = select(first, last, delta.z < 0.0);
                }
                return u.stock_max.z - (u.tool_start.z + delta.z*t);
            }
            if len > abs(delta.z) * slope && len > 0.0 {
                let tangent = delta.xy / len;
                let along = dot(rel, tangent);
                let across = abs(dot(rel, vec2(-tangent.y, tangent.x)));
                let m = delta.z * slope / len;
                let shift = abs(m) * across / sqrt(max(1.0 - m*m, 1e-12));
                let flat = sqrt(max(tip*tip - across*across, 0.0));
                t = clamp((along - sign(m) * max(shift, flat)) / len, 0.0, 1.0);
            }
            let h = max(0.0, length(rel - delta.xy*t) - tip) / slope;
            return u.stock_max.z - (u.tool_start.z + delta.z*t) - h;
        }

        // Cutter radius (perpendicular to the axis) at axial height `h`
        // above the tip. Mirrors `ToolShape::cutter_radius_at` in
        // `openmill-core/src/tool.rs` so the carve shape matches what
        // the strategy thinks the cutter is.
        fn cutter_radius_at(h: f32) -> f32 {
            let max_r = u.tool_params.x;
            let tip_r = u.tool_params.z;
            let taper = u.tool_params.w;
            let shape = u32(u.op_info.w);
            if (shape == 5u) {
                let sphere = sqrt(max(h * (2.0 * max_r - h), 0.0));
                return select(sphere, max(sphere, tip_r), h >= max_r);
            }
            if (shape == 6u) {
                return max(max_r - min(h, tip_r) * taper, 0.0);
            }
            if (shape == 1u) {
                // Ball-end: spherical bottom for h in [0, max_r],
                // cylinder above.
                if (h >= max_r) { return max_r; }
                let dh = max_r - h;
                return sqrt(max(max_r * max_r - dh * dh, 0.0));
            }
            if (shape == 3u) {
                // Bull-nose: toroidal corner — radius grows from
                // (max_r - tip_r) at h=0 to max_r at h=tip_r, then
                // stays constant. Here we re-use `tip_r` as the
                // corner radius (Rust-side packs it that way for
                // bull-nose tools).
                if (h >= tip_r) { return max_r; }
                let dh = tip_r - h;
                let arc = sqrt(max(tip_r * tip_r - dh * dh, 0.0));
                return min(max_r - tip_r + arc, max_r);
            }
            if (shape == 4u) {
                // Tapered ball-nose: C1 tangent sphere (radius = tip_r) into cone (slope = taper).
                let sin_a = taper / sqrt(1.0 + taper * taper);
                let cos_a = 1.0 / sqrt(1.0 + taper * taper);
                let h_tan = tip_r * (1.0 - sin_a);
                let r_tan = tip_r * cos_a;
                if (h <= h_tan) {
                    let dh = tip_r - h;
                    return sqrt(max(tip_r * tip_r - dh * dh, 0.0));
                }
                return clamp(r_tan + (h - h_tan) * taper, 0.0, max_r);
            }
            if (shape == 7u) {
                // FormTool: piecewise-linear axisymmetric (height, radius) knots packed 2 per vec4.
                let count = min(u32(max(tip_r, 0.0)), 16u);
                if (count == 0u) { return max_r; }
                let first_v = u.form_knots[0];
                if (h <= first_v.x) { return max(first_v.y, 0.0); }
                var prev_h = first_v.x;
                var prev_r = first_v.y;
                for (var k = 1u; k < 16u; k = k + 1u) {
                    if (k >= count) { break; }
                    let v = u.form_knots[k >> 1u];
                    let kh = select(v.x, v.z, (k & 1u) == 1u);
                    let kr = select(v.y, v.w, (k & 1u) == 1u);
                    if (h <= kh) {
                        let t = (h - prev_h) / max(kh - prev_h, 1e-6);
                        return max(mix(prev_r, kr, t), 0.0);
                    }
                    prev_h = kh;
                    prev_r = kr;
                }
                return max(prev_r, 0.0);
            }
            // Flat (shape == 0) or cone (shape == 2): linear taper
            // from tip_r at h=0 to (tip_r + cut_len * taper) at the
            // flute top. For flat, taper == 0 so radius stays at tip_r
            // (which we set to max_r on the Rust side).
            return clamp(tip_r + h * taper, 0.0, max_r);
        }

        // Distance from `p` to the line segment [a,b], with a flag
        // controlling whether to round the endpoints (capsule) or
        // hard-cut (cylinder). Ball-end uses capsule semantics at the
        // tip so the spherical bottom is included; every other shape
        // uses a cylinder so we don't carve imaginary material below
        // the flat / conical tip.
        fn pose_cutter_gap(point: vec3<f32>, t: f32) -> f32 {
            let cut_len = u.tool_params.y;
            let tip = mix(u.tool_start.xyz, u.tool_end.xyz, t);
            let axis = normalize(mix(u.tool_axis_start.xyz, u.tool_axis_end.xyz, t));
            let delta = point - tip;
            let h = dot(delta, axis);
            let r = length(delta - axis * h);
            if (h < 0.0) {
                let r_excess = max(r - cutter_radius_at(0.0), 0.0);
                return length(vec2<f32>(r_excess, -h));
            }
            if (h > cut_len) {
                let r_excess = max(r - cutter_radius_at(cut_len), 0.0);
                return length(vec2<f32>(r_excess, h - cut_len));
            }
            return r - cutter_radius_at(h);
        }

        fn variable_axis_sweep(point: vec3<f32>) -> bool {
            let N: i32 = 32;
            var best_t: f32 = 0.0;
            var best_gap: f32 = 1e9;
            for (var i = 0; i <= N; i = i + 1) {
                let t = f32(i) / f32(N);
                let g = pose_cutter_gap(point, t);
                if (g < 0.0) {
                    return true;
                }
                if (g < best_gap) {
                    best_gap = g;
                    best_t = t;
                }
            }
            let dt = 1.0 / f32(N);
            var low = max(0.0, best_t - dt);
            var high = min(1.0, best_t + dt);
            for (var k = 0; k < 10; k = k + 1) {
                let a = (2.0 * low + high) / 3.0;
                let b = (low + 2.0 * high) / 3.0;
                if (pose_cutter_gap(point, a) < pose_cutter_gap(point, b)) {
                    high = b;
                } else {
                    low = a;
                }
            }
            return pose_cutter_gap(point, (low + high) * 0.5) < 0.0;
        }

        struct TimeRange { low: f32, high: f32, };
        fn height_range(h: f32, velocity: f32, bottom: f32, top: f32) -> TimeRange {
            if (top < bottom) { return TimeRange(1.0, 0.0); }
            if (abs(velocity) < 0.0000001) {
                if (h < bottom || h > top) { return TimeRange(1.0, 0.0); }
                return TimeRange(0.0, 1.0);
            }
            let a = (h - bottom) / velocity;
            let b = (h - top) / velocity;
            return TimeRange(max(0.0, min(a,b)), min(1.0, max(a,b)));
        }
        // Test the minimum of radial_distance² - radius(height)² over a
        // time interval. Flat, conical and ball profiles are piecewise
        // quadratic, so their complete fixed-axis sweeps are analytic.
        fn quadratic_sweep(radial: vec3<f32>, radial_velocity: vec3<f32>,
            h: f32, h_velocity: f32, coefficients: vec3<f32>, interval: TimeRange) -> bool {
            if (interval.high < interval.low) { return false; }
            let a = dot(radial_velocity, radial_velocity) - coefficients.x * h_velocity * h_velocity;
            let b = -2.0 * dot(radial, radial_velocity) + (2.0 * coefficients.x * h + coefficients.y) * h_velocity;
            let c = dot(radial, radial) - (coefficients.x * h * h + coefficients.y * h + coefficients.z);
            var value = min((a * interval.low + b) * interval.low + c,
                            (a * interval.high + b) * interval.high + c);
            if (a > 0.0000001) {
                let t = clamp(-b / (2.0 * a), interval.low, interval.high);
                value = min(value, (a * t + b) * t + c);
            }
            return value < 0.0;
        }
        fn bull_gap(radial: vec3<f32>, radial_velocity: vec3<f32>, h: f32, h_velocity: f32, t: f32) -> f32 {
            return length(radial - t * radial_velocity) - cutter_radius_at(h - t * h_velocity);
        }
        fn fixed_axis_sweep(point: vec3<f32>) -> bool {
            let axis = normalize(u.tool_axis_start.xyz);
            let delta = point - u.tool_start.xyz;
            let velocity = u.tool_end.xyz - u.tool_start.xyz;
            let h = dot(delta, axis);
            let hv = dot(velocity, axis);
            let radial = delta - h * axis;
            let rv = velocity - hv * axis;
            let length = u.tool_params.y;
            let radius = u.tool_params.x;
            let kind = u32(u.op_info.w);
            let cylinder = vec3<f32>(0.0, 0.0, radius * radius);
            if (kind == 5u) {
                let neck = u.tool_params.z;
                let sphere = vec3<f32>(-1.0, 2.0 * radius, 0.0);
                return quadratic_sweep(radial,rv,h,hv,sphere,height_range(h,hv,0.0,min(2.0*radius,length))) ||
                    quadratic_sweep(radial,rv,h,hv,vec3<f32>(0.0,0.0,neck*neck),height_range(h,hv,radius,length));
            }
            if (kind == 6u) {
                let width = u.tool_params.z;
                let slope = u.tool_params.w;
                let neck = max(radius - width * slope, 0.0);
                let flare = vec3<f32>(slope*slope,-2.0*radius*slope,radius*radius);
                return quadratic_sweep(radial,rv,h,hv,flare,height_range(h,hv,0.0,min(width,length))) ||
                    quadratic_sweep(radial,rv,h,hv,vec3<f32>(0.0,0.0,neck*neck),height_range(h,hv,width,length));
            }
            if (kind == 0u) {
                return quadratic_sweep(radial,rv,h,hv,cylinder,height_range(h,hv,0.0,length));
            }
            if (kind == 1u) {
                return quadratic_sweep(radial,rv,h,hv,vec3<f32>(-1.0,2.0*radius,0.0),height_range(h,hv,0.0,min(radius,length))) ||
                    quadratic_sweep(radial,rv,h,hv,cylinder,height_range(h,hv,radius,length));
            }
            if (kind == 2u) {
                let tip = u.tool_params.z;
                let slope = u.tool_params.w;
                if (slope <= 0.0) { return quadratic_sweep(radial,rv,h,hv,cylinder,height_range(h,hv,0.0,length)); }
                let shoulder = (radius-tip)/slope;
                return quadratic_sweep(radial,rv,h,hv,vec3<f32>(slope*slope,2.0*tip*slope,tip*tip),height_range(h,hv,0.0,min(shoulder,length))) ||
                    quadratic_sweep(radial,rv,h,hv,cylinder,height_range(h,hv,shoulder,length));
            }
            if (kind == 4u) {
                let tip_r = u.tool_params.z;
                let slope = u.tool_params.w;
                let sin_a = slope / sqrt(1.0 + slope * slope);
                let cos_a = 1.0 / sqrt(1.0 + slope * slope);
                let h_tan = tip_r * (1.0 - sin_a);
                let r_tan = tip_r * cos_a;
                let b0 = r_tan - h_tan * slope;
                return quadratic_sweep(radial,rv,h,hv,vec3<f32>(-1.0,2.0*tip_r,0.0),height_range(h,hv,0.0,min(h_tan,length))) ||
                    quadratic_sweep(radial,rv,h,hv,vec3<f32>(slope*slope,2.0*b0*slope,b0*b0),height_range(h,hv,h_tan,length));
            }
            if (kind == 7u) {
                let interval = height_range(h, hv, 0.0, length);
                if (interval.high < interval.low) { return false; }
                let N: i32 = 32;
                var best_t = interval.low;
                var best_gap = 1e9;
                for (var i = 0; i <= N; i = i + 1) {
                    let t = mix(interval.low, interval.high, f32(i) / f32(N));
                    let g = bull_gap(radial, rv, h, hv, t);
                    if (g < 0.0) { return true; }
                    if (g < best_gap) {
                        best_gap = g;
                        best_t = t;
                    }
                }
                let dt = (interval.high - interval.low) / f32(N);
                var low = max(interval.low, best_t - dt);
                var high = min(interval.high, best_t + dt);
                for (var k = 0; k < 10; k = k + 1) {
                    let a = (2.0 * low + high) / 3.0;
                    let b = (low + 2.0 * high) / 3.0;
                    if (bull_gap(radial, rv, h, hv, a) < bull_gap(radial, rv, h, hv, b)) {
                        high = b;
                    } else {
                        low = a;
                    }
                }
                return bull_gap(radial, rv, h, hv, (low + high) * 0.5) < 0.0;
            }
            if (quadratic_sweep(radial,rv,h,hv,cylinder,height_range(h,hv,u.tool_params.z,length))) { return true; }
            // A bull-nose radius is concave in axial height; radial distance
            // minus radius is convex in time. Minimise on the toroidal part.
            let interval = height_range(h,hv,0.0,min(u.tool_params.z,length));
            if (interval.high < interval.low) { return false; }
            var low=interval.low; var high=interval.high;
            for (var i=0; i<32; i=i+1) {
                let a=(2.0*low+high)/3.0;let b=(low+2.0*high)/3.0;
                if (bull_gap(radial,rv,h,hv,a)<bull_gap(radial,rv,h,hv,b)) { high=b; } else { low=a; }
            }
            return min(min(bull_gap(radial,rv,h,hv,interval.low),bull_gap(radial,rv,h,hv,interval.high)),bull_gap(radial,rv,h,hv,(low+high)*0.5))<0.0;
        }

        @compute @workgroup_size(4, 4, 4)
        fn main(@builtin(global_invocation_id) invocation: vec3<u32>) {
            let id = invocation + u.dispatch_origin.xyz;
            let dims = vec3<f32>(textureDimensions(voxels));
            if (f32(id.x) >= dims.x || f32(id.y) >= dims.y || f32(id.z) >= dims.z) { return; }

            let samples = u.dispatch_origin.w;
            if invocation.z == 0u && samples > 0u {
                let size = vec2<u32>(dims.xy) * samples;
                let pitch = (u.stock_max.xy - u.stock_min.xy) / vec2<f32>(size);
                for (var y = 0u; y < samples; y++) {
                    for (var x = 0u; x < samples; x++) {
                        let xy = id.xy * samples + vec2(x,y);
                        let p = u.stock_min.xy + (vec2<f32>(xy) + 0.5) * pitch;
                        let depth = groove_depth(p);
                        // Positive float bits sort in the same order as u32.
                        if depth > 0.0 {
                            atomicMax(&v_depth[xy.y*size.x + xy.x], bitcast<u32>(depth));
                        }
                    }
                }
            }

            // Compute continuous cutter depth above even an empty column
            // before skipping air in the volumetric stock.
            let cell_id = (id.z * u32(dims.y) + id.y) * u32(dims.x) + id.x;
            if (initial_air[cell_id >> 5u] & (1u << (cell_id & 31u))) != 0u { return; }
            let norm_pos = (vec3<f32>(id) + vec3<f32>(0.5)) / dims;
            let world_pos = u.stock_min.xyz + norm_pos * (u.stock_max.xyz - u.stock_min.xyz);

            let cut_len = u.tool_params.y;
            let op_tag  = u32(u.op_info.x) + 2u;
            // A real cutter can gouge the finished part. The target SDF is
            // for deviation display, never a mask that hides over-cutting.
            // For a stationary pose use the exact axial cutter profile;
            // stacked spheres incorrectly round flat tips and widen cones.
            if (distance(u.tool_start.xyz, u.tool_end.xyz) < 0.000001 &&
                distance(u.tool_axis_start.xyz, u.tool_axis_end.xyz) < 0.000001) {
                let axis = normalize(u.tool_axis_start.xyz);
                let delta = world_pos - u.tool_start.xyz;
                let h = dot(delta, axis);
                let radial = length(delta - axis * h);
                if (h >= 0.0 && h <= cut_len && radial < cutter_radius_at(h)) {
                    textureStore(voxels, id, vec4<u32>(op_tag, 0u, 0u, 0u));
                }
                return;
            }

            if (distance(u.tool_axis_start.xyz, u.tool_axis_end.xyz) < 0.000001) {
                if (fixed_axis_sweep(world_pos)) { textureStore(voxels,id,vec4<u32>(op_tag,0u,0u,0u)); }
                return;
            }

            if (variable_axis_sweep(world_pos)) {
                textureStore(voxels, id, vec4<u32>(op_tag, 0u, 0u, 0u));
            }
        }
    "#;

    const RENDER_SHADER: &'static str = include_str!("voxel_render.wgsl");

    pub fn new(
        device: &wgpu::Device,
        resolution: [u32; 3],
        viewport_layout: &wgpu::BindGroupLayout,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("voxel_texture"),
            size: wgpu::Extent3d {
                width: resolution[0],
                height: resolution[1],
                depth_or_array_layers: resolution[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        // Limit the extra preview allocation to 20.25 MiB at 768² × 3².
        let bytes = u64::from(resolution[0]) * u64::from(resolution[1]) * 4;
        let limit = u64::from(device.limits().max_storage_buffer_binding_size);
        let v_samples = if bytes * 9 <= limit.min(768 * 768 * 9 * 4) {
            3
        } else {
            0
        };
        let v_depth = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("V cutter surface depths"),
            size: if v_samples == 0 { 4 } else { bytes * 9 },
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let initial_air = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Original air cells"),
            size: resolution.iter().copied().map(u64::from).product::<u64>().div_ceil(32) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let depth_binding = |read_only| wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: if read_only {
                wgpu::ShaderStages::FRAGMENT
            } else {
                wgpu::ShaderStages::COMPUTE
            },
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        let compute_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("voxel_compute_bgl"),
            entries: &[
                depth_binding(false),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Uint,
                        view_dimension: wgpu::TextureViewDimension::D3,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // SDF of the target part. The carve shader reads this
                // with `textureLoad` (no sampler — keeps the compute
                // bind group simple and avoids the wgpu validation
                // issue with mixing sampler bindings between adjacent
                // compute pipelines on some backends). Defaults to a
                // 1×1×1 zero texture before any model is loaded; in
                // that state the load returns 0 and the inside-test is
                // harmless.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let render_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("voxel_render_bgl"),
            entries: &[
                depth_binding(true),
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // SDF used for the "Verify" deviation heatmap. Always
                // bound (a 1×1×1 zero-filled dummy keeps the binding
                // valid when no model has been analysed yet).
                // The shader interpolates four-byte samples with textureLoad.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("voxel_uniform_buffer"),
            size: std::mem::size_of::<VoxelUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel_compute_shader"),
            source: wgpu::ShaderSource::Wgsl(Self::COMPUTE_SHADER.into()),
        });

        let compute_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("voxel_compute_layout"),
                bind_group_layouts: &[&compute_bgl],
                push_constant_ranges: &[],
            });

        let compute_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("voxel_compute_pipeline"),
            layout: Some(&compute_pipeline_layout),
            module: &compute_shader,
            entry_point: "main",
            compilation_options: Default::default(),
            cache: None,
        });

        let render_shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel_render_shader"),
            source: wgpu::ShaderSource::Wgsl(Self::RENDER_SHADER.into()),
        });

        let render_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("voxel_render_layout"),
                bind_group_layouts: &[&render_bgl, viewport_layout],
                push_constant_ranges: &[],
            });

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("voxel_render_pipeline"),
            layout: Some(&render_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &render_shader_module,
                entry_point: "vs_main",
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &render_shader_module,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stock contact shadow"),
            layout: Some(&render_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &render_shader_module,
                entry_point: "vs_contact_shadow",
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &render_shader_module,
                entry_point: "fs_contact_shadow",
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        // 1×1×1 placeholder SDF — kept "always allocated" so the render
        // bind group references a real texture even when no model has
        // been analysed. Replaced by `upload_sdf` when the user enables
        // Verify mode. `R32Float` rather than `R16Snorm` because the
        // float format is in wgpu's default feature set on every
        // backend; r16snorm needs `TEXTURE_FORMAT_16BIT_NORM` enabled
        // at device creation, which eframe doesn't request by default.
        let sdf_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sdf_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sdf_view = sdf_texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            v_depth,
            v_samples,
            texture,
            view,
            compute_pipeline,
            render_pipeline,
            shadow_pipeline,
            compute_bgl,
            render_bgl,
            uniform_buffer,
            resolution,
            initial_cells: None,
            initial_air,
            air_bits: Vec::new(),
            sdf_texture,
            sdf_view,
        }
    }

    pub fn bind(&self, device: &wgpu::Device, compute: bool) -> wgpu::BindGroup {
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&self.view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: self.uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&self.sdf_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: self.v_depth.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: self.initial_air.as_entire_binding(),
            },
        ];
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(if compute {
                "voxel_compute_bg"
            } else {
                "voxel_render_bg"
            }),
            layout: if compute {
                &self.compute_bgl
            } else {
                &self.render_bgl
            },
            entries: if compute { &entries } else { &entries[..4] },
        })
    }

    /// Upload a precomputed SDF (signed-distance field, f32 mm) to GPU.
    /// The old texture/view are replaced; the caller must rebuild any
    /// bind group that referenced the previous view.
    pub fn upload_sdf(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[f32],
        resolution: [u32; 3],
    ) {
        let expected = (resolution[0] * resolution[1] * resolution[2]) as usize;
        if data.len() != expected {
            log::warn!(
                "upload_sdf: data length {} != expected {} for resolution {:?}",
                data.len(),
                expected,
                resolution
            );
            return;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sdf_texture"),
            size: wgpu::Extent3d {
                width: resolution[0],
                height: resolution[1],
                depth_or_array_layers: resolution[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(data),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(resolution[0] * 4),
                rows_per_image: Some(resolution[1]),
            },
            wgpu::Extent3d {
                width: resolution[0],
                height: resolution[1],
                depth_or_array_layers: resolution[2],
            },
        );
        self.sdf_view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.sdf_texture = tex;
    }

    pub fn reset(&self, queue: &wgpu::Queue) {
        if !self.air_bits.is_empty() {
            queue.write_buffer(&self.initial_air, 0, bytemuck::cast_slice(&self.air_bits));
        }
        queue.write_buffer(&self.v_depth, 0, &vec![0; self.v_depth.size() as usize]);
        // Initial state: every voxel is `0u` = filled (uncut original
        // stock). Carving sets voxels to `2u + op_id`. The render shader
        // treats 0 as solid and anything else as empty.
        let texel_count = (self.resolution[0] * self.resolution[1] * self.resolution[2]) as usize;
        let empty_base;
        let data: &[u8] = if let Some(cells) = &self.initial_cells {
            bytemuck::cast_slice(cells.as_ref())
        } else {
            empty_base = vec![0u8; texel_count * 4];
            &empty_base
        };
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(self.resolution[0] * 4),
                rows_per_image: Some(self.resolution[1]),
            },
            wgpu::Extent3d {
                width: self.resolution[0],
                height: self.resolution[1],
                depth_or_array_layers: self.resolution[2],
            },
        );
        // Opening, restoring and undoing a document can replace several
        // large volumes before the first rendered frame. Submit the staging
        // uploads now so those allocations do not pile up until draw time.
        queue.submit([]);
    }

    pub fn snapshot(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        min: [f32; 3],
        max: [f32; 3],
    ) -> StockReadback {
        let [x, y, z] = self.resolution;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let row_bytes = (x * 4).div_ceil(alignment) * alignment;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stock_comparison_snapshot"),
            size: u64::from(row_bytes) * u64::from(y) * u64::from(z),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: Some(y),
                },
            },
            wgpu::Extent3d {
                width: x,
                height: y,
                depth_or_array_layers: z,
            },
        );
        let submitted = queue.submit([encoder.finish()]);
        StockReadback {
            buffer,
            submitted,
            row_bytes,
            dimensions: self.resolution,
            min: min.map(f64::from),
            max: max.map(f64::from),
        }
    }
    /// Replace the immutable material state used by every simulation reset.
    pub fn set_initial_cells(&mut self, cells: std::sync::Arc<[u32]>) -> anyhow::Result<()> {
        anyhow::ensure!(
            cells.len()
                == self
                    .resolution
                    .iter()
                    .map(|v| *v as usize)
                    .product::<usize>(),
            "Stock mask dimensions do not match the voxel texture"
        );
        anyhow::ensure!(
            cells.iter().all(|v| *v <= 1),
            "Stock mask must contain material/air values only"
        );
        self.air_bits = cells.chunks(32).map(|chunk|
            chunk.iter().enumerate().fold(0u32, |word, (i, &air)| word | (air << i))
        ).collect();
        self.initial_cells = Some(cells);
        Ok(())
    }
}
