// Display the simulated cutter's swept surface with an interpolated voxel boundary.
struct Uniforms {
    stock_min:       vec4<f32>,
    stock_max:       vec4<f32>,
    tool_start:      vec4<f32>,
    tool_end:        vec4<f32>,
    tool_axis_start: vec4<f32>,
    tool_axis_end:   vec4<f32>,
    tool_params:     vec4<f32>,
    op_info:         vec4<f32>,
    dispatch_origin: vec4<u32>,
    sdf_min:         vec4<f32>,
    sdf_max:         vec4<f32>,
    form_knots:      array<vec4<f32>, 8>,
};

struct ViewUniforms {
    view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    camera_pos: vec4<f32>,
};

@group(0) @binding(0) var voxels: texture_3d<u32>;
@group(0) @binding(1) var<uniform> u: Uniforms;
@group(0) @binding(2) var sdf_tex: texture_3d<f32>;
@group(0) @binding(3) var<storage, read> v_depth: array<f32>;
@group(1) @binding(0) var<uniform> v: ViewUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOutput {
    var corners = array<vec3<f32>, 8>(
        vec3<f32>(0.0, 0.0, 0.0),
        vec3<f32>(1.0, 0.0, 0.0),
        vec3<f32>(1.0, 1.0, 0.0),
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(0.0, 0.0, 1.0),
        vec3<f32>(1.0, 0.0, 1.0),
        vec3<f32>(1.0, 1.0, 1.0),
        vec3<f32>(0.0, 1.0, 1.0),
    );
    var idx = array<u32, 36>(
        0u, 2u, 1u,   0u, 3u, 2u,
        4u, 5u, 6u,   4u, 6u, 7u,
        0u, 4u, 7u,   0u, 7u, 3u,
        1u, 2u, 6u,   1u, 6u, 5u,
        0u, 1u, 5u,   0u, 5u, 4u,
        3u, 7u, 6u,   3u, 6u, 2u,
    );
    let pos = corners[idx[vid]];

    var out: VertexOutput;
    let world = u.stock_min.xyz + pos * (u.stock_max.xyz - u.stock_min.xyz);
    out.position = v.view_proj * vec4(world, 1.0);
    out.world_pos = world;
    return out;
}

@vertex
fn vs_contact_shadow(@builtin(vertex_index) vertex: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
        vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0),
    );
    let span = u.stock_max.xy - u.stock_min.xy;
    let padding = vec2(max(span.x, span.y) * 0.32);
    let xy = mix(u.stock_min.xy - padding, u.stock_max.xy + padding, corners[vertex]);
    let floor = u.stock_min.z - max(span.x, span.y) * 0.001;
    let p = vec3(xy, floor);
    return VertexOutput(v.view_proj * vec4(p, 1.0), p);
}

@fragment
fn fs_contact_shadow(in: VertexOutput) -> @location(0) vec4<f32> {
    let span = u.stock_max.xy - u.stock_min.xy;
    let center = (u.stock_min.xy + u.stock_max.xy) * 0.5;
    let size = max(span.x, span.y);
    let offset = in.world_pos.xy - center;
    let contact = length(max(abs(offset) - span * 0.5, vec2(0.0)));
    let soft_edge = length(max(abs(offset + v.light_dir.xy * size * 0.058) - span * 0.5, vec2(0.0)));
    let alpha = 0.49 * exp(-pow(contact / (size * 0.037), 2.0))
        + 0.26 * exp(-pow(soft_edge / (size * 0.085), 2.0));
    return vec4(0.013, 0.017, 0.024, alpha);
}

fn outside(p: vec3<f32>) -> bool {
    return any(p < u.stock_min.xyz) || any(p > u.stock_max.xyz);
}

fn raw_at(p: vec3<f32>, cell: vec3<f32>) -> u32 {
    if outside(p) { return 1u; }
    let limit = vec3<i32>(textureDimensions(voxels)) - vec3(1);
    let g = (p - u.stock_min.xyz) / cell;
    return textureLoad(voxels, clamp(vec3<i32>(floor(g)), vec3(0), limit), 0).r;
}

