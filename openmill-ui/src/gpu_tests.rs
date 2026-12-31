//! Explicit hardware gate. Run with --ignored --nocapture on a GPU host.
use crate::voxel::{VoxelUniforms, VoxelVolume};
use eframe::wgpu;
use openmill_core::ToolShape;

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
                std::thread::park_timeout(std::time::Duration::from_millis(10))
            }
        }
    }
}

fn shader_test_viewport_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    })
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_static_cutter_profiles_match_cpu_and_do_not_hide_gouges() {
    validate_profiles(&[TestMotion {
        start: [0.; 3],
        end: [0.; 3],
        axis: [0., 0., 1.],
    }]);
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_v_surface_tracks_ramps_flat_tips_overlaps_and_rewind() {
    let adapter = block_on(wgpu::Instance::default().request_adapter(&Default::default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&Default::default(), None)).unwrap();
    let volume = VoxelVolume::new(
        &device,
        [18, 12, 16],
        &shader_test_viewport_layout(&device),
        wgpu::TextureFormat::Rgba8Unorm,
    );
    assert_eq!(volume.v_samples, 3);
    let bind = volume.bind(&device, true);
    let read = || {
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: volume.v_depth.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&volume.v_depth, 0, &output, 0, output.size());
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        output
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let data = output.slice(..).get_mapped_range();
        bytemuck::cast_slice::<u8, f32>(&data).to_vec()
    };
    volume.reset(&queue);
    let mut expected = vec![0_f64; 54 * 36];
    for (a, b, diameter, angle) in [
        // A clearing pass, including entry, ramp and rising exit, followed
        // by the V cutter on the same stock. Angle zero denotes a flat mill.
        ([-1., 0., 1.], [-1., 0., -0.5], 1.5, 0.),
        ([-1., 0., -0.5], [1., 0.1, -0.9], 1.5, 0.),
        ([1., 0.1, -0.9], [1.1, 1.2, -0.2], 1.5, 0.),
        ([-2., -0.3, -0.25], [2., 0.3, -1.6], 0., 90.),
        ([0., -1.5, -1.2], [0., 1.5, -0.3], 0.4, 60.),
        ([2., -1., 1.], [2., -1., -0.7], 0., 90.),
        ([-2., 1., -0.6], [-1.9, 1., 0.], 0.1, 120.),
    ] {
        let mut u = VoxelUniforms {
            stock_min: [-3., -2., -4., 1.],
            stock_max: [3., 2., 0., 1.],
            tool_start: [a[0], a[1], a[2], 1.],
            tool_end: [b[0], b[1], b[2], 1.],
            tool_axis_start: [0., 0., 1., 0.],
            tool_axis_end: [0., 0., 1., 0.],
            dispatch_origin: [0, 0, 0, volume.v_samples],
            ..bytemuck::Zeroable::zeroed()
        };
        let shape = if angle == 0. {
            ToolShape::FlatEnd {
                diameter,
                flute_length: 5.,
            }
        } else {
            ToolShape::ChamferMill {
                diameter: 6.,
                tip_diameter: diameter,
                taper_angle: angle,
                flute_length: 5.,
            }
        };
        u.set_cutter(&shape, 0);
        assert!(u.supports_v_surface());
        let [x, y, z] = u.swept_region(volume.resolution).unwrap();
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&u));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&volume.compute_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(x.div_ceil(4), y.div_ceil(4), z.div_ceil(4));
        }
        queue.submit([encoder.finish()]);
        let actual = read();
        // Independent reference: sample 8193 poses of each cutter and
        // retain the deepest cut for each XY location across all passes.
        let slope = (angle * 0.5).to_radians().tan();
        for i in 0..=8192 {
            let p: [f64; 3] = std::array::from_fn(|j| {
                f64::from(a[j]) + (f64::from(b[j]) - f64::from(a[j])) * i as f64 / 8192.
            });
            if p[2] >= 0. {
                continue;
            }
            for (index, depth) in expected.iter_mut().enumerate() {
                let dx = (index % 54) as f64 / 9. + 0.5 / 9. - 3. - p[0];
                let dy = (index / 54) as f64 / 9. + 0.5 / 9. - 2. - p[1];
                let radius = (dx * dx + dy * dy).sqrt();
                if angle == 0. {
                    if radius < diameter * 0.5 {
                        *depth = depth.max(-p[2]);
                    }
                } else {
                    *depth = depth.max(-p[2] - (radius - diameter * 0.5).max(0.) / slope);
                }
            }
        }
        for (index, (&reference, &measured)) in expected.iter().zip(&actual).enumerate() {
            assert!(
                (reference - f64::from(measured)).abs() < 0.00055,
                "sample {index} expected {reference}, measured {measured}"
            );
        }
        u.tool_axis_end[0] = 0.1;
        assert!(!u.supports_v_surface());
        u.tool_axis_end[0] = 0.;
        u.tool_end[2] = -4.;
        assert!(!u.supports_v_surface());
    }
    volume.reset(&queue);
    assert!(read().iter().all(|&d| d == 0.));
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_fixed_axis_sweeps_match_cpu_profiles_including_axial_and_oblique_moves() {
    validate_profiles(&[
        TestMotion {
            start: [-1., 0., 0.],
            end: [1., 0., 0.],
            axis: [0., 0., 1.],
        },
        TestMotion {
            start: [-1., -1., 0.],
            end: [1., 1., 1.],
            axis: [0., 0.6, 0.8],
        },
        TestMotion {
            start: [0., 0., -2.],
            end: [0., 0., 1.],
            axis: [0., 0., 1.],
        },
    ]);
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_stock_mesh_preserves_box_and_blind_drill_geometry() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let viewport_layout = shader_test_viewport_layout(&device);
    let resolution = [32, 24, 32];
    let volume = VoxelVolume::new(
        &device,
        resolution,
        &viewport_layout,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    volume.reset(&queue);
    let mut surface = crate::marching_cubes::MarchingCubes::with_vertex_capacity(&device, 6000);
    surface.bind_voxel(&device, &volume.view, &volume.uniform_buffer);
    let mut uniforms = VoxelUniforms {
        stock_min: [-4., -4.5, -1., 0.],
        stock_max: [4., 4.5, 7., 0.],
        tool_start: [0., 0., 1., 0.],
        tool_end: [0., 0., 1., 0.],
        tool_axis_start: [0., 0., 1., 0.],
        tool_axis_end: [0., 0., 1., 0.],
        tool_params: [0.; 4],
        op_info: [0.; 4],
        dispatch_origin: [0; 4],
        sdf_min: [0.; 4],
        sdf_max: [0.; 4],
        form_knots: [[0.0; 4]; 8],
    };
    queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    let mut read_surface = || {
        let mut mesh = Vec::new();
        let mut batches = 0;
        surface
            .for_each_export_batch(&device, &queue, resolution, |vertices| {
                mesh.extend_from_slice(vertices);
                batches += usize::from(!vertices.is_empty());
                Ok(())
            })
            .unwrap();
        assert!(batches > 1, "fixture should require subdividing the region");
        mesh
    };
    let blank = read_surface();
    let blank_volume = check_stock_mesh(&blank, &uniforms);
    assert!(
        (576.0 - blank_volume).abs() < 3.0,
        "box volume: {blank_volume}"
    );

    uniforms.set_cutter(
        &ToolShape::Drill {
            diameter: 6.0,
            point_angle: 118.0,
            flute_length: 6.0,
        },
        0,
    );
    let [x, y, z] = uniforms.swept_region(resolution).unwrap();
    queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    let bind = volume.bind(&device, true);
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&volume.compute_pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(x.div_ceil(4), y.div_ceil(4), z.div_ceil(4));
    }
    queue.submit([encoder.finish()]);
    let drilled = read_surface();
    let carved_volume = blank_volume - check_stock_mesh(&drilled, &uniforms);
    let hole_volume = std::f64::consts::PI * 9.0 * (6.0 - 2.0 * 1.80258 / 3.0);
    assert!(
        (carved_volume - hole_volume).abs() < 5.0,
        "hole volume: {carved_volume}"
    );
    let mut deepest = f32::INFINITY;
    let mut cone_samples = 0;
    for vertex in drilled.chunks_exact(9) {
        let r = vertex[0].hypot(vertex[1]);
        let z = vertex[2];
        if r < 3.5 && z > 0.0 && z < 6.0 {
            deepest = deepest.min(z);
            if (1.375..=2.5).contains(&z) {
                let expected_radius = (z - 1.0) * 59.0_f32.to_radians().tan();
                assert!(
                    (r - expected_radius).abs() < 0.45,
                    "cone profile at r={r}, z={z}"
                );
                cone_samples += 1;
            }
        }
    }
    assert!((deepest - 1.0).abs() <= 0.25, "drill tip depth: {deepest}");
    assert!(
        cone_samples > 20,
        "measured the cone on {cone_samples} vertices"
    );
    println!("blank volume {blank_volume:.3} mm³, hole volume {carved_volume:.3} mm³, tip Z {deepest:.3} mm");
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_partial_progress_stock_mesh_rewind_and_reimport_stl() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let viewport_layout = shader_test_viewport_layout(&device);
    let resolution = [32, 24, 32];
    let volume = VoxelVolume::new(
        &device,
        resolution,
        &viewport_layout,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let mut surface = crate::marching_cubes::MarchingCubes::with_vertex_capacity(&device, 6000);
    surface.bind_voxel(&device, &volume.view, &volume.uniform_buffer);

    let mut base_uniforms = VoxelUniforms {
        stock_min: [-4., -4.5, -1., 0.],
        stock_max: [4., 4.5, 7., 0.],
        tool_start: [0., 0., 5., 0.],
        tool_end: [0., 0., 5., 0.],
        tool_axis_start: [0., 0., 1., 0.],
        tool_axis_end: [0., 0., 1., 0.],
        tool_params: [0.; 4],
        op_info: [0.; 4],
        dispatch_origin: [0; 4],
        sdf_min: [0.; 4],
        sdf_max: [0.; 4],
        form_knots: [[0.0; 4]; 8],
    };
    base_uniforms.set_cutter(
        &ToolShape::FlatEnd {
            diameter: 2.0,
            flute_length: 8.0,
        },
        0,
    );

    let carve_seg = |u: &mut VoxelUniforms, x0: f32, x1: f32| {
        u.tool_start = [x0, 0.0, 4.0, 0.0];
        u.tool_end = [x1, 0.0, 4.0, 0.0];
        let [sx, sy, sz] = u.swept_region(resolution).unwrap();
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(u));
        let bind = volume.bind(&device, true);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&volume.compute_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(sx.div_ceil(4), sy.div_ceil(4), sz.div_ceil(4));
        }
        queue.submit([encoder.finish()]);
    };

    let mut export_reimport_volume = |u: &VoxelUniforms, tag: &str| -> f64 {
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(u));
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(format!("{tag}.stl"));
        let mut raw_vertices = Vec::new();
        let tri_count = crate::stl_export::write_binary_stl(&path, |writer| {
            surface.for_each_export_batch(&device, &queue, resolution, |batch| {
                raw_vertices.extend_from_slice(batch);
                writer.append(batch)
            })
        })
        .unwrap();
        assert!(tri_count > 0, "{tag} STL must not be empty");
        let vol = check_stock_mesh(&raw_vertices, u);
        let bytes = std::fs::read(&path).unwrap();
        let reimported = openmill_core::import_stl_reader(&mut std::io::Cursor::new(bytes))
            .expect("exported partial STL must reimport cleanly");
        assert_eq!(reimported.mesh.indices().len(), tri_count);
        for axis in 0..3 {
            assert!((reimported.aabb.mins[axis] - u.stock_min[axis]).abs() < 1e-3);
            assert!((reimported.aabb.maxs[axis] - u.stock_max[axis]).abs() < 1e-3);
        }
        vol
    };

    // Blank stock
    volume.reset(&queue);
    let v_blank = export_reimport_volume(&base_uniforms, "blank");

    // 100% (two segments: -2..0 and 0..2)
    carve_seg(&mut base_uniforms, -2.0, 0.0);
    carve_seg(&mut base_uniforms, 0.0, 2.0);
    let v_100 = export_reimport_volume(&base_uniforms, "full_100");

    // Rewind and replay only 50% (segment 1 only: -2..0)
    volume.reset(&queue);
    carve_seg(&mut base_uniforms, -2.0, 0.0);
    let v_50 = export_reimport_volume(&base_uniforms, "partial_50");

    assert!(
        v_100 + 2.0 < v_50 && v_50 + 2.0 < v_blank,
        "expected v_100 < v_50 < v_blank, got v_100={v_100:.3}, v_50={v_50:.3}, v_blank={v_blank:.3}"
    );
    println!("partial STL rewind OK: blank={v_blank:.3}, 50%={v_50:.3}, 100%={v_100:.3} mm³");
}

