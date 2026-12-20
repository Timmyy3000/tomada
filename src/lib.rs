//! Tomada M0 "hello frame": a headless editing engine for one still and one
//! title, with replayable history in a SQLite `.toma` project.
//!
//! [`Workspace`] is the SDK. The `tomada-mcp` binary serves the same
//! operations over MCP. Both speak the types in [`contract`].

pub mod contract;
pub mod image;
pub mod mcp;
mod paths;
pub mod render;
pub mod state;
pub mod store;
pub mod text;
mod workspace;

pub use contract::*;
pub use workspace::Workspace;
