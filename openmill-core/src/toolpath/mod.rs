pub(crate) mod blocks;
pub mod cancellation;
pub mod leads;
pub mod playback;
pub mod projection;
pub mod surface_map;
mod types;
pub mod uv_map;
pub use projection::{project_toolpath_z, ProjectionParams};
pub use surface_map::{
    project_toolpath_normal, wrap_toolpath_cylinder, NormalProjectionParams, RotaryWrapParams,
    WrapAxis,
};
pub use uv_map::{map_toolpath_uv, UvDistortionReport, UvMapParams, UvSurfacePatch};

pub use leads::{
    apply_leads, apply_leads_with_contact_bounds, apply_leads_within_bounds, LeadConfig,
    LeadContactBounds, LeadKind,
};
pub use types::{
    aggregate_metrics, LaserPowerConfig, MachiningSpan, MoveType, OperationType, TappingProcess, Toolpath, ToolpathMetrics,
    PartialOutline, ToolpathPoint, ToolpathProcess,
};