fn occupied(index: vec3<i32>, upper: vec3<i32>) -> f32 {
    return select(0.0, 1.0, textureLoad(voxels, min(index, upper), 0).r == 0u);
}

// Interpolate at the same lattice locations the cutter shader writes.
fn density(p: vec3<f32>, cell: vec3<f32>) -> f32 {
    if outside(p) { return 0.0; }
    let upper = vec3<i32>(textureDimensions(voxels)) - vec3(1);
    let local = clamp((p - u.stock_min.xyz) / cell - vec3(0.5), vec3(0.0), vec3<f32>(upper));
    let i = vec3<i32>(floor(local));
    let f = fract(local);
    let a = mix(occupied(i, upper), occupied(i + vec3(1, 0, 0), upper), f.x);
    let b = mix(occupied(i + vec3(0, 1, 0), upper), occupied(i + vec3(1, 1, 0), upper), f.x);
    let c = mix(occupied(i + vec3(0, 0, 1), upper), occupied(i + vec3(1, 0, 1), upper), f.x);
    let d = mix(occupied(i + vec3(0, 1, 1), upper), occupied(i + vec3(1, 1, 1), upper), f.x);
    return mix(mix(a, b, f.y), mix(c, d, f.y), f.z);
}

fn box_normal(p: vec3<f32>) -> vec3<f32> {
    let a = abs(p - u.stock_min.xyz);
    let b = abs(u.stock_max.xyz - p);
    let d = min(a, b);
    let signs = select(vec3(-1.0), vec3(1.0), b < a);
    if d.x <= min(d.y, d.z) { return vec3(signs.x, 0.0, 0.0); }
    if d.y <= d.z { return vec3(0.0, signs.y, 0.0); }
    return vec3(0.0, 0.0, signs.z);
}

fn surface_normal(p: vec3<f32>, cell: vec3<f32>) -> vec3<f32> {
    // Scale derivatives in millimetres. Rectangular voxel cells must not
    // change the apparent angle of a V groove.
    let h = cell * 1.10;
    let x = vec3(h.x, 0.0, 0.0);
    let y = vec3(0.0, h.y, 0.0);
    let z = vec3(0.0, 0.0, h.z);
    let gradient = vec3(
        density(p - x, cell) - density(p + x, cell),
        density(p - y, cell) - density(p + y, cell),
        density(p - z, cell) - density(p + z, cell),
    ) / h;
    if length(gradient) < 1e-4 { return box_normal(p); }
    return normalize(gradient);
}