fn check_stock_mesh(vertices: &[f32], uniforms: &VoxelUniforms) -> f64 {
    use std::collections::BTreeMap;

    assert!(!vertices.is_empty(), "stock mesh has no exterior surface");
    assert_eq!(vertices.len() % 27, 0);
    let mut edges = BTreeMap::<_, (usize, i32)>::new();
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    let mut six_times_volume = 0.0;
    for triangle in vertices.chunks_exact(27) {
        let points: [[f32; 3]; 3] =
            std::array::from_fn(|i| triangle[i * 9..i * 9 + 3].try_into().unwrap());
        for point in points {
            for i in 0..3 {
                low[i] = low[i].min(point[i]);
                high[i] = high[i].max(point[i]);
            }
        }
        let [a, b, c] = points.map(|p| nalgebra::Vector3::from(p.map(f64::from)));
        assert!((b - a).cross(&(c - a)).norm_squared() > 0.0);
        six_times_volume += a.dot(&b.cross(&c));
        let keys = points.map(|p| p.map(|x| (x * 1e5).round() as i32));
        for (a, b) in [(keys[0], keys[1]), (keys[1], keys[2]), (keys[2], keys[0])] {
            let (edge, orientation) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            let (count, direction) = edges.entry(edge).or_default();
            *count += 1;
            *direction += orientation;
        }
    }
    assert!(
        edges.values().all(|pair| *pair == (2, 0)),
        "mesh has an open or inverted edge"
    );
    for i in 0..3 {
        assert!((low[i] - uniforms.stock_min[i]).abs() < 1e-5);
        assert!((high[i] - uniforms.stock_max[i]).abs() < 1e-5);
    }
    assert!(six_times_volume > 0.0, "stock faces point inward");
    six_times_volume / 6.0
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_cylinder_stock_reset_restores_exact_cpu_mask() {
    let instance = wgpu::Instance::default();
    let adapter =
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    let mut volume = VoxelVolume::new(
        &device,
        [16, 16, 16],
        &layout,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let grid = openmill_core::stock_grid::GridSpec::new([-1.0; 3], [1.0; 3], [16; 3]).unwrap();
    let stock =
        openmill_core::stock_grid::InitialStockGrid::from_cylinder(grid, [0., 0.], 0.75, -1., 1.)
            .unwrap();
    volume.set_initial_cells(stock.base_cells()).unwrap();
    volume.reset(&queue);
    let read = || {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 16 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &volume.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(16),
                },
            },
            wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 16,
            },
        );
        queue.submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let bytes = buffer.slice(..).get_mapped_range();
        let mut cells = Vec::new();
        for z in 0..16 {
            for y in 0..16 {
                for x in 0..16 {
                    let offset = (z * 16 + y) * 256 + x * 4;
                    cells.push(u32::from_le_bytes(
                        bytes[offset..offset + 4].try_into().unwrap(),
                    ));
                }
            }
        }
        cells
    };
    assert_eq!(read(), stock.cells());
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &volume.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &vec![0; 16 * 16 * 16 * 4],
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(16 * 4),
            rows_per_image: Some(16),
        },
        wgpu::Extent3d {
            width: 16,
            height: 16,
            depth_or_array_layers: 16,
        },
    );
    volume.reset(&queue);
    assert_eq!(read(), stock.cells());
}
#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_imported_model_stock_carves_and_resets_to_exact_solid_mask() {
    use openmill_core::stock_grid::{GridSpec, InitialStockGrid, ValidatedSolid};

    let instance = wgpu::Instance::default();
    let adapter =
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    let mut volume = VoxelVolume::new(&device, [16; 3], &layout, wgpu::TextureFormat::Rgba8Unorm);
    let model = openmill_core::import_stl_reader(&mut std::io::Cursor::new(include_bytes!(
        "../../openmill-core/tests/fixtures/box_mm.stl"
    )))
    .unwrap();
    let solid = ValidatedSolid::from_mesh(&model.mesh).unwrap();
    // CPU grid centres coincide with the world coordinates sampled by the GPU.
    let grid = GridSpec::new([-5., -5., -5.], [15., 25., 10.], [16; 3]).unwrap();
    let stock = InitialStockGrid::from_solid(&solid, grid).unwrap();
    assert!(stock.cells().iter().any(|v| *v == 0));
    assert!(stock.cells().iter().any(|v| *v == 1));
    volume.set_initial_cells(stock.base_cells()).unwrap();
    volume.reset(&queue);
    let read = || {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 16 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &volume.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(16),
                },
            },
            wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 16,
            },
        );
        queue.submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let bytes = buffer.slice(..).get_mapped_range();
        (0..16)
            .flat_map(|z| {
                (0..16).flat_map(move |y| (0..16).map(move |x| (z * 16 + y) * 256 + x * 4))
            })
            .map(|offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(read(), stock.cells());
    let bind = volume.bind(&device, true);
    let motion = TestMotion {
        start: [2., 10., 0.],
        end: [8., 10., 0.],
        axis: [0., 0., 1.],
    };
    let uniforms = VoxelUniforms {
        stock_min: [-5., -5., -5., 0.],
        stock_max: [15., 25., 10., 0.],
        tool_start: [2., 10., 0., 0.],
        tool_end: [8., 10., 0., 0.],
        tool_axis_start: [0., 0., 1., 0.],
        tool_axis_end: [0., 0., 1., 0.],
        tool_params: [2., 9., 2., 0.],
        op_info: [0., 0., 0., 0.],
        dispatch_origin: [0; 4],
        sdf_min: [0.; 4],
        sdf_max: [0.; 4],
        form_knots: [[0.0; 4]; 8],
    };
    queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&volume.compute_pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(4, 4, 4);
    }
    queue.submit(Some(encoder.finish()));
    let carved = read();
    let shape = ToolShape::FlatEnd {
        diameter: 4.,
        flute_length: 9.,
    };
    let mut removed = 0;
    let mut retained = 0;
    for z in 0..16 {
        for y in 0..16 {
            for x in 0..16 {
                let idx = (z * 16 + y) * 16 + x;
                if stock.cells()[idx] != 0 {
                    assert_eq!(carved[idx], 1, "sweeping through air must not generate a cut tag");
                    continue;
                }
                let point = nalgebra::Vector3::new(
                    -5. + (x as f64 + 0.5) * 1.25,
                    -5. + (y as f64 + 0.5) * 1.875,
                    -5. + (z as f64 + 0.5) * 0.9375,
                );
                let (expected, boundary) = reference_sweep(&shape, &motion, point);
                if boundary {
                    continue;
                }
                assert_eq!(carved[idx] >= 2, expected, "cell {x},{y},{z}");
                if expected {
                    removed += 1;
                } else {
                    retained += 1;
                }
            }
        }
    }
    assert!(removed > 0 && retained > 0);
    volume.reset(&queue);
    assert_eq!(read(), stock.cells());
}
#[derive(Clone, Copy, Debug)]
struct TestMotion {
    start: [f32; 3],
    end: [f32; 3],
    axis: [f32; 3],
}
fn validate_profiles(motions: &[TestMotion]) {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required");
    println!("GPU adapter: {:?}", adapter.get_info());
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let viewport_layout = shader_test_viewport_layout(&device);
    let volume = VoxelVolume::new(
        &device,
        [16, 16, 16],
        &viewport_layout,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    // A negative target SDF must not prevent material removal.
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &volume.sdf_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::bytes_of(&-10.0_f32),
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let bind = volume.bind(&device, true);
    let shapes = test_stock_profiles();
    for shape in &shapes {
        for motion in motions {
            volume.reset(&queue);
            let mut uniforms = VoxelUniforms {
                stock_min: [-4., -4., -1., 0.],
                stock_max: [4., 4., 7., 0.],
                tool_start: [motion.start[0], motion.start[1], motion.start[2], 0.],
                tool_end: [motion.end[0], motion.end[1], motion.end[2], 0.],
                tool_axis_start: [motion.axis[0], motion.axis[1], motion.axis[2], 0.],
                tool_axis_end: [motion.axis[0], motion.axis[1], motion.axis[2], 0.],
                tool_params: [0.; 4],
                op_info: [0.; 4],
                dispatch_origin: [0; 4],
                sdf_min: [0.; 4],
                sdf_max: [0.; 4],
                form_knots: [[0.0; 4]; 8],
            };
            uniforms.set_cutter(shape, 0);
            let [sx, sy, sz] = uniforms.swept_region(volume.resolution).unwrap();
            queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 256 * 16 * 16,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(&volume.compute_pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(sx.div_ceil(4), sy.div_ceil(4), sz.div_ceil(4));
            }
            encoder.copy_texture_to_buffer(
                wgpu::ImageCopyTexture {
                    texture: &volume.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::ImageCopyBuffer {
                    buffer: &buffer,
                    layout: wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(16),
                    },
                },
                wgpu::Extent3d {
                    width: 16,
                    height: 16,
                    depth_or_array_layers: 16,
                },
            );
            queue.submit(Some(encoder.finish()));
            let (tx, rx) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            device.poll(wgpu::Maintain::Wait);
            rx.recv().unwrap().unwrap();
            let data = buffer.slice(..).get_mapped_range();
            for z in 0..16 {
                for y in 0..16 {
                    for x in 0..16 {
                        let point = nalgebra::Vector3::new(
                            -4. + (x as f64 + 0.5) * 0.5,
                            -4. + (y as f64 + 0.5) * 0.5,
                            -1. + (z as f64 + 0.5) * 0.5,
                        );
                        let (expected, near_boundary) = reference_sweep(shape, motion, point);
                        if near_boundary {
                            continue;
                        }
                        let offset = (z * 16 + y) * 256 + x * 4;
                        let actual =
                            u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) >= 2;
                        assert_eq!(
                            actual, expected,
                            "{shape:?}: cell {x},{y},{z}; motion={motion:?}"
                        );
                    }
                }
            }
        }
    }
}

