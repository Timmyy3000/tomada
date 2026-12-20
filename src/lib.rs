//! Tomada, a headless editing engine. M0 "hello frame" placed a title on a
//! still; M1 "first cut" adds a timeline of video and audio clips at exact
//! rational times, branching history, range renders and a cuts-only export.
//! Everything lives in a SQLite `.toma` project with replayable history.
//!
//! [`Workspace`] is the SDK. The `tomada-mcp` binary serves the same
//! operations over MCP. Both speak the types in [`contract`].

pub mod contract;
pub mod export;
pub mod image;
pub mod mcp;
pub mod media;
mod paths;
pub mod render;
pub mod state;
pub mod store;
pub mod text;
pub mod time;
pub mod timeline;
mod workspace;

pub use contract::*;
pub use workspace::Workspace;
