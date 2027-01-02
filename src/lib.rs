//! Tomada, a headless editing engine. M0 "hello frame" placed a title on a
//! still; M1 "first cut" adds a timeline of video and audio clips at exact
//! rational times, branching history, range renders and a cuts-only export.
//! M2a "editable type" adds shaped multilingual text with named ranges and
//! SVG layers whose paths can be selected and edited. M2b "motion" lets a
//! text layer move by depth, squash, tracking and camera, and a vector layer
//! draw its strokes, with every frame a pure function of the project and the
//! frame number.
//! M2c "incremental rendering" keeps composited frames by the content that
//! decides them, so a render reuses every frame an edit did not change, and
//! adds a blur channel.
//! Everything lives in a SQLite `.toma` project with replayable history.
//!
//! [`Workspace`] is the SDK. The `tomada-mcp` binary serves the same
//! operations over MCP. Both speak the types in [`contract`].

#![recursion_limit = "256"]

mod asked;
pub mod audio;
mod bare;
pub mod cache;
pub mod captions;
pub mod contract;
pub mod copying;
mod cueing;
pub mod cutout;
mod easing;
mod edits;
mod ending;
mod keysheet;
pub mod effects;
pub mod export;
pub mod figure;
mod finding;
pub mod plot;
pub mod folder;
mod follow;
mod hold;
pub mod footage;
pub mod frames;
pub mod guide;
pub mod groups;
pub mod history;
pub mod image;
pub mod leftovers;
mod limiter;
mod listen;
pub mod live;
pub mod ink;
mod letters;
mod links;
mod locks;
pub mod mask;
mod mask_pass;
pub mod mcp;
pub mod media;
pub mod memory;
mod moments;
pub mod motion;
mod notes;
mod order;
pub mod outline;
mod paths;
mod beats;
mod peaks;
mod pose;
pub mod picture;
pub mod placed;
pub mod pictures;
mod ramp;
pub mod render;
mod replace;

/// Whether `shot_make` can run on this computer.
pub fn shots_available() -> bool {
    shots::available()
}
pub mod resample;
pub(crate) mod room;
pub mod sequence;
pub mod session;
pub mod speech;
pub mod spoken;
pub mod shape;
mod sheet;
pub mod shutter;
pub mod small;
mod shorten;
mod shots;
pub mod solid;
pub mod sounds;
mod speed;
mod spelling;
pub mod staging;
mod stall;
pub mod state;
pub mod still;
pub mod store;
mod stretch;
pub mod stroke;
pub mod svg;
pub mod telemetry;
pub mod telling;
mod take;
pub mod text;
mod tighten;
pub mod time;
mod unwritten;
pub mod timeline;
pub mod timing;
pub mod together;
pub mod watch;
pub mod watching;
mod workspace;
pub mod whole;
pub mod yuv;
mod yuv_pass;
mod zoom;

pub use contract::*;
pub use workspace::{CacheConfig, Film, Job, MixOptions, Moments, Workspace};
