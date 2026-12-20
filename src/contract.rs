//! The versioned contract: every operation the engine accepts and every result
//! it returns. The SDK (`Workspace`) and the MCP service both speak exactly
//! these types; MCP is a transport over `Workspace::execute`.

use serde::{Deserialize, Serialize};

pub use crate::time::Time;

/// Version of this contract, independent of the crate version.
pub const CONTRACT_VERSION: &str = "0.2.0";

// ------------------------------------------------------------------ errors

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// `expected_revision` is not the project head. Read the head and retry.
    StaleRevision,
    /// An operation in the batch is invalid. Nothing was committed.
    InvalidOp,
    /// The same `batch_id` was committed earlier with different content.
    BatchConflict,
    NothingToUndo,
    NotFound,
    /// A path leaves the workspace root or would replace something unsafe.
    UnsafePath,
    InvalidRequest,
    /// The project file failed verification.
    Corrupt,
    Io,
    Render,
    /// FFmpeg is missing or could not read or write a media file.
    Media,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Error {
    pub code: Code,
    pub message: String,
    /// Set on `stale_revision`: the branch tip to pass next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_revision: Option<i64>,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Error {
        Error { code, message: message.into(), head_revision: None }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

// ------------------------------------------------------------------ project state

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// `x` is the start of the advance line.
    #[default]
    Left,
    /// `x` is the middle of the advance line (not of the ink).
    Center,
    Right,
}

/// A single-line title. `x`, `y` position the baseline in canvas pixels,
/// origin top-left, y down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Title {
    pub id: String,
    pub text: String,
    /// SHA-256 of an embedded font asset.
    pub font: String,
    pub size_px: f64,
    pub x: f64,
    pub y: f64,
    pub align: Align,
    /// `#rrggbb`, sRGB.
    pub color: String,
    pub opacity: f64,
    /// Extra space between letters, in pixels.
    pub tracking_px: f64,
}

/// The whole editable state at one revision. Its canonical JSON is hashed
/// into `state_hash`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct State {
    pub canvas: Canvas,
    /// SHA-256 of an embedded image asset, stretched to the canvas.
    pub background: Option<String>,
    /// Paint order: first is lowest.
    pub layers: Vec<Title>,
    /// Present when the project was created with a frame rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Timeline>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    Video,
    Audio,
}

/// One stream of one media file placed on the timeline. It occupies the
/// half-open interval `start .. start + duration` and plays the source from
/// `source_in` at its own speed. Picture and sound are separate clips.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    /// SHA-256 of an imported media file.
    pub media: String,
    pub stream: Stream,
    /// Video: the highest track with a clip at a given time is shown, filling
    /// the canvas. Audio: all tracks are summed.
    pub track: u32,
    /// Timeline seconds.
    pub start: Time,
    /// Source seconds, on the media file's own clock.
    pub source_in: Time,
    pub duration: Time,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Output frames per second, exact (`"30"`, `"30000/1001"`).
    pub frame_rate: Time,
    /// Output samples per second. The mix is stereo.
    pub audio_rate: u32,
    /// Sorted by stream, track, start, id.
    pub clips: Vec<Clip>,
}

// ------------------------------------------------------------------ edit operations

fn white() -> String {
    "#ffffff".into()
}
fn one() -> f64 {
    1.0
}
fn zero() -> Time {
    Time::ZERO
}

/// One edit. A batch of these commits atomically as one revision.
/// The stored (resolved) form has every optional field of `add_title` filled.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    SetBackground {
        asset: Option<String>,
    },
    AddTitle {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        /// Position in paint order. Top when omitted.
        #[serde(default)]
        index: Option<usize>,
        text: String,
        font: String,
        size_px: f64,
        x: f64,
        y: f64,
        #[serde(default)]
        align: Align,
        #[serde(default = "white")]
        color: String,
        #[serde(default = "one")]
        opacity: f64,
        #[serde(default)]
        tracking_px: f64,
    },
    /// Changes only the fields that are present.
    UpdateTitle {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size_px: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<Align>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tracking_px: Option<f64>,
    },
    RemoveLayer {
        id: String,
    },
    AddClip {
        /// Assigned by the engine when omitted.
        #[serde(default)]
        id: Option<String>,
        media: String,
        stream: Stream,
        #[serde(default)]
        track: u32,
        start: Time,
        /// Start of the source. Default 0.
        #[serde(default = "zero")]
        source_in: Time,
        duration: Time,
    },
    /// Moves a clip on the timeline. Its source in-point and duration do not
    /// change. Give `start` or `delta_frames`; the stored form has `start`.
    MoveClip {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Time>,
        /// Timeline frames; negative is earlier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta_frames: Option<i64>,
    },
    RemoveClip {
        id: String,
    },
}

// ------------------------------------------------------------------ requests

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Font,
}