fn test_stock_profiles() -> [ToolShape; 13] {
    [
        ToolShape::Lollipop { diameter: 5., neck_diameter: 2., flute_length: 6. },
        ToolShape::Dovetail { diameter: 6., width: 2., angle: 35., flute_length: 6. },
        ToolShape::TaperedMill { tip_diameter: 1., taper_angle: 12., flute_length: 6. },
        ToolShape::DiamondDrag {
            included_angle_deg: 90.,
            tip_radius_mm: 0.1,
            spring_preload_mm: 2.0,
            flute_length: 4.0,
        },
        ToolShape::FormTool {
            name: "OgeeTest".into(),
            profile: vec![(0.0, 0.5), (1.5, 2.2), (3.0, 1.4), (5.0, 3.0)],
            flute_length: 5.0,
        },
        ToolShape::FlatEnd {
            diameter: 6.,
            flute_length: 6.,
        },
        ToolShape::BallEnd {
            diameter: 6.,
            flute_length: 6.,
        },
        ToolShape::ChamferMill {
            tip_diameter: 0.,
            diameter: 6.,
            taper_angle: 90.,
            flute_length: 6.,
        },
        ToolShape::BullNose {
            diameter: 6.,
            corner_radius: 1.,
            flute_length: 6.,
        },
        ToolShape::TaperedBallNose {
            tip_radius: 1.,
            side_angle_deg: 15.,
            flute_length: 6.,
        },
        ToolShape::Drill {
            diameter: 6.,
            point_angle: 118.,
            flute_length: 6.,
        },
        ToolShape::Drill {
            diameter: 6.,
            point_angle: 180.,
            flute_length: 6.,
        },
        ToolShape::Drill {
            diameter: 6.,
            point_angle: 90.,
            flute_length: 0.4,
        },
    ]
}

