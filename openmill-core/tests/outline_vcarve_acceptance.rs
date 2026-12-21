use openmill_core::{
    geometry2d::{
        medial::{swept_disk_fits, vcarve_medial, MedialSettings, VBit},
        Affine2, Path2, Region2,
    },
    *,
};
fn bit() -> VBit {
    VBit {
        included_angle_deg: 90.,
        tip_diameter: 0.,
        diameter: 20.,
        flute_length: 20.,
    }
}
fn verify(region: Region2) {
    let bit = bit();
    let solution = vcarve_medial(
        &region,
        bit,
        MedialSettings {
            max_depth_mm: 10.,
            tolerance_mm: 0.005,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!solution.paths.is_empty());
    for path in solution.paths {
        for pair in path.points.windows(2) {
            assert!(swept_disk_fits(
                &region,
                pair[0].xy,
                pair[1].xy,
                bit.radius_at_depth(pair[0].depth),
                bit.radius_at_depth(pair[1].depth),
                0.005
            ));
            // Independently sample the physical top footprint between output
            // vertices. This also exercises variable radii between endpoints.
            for k in 0..=10 {
                let t = k as f64 / 10.;
                let a = pair[0];
                let b = pair[1];
                let xy = [
                    a.xy[0] + (b.xy[0] - a.xy[0]) * t,
                    a.xy[1] + (b.xy[1] - a.xy[1]) * t,
                ];
                let r = bit.radius_at_depth(a.depth + (b.depth - a.depth) * t);
                assert!(region.signed_distance(xy) + 0.005 >= r);
            }
        }
    }
}
#[test]
fn letters_o_a_r_star_and_nested_islands_preserve_their_exclusions() {
    let o = Region2::new(
        vec![
            Path2::ellipse([0., 0.], [6., 8.])
                .flatten(0.005, Affine2::default())
                .unwrap(),
            Path2::ellipse([0., 0.], [3., 5.])
                .flatten(0.005, Affine2::default())
                .unwrap(),
        ],
        0.005,
    )
    .unwrap();
    verify(o);
    let a = Region2::new(
        vec![
            vec![[0., 0.], [2., 0.], [3., 3.], [4., 0.], [6., 0.], [3., 10.]],
            vec![[2.5, 5.], [3., 7.], [3.5, 5.]],
        ],
        0.005,
    )
    .unwrap();
    verify(a);
    let r = Region2::new(
        vec![
            vec![
                [0., 0.],
                [1., 0.],
                [1., 4.],
                [3., 4.],
                [5., 0.],
                [6., 0.],
                [4., 4.],
                [5., 5.],
                [5., 9.],
                [4., 10.],
                [0., 10.],
            ],
            vec![[1., 6.], [4., 6.], [4., 9.], [1., 9.]],
        ],
        0.005,
    )
    .unwrap();
    verify(r);
    let star = (0..10)
        .map(|i| {
            let angle = i as f64 * std::f64::consts::PI / 5.;
            let r = if i % 2 == 0 { 6. } else { 2.5 };
            [r * angle.cos(), r * angle.sin()]
        })
        .collect();
    verify(Region2::new(vec![star], 0.005).unwrap());
    let square = |a: f64, b: f64| vec![[a, a], [b, a], [b, b], [a, b]];
    verify(
        Region2::new(
            vec![square(0., 20.), square(3., 17.), square(7., 13.)],
            0.005,
        )
        .unwrap(),
    );
}
#[test]
fn narrow_slot_is_cut_by_sharp_tip_and_rejected_for_an_oversized_flat_tip() {
    let region = Region2::new(
        vec![vec![[0., 0.], [10., 0.], [10., 0.1], [0., 0.1]]],
        0.001,
    )
    .unwrap();
    let solution = vcarve_medial(
        &region,
        bit(),
        MedialSettings {
            tolerance_mm: 0.001,
            ..Default::default()
        },
    )
    .unwrap();
    assert!((solution.required_depth_mm - 0.05).abs() < 0.001);
    assert!(vcarve_medial(
        &region,
        VBit {
            tip_diameter: 0.2,
            ..bit()
        },
        MedialSettings::default()
    )
    .is_err());
}
#[test]
fn invalid_drawing_references_and_open_paths_are_reported() {
    let mut doc = openmill_core::geometry2d::VectorDocument::default();
    let id = doc.add(
        "open",
        vec![Path2::polyline(vec![[0., 0.], [3., 0.]], false).unwrap()],
    );
    assert!(doc.region(&[id]).is_err());
    assert!(doc.region(&["missing".into()]).is_err());
}
#[test]
fn source_curves_and_entities_survive_project_roundtrip() {
    let mut job = Job::default();
    let id = job
        .vectors
        .add("curved source", vec![Path2::ellipse([3., 4.], [2., 1.])]);
    let original = job.vectors.entities[0].paths.clone();
    let restored: Job = serde_json::from_slice(&serde_json::to_vec(&job).unwrap()).unwrap();
    assert_eq!(restored.vectors.entities[0].id, id);
    assert_eq!(restored.vectors.entities[0].paths, original);
    restored.validate_document().unwrap();
}