// Find the original stock boundary along the dominant normal axis.
// Operation tags mark material that was present before machining.
fn stock_height(base: vec3<i32>, axis: vec3<i32>, upper: vec3<i32>) -> f32 {
    var lo = -16;
    var hi = 16;
    for (var k = 0; k < 5; k++) {
        let mid = lo + (hi - lo) / 2;
        let index = base + mid * axis;
        let value = textureLoad(voxels, clamp(index, vec3(0), upper), 0).r;
        if value == 1u || any(index < vec3(0)) || any(index > upper) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    return f32(lo);
}

// Fit a slope to the two principal cross sections. Only the illumination
// of unmachined faces uses this estimate. Actual hits and cuts stay intact.
fn stock_normal(p: vec3<f32>, cell: vec3<f32>) -> vec3<f32> {
    let local = surface_normal(p, cell);
    let upper = vec3<i32>(textureDimensions(voxels)) - vec3(1);
    let g = clamp(vec3<i32>(floor((p - u.stock_min.xyz) / cell)), vec3(0), upper);
    // A single voxel step can face sideways even at the crest of a cylinder.
    // Select the sampling axis from the surrounding original stock instead.
    var normal = vec3(0.0);
    for (var k = -1; k <= 1; k++) {
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let offset = vec3(i, j, k);
                let q = g + 3 * offset;
                let value = textureLoad(voxels, clamp(q, vec3(0), upper), 0).r;
                if value == 1u || any(q < vec3(0)) || any(q > upper) {
                    normal += vec3<f32>(offset);
                }
            }
        }
    }
    if dot(normal, normal) < 1.0 { return local; }
    let a = abs(normal);
    var axis = vec3(0, 0, 1);
    if a.x > max(a.y, a.z) { axis = vec3(1, 0, 0); }
    else if a.y > a.z { axis = vec3(0, 1, 0); }
    let u_axis = axis.yzx;
    let v_axis = axis.zxy;
    if dot(normal, vec3<f32>(axis)) < 0.0 { axis = -axis; }
    var slope = vec2(0.0);
    var norm = 0.0;
    var bend = 0.0;
    let centre = stock_height(g, axis, upper);
    if abs(centre) > 2.0 { return local; }
    for (var i = 1; i <= 10; i++) {
        let r = f32(i);
        let w = r * (121.0 - r * r);
        let du = i * u_axis;
        let dv = i * v_axis;
        let plus = vec2(
            stock_height(clamp(g+du, vec3(0), upper), axis, upper),
            stock_height(clamp(g+dv, vec3(0), upper), axis, upper));
        let minus = vec2(
            stock_height(clamp(g-du, vec3(0), upper), axis, upper),
            stock_height(clamp(g-dv, vec3(0), upper), axis, upper));
        let curvature = abs(plus + minus - vec2(2.0 * centre));
        bend = max(bend, max(curvature.x, curvature.y));
        slope += w * (plus - minus);
        norm += w * 2.0 * r;
    }
    slope /= norm;
    let n = vec3<f32>(axis) - vec3<f32>(u_axis)*slope.x - vec3<f32>(v_axis)*slope.y;
    let fitted = normalize(n / cell);
    // Keep the local estimate at sharp corners and thin walls.
    let reliable = (1.0 - smoothstep(2.0, 5.0, bend)) * smoothstep(0.6, 0.9, dot(normalize(normal/cell), fitted));
    return normalize(mix(local, fitted, reliable));
}

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(vec3(p.x, p.y, p.x) * vec3(0.1031, 0.1030, 0.0973));
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let t = fract(p);
    let f = t * t * (3.0 - 2.0 * t);
    return mix(
        mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
        mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0)), f.x),
        f.y,
    );
}

fn stock_albedo(p: vec3<f32>, n: vec3<f32>, kind: i32) -> vec3<f32> {
    if kind <= 1 {
        // Grain runs along X. The same wood volume is visible on the
        // outer board, the end grain and the interior surfaces of the cut.
        let drift = (noise(p.xz * vec2(0.065, 0.12)) - 0.5) * 2.3;
        let cross = p.y + p.z * 0.36 + drift;
        let figure = noise(vec2(p.x * 0.052, cross * 0.31));
        let fiber_coord = vec2(p.x * 0.14, cross * 5.2);
        let fiber = noise(fiber_coord);
        let speck = noise(vec2(p.x * 1.40, cross * 10.0));
        let end_grain = noise(p.yz * vec2(2.4, 3.1));
        let abrasion = mix(speck, end_grain, abs(n.x) * abs(n.x));
        let tone = 0.81 + figure * 0.20 + fiber * 0.12 + abrasion * 0.035;
        let oak = vec3(0.51, 0.34, 0.185);
        let pine = vec3(0.65, 0.46, 0.26);
        return select(oak, pine, kind == 1) * tone;
    }
    let brushing = (noise(vec2(p.x * 0.14, p.y * 6.4 + p.z * 0.7)) - 0.5) * 0.045;
    switch kind {
        case 2: { return vec3(0.47, 0.51, 0.57) + brushing; }
        case 3: { return vec3(0.26, 0.30, 0.35) + brushing; }
        case 4: { return vec3(0.53, 0.35, 0.115) + brushing; }
        case 5: { return vec3(0.68, 0.71, 0.73); }
        default: { return vec3(0.58, 0.45, 0.20); }
    }
}

