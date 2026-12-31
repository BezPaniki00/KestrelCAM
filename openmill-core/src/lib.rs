pub mod feature;
pub mod geometry2d;
pub use strategies::{
    tool_tip_z_on_heightfield, analyze_relief_tool_residual, FlatBottomParams, FlatClearingParams, FluteRampMode,
    FluteRampType, Fluting, FlutingParams, InlayPart, LaserMode, LaserProcessParams,
    LaserStrategy, Moulding, MouldingParams, OutlineSurfaceProjection, OutlineVCarve,
    OutlineVCarveParams, PhotoVCarve, PhotoVCarveParams, Pocket2D, Pocket2DParams,
    Pocket2DPattern, PrismCarving, PrismCarvingParams, Profile2D, Profile2DParams,
    Profile2DSource, ProfileSide, ReliefBoundaryMode, ReliefFinishStrategy, ReliefFinishing,
    ReliefFinishingParams, ReliefResidualReport, ReliefRoughing, ReliefRoughingParams,
    ReliefRoughingPattern, TabConfig, TextureParams, TextureToolpath, VCarveInlay,
    VCarveInlayParams, build_relief_machining_mask,
};
pub mod assets;
pub mod cabinet;
pub use assets::AssetStore;
pub use cabinet::{
    cabinet_order_to_vector_entities, import_cabinet_csv, import_cabinet_json, plan_drill_bank,
    CabinetBore, CabinetGroove, CabinetOrder, CabinetPanel, DrillBankAxis, DrillBankConfig,
    DrillBankPlan, DrillBankStroke,
};
pub mod commands;
pub mod fixture;
pub mod import;
pub mod job;
pub mod kinematics;
pub mod machine;
pub mod machine_geometry;
pub mod material;
pub mod mesh_repair;
pub mod model;
pub mod persistence;
pub mod production;
pub mod relief;
pub mod relief_ops;
pub mod sdf;
pub mod shared_library;
pub mod stock_grid;
pub mod strategies;
pub mod surface;
pub mod templates;
pub mod tool;
pub mod tool_library;
pub mod toolpath;
pub mod verify;

