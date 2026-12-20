//! The SDK: typed calls over projects inside one workspace root. The MCP
//! service calls [`Workspace::execute`], which dispatches to these same methods.

use std::path::Path;

use rusqlite::Connection;

use crate::contract::*;
use crate::paths::Root;
use crate::render::{Paint, Renderer};
use crate::state::{parse_color, sha256_hex};
use crate::{image, store, text};

pub struct Workspace {
    root: Root,
    /// Created on first render and kept for the life of the workspace.
    renderer: Option<Renderer>,
}

impl Workspace {
    /// All project, asset and output paths must stay inside `root`.
    pub fn new(root: impl AsRef<Path>) -> Result<Workspace> {
        Ok(Workspace { root: Root::new(root.as_ref())?, renderer: None })
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    fn open(&self, project: &str) -> Result<Connection> {
        store::open(&self.root.existing(project, "toma")?)
    }

    pub fn project_create(&mut self, project: &str, width: u32, height: u32) -> Result<ProjectStatus> {
        let path = self.root.new_file(project, "toma")?;
        if let Err(e) = store::create(&path, Canvas { width, height }) {
            let _ = std::fs::remove_file(&path);
            return Err(e);
        }
        self.project_status(project, None)
    }

    pub fn project_status(&mut self, project: &str, revision: Option<i64>) -> Result<ProjectStatus> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let assets = store::assets(&conn)?;
        Ok(ProjectStatus {
            contract: CONTRACT_VERSION.into(),
            revision,
            head_revision: store::head(&conn)?,
            state_hash,
            state,
            embedded_bytes: assets.iter().map(|a| a.bytes).sum(),
            assets,
        })
    }

    pub fn asset_import(&mut self, project: &str, path: &str, kind: AssetKind) -> Result<AssetInfo> {
        let mut conn = self.open(project)?;
        let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let allowed: &[&str] = if kind == AssetKind::Image { &["png"] } else { &["otf", "ttf"] };
        if !allowed.contains(&extension.as_str()) {
            return Err(Error::new(Code::InvalidRequest, format!("a {kind:?} asset must be one of {allowed:?}")));
        }
        let file = self.root.existing(path, &extension)?;
        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        if size > store::MAX_ASSET_BYTES {
            return Err(Error::new(Code::InvalidRequest, format!("{path:?} is {size} bytes; the limit for an embedded asset is {}", store::MAX_ASSET_BYTES)));
        }
        let bytes = std::fs::read(&file).map_err(|e| Error::new(Code::Io, format!("reading {path:?}: {e}")))?;
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        store::import_asset(&mut conn, &name, kind, &bytes)
    }

    pub fn edit_apply(&mut self, project: &str, expected_revision: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
        store::commit(&mut self.open(project)?, expected_revision, ops, batch_id, label)
    }

    pub fn edit_undo(&mut self, project: &str, expected_revision: i64) -> Result<Undo> {
        store::undo(&mut self.open(project)?, expected_revision)
    }

    pub fn history_list(&mut self, project: &str) -> Result<Vec<Revision>> {
        store::revisions(&self.open(project)?)
    }

    /// Rebuild every revision from its stored operations and verify each hash.
    pub fn project_replay(&mut self, project: &str) -> Result<Replay> {
        let conn = self.open(project)?;
        let (head_revision, state, state_hash) = store::replay(&conn, None)?;
        Ok(Replay { revisions_verified: head_revision + 1, head_revision, state_hash, state })
    }

