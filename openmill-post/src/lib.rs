mod arcs;
pub mod centroid;
pub mod fanuc;
pub mod feed_rate;
mod motion_check;
pub mod fluidnc;
pub mod grbl;
pub mod linuxcnc;
pub mod mach3;
pub mod mach4;
mod posted_motion;
pub use posted_motion::posted_vertical_paths;
pub mod program;
pub mod streamer;
mod tapping;
mod timing;
pub mod traits;
pub mod validation;
pub use program::{
    post_operation, post_operation_in_program, requires_rotary, ProgramLine, ProgramPoint,
};
pub use motion_check::{MotionCheckedProgram, PostedMotionSite};
pub use posted_motion::rotary_angles_by_point;
pub use motion_check::MotionCheckedProgram as FixtureProgram;
pub use streamer::{
    GrblStreamer, LoopbackTransport, MachineTransport, StreamReport, StreamState,
    TcpBridgeTransport,
};
pub use timing::{PlaybackTimeline, ProgramTimer};

pub use centroid::CentroidPost;
pub use fanuc::FanucPost;
pub use feed_rate::{
    compute_inverse_time_feed, inverse_time_feed_from_joints, MAX_ROTARY_VELOCITY,
};
pub use fluidnc::FluidNcPost;
pub use grbl::GrblPost;
pub use linuxcnc::LinuxCncPost;
pub use mach3::Mach3Post;
pub use mach4::Mach4Post;
pub use traits::PostProcessor;

pub use openmill_core::{PostConfig, Units};

pub const POST_PROCESSOR_NAMES: &[&str] = &[
    "LinuxCNC", "GRBL", "FluidNC", "Fanuc", "Mach3", "Mach4", "Centroid",
];

pub fn get_post(name: &str) -> Box<dyn PostProcessor> {
    match name {
        "GRBL" => Box::new(GrblPost),
        "FluidNC" => Box::new(FluidNcPost),
        "Fanuc" => Box::new(FanucPost),
        "Mach3" => Box::new(Mach3Post),
        "Mach4" => Box::new(Mach4Post),
        "Centroid" => Box::new(CentroidPost),
        _ => Box::new(LinuxCncPost),
    }
}