fn reference_radius(shape: &openmill_core::ToolShape, h: f64) -> f64 {
    match *shape {
        ToolShape::Lollipop { diameter, neck_diameter, .. } => {
            let r = (h * (diameter - h)).max(0.).sqrt();
            if 2. * h <= diameter { r } else { r.max(neck_diameter / 2.) }
        }
        ToolShape::Dovetail { diameter, width, angle, .. } => {
            diameter / 2. - angle.to_radians().tan() * h.min(width)
        }
        openmill_core::ToolShape::Drill {
            diameter,
            point_angle,
            ..
        } if point_angle < 180. => (h * (point_angle.to_radians() * 0.5).tan()).min(diameter * 0.5),
        _ => shape.cutter_radius_at(h),
    }
}

// Independent f64 minimisation of the axial cutter profile. The GPU uses
// analytic piecewise quadratics for flat, V and ball cutters. Compare every
// grid point away from the f32 boundary, including the endpoint footprints.
fn reference_sweep(
    shape: &openmill_core::ToolShape,
    motion: &TestMotion,
    point: nalgebra::Vector3<f64>,
) -> (bool, bool) {
    let start = nalgebra::Vector3::from(motion.start).cast::<f64>();
    let velocity = nalgebra::Vector3::from(motion.end).cast::<f64>() - start;
    let axis = nalgebra::Vector3::from(motion.axis)
        .cast::<f64>()
        .normalize();
    let delta = point - start;
    let height = delta.dot(&axis);
    let hv = velocity.dot(&axis);
    let length = shape.flute_length();
    let (mut low, mut high) = (0_f64, 1_f64);
    if hv.abs() < 1e-12 {
        if height < 0. || height > length {
            return (false, false);
        }
    } else {
        let a = height / hv;
        let b = (height - length) / hv;
        low = low.max(a.min(b));
        high = high.min(a.max(b));
    }
    if low > high {
        return (false, false);
    }
    let gap = |time: f64| {
        let d = delta - velocity * time;
        let h = d.dot(&axis);
        (d - axis * h).norm() - reference_radius(shape, h.clamp(0., length))
    };
    // Undercuts can give separate local minima on the head and neck.
    let transition = match *shape {
        ToolShape::Lollipop { diameter, neck_diameter, .. } => {
            Some((diameter + (diameter * diameter - neck_diameter * neck_diameter).sqrt()) / 2.)
        }
        ToolShape::Dovetail { width, .. } => Some(width),
        _ => None,
    };
    let minimize = |mut low: f64, mut high: f64| {
        let endpoints = gap(low).min(gap(high));
        for _ in 0..70 {
            let a = (2. * low + high) / 3.;
            let b = (low + 2. * high) / 3.;
            if gap(a) < gap(b) { high = b; } else { low = a; }
        }
        endpoints.min(gap((low + high) * 0.5))
    };
    let split = transition.filter(|_| hv.abs() > 1e-12).map(|h| (height - h) / hv);
    let minimum = match split {
        Some(t) if low < t && t < high => minimize(low, t).min(minimize(t, high)),
        _ => minimize(low, high),
    };
    (minimum < 0., minimum.abs() < 2e-4)
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_variable_axis_sweeps_match_cpu_profiles() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    let viewport_layout = shader_test_viewport_layout(&device);
    let volume = VoxelVolume::new(
        &device,
        [16, 16, 16],
        &viewport_layout,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let bind = volume.bind(&device, true);
    let shapes = test_stock_profiles();

    let start = [-1.0_f64, -0.5, 0.0];
    let end = [1.0_f64, 0.5, 0.5];
    let axis_start = [0.0_f64, 0.0, 1.0];
    let axis_end = [0.0_f64, 0.6, 0.8];

    let cpu_var_sweep = |shape: &ToolShape, pt: nalgebra::Vector3<f64>| -> (bool, bool) {
        let len = shape.flute_length();
        let eval_t = |t: f64| -> f64 {
            let tip = nalgebra::Vector3::from(start) * (1.0 - t) + nalgebra::Vector3::from(end) * t;
            let axis = (nalgebra::Vector3::from(axis_start) * (1.0 - t)
                + nalgebra::Vector3::from(axis_end) * t)
                .normalize();
            let d = pt - tip;
            let h = d.dot(&axis);
            let r = (d - axis * h).norm();
            if h < 0.0 {
                let re = (r - reference_radius(shape, 0.0)).max(0.0);
                re.hypot(-h)
            } else if h > len {
                let re = (r - reference_radius(shape, len)).max(0.0);
                re.hypot(h - len)
            } else {
                r - reference_radius(shape, h)
            }
        };
        let n = 256usize;
        let mut best_t = 0.0;
        let mut min_g = f64::INFINITY;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let g = eval_t(t);
            if g < min_g {
                min_g = g;
                best_t = t;
            }
        }
        let dt = 1.0 / n as f64;
        let mut lo = (best_t - dt).max(0.0);
        let mut hi = (best_t + dt).min(1.0);
        for _ in 0..40 {
            let a = (2.0 * lo + hi) / 3.0;
            let b = (lo + 2.0 * hi) / 3.0;
            if eval_t(a) < eval_t(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        let g = eval_t((lo + hi) * 0.5).min(min_g);
        (g < 0.0, g.abs() < 5e-3)
    };

    for shape in &shapes {
        volume.reset(&queue);
        let mut uniforms = VoxelUniforms {
            stock_min: [-4., -4., -1., 0.],
            stock_max: [4., 4., 7., 0.],
            tool_start: [start[0] as f32, start[1] as f32, start[2] as f32, 0.],
            tool_end: [end[0] as f32, end[1] as f32, end[2] as f32, 0.],
            tool_axis_start: [
                axis_start[0] as f32,
                axis_start[1] as f32,
                axis_start[2] as f32,
                0.,
            ],
            tool_axis_end: [
                axis_end[0] as f32,
                axis_end[1] as f32,
                axis_end[2] as f32,
                0.,
            ],
            tool_params: [0.; 4],
            op_info: [0.; 4],
            dispatch_origin: [0; 4],
            sdf_min: [0.; 4],
            sdf_max: [0.; 4],
            form_knots: [[0.0; 4]; 8],
        };
        uniforms.set_cutter(shape, 0);
        let [sx, sy, sz] = uniforms.swept_region(volume.resolution).unwrap();
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 16 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&volume.compute_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(sx.div_ceil(4), sy.div_ceil(4), sz.div_ceil(4));
        }
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &volume.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(16),
                },
            },
            wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 16,
            },
        );
        queue.submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().unwrap();
        let data = buffer.slice(..).get_mapped_range();
        for z in 0..16 {
            for y in 0..16 {
                for x in 0..16 {
                    let pt = nalgebra::Vector3::new(
                        -4. + (x as f64 + 0.5) * 0.5,
                        -4. + (y as f64 + 0.5) * 0.5,
                        -1. + (z as f64 + 0.5) * 0.5,
                    );
                    let (expected, near) = cpu_var_sweep(shape, pt);
                    if near {
                        continue;
                    }
                    let offset = (z * 16 + y) * 256 + x * 4;
                    let actual =
                        u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) >= 2;
                    assert_eq!(actual, expected, "{shape:?}: cell {x},{y},{z}");
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_viewport_shaders_and_pipelines_validate() {
    let instance = wgpu::Instance::default();
    let adapter =
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    let (device, _queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).unwrap();
    device.on_uncaptured_error(Box::new(|err| {
        panic!("wgpu uncaptured error during viewport shader validation: {err}");
    }));
    crate::viewport::validate_viewport_shaders(&device);
    device.poll(wgpu::Maintain::Wait);
}

/// Read back all raw voxel tags from the 3D texture.
/// In `voxel.rs`, `0` = untouched solid material, `1` = initial air, `2 + op_id` = carved by op `op_id`.
fn read_voxel_tags(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    volume: &VoxelVolume,
) -> Vec<u32> {
    let [nx, ny, nz] = volume.resolution;
    assert_eq!(nx % 64, 0, "nx must be a multiple of 64 for 256-byte row alignment");
    let bpr = nx * 4;
    let total_bytes = (bpr * ny * nz) as u64;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("voxel_count_readback"),
        size: total_bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::ImageCopyTexture {
            texture: &volume.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::ImageCopyBuffer {
            buffer: &buffer,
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
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::Maintain::Wait);
    rx.recv().unwrap().unwrap();
    let data = buffer.slice(..).get_mapped_range();
    data.chunks_exact(4)
        .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
        .collect()
}

/// Return `(removed_voxels, op0_voxels, op1_voxels, total_voxels)` from a voxel tag snapshot.
fn summarize_voxel_tags(tags: &[u32]) -> (usize, usize, usize, usize) {
    let mut removed = 0usize;
    let mut op0 = 0usize;
    let mut op1 = 0usize;
    for &val in tags {
        if val >= 2 {
            removed += 1;
            if val == 2 {
                op0 += 1;
            } else if val == 3 {
                op1 += 1;
            }
        }
    }
    (removed, op0, op1, tags.len())
}

/// Count voxels that were carved in `prev` (`>= 2`) but reverted back to untouched solid (`0`) in `next`.
fn count_reverted_voxels(prev: &[u32], next: &[u32]) -> usize {
    assert_eq!(prev.len(), next.len());
    prev.iter()
        .zip(next.iter())
        .filter(|&(&a, &b)| a >= 2 && b == 0)
        .count()
}

#[allow(clippy::too_many_arguments)]
fn carve_toolpath_slice_cumulative(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    volume: &VoxelVolume,
    bind: &wgpu::BindGroup,
    stock_min: [f32; 3],
    stock_max: [f32; 3],
    tp: &openmill_core::Toolpath,
    start_idx: usize,
    end_idx: usize,
    tool: &openmill_core::Tool,
    op_id: u32,
) -> usize {
    let end = end_idx.min(tp.points.len());
    let start = start_idx.min(end);
    let mut carved = 0usize;
    for w in tp.points[start..end].windows(2) {
        if !w[1].move_type.is_cutting() {
            continue;
        }
        let s = w[0].position;
        let e = w[1].position;
        let ax = w[0].orientation.into_inner();
        let ae = w[1].orientation.into_inner();
        let mut u = VoxelUniforms {
            stock_min: [stock_min[0], stock_min[1], stock_min[2], 0.0],
            stock_max: [stock_max[0], stock_max[1], stock_max[2], 0.0],
            tool_start: [s.x as f32, s.y as f32, s.z as f32, 0.0],
            tool_end: [e.x as f32, e.y as f32, e.z as f32, 0.0],
            tool_axis_start: [ax.x as f32, ax.y as f32, ax.z as f32, 0.0],
            tool_axis_end: [ae.x as f32, ae.y as f32, ae.z as f32, 0.0],
            tool_params: [0.0; 4],
            op_info: [0.0; 4],
            dispatch_origin: [0; 4],
            sdf_min: [0.0; 4],
            sdf_max: [0.0; 4],
            form_knots: [[0.0; 4]; 8],
        };
        u.set_cutter(&tool.shape, op_id);
        let Some([sx, sy, sz]) = u.swept_region(volume.resolution) else {
            continue;
        };
        if sx == 0 || sy == 0 || sz == 0 {
            continue;
        }
        queue.write_buffer(&volume.uniform_buffer, 0, bytemuck::bytes_of(&u));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&volume.compute_pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.dispatch_workgroups(sx.div_ceil(4), sy.div_ceil(4), sz.div_ceil(4));
        }
        queue.submit(Some(encoder.finish()));
        carved += 1;
    }
    carved
}

fn toolpath_metrics_summary(tp: &openmill_core::Toolpath) -> (usize, usize, f64, f64) {
    let mut retracts = 0usize;
    let mut cut_moves = 0usize;
    let mut rapid_mm = 0.0_f64;
    let mut cut_mm = 0.0_f64;
    for w in tp.points.windows(2) {
        let d = (w[1].position - w[0].position).norm();
        if w[1].move_type == openmill_core::MoveType::Rapid {
            rapid_mm += d;
            if w[0].move_type.is_cutting() {
                retracts += 1;
            }
        } else {
            cut_mm += d;
            cut_moves += 1;
        }
    }
    (retracts, cut_moves, rapid_mm, cut_mm)
}

#[test]
#[ignore = "requires a GPU adapter; explicit hardware validation"]
fn gpu_cumulative_roughing_then_finishing_and_curved_relief_audit() {
    use openmill_core::{
        curved_substrate_uv_patch, drape_heightfield_onto_curved_surface, map_toolpath_uv,
        tool_tip_z_on_heightfield, CurvedSubstrateKind, Heightfield, ReliefFinishing,
        ReliefFinishingParams, ReliefRoughing, ReliefRoughingParams, ReliefRoughingPattern,
        Tool, ToolpathStrategy, UvMapParams, WorkpieceModel,
    };
    use openmill_core::kinematics::default_machines::default_trunnion_config;
    use openmill_core::surface::contact::BottomProfile;

    let mut z = vec![0.0_f64; 61 * 31];
    for r in 0..31 {
        let y = r as f64;
        for c in 0..61 {
            let x = c as f64;
            let h1 = (6.0 - (x - 18.0).hypot(y - 15.0) * 0.5).max(0.0);
            let h2 = (5.0 - (x - 42.0).hypot(y - 15.0) * 0.45).max(0.0);
            z[r * 61 + c] = h1.max(h2);
        }
    }
    let hf = Heightfield {
        cols: 61,
        rows: 31,
        origin: [0.0, 0.0],
        pixel_size_mm: 1.0,
        z,
    };
    let substrate = CurvedSubstrateKind::ArchX { radius_mm: 70.0 };
    let curved_hf = drape_heightfield_onto_curved_surface(&hf, substrate).unwrap();
    let mesh = curved_hf.to_tri_mesh(-2.0).unwrap();
    let model = WorkpieceModel::with_uniform_stock(mesh, 1.0);
    let machine = default_trunnion_config();
    let rough_tool = Tool::flat_end(1, "6mm Flat", 6.0, 30.0);
    let finish_tool = Tool::ball_end(2, "2mm Ball", 2.0, 30.0);

    let rough_tp = ReliefRoughing {
        heightfield: curved_hf.clone(),
        boundary: None,
    }
    .generate(
        &model,
        &rough_tool,
        &machine,
        &ReliefRoughingParams {
            step_over: 2.5,
            step_down: 2.5,
            stock_to_leave: 0.5,
            pattern: ReliefRoughingPattern::ZLevelOffset,
            ramp_length_mm: 6.0,
            sample_step_mm: 1.0,
            ..Default::default()
        },
    )
    .unwrap();

    let finish_tp = ReliefFinishing {
        heightfield: curved_hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &finish_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 1.5,
            sample_step_mm: 1.0,
            stock_to_leave: 0.0,
            ..Default::default()
        },
    )
    .unwrap();

    // Verify zero gouges on curved relief
    let prof_r = BottomProfile::from_tool(&rough_tool).unwrap();
    for pt in &rough_tp[0].points {
        if pt.move_type == openmill_core::MoveType::Linear {
            let min_z = tool_tip_z_on_heightfield(&curved_hf, prof_r, pt.position.x, pt.position.y, 0.5).unwrap();
            assert!(pt.position.z >= min_z - 1e-6);
        }
    }

    // Also verify UV patch mapping works cleanly on the curved substrate
    let patch = curved_substrate_uv_patch(&hf, substrate, 16, 8).unwrap();
    let (_mapped_uv, rep) = map_toolpath_uv(
        &finish_tp[0],
        &patch,
        &UvMapParams {
            xy_origin: [0.0, 0.0],
            xy_size: [60.0, 30.0],
            align_to_normal: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep.out_of_chart_points, 0);

    // Cumulative GPU voxel test WITHOUT resetting between Op 1 and Op 2!
    let adapter = block_on(wgpu::Instance::default().request_adapter(&Default::default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&Default::default(), None)).unwrap();
    let volume = VoxelVolume::new(
        &device,
        [64, 32, 32],
        &shader_test_viewport_layout(&device),
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let bind = volume.bind(&device, true);
    let (_, z_max) = curved_hf.z_range();
    let stock_min = [0.0_f32, 0.0, -2.0];
    let stock_max = [60.0_f32, 30.0, (z_max + 2.0) as f32];
    volume.reset(&queue);
    let tags_blank = read_voxel_tags(&device, &queue, &volume);
    let (v_blank, _, _, _) = summarize_voxel_tags(&tags_blank);

    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, stock_min, stock_max, &rough_tp[0], 0, rough_tp[0].points.len(), &rough_tool, 0);
    let tags_rough = read_voxel_tags(&device, &queue, &volume);
    let (v_rough, r_op0, r_op1, _) = summarize_voxel_tags(&tags_rough);

    // NO volume.reset here — Op 2 carves straight on top of Op 1 (Aspire-style)!
    let fin_len = finish_tp[0].points.len();
    let fin_mid = fin_len / 2;
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, stock_min, stock_max, &finish_tp[0], 0, fin_mid, &finish_tool, 1);
    let tags_mid = read_voxel_tags(&device, &queue, &volume);
    let (v_mid, m_op0, m_op1, _) = summarize_voxel_tags(&tags_mid);

    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, stock_min, stock_max, &finish_tp[0], fin_mid.saturating_sub(1), fin_len, &finish_tool, 1);
    let tags_finish = read_voxel_tags(&device, &queue, &volume);
    let (v_finish, _, _, _) = summarize_voxel_tags(&tags_finish);

    assert_eq!(v_blank, 0);
    assert!(v_rough > 0 && r_op0 == v_rough && r_op1 == 0);
    assert!(v_mid > v_rough, "50% finishing must add removal over roughing: {v_mid} vs {v_rough}");
    assert_eq!(count_reverted_voxels(&tags_rough, &tags_mid), 0, "roughing voxels must not revert during 50% finishing");
    assert!(m_op0 > 0 && m_op1 > 0, "at 50% finishing both op0 ({m_op0}) and op1 ({m_op1}) tags must coexist!");
    assert!(v_finish >= v_mid && v_finish > v_rough);
    assert_eq!(count_reverted_voxels(&tags_rough, &tags_finish), 0, "roughing voxels must not revert during 100% finishing");
    assert_eq!(count_reverted_voxels(&tags_mid, &tags_finish), 0, "mid-finishing voxels must not revert during 100% finishing");
}