/// Every call the engine accepts. The variant name in snake_case is the MCP
/// tool name and the fields are its arguments. All paths are relative to the
/// workspace root.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "tool", content = "args", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    ProjectCreate {
        project: String,
        width: u32,
        height: u32,
        /// Gives the project a timeline. Fixed for the life of the project.
        #[serde(default)]
        frame_rate: Option<Time>,
        /// Default 48000. Only with `frame_rate`.
        #[serde(default)]
        audio_rate: Option<u32>,
    },
    ProjectStatus {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
    },
    AssetImport { project: String, path: String, kind: AssetKind },
    MediaImport { project: String, path: String },
    BranchCreate { project: String, name: String, revision: i64 },
    EditApply {
        project: String,
        expected_revision: i64,
        ops: Vec<Op>,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        /// Default `main`.
        #[serde(default)]
        branch: Option<String>,
    },
    EditUndo {
        project: String,
        expected_revision: i64,
        #[serde(default)]
        branch: Option<String>,
    },
    HistoryList { project: String },
    RenderPng {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        #[serde(default)]
        overwrite: bool,
    },
    LayerInspect {
        project: String,
        layer: String,
        #[serde(default)]
        revision: Option<i64>,
    },
    ProjectReplay { project: String },
    TimelineInspect {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
    },
    RenderRange {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        frame_hashes: bool,
    },
    RenderCompare {
        project: String,
        a: i64,
        b: i64,
        #[serde(default)]
        start: Option<Time>,
        #[serde(default)]
        end: Option<Time>,
    },
    TimelineExport {
        project: String,
        output: String,
        #[serde(default)]
        revision: Option<i64>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        absolute_media_paths: bool,
    },
}

/// MCP tool names, one per [`Request`] variant, in listing order.
pub const TOOLS: &[&str] = &[
    "project_create",
    "project_status",
    "asset_import",
    "edit_apply",
    "edit_undo",
    "history_list",
    "render_png",
    "layer_inspect",
    "project_replay",
    "media_import",
    "branch_create",
    "timeline_inspect",
    "render_range",
    "render_compare",
    "timeline_export",
];

// ------------------------------------------------------------------ results

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AssetInfo {
    pub hash: String,
    pub kind: AssetKind,
    pub name: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    /// Nominal frames per second. Frame times come from the file's own
    /// presentation timestamps, so this is informative.
    pub frame_rate: Time,
    pub codec: String,
    /// Source seconds of the first frame and of the end of the last frame.
    pub start: Time,
    pub end: Time,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u32,
    /// Decoded samples per channel.
    pub samples: u64,
    pub codec: String,
    pub start: Time,
    pub end: Time,
}

