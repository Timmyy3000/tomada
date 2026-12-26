//! Sounds made from a recipe, and effects on the sound of a clip.
//!
//! - [`file`]: the format, a manifest in JSON that says how a sound is made.
//! - [`synth`]: its samples. Each repeat of a layer is worked out from its own
//!   beginning, so that any part of a sound is the same whichever is asked for.
//! - [`shape`]: `phone`, `filter` and `room`.
//!
//! Everything counts with `+ - * /` and square roots alone, so the samples are
//! the same bits on every machine. See `docs/sounds.md`.

pub mod file;
pub mod shape;
pub mod synth;

pub use file::{Made, Sound};
pub use synth::Plan;

/// The rate sounds are made at. A timeline at another resamples them like a file.
pub const RATE: u32 = 48_000;
/// Longest sound, and longest one repeat of a layer, in seconds.
pub const MAX_SECONDS: f64 = 30.0;
/// How long one that repeats can be played, in seconds.
pub const ENDLESS: i64 = 3600;
pub const MAX_LAYERS: usize = 16;
/// Seconds of layers that can sound within one sound or one repeat, all together: more
/// would keep a player waiting.
pub const MAX_WORK: f64 = 240.0;
/// Repeats of one layer that may sound at a time.
pub const MAX_OVERLAP: i64 = 8;
/// Least time from one repeat to the next, in seconds.
pub const MIN_EVERY: f64 = 0.05;
