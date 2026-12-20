//! The versioned contract: every operation the engine accepts and every result
//! it returns. The SDK (`Workspace`) and the MCP service both speak exactly
//! these types; MCP is a transport over `Workspace::execute`.

use serde::{Deserialize, Serialize};

/// Version of this contract, independent of the crate version.
pub const CONTRACT_VERSION: &str = "0.1.0";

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
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Error {
    pub code: Code,
    pub message: String,
    /// Set on `stale_revision`: the revision to pass next time.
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
}

// ------------------------------------------------------------------ edit operations

fn white() -> String {
    "#ffffff".into()
}
fn one() -> f64 {
    1.0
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
    ProjectCreate { project: String, width: u32, height: u32 },
    ProjectStatus {
        project: String,
        #[serde(default)]
        revision: Option<i64>,
    },
    AssetImport { project: String, path: String, kind: AssetKind },
    EditApply {
        project: String,
        expected_revision: i64,
        ops: Vec<Op>,
        #[serde(default)]
        batch_id: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
    EditUndo { project: String, expected_revision: i64 },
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
}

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
pub struct ProjectStatus {
    pub contract: String,
    /// The revision described here.
    pub revision: i64,
    /// The newest revision. Pass it as `expected_revision`.
    pub head_revision: i64,
    pub state_hash: String,
    pub state: State,
    pub assets: Vec<AssetInfo>,
    pub embedded_bytes: u64,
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
    /// Revisions rebuilt from stored operations and checked against their hashes.
    pub revisions_verified: i64,
    pub head_revision: i64,
    pub state_hash: String,
    pub state: State,
}