/// A linked media file. Only its hash, location and index live in the project.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MediaInfo {
    pub hash: String,
    pub name: String,
    /// Where the file was last seen, relative to the workspace root.
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// A named version: a pointer to the newest revision on one line of edits.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    /// Pass it as `expected_revision` to edit this branch.
    pub tip: i64,
    /// The revision the branch was created from.
    pub origin: i64,
    pub state_hash: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectStatus {
    pub contract: String,
    /// The revision described here.
    pub revision: i64,
    /// The tip of `main`. Pass it as `expected_revision` to edit `main`.
    pub head_revision: i64,
    pub state_hash: String,
    pub state: State,
    pub assets: Vec<AssetInfo>,
    pub embedded_bytes: u64,
    pub branches: Vec<Branch>,
    pub media: Vec<MediaInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Commit {
    pub revision: i64,
    pub parent: i64,
    pub state_hash: String,
    /// The operations as stored, with engine-assigned ids.
    pub ops: Vec<Op>,
    /// True when this `batch_id` was already committed and nothing new was written.
    pub retried: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Undo {
    pub revision: i64,
    pub undone_revision: i64,
    pub state_hash: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RevisionKind {
    Create,
    Edit,
    Undo,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Revision {
    pub revision: i64,
    pub parent: Option<i64>,
    pub kind: RevisionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub ops: Vec<Op>,
    pub state_hash: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    /// True for a CPU rasteriser such as llvmpipe or WARP.
    pub software: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Render {
    /// Absolute path of the PNG that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub width: u32,
    pub height: u32,
    /// SHA-256 of the packed RGB8 pixels, row by row.
    pub pixels_sha256: String,
    pub file_sha256: String,
    pub adapter: Adapter,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// Whole pixels: columns `x0..x1` and rows `y0..y1` (ends exclusive).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Inspection {
    pub layer: String,
    pub revision: i64,
    pub text: String,
    pub canvas: Canvas,
    /// The layer rasterised alone at full opacity: the tight box around every
    /// pixel that received ink, clipped to the canvas. Measured from pixels.
    pub ink_bounds: Option<PixelRect>,
    pub ink_pixels: u64,
    /// Bounds of the glyph outlines before rasterising. May leave the canvas.
    pub outline_bounds: Option<Rect>,
    /// The advance line from ascender to descender.
    pub line_box: Rect,
    /// True when the outlines extend past the canvas edge.
    pub clipped: bool,
    pub adapter: Adapter,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Replay {
    /// Revisions rebuilt from stored operations and checked against their
    /// hashes, on every branch.
    pub revisions_verified: i64,
    /// The tip of `main`, with its state.
    pub head_revision: i64,
    pub state_hash: String,
    pub state: State,
    pub branches: Vec<Branch>,
}

// ------------------------------------------------------------------ timeline results

/// Where one clip lands on the output grid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClipTiming {
    pub id: String,
    pub stream: Stream,
    pub track: u32,
    pub media: String,
    pub start: Time,
    /// `start + duration`. The clip does not own this instant.
    pub end: Time,
    pub source_in: Time,
    pub duration: Time,
    /// Output frames (video) or samples (audio) the clip covers: `first .. end_index`.
    pub first: i64,
    pub end_index: i64,
    /// False when `start` or `end` falls between output frames or samples.
    pub on_grid: bool,
}

/// A run of output frames showing one clip, or nothing when `clip` is absent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VideoSpan {
    pub first_frame: i64,
    pub end_frame: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Zero-based source frames shown by the first and last output frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_first_frame: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_last_frame: Option<i64>,
    /// Source seconds sampled by the first output frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_time: Option<Time>,
}

/// A run of output samples one audio clip contributes to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AudioSpan {
    pub first_sample: i64,
    pub end_sample: i64,
    pub clip: String,
    pub media: String,
    /// Zero-based source sample played at `first_sample`.
    pub source_first_sample: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TimelineInspection {
    pub revision: i64,
    pub state_hash: String,
    pub frame_rate: Time,
    pub audio_rate: u32,
    /// End of the last clip, in seconds.
    pub duration: Time,
    pub frames: i64,
    pub samples: i64,
    /// The inspected range, in output frames: `first_frame .. end_frame`.
    pub first_frame: i64,
    pub end_frame: i64,
    pub clips: Vec<ClipTiming>,
    pub video: Vec<VideoSpan>,
    pub audio: Vec<AudioSpan>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RangeRender {
    /// Absolute path of the file that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    /// `mkv` is lossless (FFV1, 32-bit float PCM); `mp4` is H.264 and AAC for viewing.
    pub format: String,
    pub lossless: bool,
    pub width: u32,
    pub height: u32,
    pub frame_rate: Time,
    pub first_frame: i64,
    pub end_frame: i64,
    pub audio_rate: u32,
    pub first_sample: i64,
    pub end_sample: i64,
    /// SHA-256 of every composited RGB8 frame in order, before encoding.
    pub frames_sha256: String,
    /// SHA-256 of the mixed stereo PCM as 32-bit little-endian floats, before encoding.
    pub audio_sha256: String,
    /// One SHA-256 per frame when `frame_hashes` was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_hashes: Option<Vec<String>>,
    pub file_sha256: String,
    pub video: Vec<VideoSpan>,
    pub audio: Vec<AudioSpan>,
    pub warnings: Vec<String>,
    /// Absent when no frame needed the compositor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Adapter>,
}

/// Two revisions rendered with the same settings and compared frame by frame
/// and sample by sample. Frame ranges are `[first, end)` pairs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Comparison {
    pub a: i64,
    pub b: i64,
    pub first_frame: i64,
    pub end_frame: i64,
    /// Frames whose rendered pixels differ.
    pub differing_frames: Vec<[i64; 2]>,
    /// Frames the two timelines resolve differently: the union of affected ranges.
    pub affected_frames: Vec<[i64; 2]>,
    /// Differing frames outside the affected ranges. Empty when the edit touched nothing else.
    pub unexpected_frames: Vec<[i64; 2]>,
    pub first_sample: i64,
    pub end_sample: i64,
    pub audio_identical: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_differing_sample: Option<i64>,
    pub differing_samples: i64,
    pub a_audio_sha256: String,
    pub b_audio_sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ExportNote {
    /// A clip or layer id, or the part of the project concerned.
    pub item: String,
    pub note: String,
}

/// What an export kept and what it did not. Nothing is left out silently.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ExportReport {
    /// Written as editable items with exact timing.
    pub survived: Vec<ExportNote>,
    /// Written as editable items, with timing or meaning the target may interpret differently.
    pub approximated: Vec<ExportNote>,
    /// Rendered into pixels or samples. A cuts-only export bakes nothing.
    pub baked: Vec<ExportNote>,
    /// Not in the exported file at all.
    pub dropped: Vec<ExportNote>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Export {
    /// Absolute path of the file that was written.
    pub path: String,
    pub revision: i64,
    pub state_hash: String,
    pub format: String,
    pub file_sha256: String,
    pub report: ExportReport,
}
