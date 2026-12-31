pub mod adaptive_clearing;
pub mod contour_parallel;
pub mod decorative;
pub mod decorative_extra;
pub mod drilling;
pub mod four_plus_one;
pub mod geodesic;
pub mod laser;
pub mod multi_axis_roughing;
pub mod outline_vcarve;
pub mod pencil;
pub mod pocket_2d;
pub mod pocket_clearing;
pub mod profile_2d;
pub mod projected_vcarve;
pub mod relief_cam;
pub mod sketch_drag;
pub use decorative::{
    Chamfer2D, Chamfer2DParams, FluteRampMode, FluteRampType, Fluting, FlutingParams, InlayPart,
    ProfileInlay, ProfileInlayParams, QuickEngrave, QuickEngraveParams, QuickEngravePattern,
    VCarveInlay, VCarveInlayParams,
};
pub use decorative_extra::{
    Moulding, MouldingParams, PhotoVCarve, PhotoVCarveParams, PrismCarving, PrismCarvingParams,
    TextureParams, TextureToolpath,
};
pub use outline_vcarve::{
    FlatBottomParams, FlatClearingParams, OutlineSurfaceProjection, OutlineVCarve,
    OutlineVCarveParams,
};
pub use pocket_2d::{Pocket2D, Pocket2DParams, Pocket2DPattern};
pub use profile_2d::{Profile2D, Profile2DParams, Profile2DSource, ProfileSide, TabConfig};
pub use sketch_drag::{
    DiamondDragEngrave, DiamondDragParams, SketchCarve, SketchCarveParams,
};
pub use projected_vcarve::{ProjectedVCarve, ProjectedVCarveParams, RasterImage};
pub use relief_cam::{
    analyze_relief_tool_residual, build_relief_machining_mask, tool_tip_z_on_heightfield,
    ReliefBoundaryMode, ReliefFinishStrategy, ReliefFinishing, ReliefFinishingParams,
    ReliefResidualReport, ReliefRoughing, ReliefRoughingParams, ReliefRoughingPattern,
};
pub mod params;
pub mod simultaneous_4axis;
pub mod surface_normal_5axis;
pub mod swarf_5axis;
pub mod tapping;
pub mod thread_milling;
pub mod three_plus_two;
pub mod traits;
pub mod transforms;
pub use params::decode_params;

pub use adaptive_clearing::{AdaptiveClearing, AdaptiveClearingParams};
pub use contour_parallel::{ContourParallel, ContourParallelParams};
pub use laser::{LaserMode, LaserProcessParams, LaserStrategy};
pub use drilling::{CycleType, Drilling5Axis, DrillingParams, Hole};
pub use four_plus_one::{FourPlusOne, FourPlusOneParams};
pub use geodesic::{GeodesicParallel, GeodesicParams};
pub use multi_axis_roughing::{MultiAxisRoughing, MultiAxisRoughingParams};
pub use pencil::{PencilParams, PencilTracing};
pub use pocket_clearing::{PocketClearing, PocketClearingParams, PocketRef};
pub use simultaneous_4axis::{Simultaneous4Axis, Simultaneous4AxisParams};
pub use surface_normal_5axis::{DrivePattern, SurfaceNormal5Axis, SurfaceNormal5AxisParams};
pub use swarf_5axis::{Swarf5Axis, Swarf5AxisParams};
pub use tapping::{Tapping, TappingParams};
pub use thread_milling::{ThreadMilling, ThreadMillingParams};
pub use three_plus_two::{ThreePlusTwo, ThreePlusTwoParams};
pub use traits::ToolpathStrategy;
pub use transforms::{
    apply_common, apply_common_with_stock, apply_direction, apply_entry_mode, apply_spring_pass,
    apply_z_range, step_over_from_cusp, step_over_mm_for, CommonStrategyParams, CutDirection,
    EntryMode, SpringPass, TapMode, ThreadDirection, ZRange,
};