// Flat re-exports for convenience.
pub use feature::{
    detect_holes, detect_pockets, feature_to_hole, pick_face, Feature, FeatureKind, PickedFace,
};
pub use fixture::{Fixture, FixtureShape};
pub use import::{
    layout_font_text_entity, load_font_bytes, load_font_from_file, LoadedFont, ShxFont, TtfFont,
};
pub use import::{import_3mf, import_3mf_reader, import_stl, import_stl_reader};
pub use import::{
    import_step, import_step_reader, import_step_reader_cancellable,
    import_step_reader_with_options, import_step_with_options, StepFace, StepImportOptions,
    StepSolid,
};
pub use job::{
    load_stock_mesh, load_stock_mesh_bytes, Job, JobSettings, MachineTravelReference,
    MachiningSetup, Operation, ProjectDocument, StockDef, WorkOriginPreset, WorkSide,
};
pub use kinematics::{
    check_joint_dynamics, AxisLimits, ForwardKinematics, IkError, InverseKinematics,
    JointDynamicsLimits, JointDynamicsReport, JointDynamicsViolation, JointSolver, KinematicType,
    MachineConfig, PostConfig, RotaryAxis, TableTable, Units, VERTICAL_AXIS_TOL,
};
pub use machine::MachineLibrary;
pub use machine_geometry::{MachineBody, MachineGeometry, MachineMount};
pub use material::{Material, MaterialCategory, MaterialLibrary};
pub use mesh_repair::{diagnose_mesh, repair_mesh, MeshDiagnostics, MeshRepairReport};
pub use shared_library::{LibraryAccessMode, MergeReport, SharedLibraryPackage};
pub use model::{StockShape, WorkpieceModel};
pub use relief::{
    CombineMode, Heightfield, ReliefComponent, ReliefDocument, ReliefProfile, ReliefSource,
    TiltFade,
};
pub use relief_ops::{
    apply_draft_angle, apply_sculpt_brush_with_delta, clip_heightfield_to_region,
    curved_substrate_uv_patch, diff_heightfields, drape_heightfield_onto_curved_surface,
    extract_relief_boundary_vectors, extrude_and_weave, invert_heightfield, offset_heightfield,
    position_relief_in_stock, sculpt_brush, sculpt_brush_ex, slice_heightfield_to_z_layers,
    smooth_heightfield, turn_spin_profile, two_rail_sweep, two_rail_sweep_multi,
    CurvedSubstrateKind, ReliefDelta, ReliefDeltaHistory, ReliefSlice, SculptBrushKind,
};
pub use production::{
    apply_nesting_to_entities, generate_registration_dowels, merge_and_optimize_toolpaths,
    nest_entities_on_sheets, tile_toolpath, two_sided_flip_entities, two_sided_flip_toolpath,
    DowelPinConfig, FlipAxis, NestedPlacement, NestingReport, NestingSettings, TileAxis,
    TilingParams, ToolpathTile,
};
pub use strategies::{
    apply_common as apply_common_transforms, apply_common_with_stock, apply_direction,
    apply_entry_mode, apply_spring_pass, apply_z_range, decode_params, step_over_from_cusp,
    step_over_mm_for, AdaptiveClearing, AdaptiveClearingParams, CommonStrategyParams,
    ContourParallel, ContourParallelParams, CutDirection, CycleType, Drilling5Axis, DrillingParams,
    DrivePattern, EntryMode, FourPlusOne, FourPlusOneParams, GeodesicParallel, GeodesicParams,
    MultiAxisRoughing, MultiAxisRoughingParams, PencilParams, PencilTracing, PocketClearing,
    PocketClearingParams, PocketRef, Simultaneous4Axis, Simultaneous4AxisParams, SpringPass,
    SurfaceNormal5Axis, SurfaceNormal5AxisParams, Swarf5Axis, Swarf5AxisParams, TapMode, Tapping,
    TappingParams, ThreadDirection, ThreadMilling, ThreadMillingParams, ThreePlusTwo,
    ThreePlusTwoParams, ToolpathStrategy, ZRange,
};
pub use strategies::{
    Chamfer2D, Chamfer2DParams, DiamondDragEngrave, DiamondDragParams, ProfileInlay,
    ProfileInlayParams, ProjectedVCarve, ProjectedVCarveParams, QuickEngrave, QuickEngraveParams,
    QuickEngravePattern, RasterImage, SketchCarve, SketchCarveParams,
};
pub use templates::{
    builtin_cliparts, builtin_templates, create_job_from_template, instantiate_clipart,
    ClipartItem, ProjectTemplate,
};
pub use tool::{
    holder_collision, starter_presets_for, Coolant, FeedSpeedPreset, HolderOrigin, Tool,
    ToolHolder, ToolShape,
};
pub use tool_library::{
    CuttingData, MachineToolAssignment, ResolvedTool, ToolAssembly, ToolDefinition,
    ToolLibraryDocument, TOOL_LIBRARY_SCHEMA_VERSION,
};
pub use toolpath::{
    aggregate_metrics, apply_leads, apply_leads_with_contact_bounds, apply_leads_within_bounds,
    LaserPowerConfig, LeadConfig, LeadContactBounds, LeadKind, MoveType, OperationType,
    TappingProcess, Toolpath, ToolpathMetrics, ToolpathPoint, ToolpathProcess,
};
pub use toolpath::{
    map_toolpath_uv, project_toolpath_normal, project_toolpath_z, wrap_toolpath_cylinder,
    NormalProjectionParams, ProjectionParams, RotaryWrapParams, UvDistortionReport, UvMapParams,
    UvSurfacePatch, WrapAxis,
};
pub use verify::{check_error_budget_issue, has_errors, verify_error_budget, verify_job, Issue, IssueLevel};
pub use surface::error_budget::{
    mesh_f32_error_mm, nc_quantization_error_mm, ErrorBudget, ErrorBudgetReport, ErrorComponent,
};
pub use commands::{
    execute_command, parse_command_script_json, run_command_script, CommandBatchReport,
    CommandStepLog, DocumentCommand, ReliefTransformKind,
};

/// Encode a tightly packed RGBA8 buffer to a PNG file (reusing `image`, zero new deps).
pub fn save_rgba_png(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| anyhow::anyhow!("Invalid RGBA buffer size for {width}x{height} PNG"))?;
    img.save_with_format(path, image::ImageFormat::Png)?;
    Ok(())
}