#[test]
#[ignore = "requires OPENMILL_AUDIT_STL env var and a GPU adapter"]
fn audit_external_stl_relief_planar_and_curved() {
    use openmill_core::{
        curved_substrate_uv_patch, drape_heightfield_onto_curved_surface, import_stl,
        map_toolpath_uv, tool_tip_z_on_heightfield, CurvedSubstrateKind, Heightfield,
        ReliefFinishing, ReliefFinishingParams, ReliefRoughing, ReliefRoughingParams,
        ReliefRoughingPattern, Tool, ToolpathStrategy, UvMapParams,
    };
    use openmill_core::kinematics::default_machines::default_trunnion_config;
    use openmill_core::surface::contact::BottomProfile;
    use std::time::Instant;

    let stl_path = std::env::var("OPENMILL_AUDIT_STL")
        .expect("Set OPENMILL_AUDIT_STL to the STL model path to run this audit");
    let t0 = Instant::now();
    let model = import_stl(std::path::Path::new(&stl_path)).expect("import STL");
    let import_ms = t0.elapsed().as_millis();
    let ext = model.aabb.maxs - model.aabb.mins;
    println!(
        "STL IMPORT: {} ms | tris={} | verts={} | dims={:.2}x{:.2}x{:.2} mm",
        import_ms,
        model.mesh.indices().len(),
        model.mesh.vertices().len(),
        ext.x,
        ext.y,
        ext.z
    );

    let t_hf = Instant::now();
    let hf = Heightfield::from_model_top(&model, 1.0).expect("rasterize heightfield");
    let hf_ms = t_hf.elapsed().as_millis();
    let (zmin, zmax) = hf.z_range();
    println!(
        "HEIGHTFIELD (1.0 mm): {} ms | {}x{} = {} cells | z=[{:.2}, {:.2}] mm",
        hf_ms,
        hf.cols,
        hf.rows,
        hf.cols * hf.rows,
        zmin,
        zmax
    );

    let machine = default_trunnion_config();
    let rough_tool = Tool::flat_end(1, "6mm Flat", 6.0, 30.0);
    let finish_tool = Tool::ball_end(2, "2mm Ball", 2.0, 30.0);
    let prof_r = BottomProfile::from_tool(&rough_tool).unwrap();
    let prof_f = BottomProfile::from_tool(&finish_tool).unwrap();

    // 1. A/B/C comparison on PLANAR relief
    println!("--- PLANAR ROUGHING BENCHMARK (6mm Flat, step_over=2.5, step_down=2.5, stock=0.5) ---");
    let mut best_planar_rough = None;
    for pattern in [
        ReliefRoughingPattern::LegacyRaster,
        ReliefRoughingPattern::SmartRaster,
        ReliefRoughingPattern::ZLevelOffset,
    ] {
        let t = Instant::now();
        let tp = ReliefRoughing {
            heightfield: hf.clone(),
            boundary: None,
        }
        .generate(
            &model,
            &rough_tool,
            &machine,
            &ReliefRoughingParams {
                step_over: 2.5,
                step_down: 2.5,
                stock_to_leave: 0.5,
                pattern,
                ramp_length_mm: 8.0,
                sample_step_mm: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        let ms = t.elapsed().as_millis();
        let mut gouges = 0usize;
        for pt in &tp[0].points {
            if pt.move_type == openmill_core::MoveType::Linear {
                let min_z = tool_tip_z_on_heightfield(&hf, prof_r, pt.position.x, pt.position.y, 0.5).unwrap();
                if pt.position.z < min_z - 1e-5 {
                    gouges += 1;
                }
            }
        }
        let (retracts, cut_moves, rapid_mm, cut_mm) = toolpath_metrics_summary(&tp[0]);
        println!(
            "  {pattern:?}: gen={ms} ms | pts={} | retracts={retracts} | cut_moves={cut_moves} | rapid={rapid_mm:.1} mm | cut={cut_mm:.1} mm | gouges={gouges}",
            tp[0].points.len()
        );
        assert_eq!(gouges, 0, "{pattern:?} planar gouged!");
        if pattern == ReliefRoughingPattern::ZLevelOffset {
            best_planar_rough = Some(tp[0].clone());
        }
    }
    let planar_rough = best_planar_rough.unwrap();

    // Planar finishing (2mm ball)
    let tf = Instant::now();
    let planar_finish = ReliefFinishing {
        heightfield: hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &finish_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 1.5,
            sample_step_mm: 1.0,
            stock_to_leave: 0.0,
            ..Default::default()
        },
    )
    .unwrap();
    let fin_ms = tf.elapsed().as_millis();
    let mut fin_gouges = 0usize;
    for pt in &planar_finish[0].points {
        if pt.move_type == openmill_core::MoveType::Linear {
            let min_z = tool_tip_z_on_heightfield(&hf, prof_f, pt.position.x, pt.position.y, 0.0).unwrap();
            if pt.position.z < min_z - 1e-5 {
                fin_gouges += 1;
            }
        }
    }
    let (fr, fcm, frap, fcut) = toolpath_metrics_summary(&planar_finish[0]);
    println!(
        "PLANAR FINISHING (2mm Ball, step=1.5): gen={fin_ms} ms | pts={} | retracts={fr} | cut_moves={fcm} | rapid={frap:.1} mm | cut={fcut:.1} mm | gouges={fin_gouges}",
        planar_finish[0].points.len()
    );
    assert_eq!(fin_gouges, 0, "planar finishing gouged!");

    // 2. Drape relief onto CURVED arch material (R=350 mm across ~408 mm width -> ~66 mm crown rise!)
    let substrate = CurvedSubstrateKind::ArchX { radius_mm: 350.0 };
    let (hmin, hmax) = hf.bounds_xy();
    let rise = substrate
        .crown_rise_mm((hmax[0] - hmin[0]) * 0.5, (hmax[1] - hmin[1]) * 0.5)
        .unwrap();
    let curved_hf = drape_heightfield_onto_curved_surface(&hf, substrate).unwrap();
    let (czmin, czmax) = curved_hf.z_range();
    println!(
        "CURVED SUBSTRATE (ArchX R=350 mm): crown_rise={rise:.2} mm | z=[{czmin:.2}, {czmax:.2}] mm"
    );

    let t_cr = Instant::now();
    let curved_rough = ReliefRoughing {
        heightfield: curved_hf.clone(),
        boundary: None,
    }
    .generate(
        &model,
        &rough_tool,
        &machine,
        &ReliefRoughingParams {
            step_over: 4.0,
            step_down: 5.0,
            stock_to_leave: 0.5,
            pattern: ReliefRoughingPattern::ZLevelOffset,
            ramp_length_mm: 10.0,
            sample_step_mm: 2.0,
            ..Default::default()
        },
    )
    .unwrap();
    let cr_ms = t_cr.elapsed().as_millis();
    let mut cr_gouges = 0usize;
    for pt in &curved_rough[0].points {
        if pt.move_type == openmill_core::MoveType::Linear {
            let min_z = tool_tip_z_on_heightfield(&curved_hf, prof_r, pt.position.x, pt.position.y, 0.5).unwrap();
            if pt.position.z < min_z - 1e-5 {
                cr_gouges += 1;
            }
        }
    }
    let (crr, crcm, crrap, crcut) = toolpath_metrics_summary(&curved_rough[0]);
    println!(
        "CURVED ROUGHING (ZLevelOffset, 6mm Flat, step=4/5): gen={cr_ms} ms | pts={} | retracts={crr} | cut_moves={crcm} | rapid={crrap:.1} mm | cut={crcut:.1} mm | gouges={cr_gouges}",
        curved_rough[0].points.len()
    );
    assert_eq!(cr_gouges, 0, "curved roughing gouged!");

    let t_cf = Instant::now();
    let curved_finish = ReliefFinishing {
        heightfield: curved_hf.clone(),
        boundary: None,
        previous_tool: None,
    }
    .generate(
        &model,
        &finish_tool,
        &machine,
        &ReliefFinishingParams {
            step_over: 2.0,
            sample_step_mm: 1.5,
            stock_to_leave: 0.0,
            ..Default::default()
        },
    )
    .unwrap();
    let cf_ms = t_cf.elapsed().as_millis();
    let mut cf_gouges = 0usize;
    for pt in &curved_finish[0].points {
        if pt.move_type == openmill_core::MoveType::Linear {
            let min_z = tool_tip_z_on_heightfield(&curved_hf, prof_f, pt.position.x, pt.position.y, 0.0).unwrap();
            if pt.position.z < min_z - 1e-5 {
                cf_gouges += 1;
            }
        }
    }
    let (cfr, cfcm, cfrap, cfcut) = toolpath_metrics_summary(&curved_finish[0]);
    println!(
        "CURVED FINISHING 3-AXIS (2mm Ball, step=2.0): gen={cf_ms} ms | pts={} | retracts={cfr} | cut_moves={cfcm} | rapid={cfrap:.1} mm | cut={cfcut:.1} mm | gouges={cf_gouges}",
        curved_finish[0].points.len()
    );
    assert_eq!(cf_gouges, 0, "curved finishing gouged!");

    // 3. 5-Axis Surface-Normal UV mapping onto the curved substrate patch
    let patch = curved_substrate_uv_patch(&hf, substrate, 32, 16).unwrap();
    let (mapped_5ax, uv_rep) = map_toolpath_uv(
        &planar_finish[0],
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
    let max_tilt_deg = mapped_5ax
        .points
        .iter()
        .map(|p| p.orientation.into_inner().z.clamp(-1.0, 1.0).acos().to_degrees())
        .fold(0.0_f64, f64::max);
    println!(
        "CURVED 5-AXIS UV MAP: pts={} | out_of_chart={} | stretch={:.3}x | anisotropy={:.3}x | max_tilt={:.2} deg",
        mapped_5ax.points.len(),
        uv_rep.out_of_chart_points,
        uv_rep.max_stretch,
        uv_rep.max_anisotropy,
        max_tilt_deg
    );
    assert_eq!(uv_rep.out_of_chart_points, 0);

    // 4. NC export verification (GRBL & LinuxCNC)
    let grbl_nc = openmill_post::get_post("GRBL")
        .process_toolpath(&curved_rough[0], &machine)
        .unwrap();
    let lnx_nc = openmill_post::get_post("LinuxCNC")
        .process_toolpath(&curved_rough[0], &machine)
        .unwrap();
    println!(
        "NC EXPORT (curved roughing): GRBL={} lines | LinuxCNC={} lines",
        grbl_nc.len(),
        lnx_nc.len()
    );
    assert!(!grbl_nc.is_empty() && !lnx_nc.is_empty());

    // 5. Cumulative Vulkan GPU voxel volume audit (PLANAR + CURVED)
    let adapter = block_on(wgpu::Instance::default().request_adapter(&Default::default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&Default::default(), None)).unwrap();
    let volume = VoxelVolume::new(
        &device,
        [64, 32, 32],
        &shader_test_viewport_layout(&device),
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let bind = volume.bind(&device, true);

    // Planar cumulative (4 stages without reset)
    let p_min = [hmin[0] as f32, hmin[1] as f32, zmin as f32 - 2.0];
    let p_max = [hmax[0] as f32, hmax[1] as f32, zmax as f32 + 1.0];
    volume.reset(&queue);
    let pt_blank = read_voxel_tags(&device, &queue, &volume);
    let (vp_blank, _, _, vp_tot) = summarize_voxel_tags(&pt_blank);
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, p_min, p_max, &planar_rough, 0, planar_rough.points.len(), &rough_tool, 0);
    let pt_rough = read_voxel_tags(&device, &queue, &volume);
    let (vp_rough, pr_op0, pr_op1, _) = summarize_voxel_tags(&pt_rough);
    let pf_len = planar_finish[0].points.len();
    let pf_mid = pf_len / 2;
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, p_min, p_max, &planar_finish[0], 0, pf_mid, &finish_tool, 1);
    let pt_mid = read_voxel_tags(&device, &queue, &volume);
    let (vp_mid, pm_op0, pm_op1, _) = summarize_voxel_tags(&pt_mid);
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, p_min, p_max, &planar_finish[0], pf_mid.saturating_sub(1), pf_len, &finish_tool, 1);
    let pt_fin = read_voxel_tags(&device, &queue, &volume);
    let (vp_fin, pf_op0, pf_op1, _) = summarize_voxel_tags(&pt_fin);
    let p_rev_mid = count_reverted_voxels(&pt_rough, &pt_mid);
    let p_rev_fin_r = count_reverted_voxels(&pt_rough, &pt_fin);
    let p_rev_fin_m = count_reverted_voxels(&pt_mid, &pt_fin);
    println!(
        "GPU CUMULATIVE PLANAR (64x32x32={vp_tot}): blank={vp_blank} | after_rough={vp_rough} ({:.1}%, op0={pr_op0}, op1={pr_op1}) | mid_finish_50pct={vp_mid} ({:.1}%, op0={pm_op0}, op1={pm_op1}, reverted={p_rev_mid}) | after_finish_100pct={vp_fin} ({:.1}%, op0={pf_op0}, op1={pf_op1}, reverted_vs_rough={p_rev_fin_r}, reverted_vs_mid={p_rev_fin_m})",
        100.0 * vp_rough as f64 / vp_tot as f64,
        100.0 * vp_mid as f64 / vp_tot as f64,
        100.0 * vp_fin as f64 / vp_tot as f64
    );
    assert_eq!(vp_blank, 0);
    assert!(vp_rough > 0 && pr_op0 == vp_rough && pr_op1 == 0);
    assert!(vp_mid > vp_rough && p_rev_mid == 0);
    assert!(pm_op0 > 0 && pm_op1 > 0, "planar 50% finishing must show both op0 ({pm_op0}) and op1 ({pm_op1})");
    assert!(vp_fin >= vp_mid && vp_fin > vp_rough && p_rev_fin_r == 0 && p_rev_fin_m == 0);

    // Curved cumulative (4 stages without reset)
    let c_min = [hmin[0] as f32, hmin[1] as f32, czmin as f32 - 2.0];
    let c_max = [hmax[0] as f32, hmax[1] as f32, czmax as f32 + 1.0];
    volume.reset(&queue);
    let ct_blank = read_voxel_tags(&device, &queue, &volume);
    let (vc_blank, _, _, vc_tot) = summarize_voxel_tags(&ct_blank);
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, c_min, c_max, &curved_rough[0], 0, curved_rough[0].points.len(), &rough_tool, 0);
    let ct_rough = read_voxel_tags(&device, &queue, &volume);
    let (vc_rough, cr_op0, cr_op1, _) = summarize_voxel_tags(&ct_rough);
    let cf_len = curved_finish[0].points.len();
    let cf_mid = cf_len / 2;
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, c_min, c_max, &curved_finish[0], 0, cf_mid, &finish_tool, 1);
    let ct_mid = read_voxel_tags(&device, &queue, &volume);
    let (vc_mid, cm_op0, cm_op1, _) = summarize_voxel_tags(&ct_mid);
    carve_toolpath_slice_cumulative(&device, &queue, &volume, &bind, c_min, c_max, &curved_finish[0], cf_mid.saturating_sub(1), cf_len, &finish_tool, 1);
    let ct_fin = read_voxel_tags(&device, &queue, &volume);
    let (vc_fin, cf_op0, cf_op1, _) = summarize_voxel_tags(&ct_fin);
    let c_rev_mid = count_reverted_voxels(&ct_rough, &ct_mid);
    let c_rev_fin_r = count_reverted_voxels(&ct_rough, &ct_fin);
    let c_rev_fin_m = count_reverted_voxels(&ct_mid, &ct_fin);
    println!(
        "GPU CUMULATIVE CURVED (64x32x32={vc_tot}): blank={vc_blank} | after_rough={vc_rough} ({:.1}%, op0={cr_op0}, op1={cr_op1}) | mid_finish_50pct={vc_mid} ({:.1}%, op0={cm_op0}, op1={cm_op1}, reverted={c_rev_mid}) | after_finish_100pct={vc_fin} ({:.1}%, op0={cf_op0}, op1={cf_op1}, reverted_vs_rough={c_rev_fin_r}, reverted_vs_mid={c_rev_fin_m})",
        100.0 * vc_rough as f64 / vc_tot as f64,
        100.0 * vc_mid as f64 / vc_tot as f64,
        100.0 * vc_fin as f64 / vc_tot as f64
    );
    assert_eq!(vc_blank, 0);
    assert!(vc_rough > 0 && cr_op0 == vc_rough && cr_op1 == 0);
    assert!(vc_mid > vc_rough && c_rev_mid == 0);
    assert!(cm_op0 > 0 && cm_op1 > 0, "curved 50% finishing must show both op0 ({cm_op0}) and op1 ({cm_op1})");
    assert!(vc_fin >= vc_mid && vc_fin > vc_rough && c_rev_fin_r == 0 && c_rev_fin_m == 0);
}
