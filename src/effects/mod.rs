//! Effects as files: a look an agent writes in WGSL, stored in the project
//! under the hash of its text and drawn like the engine's own blur.
//!
//! - [`builtin`]: the engine's own effects, files like any other.
//! - [`file`]: the format, its manifest and its checks.
//! - [`apart`]: a text is read first where it can do no harm.
//! - `check`: the WGSL checks. Every loop has a constant bound and one pixel
//!   a bounded amount of work; and should one get past that, every loop also
//!   counts down a budget as it runs, and stops when it is spent.
//! - [`stored`]: what an edit may store on a clip.
//! - [`look`]: what the stack does at one frame.
//! - [`strip`]: the pictures and measures of `effect_test`.
//!
//! See `docs/effect-files.md`.

pub mod apart;
pub mod builtin;
pub(crate) mod check;
pub mod file;
pub mod look;
pub mod stored;
pub mod strip;
pub mod types;

pub use file::File;
pub use types::*;

#[cfg(test)]
mod tests;

/// Longest effect file.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// Effect files one project holds.
pub const MAX_FILES: i64 = 256;
pub const MAX_PARAMS: usize = 16;
pub const MAX_PASSES: usize = 8;
/// Turns of one loop.
pub const MAX_STEPS: u64 = 1024;
/// Shader operations one pixel may take, counting every loop at its longest,
/// every branch at its dearest and every value by its size: about 1,100
/// samples of the picture. At 1080p that is a fraction of a second on a small
/// graphics card.
pub const MAX_WORK: u64 = 200_000;
/// How deep an expression, and how deep blocks, may lie in each other. What
/// writes the code out for a card goes down into them on the stack.
pub const MAX_NESTED: usize = 256;
/// Bytes of variables one pixel may hold at once.
pub const MAX_HELD_BYTES: u64 = 64 * 1024;
/// Largest value of one type, such as an array.
pub const MAX_VARIABLE_BYTES: u64 = 16 * 1024;

/// The example every author can start from.
pub const TEMPLATE: &str = include_str!("template.wgsl");