fn operation_color(tag: u32) -> vec3<f32> {
    var colors = array<vec3<f32>, 6>(
        vec3(0.88, 0.38, 0.10), vec3(0.92, 0.72, 0.12), vec3(0.28, 0.52, 0.86),
        vec3(0.85, 0.46, 0.30), vec3(0.66, 0.69, 0.74), vec3(0.84, 0.24, 0.22),
    );
    return colors[(tag - 2u) % 6u];
}

// Blue marks excess, silver-gray is within tolerance and red marks overcut.
fn deviation_color(d_mm: f32, tol_mm: f32) -> vec3<f32> {
    let abs_d = abs(d_mm);
    if (abs_d <= tol_mm) {
        return vec3(0.82, 0.84, 0.86);
    }
    let t = clamp((abs_d - tol_mm) / max(tol_mm * 5.0, 0.01), 0.0, 1.0);
    if (d_mm > 0.0) {
        return mix(vec3(0.40, 0.72, 0.98), vec3(0.18, 0.42, 0.96), t);
    }
    return mix(vec3(1.0, 0.46, 0.32), vec3(0.93, 0.12, 0.14), t);
}

fn sdf_sample(i: vec3<i32>, upper: vec3<i32>) -> f32 {
    return textureLoad(sdf_tex, min(i, upper), 0).r;
}

// The field has its own bounds and one sample at the centre of each texel.
fn sdf_at(p: vec3<f32>) -> f32 {
    let dims = vec3<f32>(textureDimensions(sdf_tex));
    let upper = vec3<i32>(dims) - vec3(1);
    let uv = (p - u.sdf_min.xyz) / (u.sdf_max.xyz - u.sdf_min.xyz);
    let g = clamp(uv * dims - vec3(0.5), vec3(0.0), vec3<f32>(upper));
    let i = vec3<i32>(floor(g));
    let f = fract(g);
    let a = mix(sdf_sample(i, upper), sdf_sample(i + vec3(1, 0, 0), upper), f.x);
    let b = mix(sdf_sample(i + vec3(0, 1, 0), upper), sdf_sample(i + vec3(1, 1, 0), upper), f.x);
    let c = mix(sdf_sample(i + vec3(0, 0, 1), upper), sdf_sample(i + vec3(1, 0, 1), upper), f.x);
    let d = mix(sdf_sample(i + vec3(0, 1, 1), upper), sdf_sample(i + vec3(1, 1, 1), upper), f.x);
    return mix(mix(a, b, f.y), mix(c, d, f.y), f.z);
}