    fn renderer(&mut self) -> Result<&mut Renderer> {
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::new()?);
        }
        Ok(self.renderer.as_mut().unwrap())
    }

    fn draw(&mut self, conn: &Connection, state: &State, only: Option<&Title>) -> Result<Vec<u8>> {
        let background = match (&state.background, only) {
            (Some(hash), None) => Some(image::decode_png(&store::asset_bytes(conn, hash)?)?),
            _ => None,
        };
        let mut layouts = Vec::new();
        for t in state.layers.iter().filter(|t| only.is_none_or(|o| o.id == t.id)) {
            let rgb = parse_color(&t.color).ok_or_else(|| Error::new(Code::Corrupt, "stored colour is invalid"))?;
            let (color, opacity) = if only.is_some() { ([255; 3], 1.0) } else { (rgb, t.opacity as f32) };
            let layout = text::layout(&store::asset_bytes(conn, &t.font)?, t)?;
            layouts.push((layout, [color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0, opacity]));
        }
        let paints: Vec<Paint> = layouts.iter().map(|(l, color)| Paint { shapes: &l.shapes, color: *color }).collect();
        let Canvas { width, height } = state.canvas;
        self.renderer()?.render(width, height, background.as_ref(), &paints)
    }

    /// Render a revision (head when `None`) to packed RGB8 without touching disk.
    pub fn render_pixels(&mut self, project: &str, revision: Option<i64>) -> Result<(Canvas, Vec<u8>)> {
        let conn = self.open(project)?;
        let (_, state, _) = store::replay(&conn, revision)?;
        Ok((state.canvas, self.draw(&conn, &state, None)?))
    }

    pub fn render_png(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool) -> Result<Render> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let rgb = self.draw(&conn, &state, None)?;
        let Canvas { width, height } = state.canvas;
        let png = image::encode_png(width, height, &rgb)?;
        let path = self.root.write_png(output, &png, overwrite)?;
        Ok(Render {
            path: path.to_string_lossy().into_owned(),
            revision,
            state_hash,
            width,
            height,
            pixels_sha256: sha256_hex(&rgb),
            file_sha256: sha256_hex(&png),
            adapter: self.renderer()?.adapter().clone(),
        })
    }

    /// Measure one title: rasterise it alone and report where ink actually landed.
    pub fn layer_inspect(&mut self, project: &str, layer: &str, revision: Option<i64>) -> Result<Inspection> {
        let conn = self.open(project)?;
        let (revision, state, _) = store::replay(&conn, revision)?;
        let title = state.layers.iter().find(|t| t.id == layer).ok_or_else(|| {
            let ids: Vec<&str> = state.layers.iter().map(|t| t.id.as_str()).collect();
            Error::new(Code::NotFound, format!("no layer {layer:?} at revision {revision}; layers are {ids:?}"))
        })?;
        let layout = text::layout(&store::asset_bytes(&conn, &title.font)?, title)?;
        let rgb = self.draw(&conn, &state, Some(title))?;
        let Canvas { width, height } = state.canvas;
        let (mut ink_pixels, mut b) = (0u64, PixelRect { x0: u32::MAX, y0: u32::MAX, x1: 0, y1: 0 });
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            if px[0] > 0 {
                let (x, y) = (i as u32 % width, i as u32 / width);
                ink_pixels += 1;
                b = PixelRect { x0: b.x0.min(x), y0: b.y0.min(y), x1: b.x1.max(x + 1), y1: b.y1.max(y + 1) };
            }
        }
        let clipped = layout.outline_bounds.is_some_and(|o| o.x0 < 0.0 || o.y0 < 0.0 || o.x1 > width as f64 || o.y1 > height as f64);
        Ok(Inspection {
            layer: title.id.clone(),
            revision,
            text: title.text.clone(),
            canvas: state.canvas,
            ink_bounds: (ink_pixels > 0).then_some(b),
            ink_pixels,
            outline_bounds: layout.outline_bounds,
            line_box: layout.line_box,
            clipped,
            adapter: self.renderer()?.adapter().clone(),
        })
    }

    /// Run any contract request. This is the single entry point the MCP service uses.
    pub fn execute(&mut self, request: Request) -> Result<serde_json::Value> {
        fn out<T: serde::Serialize>(v: T) -> Result<serde_json::Value> {
            Ok(serde_json::to_value(v).expect("results serialise"))
        }
        match request {
            Request::ProjectCreate { project, width, height } => out(self.project_create(&project, width, height)?),
            Request::ProjectStatus { project, revision } => out(self.project_status(&project, revision)?),
            Request::AssetImport { project, path, kind } => out(self.asset_import(&project, &path, kind)?),
            Request::EditApply { project, expected_revision, ops, batch_id, label } => {
                out(self.edit_apply(&project, expected_revision, &ops, batch_id.as_deref(), label.as_deref())?)
            }
            Request::EditUndo { project, expected_revision } => out(self.edit_undo(&project, expected_revision)?),
            Request::HistoryList { project } => out(serde_json::json!({ "revisions": self.history_list(&project)? })),
            Request::RenderPng { project, output, revision, overwrite } => out(self.render_png(&project, &output, revision, overwrite)?),
            Request::LayerInspect { project, layer, revision } => out(self.layer_inspect(&project, &layer, revision)?),
            Request::ProjectReplay { project } => out(self.project_replay(&project)?),
        }
    }
}
