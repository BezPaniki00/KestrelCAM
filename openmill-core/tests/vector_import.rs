use openmill_core::{
    geometry2d::{Affine2, Path2, VectorFillRule},
    import::vectors::{import_dxf, import_svg, ImportedVector, VectorImport},
    *,
};
#[test]
fn failed_append_is_transactional_and_keeps_existing_curves() {
    let mut job = Job::default();
    job.vectors
        .add("original", vec![Path2::ellipse([0., 0.], [2., 1.])]);
    let before = serde_json::to_vec(&job).unwrap();
    let mut import = VectorImport::default();
    import.entities.push(ImportedVector {
        name: "invalid".into(),
        layer: "file".into(),
        paths: vec![Path2::rectangle(0., 0., 1., 1.).unwrap()],
        transform: Affine2::scale(0., 1.),
        fill_rule: VectorFillRule::NonZero,
    });
    assert!(import.append_to(&mut job.vectors).is_err());
    assert_eq!(serde_json::to_vec(&job).unwrap(), before);
}
#[test]
fn imported_fill_rule_and_source_curves_survive_project_history_encoding() {
    let report=import_svg(r#"<svg width="10mm" height="10mm" viewBox="0 0 10 10"><path d="M0 0H10V10H0Z M2 2H8V8H2Z"/></svg>"#,&Default::default()).unwrap();
    let mut job = Job::default();
    let ids = report.append_to(&mut job.vectors).unwrap();
    let restored: Job = serde_json::from_slice(&job.state_snapshot().unwrap()).unwrap();
    assert_eq!(
        restored.vectors.entities[0].fill_rule,
        VectorFillRule::NonZero
    );
    assert!((restored.vectors.region(&ids).unwrap().area() - 100.).abs() < 1e-8);
    assert_eq!(
        restored.vectors.entities[0].paths,
        job.vectors.entities[0].paths
    );
}
#[test]
fn dxf_layer_visibility_and_lock_state_are_kept_and_invisible_source_is_not_machined() {
    let text="0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nLAYER\n2\nHidden\n70\n4\n62\n-1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\nHidden\n40\n2\n0\nENDSEC\n0\nEOF\n";
    let report = import_dxf(text, &Default::default()).unwrap();
    let mut job = Job::default();
    let ids = report.append_to(&mut job.vectors).unwrap();
    let layer = job
        .vectors
        .layers
        .iter()
        .find(|l| l.name == "Hidden")
        .unwrap();
    assert!(!layer.visible && layer.locked);
    assert!(job.vectors.region(&ids).is_err());
}
#[test]
fn old_vector_schema_keeps_evenodd_and_future_schemas_are_rejected() {
    let mut job = Job::default();
    job.vectors
        .add("original", vec![Path2::rectangle(0., 0., 2., 2.).unwrap()]);
    let mut json = serde_json::to_value(&job).unwrap();
    json["schema_version"] = serde_json::json!(2);
    json["vectors"]["entities"][0]
        .as_object_mut()
        .unwrap()
        .remove("fill_rule");
    let migrated: Job = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(migrated.schema_version, job::SCHEMA_VERSION);
    assert_eq!(
        migrated.vectors.entities[0].fill_rule,
        VectorFillRule::EvenOdd
    );
    json["schema_version"] = serde_json::json!(job::SCHEMA_VERSION + 1);
    assert!(serde_json::from_value::<Job>(json).is_err());
}