struct SurfaceFragment {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// Depth is evaluated at subcell centres along the actual CAM moves. Keep the
// original voxel path for verification, operation colours and multi-axis work.
fn groove_surface(xy: vec2<f32>) -> f32 {
    let size = textureDimensions(voxels).xy * u.dispatch_origin.w;
    let uv = (xy - u.stock_min.xy) / (u.stock_max.xy - u.stock_min.xy);
    let g = clamp(uv * vec2<f32>(size) - 0.5, vec2(0.0), vec2<f32>(size - 1u));
    let lo = vec2<u32>(g);
    let hi = min(lo + 1u, size - 1u);
    let f = fract(g);
    let a = lo.y * size.x;
    let b = hi.y * size.x;
    return u.stock_max.z - mix(
        mix(v_depth[a + lo.x], v_depth[a + hi.x], f.x),
        mix(v_depth[b + lo.x], v_depth[b + hi.x], f.x), f.y);
}

fn groove_normal(xy: vec2<f32>, h: vec2<f32>) -> vec3<f32> {
    let dx = vec2(h.x, 0.0);
    let dy = vec2(0.0, h.y);
    let gradient = vec2(
        groove_surface(xy - dx) - groove_surface(xy + dx),
        groove_surface(xy - dy) - groove_surface(xy + dy)
    ) / (2.0*h);
    return normalize(vec3(gradient, 1.0));
}

fn groove_occlusion(p: vec3<f32>, width: f32) -> f32 {
    if outside(p) { return 0.0; }
    return smoothstep(-width, width, groove_surface(p.xy) - p.z);
}

fn sample_visibility(p: vec3<f32>, n: vec3<f32>, key: vec3<f32>, cell: vec3<f32>) -> vec2<f32> {
    let pitch = max(cell.x, max(cell.y, cell.z));
    if u.stock_min.w > 0.5 && u.dispatch_origin.w > 0u && u.op_info.w <= 0.5 {
        let w = pitch / f32(u.dispatch_origin.w);
        let start = p + n * (0.65 * w);
        let shadow = groove_occlusion(start + key * (2.0*pitch), w) * 0.35
            + groove_occlusion(start + key * (5.0*pitch), w*1.6) * 0.32
            + groove_occlusion(start + key * (9.0*pitch), w*2.7) * 0.23;
        let contact = groove_occlusion(start + n * (2.0*pitch), w) * 0.36
            + groove_occlusion(start + n * (4.0*pitch), w*1.8) * 0.28;
        return vec2(1.0 - contact, 1.0 - shadow);
    }
    let contact = density(p + n * pitch * 1.4, cell) * 0.38
        + density(p + n * pitch * 3.2, cell) * 0.27
        + density(p + n * pitch * 6.0, cell) * 0.15;
    let origin = p + n * pitch * 1.05;
    let shadow = density(origin + key * pitch * 2.5, cell) * 0.40
        + density(origin + key * pitch * 5.5, cell) * 0.32
        + density(origin + key * pitch * 11.0, cell) * 0.20;
    return vec2(1.0 - contact, 1.0 - shadow);
}

fn shade_surface(
    p: vec3<f32>, n: vec3<f32>, ray: vec3<f32>, cell: vec3<f32>, tag: u32, outer: bool
) -> vec3<f32> {
    let kind = i32(round(v.light_dir.w));
    if u.op_info.y > 0.5 {
        let color = deviation_color(sdf_at(p), max(u.op_info.z, 0.001));
        return color * (0.50 + 0.50 * max(dot(n, normalize(v.light_dir.xyz)), 0.0));
    }
    var base = stock_albedo(p, n, kind);
    if tag >= 2u && u.op_info.w > 0.5 {
        base = operation_color(tag);
    }
    let key = normalize(v.light_dir.xyz);
    let key_diff = max(dot(n, key), 0.0);
    let fill = max(dot(n, normalize(vec3(0.54, 0.38, 0.73))), 0.0);
    var visibility = vec2(1.0);
    if !outer { visibility = sample_visibility(p, n, key, cell); }
    let ambient = (0.20 + 0.13 * max(n.z, 0.0)) * visibility.x;
    let bounce = 0.17 * fill * mix(0.45, 1.0, visibility.x);
    let light = vec3(0.96, 0.98, 1.0) * (ambient + bounce)
        + vec3(1.0, 0.93, 0.82) * key_diff * 0.65 * visibility.y;
    let metal = kind >= 2 && kind <= 4;
    let halfway = normalize(key - ray);
    let specular = pow(max(dot(n, halfway), 0.0), select(30.0, 64.0, metal))
        * select(0.045, 0.25, metal) * visibility.y * select(0.0, 1.0, key_diff > 0.0);
    // Keep a shallow relief readable even when its illuminated face
    // happens to receive the same direct light as the uncut surface.
    let recess = max(u.stock_max.z - p.z, 0.0);
    let cavity = select(
        1.0,
        0.88 - 0.12 * smoothstep(0.03, 0.75, recess),
        tag >= 2u && u.op_info.w <= 0.5,
    );
    return (base * light + vec3(specular)) * cavity;
}

fn groove_hit(entry: vec3<f32>, ray: vec3<f32>, cell: vec3<f32>) -> SurfaceFragment {
    let h = cell.xy / f32(u.dispatch_origin.w);
    let stride = h / max(abs(ray.xy), vec2(1e-6));
    let step = ray * min(min(stride.x, stride.y) * 0.8, cell.z / max(abs(ray.z), 1e-6));
    var low = entry;
    var hit = entry;
    var normal = box_normal(entry);
    let outer = entry.z <= groove_surface(entry.xy);
    if !outer {
        // The ray enters through the opening of a groove. Follow it to the
        // first surface, including when a near wall obscures the bottom.
        for (var i = 0; i < 4096; i++) {
            hit = low + step;
            if hit.z <= groove_surface(hit.xy) { break; }
            if outside(hit) { discard; }
            low = hit;
        }
        for (var i = 0; i < 6; i++) {
            let mid = (low + hit) * 0.5;
            if mid.z > groove_surface(mid.xy) { low = mid; }
            else { hit = mid; }
        }
        if outside(hit) { discard; }
        normal = groove_normal(hit.xy, h);
    }
    let clip = v.view_proj * vec4(hit, 1.0);
    return SurfaceFragment(
        vec4(shade_surface(hit, normal, ray, cell, select(1u, 2u, !outer), outer), 1.0),
        clamp(clip.z / clip.w, 0.0, 1.0));
}

@fragment
fn fs_main(in: VertexOutput) -> SurfaceFragment {
    let ray = normalize(in.world_pos - v.camera_pos.xyz);
    let cell = (u.stock_max.xyz - u.stock_min.xyz) / vec3<f32>(textureDimensions(voxels));
    if u.stock_min.w > 0.5 && u.dispatch_origin.w > 0u && u.op_info.y <= 0.5 && u.op_info.w <= 0.5 {
        return groove_hit(clamp(in.world_pos, u.stock_min.xyz, u.stock_max.xyz), ray, cell);
    }
    let axis_steps = cell / max(abs(ray), vec3(1e-6));
    let step = ray * (0.78 * min(axis_steps.x, min(axis_steps.y, axis_steps.z)));
    // Proxy faces are kept planar. Only the first internal solid boundary
    // needs refinement; the actual hit depth is output for correct overlays.
    var p = clamp(in.world_pos + step * 0.013, u.stock_min.xyz, u.stock_max.xyz);
    var last_empty = 1u;
    var last_p = p;
    for (var i = 0; i < 2048; i += 1) {
        if outside(p) { break; }
        let value = raw_at(p, cell);
        if value == 0u {
            let outer = i == 0;
            var hit = clamp(in.world_pos, u.stock_min.xyz, u.stock_max.xyz);
            var normal = box_normal(hit);
            if !outer {
                var low = last_p;
                var high = p;
                for (var refine = 0; refine < 5; refine += 1) {
                    let mid = (low + high) * 0.5;
                    if density(mid, cell) < 0.5 { low = mid; }
                    else { high = mid; }
                }
                hit = (low + high) * 0.5;
                if last_empty == 1u && u.op_info.y <= 0.5 {
                    normal = stock_normal(hit, cell);
                } else {
                    normal = surface_normal(hit, cell);
                    // A non-rectangular blank can have holes and multiple
                    // layers. Retain the actual voxel hit and depth. Only use
                    // the high-resolution tool normal where the upper sweep
                    // agrees with that hit within the cell's projected width.
                    if last_empty >= 2u && u.dispatch_origin.w > 0u && u.stock_min.w < 0.5
                        && u.op_info.y <= 0.5 && u.op_info.w <= 0.5 {
                        let tool_n = groove_normal(hit.xy, cell.xy / f32(u.dispatch_origin.w));
                        let dz = groove_surface(hit.xy) - hit.z;
                        if tool_n.z > 0.05 && abs(dz)*tool_n.z <= dot(abs(tool_n),cell)
                            && dot(tool_n,normal) > 0.2 {
                            normal = tool_n;
                        }
                    }
                }
            }
            let clip = v.view_proj * vec4(hit, 1.0);
            return SurfaceFragment(
                vec4(shade_surface(hit, normal, ray, cell, last_empty, outer), 1.0),
                clamp(clip.z / clip.w, 0.0, 1.0),
            );
        }
        last_p = p;
        last_empty = value;
        p += step;
    }
    discard;
}
