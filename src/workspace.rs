//! The SDK: typed calls over projects inside one workspace root. The MCP
//! service calls [`Workspace::execute`], which dispatches to these same methods.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::contract::*;
use crate::media::{Encoder, Format, FrameReader};
use crate::paths::Root;
use crate::render::{Paint, Renderer};
use crate::state::{hex, parse_color, sha256_hex};
use crate::timeline::{self, Library, Shown};
use crate::{export, image, media, shape, store, svg, text};

/// Longest range one render or comparison accepts.
const MAX_RANGE_FRAMES: i64 = 216_000;

pub struct Workspace {
    root: Root,
    /// Created on first render and kept for the life of the workspace.
    renderer: Option<Renderer>,
    /// Content hashes of media files already read, valid while size and
    /// modification time are unchanged.
    hashed: HashMap<PathBuf, (u64, SystemTime, String)>,
}

/// Most ranges or paths of one layer that are each measured from pixels in a
/// listing. Past this, ask for one by name.
const MAX_MEASURED_PARTS: usize = 64;
/// Longest path data shown in a listing of paths.
const MAX_LISTED_PATH_DATA: usize = 1024;

/// Everything that stays the same from frame to frame: layers laid out once
/// and the still background.
struct Scene {
    canvas: Canvas,
    layers: Vec<Drawn>,
    background: Option<image::Rgba>,
}

/// A layer laid out in device space.
enum Laid {
    Title(text::Layout),
    Text(shape::Line),
    Vector(svg::Doc, Vec<svg::Placed>),
}

struct Drawn {
    laid: Laid,
    /// The layer's own colour and opacity. Vector paths bring their own colour.
    color: [f32; 4],
}

fn rgba(rgb: [u8; 3], alpha: f64) -> [f32; 4] {
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, alpha as f32]
}

const MASK: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

impl Drawn {
    /// The layer as it appears in a frame.
    fn paints(&self) -> Vec<Paint<'_>> {
        match &self.laid {
            Laid::Title(l) => vec![Paint { shapes: l.shapes.iter().collect(), color: self.color, even_odd: false }],
            Laid::Text(l) => vec![Paint { shapes: l.glyphs.iter().map(|g| &g.shape).collect(), color: self.color, even_odd: false }],
            Laid::Vector(_, paths) => paths
                .iter()
                .filter_map(|p| p.fill.map(|fill| Paint { shapes: vec![&p.shape], color: rgba(fill, p.opacity * self.color[3] as f64), even_odd: p.even_odd }))
                .collect(),
        }
    }

    /// The layer, or the listed glyphs or paths of it, alone in opaque white:
    /// what `layer_inspect` rasterises to find where ink lands.
    fn mask(&self, parts: Option<&[usize]>) -> Vec<Paint<'_>> {
        let wanted = |i: usize| parts.is_none_or(|p| p.contains(&i));
        match &self.laid {
            Laid::Title(l) => vec![Paint { shapes: l.shapes.iter().collect(), color: MASK, even_odd: false }],
            Laid::Text(l) => vec![Paint { shapes: l.glyphs.iter().enumerate().filter(|(i, _)| wanted(*i)).map(|(_, g)| &g.shape).collect(), color: MASK, even_odd: false }],
            Laid::Vector(_, paths) => {
                paths.iter().enumerate().filter(|(i, p)| wanted(*i) && p.fill.is_some()).map(|(_, p)| Paint { shapes: vec![&p.shape], color: MASK, even_odd: p.even_odd }).collect()
            }
        }
    }
}

fn union(a: Option<Rect>, b: Rect) -> Option<Rect> {
    Some(a.map_or(b, |u| Rect { x0: u.x0.min(b.x0), y0: u.y0.min(b.y0), x1: u.x1.max(b.x1), y1: u.y1.max(b.y1) }))
}

fn file_sha256(file: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(file)?;
    let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex(&hasher.finalize())),
            n => hasher.update(&buf[..n]),
        }
    }
}

fn pcm_bytes(pcm: &[f32]) -> Vec<u8> {
    pcm.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl Workspace {
    /// All project, asset and output paths must stay inside `root`.
    pub fn new(root: impl AsRef<Path>) -> Result<Workspace> {
        Ok(Workspace { root: Root::new(root.as_ref())?, renderer: None, hashed: HashMap::new() })
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    fn open(&self, project: &str) -> Result<Connection> {
        store::open(&self.root.existing(project, "toma")?)
    }

    /// A project for stills: a canvas and titles, no timeline.
    pub fn project_create(&mut self, project: &str, width: u32, height: u32) -> Result<ProjectStatus> {
        self.create(project, width, height, None)
    }

    /// A project with a timeline at an exact frame rate, such as
    /// `Time::int(30)` or 30000/1001. `audio_rate` defaults to 48000.
    pub fn project_create_timeline(&mut self, project: &str, width: u32, height: u32, frame_rate: Time, audio_rate: Option<u32>) -> Result<ProjectStatus> {
        self.create(project, width, height, Some(Timeline { frame_rate, audio_rate: audio_rate.unwrap_or(48000), clips: Vec::new() }))
    }

    fn create(&mut self, project: &str, width: u32, height: u32, timeline: Option<Timeline>) -> Result<ProjectStatus> {
        let path = self.root.new_file(project, "toma")?;
        if let Err(e) = store::create(&path, Canvas { width, height }, timeline) {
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
            branches: store::branches(&conn)?,
            media: {
                let mut media: Vec<MediaInfo> = store::media_library(&conn)?.into_values().map(|m| m.info).collect();
                media.sort_by(|a, b| (&a.name, &a.hash).cmp(&(&b.name, &b.hash)));
                media
            },
        })
    }

    pub fn asset_import(&mut self, project: &str, path: &str, kind: AssetKind) -> Result<AssetInfo> {
        let mut conn = self.open(project)?;
        let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let allowed: &[&str] = match kind {
            AssetKind::Image => &["png"],
            AssetKind::Font => &["otf", "ttf"],
            AssetKind::Svg => &["svg"],
        };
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

    /// Link a video or audio file by content hash and index it. The file
    /// stays where it is; the project records its hash, where it was seen and
    /// its frame times. Importing the same bytes from a new place relinks it.
    pub fn media_import(&mut self, project: &str, path: &str) -> Result<MediaInfo> {
        let mut conn = self.open(project)?;
        let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !media::EXTENSIONS.contains(&extension.as_str()) {
            return Err(Error::new(Code::InvalidRequest, format!("media must be one of {:?}", media::EXTENSIONS)));
        }
        let file = self.root.existing(path, &extension)?;
        let hash = self.hash_of(&file)?;
        let relative = file.strip_prefix(self.root.path()).unwrap_or(&file).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        let (info, index) = media::probe(&file, &hash, &name, &relative, bytes)?;
        store::import_media(&mut conn, &info, &index)?;
        Ok(info)
    }

    fn hash_of(&mut self, file: &Path) -> Result<String> {
        let io = |e: std::io::Error| Error::new(Code::Io, format!("reading {}: {e}", file.display()));
        let meta = std::fs::metadata(file).map_err(io)?;
        let stamp = (meta.len(), meta.modified().map_err(io)?);
        if let Some((len, modified, hash)) = self.hashed.get(file) {
            if (*len, *modified) == stamp {
                return Ok(hash.clone());
            }
        }
        let hash = file_sha256(file).map_err(io)?;
        self.hashed.insert(file.to_path_buf(), (stamp.0, stamp.1, hash.clone()));
        Ok(hash)
    }

    /// The file behind a media record, verified by content. A missing or
    /// changed file is an error naming the exact media needed; nothing else
    /// is ever used in its place.
    fn locate(&mut self, media: &MediaInfo) -> Result<PathBuf> {
        let extension = Path::new(&media.path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let wanted = format!("media {:?} (sha256 {})", media.name, media.hash);
        let file = self
            .root
            .existing(&media.path, &extension)
            .map_err(|_| Error::new(Code::NotFound, format!("{wanted} is not at {:?}; restore the file, or import it from where it is now with media_import", media.path)))?;
        let found = self.hash_of(&file)?;
        if found != media.hash {
            return Err(Error::new(Code::NotFound, format!("the file at {:?} has changed since it was imported (sha256 is now {found}); {wanted} is needed and a different file is never used in its place", media.path)));
        }
        Ok(file)
    }

    /// Edit `main`.
    pub fn edit_apply(&mut self, project: &str, expected_revision: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
        self.edit_apply_on(project, store::MAIN, expected_revision, ops, batch_id, label)
    }

    /// Commit a batch at the tip of a branch. `expected_revision` must be that tip.
    pub fn edit_apply_on(&mut self, project: &str, branch: &str, expected_revision: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
        store::commit(&mut self.open(project)?, branch, expected_revision, ops, batch_id, label)
    }

    pub fn edit_undo(&mut self, project: &str, expected_revision: i64) -> Result<Undo> {
        self.edit_undo_on(project, store::MAIN, expected_revision)
    }

    pub fn edit_undo_on(&mut self, project: &str, branch: &str, expected_revision: i64) -> Result<Undo> {
        store::undo(&mut self.open(project)?, branch, expected_revision)
    }

    /// Start a named version at any saved revision. Existing branches are untouched.
    pub fn branch_create(&mut self, project: &str, name: &str, revision: i64) -> Result<Branch> {
        store::branch_create(&mut self.open(project)?, name, revision)
    }

    pub fn branch_list(&mut self, project: &str) -> Result<Vec<Branch>> {
        store::branches(&self.open(project)?)
    }

    pub fn history_list(&mut self, project: &str) -> Result<Vec<Revision>> {
        store::revisions(&self.open(project)?)
    }

    /// Rebuild every revision on every branch from its stored operations and verify each hash.
    pub fn project_replay(&mut self, project: &str) -> Result<Replay> {
        let conn = self.open(project)?;
        let revisions_verified = store::verify(&conn)?;
        let (head_revision, state, state_hash) = store::replay(&conn, None)?;
        Ok(Replay { revisions_verified, head_revision, state_hash, state, branches: store::branches(&conn)? })
    }

    fn renderer(&mut self) -> Result<&mut Renderer> {
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::new()?);
        }
        Ok(self.renderer.as_mut().unwrap())
    }

    /// Lay one layer out in device space: shape its text, or place its paths.
    fn lay(conn: &Connection, layer: &Layer) -> Result<Drawn> {
        let stored = |color: &str, opacity: f64| parse_color(color).map(|rgb| rgba(rgb, opacity)).ok_or_else(|| Error::new(Code::Corrupt, "stored colour is invalid"));
        Ok(match layer {
            Layer::Title(t) => Drawn { laid: Laid::Title(text::layout(&store::asset_bytes(conn, &t.font)?, t)?), color: stored(&t.color, t.opacity)? },
            Layer::Text(t) => {
                let fonts = std::iter::once(&t.font).chain(&t.fallback).map(|hash| store::asset_bytes(conn, hash)).collect::<Result<Vec<_>>>()?;
                let fonts: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
                Drawn { laid: Laid::Text(shape::layout(&fonts, t)?), color: stored(&t.color, t.opacity)? }
            }
            Layer::Vector(v) => {
                let doc = svg::parse(&store::asset_bytes(conn, &v.svg)?)?;
                let paths = svg::place(&doc, v)?;
                Drawn { laid: Laid::Vector(doc, paths), color: [0.0, 0.0, 0.0, v.opacity as f32] }
            }
        })
    }

    fn scene(&mut self, conn: &Connection, state: &State) -> Result<Scene> {
        let background = match &state.background {
            Some(hash) => Some(image::decode_png(&store::asset_bytes(conn, hash)?)?),
            None => None,
        };
        let layers = state.layers.iter().map(|l| Self::lay(conn, l)).collect::<Result<Vec<_>>>()?;
        Ok(Scene { canvas: state.canvas, layers, background })
    }

    /// Composite the scene over `picture`, or over the still background when there is none.
    fn composite(&mut self, scene: &Scene, picture: Option<&image::Rgba>) -> Result<Vec<u8>> {
        let paints: Vec<Paint> = scene.layers.iter().flat_map(Drawn::paints).collect();
        self.renderer()?.render(scene.canvas.width, scene.canvas.height, picture.or(scene.background.as_ref()), &paints)
    }

    fn draw(&mut self, conn: &Connection, state: &State) -> Result<Vec<u8>> {
        let scene = self.scene(conn, state)?;
        self.composite(&scene, None)
    }

    /// Rasterise a mask on an empty canvas and box the pixels that got ink.
    fn ink(&mut self, canvas: Canvas, mask: &[Paint]) -> Result<(Option<PixelRect>, u64)> {
        let rgb = self.renderer()?.render(canvas.width, canvas.height, None, mask)?;
        let (mut pixels, mut b) = (0u64, PixelRect { x0: u32::MAX, y0: u32::MAX, x1: 0, y1: 0 });
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            if px[0] > 0 {
                let (x, y) = (i as u32 % canvas.width, i as u32 / canvas.width);
                pixels += 1;
                b = PixelRect { x0: b.x0.min(x), y0: b.y0.min(y), x1: b.x1.max(x + 1), y1: b.y1.max(y + 1) };
            }
        }
        Ok(((pixels > 0).then_some(b), pixels))
    }

    /// Render output frames `first .. end` of a timeline, handing each to
    /// `sink` as packed RGB8. Returns what every frame showed and whether the
    /// compositor ran. A source frame the size of the canvas with nothing
    /// over it is passed through untouched, which is what the compositor
    /// would produce.
    fn frames(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, end: i64, mut sink: impl FnMut(i64, &[u8]) -> Result<()>) -> Result<(Vec<Shown>, bool)> {
        let tl = timeline::of(state)?;
        let shown = timeline::video(tl, library, first, end)?;
        let scene = self.scene(conn, state)?;
        let Canvas { width, height } = scene.canvas;
        let plain = scene.layers.is_empty();
        let mut composited = false;
        // Frames with no clip all look the same: the still under the titles, or black.
        let mut empty: Option<Vec<u8>> = None;
        let mut reader: Option<(usize, FrameReader)> = None;
        for (offset, what) in shown.iter().enumerate() {
            let k = first + offset as i64;
            let Some((clip, source)) = *what else {
                if empty.is_none() {
                    empty = Some(if plain && scene.background.is_none() {
                        vec![0; width as usize * height as usize * 3]
                    } else {
                        composited = true;
                        self.composite(&scene, None)?
                    });
                }
                sink(k, empty.as_ref().unwrap())?;
                continue;
            };
            let info = &library[&tl.clips[clip].media].info;
            let video = info.video.as_ref().ok_or_else(|| Error::new(Code::Corrupt, format!("media {} has no video index", info.hash)))?;
            if !reader.as_ref().is_some_and(|(c, r)| *c == clip && r.reaches(source)) {
                // One decoder per run of frames from the same clip; it stops at the last frame the run needs.
                let last = shown[offset..].iter().map_while(|s| s.filter(|(c, _)| *c == clip)).map(|(_, f)| f).max().unwrap_or(source);
                let file = self.locate(info)?;
                reader = Some((clip, FrameReader::open(&file, video.width, video.height, source, last)?));
            }
            let rgb = reader.as_mut().unwrap().1.frame(source)?;
            if plain && (video.width, video.height) == (width, height) {
                sink(k, rgb)?;
            } else {
                let picture = image::Rgba { width: video.width, height: video.height, data: rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
                composited = true;
                sink(k, &self.composite(&scene, Some(&picture))?)?;
            }
        }
        Ok((shown, composited))
    }

    /// Mix output samples `first .. end` to interleaved stereo floats. Each
    /// clip is a whole-sample copy of its source; overlapping clips are summed
    /// in timeline order. A sample only one clip touches is that clip's
    /// sample, bit for bit.
    fn mix(&mut self, tl: &Timeline, library: &Library, first: i64, end: i64) -> Result<(Vec<f32>, Vec<AudioSpan>)> {
        let spans = timeline::audio_spans(tl, library, first, end)?;
        let count = (end - first).max(0) as usize;
        let (mut out, mut written) = (vec![0f32; count * 2], vec![false; count]);
        for span in &spans {
            let info = &library[&span.media].info;
            let channels = info.audio.as_ref().map(|a| a.channels).unwrap_or(2);
            // Source positions before the first sample are silence.
            let skip = (-span.source_first_sample).max(0);
            let length = span.end_sample - span.first_sample - skip;
            if length <= 0 {
                continue;
            }
            let file = self.locate(info)?;
            let from = span.source_first_sample + skip;
            let pcm = media::decode_audio(&file, channels, from, from + length)?;
            let at = (span.first_sample - first + skip) as usize;
            for (i, frame) in pcm.chunks_exact(2).enumerate() {
                let o = at + i;
                if written[o] {
                    out[o * 2] += frame[0];
                    out[o * 2 + 1] += frame[1];
                } else {
                    out[o * 2] = frame[0];
                    out[o * 2 + 1] = frame[1];
                    written[o] = true;
                }
            }
        }
        Ok((out, spans))
    }

    /// Resolve a revision's timeline without rendering: where every clip
    /// lands on the output grid, which source frames and samples each run of
    /// output uses, and what deserves a look.
    pub fn timeline_inspect(&mut self, project: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>) -> Result<TimelineInspection> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let tl = timeline::of(&state)?;
        let library = store::media_library(&conn)?;
        let frames = timeline::frames(tl)?;
        let (first_frame, end_frame) = if frames == 0 { (0, 0) } else { timeline::frame_range(tl, start, end)? };
        let shown = timeline::video(tl, &library, first_frame, end_frame)?;
        let video = timeline::video_spans(tl, &shown, first_frame)?;
        let audio = timeline::audio_spans(tl, &library, timeline::sample_at_frame(tl, first_frame)?, timeline::sample_at_frame(tl, end_frame)?)?;
        let clips = tl.clips.iter().map(|c| timeline::clip_timing(tl, c)).collect::<Result<Vec<_>>>()?;
        let duration = timeline::duration(tl)?;
        Ok(TimelineInspection {
            revision,
            state_hash,
            frame_rate: tl.frame_rate,
            audio_rate: tl.audio_rate,
            duration,
            frames,
            samples: duration.times(Time::int(tl.audio_rate as i64))?.ceil(),
            first_frame,
            end_frame,
            warnings: timeline::warnings(tl, &library, &clips, &video),
            clips,
            video,
            audio,
        })
    }

    /// Render a time range of a revision with picture and sound. The range is
    /// widened to whole frames and defaults to the whole timeline. `.mkv`
    /// output is lossless and decodes to exactly the frames and samples
    /// hashed here; `.mp4` is for viewing.
    #[allow(clippy::too_many_arguments)]
    pub fn render_range(&mut self, project: &str, output: &str, revision: Option<i64>, start: Option<Time>, end: Option<Time>, overwrite: bool, frame_hashes: bool) -> Result<RangeRender> {
        let format = match Path::new(output).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("mkv") => Format::Mkv,
            Some("mp4") => Format::Mp4,
            _ => return Err(Error::new(Code::InvalidRequest, "output must end in .mkv (lossless, for checking) or .mp4 (H.264 and AAC, for viewing)")),
        };
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let tl = timeline::of(&state)?;
        let library = store::media_library(&conn)?;
        let (first_frame, end_frame) = timeline::frame_range(tl, start, end)?;
        if end_frame - first_frame > MAX_RANGE_FRAMES {
            return Err(Error::new(Code::InvalidRequest, format!("a render is limited to {MAX_RANGE_FRAMES} frames; choose a shorter range")));
        }
        let Canvas { width, height } = state.canvas;
        if format == Format::Mp4 && (width % 2 == 1 || height % 2 == 1) {
            return Err(Error::new(Code::InvalidRequest, "an .mp4 needs even canvas dimensions; render to .mkv instead"));
        }
        let (first_sample, end_sample) = (timeline::sample_at_frame(tl, first_frame)?, timeline::sample_at_frame(tl, end_frame)?);
        let pending = self.root.begin(output, format.extension(), overwrite)?;
        let (pcm, audio) = self.mix(tl, &library, first_sample, end_sample)?;
        let pcm = pcm_bytes(&pcm);
        std::fs::write(pending.side(), &pcm).map_err(|e| Error::new(Code::Io, format!("writing audio: {e}")))?;

        let mut encoder = Encoder::start(pending.tmp(), format, width, height, tl.frame_rate, pending.side(), tl.audio_rate)?;
        let mut all = Sha256::new();
        let mut each = frame_hashes.then(Vec::new);
        let (shown, composited) = self.frames(&conn, &state, &library, first_frame, end_frame, |_, rgb| {
            all.update(rgb);
            if let Some(each) = each.as_mut() {
                each.push(sha256_hex(rgb));
            }
            encoder.frame(rgb)
        })?;
        encoder.finish()?;
        let file_sha256 = file_sha256(pending.tmp()).map_err(|e| Error::new(Code::Io, format!("reading the render back: {e}")))?;
        let path = pending.commit()?;
        let video = timeline::video_spans(tl, &shown, first_frame)?;
        let clips = tl.clips.iter().map(|c| timeline::clip_timing(tl, c)).collect::<Result<Vec<_>>>()?;
        Ok(RangeRender {
            path: path.to_string_lossy().into_owned(),
            revision,
            state_hash,
            format: format.extension().into(),
            lossless: format == Format::Mkv,
            width,
            height,
            frame_rate: tl.frame_rate,
            first_frame,
            end_frame,
            audio_rate: tl.audio_rate,
            first_sample,
            end_sample,
            frames_sha256: hex(&all.finalize()),
            audio_sha256: sha256_hex(&pcm),
            frame_hashes: each,
            file_sha256,
            warnings: timeline::warnings(tl, &library, &clips, &video),
            video,
            audio,
            adapter: if composited { Some(self.renderer()?.adapter().clone()) } else { None },
        })
    }

    /// Render two revisions over the same range with the same settings and
    /// compare them: every frame's pixels and every sample of the mix. Also
    /// reports which frames the two timelines resolve differently, so a
    /// difference anywhere else stands out.
    pub fn render_compare(&mut self, project: &str, a: i64, b: i64, start: Option<Time>, end: Option<Time>) -> Result<Comparison> {
        let conn = self.open(project)?;
        let (_, state_a, _) = store::replay(&conn, Some(a))?;
        let (_, state_b, _) = store::replay(&conn, Some(b))?;
        let (tl_a, tl_b) = (timeline::of(&state_a)?, timeline::of(&state_b)?);
        let library = store::media_library(&conn)?;
        // The range covers whichever version is longer.
        let longer = if timeline::frames(tl_a)? >= timeline::frames(tl_b)? { tl_a } else { tl_b };
        let (first_frame, end_frame) = timeline::frame_range(longer, start, end)?;
        if end_frame - first_frame > MAX_RANGE_FRAMES {
            return Err(Error::new(Code::InvalidRequest, format!("a comparison is limited to {MAX_RANGE_FRAMES} frames; choose a shorter range")));
        }
        let render = |ws: &mut Workspace, state: &State| -> Result<(Vec<Shown>, Vec<[u8; 32]>)> {
            let mut hashes = Vec::new();
            let (shown, _) = ws.frames(&conn, state, &library, first_frame, end_frame, |_, rgb| {
                hashes.push(Sha256::digest(rgb).into());
                Ok(())
            })?;
            Ok((shown, hashes))
        };
        let (shown_a, pixels_a) = render(self, &state_a)?;
        let (shown_b, pixels_b) = render(self, &state_b)?;
        let differing: Vec<bool> = pixels_a.iter().zip(&pixels_b).map(|(x, y)| x != y).collect();
        // What a frame draws from: its media and source frame, not the clip id.
        let source = |tl: &Timeline, s: &Shown| s.map(|(clip, frame)| (tl.clips[clip].media.clone(), frame));
        let scene_differs = state_a.layers != state_b.layers || state_a.background != state_b.background || state_a.canvas != state_b.canvas;
        let affected: Vec<bool> = shown_a.iter().zip(&shown_b).map(|(x, y)| scene_differs || source(tl_a, x) != source(tl_b, y)).collect();

        let (first_sample, end_sample) = (timeline::sample_at_frame(longer, first_frame)?, timeline::sample_at_frame(longer, end_frame)?);
        let (pcm_a, _) = self.mix(tl_a, &library, first_sample, end_sample)?;
        let (pcm_b, _) = self.mix(tl_b, &library, first_sample, end_sample)?;
        let differs = |i: usize| pcm_a[i * 2].to_bits() != pcm_b[i * 2].to_bits() || pcm_a[i * 2 + 1].to_bits() != pcm_b[i * 2 + 1].to_bits();
        let samples = pcm_a.len() / 2;
        let first_differing = (0..samples).find(|i| differs(*i));
        Ok(Comparison {
            a,
            b,
            first_frame,
            end_frame,
            differing_frames: timeline::runs(first_frame, differing.iter().copied()),
            affected_frames: timeline::runs(first_frame, affected.iter().copied()),
            unexpected_frames: timeline::runs(first_frame, differing.iter().zip(&affected).map(|(d, a)| *d && !*a)),
            first_sample,
            end_sample,
            audio_identical: first_differing.is_none(),
            first_differing_sample: first_differing.map(|i| first_sample + i as i64),
            differing_samples: (0..samples).filter(|i| differs(*i)).count() as i64,
            a_audio_sha256: sha256_hex(&pcm_bytes(&pcm_a)),
            b_audio_sha256: sha256_hex(&pcm_bytes(&pcm_b)),
        })
    }

    /// Write a revision as a cuts-only OpenTimelineIO file another editor can
    /// open, with a report of what the file keeps. The project and its
    /// history are not touched. Media links are relative to the exported file
    /// unless `absolute_media_paths` is set.
    pub fn timeline_export(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool, absolute_media_paths: bool) -> Result<Export> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let library = store::media_library(&conn)?;
        let pending = self.root.begin(output, "otio", overwrite)?;
        let root = self.root.path().to_path_buf();
        let from = pending.tmp().parent().unwrap_or(&root).to_path_buf();
        let url = |m: &MediaInfo| {
            let file = root.join(&m.path);
            if absolute_media_paths {
                let encoded: String = file.to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
                return format!("file://{encoded}");
            }
            let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), file.components().collect());
            let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            let up = std::iter::repeat_n("..".to_string(), a.len() - shared);
            up.chain(b[shared..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned())).collect::<Vec<_>>().join("/")
        };
        let name = Path::new(project).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (doc, mut report) = export::otio(&format!("{name} r{revision}"), &state, &library, &url)?;
        let mut used: Vec<&MediaInfo> = library.values().map(|m| &m.info).filter(|m| timeline::of(&state).is_ok_and(|tl| tl.clips.iter().any(|c| c.media == m.hash))).collect();
        used.sort_by(|a, b| a.hash.cmp(&b.hash));
        for m in used {
            if let Err(e) = self.locate(m) {
                report.dropped.push(ExportNote { item: m.hash.clone(), note: format!("the link will not resolve: {}", e.message) });
            }
        }
        let bytes = serde_json::to_vec_pretty(&doc).expect("timeline serialises");
        std::fs::write(pending.tmp(), &bytes).map_err(|e| Error::new(Code::Io, format!("writing {output:?}: {e}")))?;
        let path = pending.commit()?;
        Ok(Export { path: path.to_string_lossy().into_owned(), revision, state_hash, format: "otio".into(), file_sha256: sha256_hex(&bytes), report })
    }

    /// Render a revision (head when `None`) to packed RGB8 without touching disk.
    pub fn render_pixels(&mut self, project: &str, revision: Option<i64>) -> Result<(Canvas, Vec<u8>)> {
        let conn = self.open(project)?;
        let (_, state, _) = store::replay(&conn, revision)?;
        Ok((state.canvas, self.draw(&conn, &state)?))
    }

    pub fn render_png(&mut self, project: &str, output: &str, revision: Option<i64>, overwrite: bool) -> Result<Render> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        let rgb = self.draw(&conn, &state)?;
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

    /// Measure one layer: rasterise it alone and report where ink actually
    /// landed. A text layer also reports how it was shaped and where each
    /// named range sits; a vector layer lists its paths.
    pub fn layer_inspect(&mut self, project: &str, layer: &str, revision: Option<i64>) -> Result<Inspection> {
        self.layer_inspect_part(project, layer, revision, None, None)
    }

    /// [`Workspace::layer_inspect`], narrowed to one named range of a text
    /// layer or one path of a vector layer.
    pub fn layer_inspect_part(&mut self, project: &str, layer: &str, revision: Option<i64>, range: Option<&str>, path: Option<&str>) -> Result<Inspection> {
        let conn = self.open(project)?;
        let (revision, state, _) = store::replay(&conn, revision)?;
        let found = state.layers.iter().find(|l| l.id() == layer).ok_or_else(|| {
            let ids: Vec<&str> = state.layers.iter().map(|l| l.id()).collect();
            Error::new(Code::NotFound, format!("no layer {layer:?} at revision {revision}; layers are {ids:?}"))
        })?;
        match (found.kind(), range, path) {
            (kind, Some(_), _) if kind != LayerKind::Text => return Err(Error::new(Code::InvalidRequest, format!("range selects part of a text layer; {layer:?} is a {kind:?} layer"))),
            (kind, _, Some(_)) if kind != LayerKind::Vector => return Err(Error::new(Code::InvalidRequest, format!("path selects part of a vector layer; {layer:?} is a {kind:?} layer"))),
            _ => {}
        }
        let canvas = state.canvas;
        let drawn = Self::lay(&conn, found)?;
        let (ink_bounds, ink_pixels) = self.ink(canvas, &drawn.mask(None))?;
        let mut seen = Inspection {
            layer: layer.to_string(),
            kind: found.kind(),
            revision,
            text: String::new(),
            canvas,
            ink_bounds,
            ink_pixels,
            outline_bounds: None,
            line_box: Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 },
            clipped: false,
            shaping: None,
            ranges: Vec::new(),
            paths: Vec::new(),
            adapter: self.renderer()?.adapter().clone(),
        };
        match (&drawn.laid, found) {
            (Laid::Title(layout), Layer::Title(t)) => {
                seen.text = t.text.clone();
                seen.outline_bounds = layout.outline_bounds;
                seen.line_box = layout.line_box;
            }
            (Laid::Text(line), Layer::Text(t)) => {
                seen.text = t.text.clone();
                seen.outline_bounds = line.outline_bounds;
                seen.line_box = line.line_box;
                let font = |index: usize| if index == 0 { t.font.clone() } else { t.fallback[index - 1].clone() };
                seen.shaping = Some(ShapingInspection {
                    direction: if line.rtl_base { Direction::Rtl } else { Direction::Ltr },
                    width: line.width,
                    runs: line.runs.iter().map(|r| RunInspection { start: r.start, end: r.end, script: r.script.clone(), rtl: r.rtl, font: font(r.font) }).collect(),
                    clusters: line
                        .clusters
                        .iter()
                        .map(|c| ClusterInspection {
                            start: c.start,
                            end: c.end,
                            text: shape::slice(&t.text, c.start, c.end),
                            glyphs: line.glyphs[c.glyphs.clone()].iter().map(|g| g.name.clone()).collect(),
                            font: font(c.font),
                            x0: c.x0,
                            x1: c.x1,
                            rtl: c.rtl,
                        })
                        .collect(),
                });
                if let Some(wanted) = range {
                    if !t.ranges.iter().any(|r| r.id == wanted) {
                        let ids: Vec<&str> = t.ranges.iter().map(|r| r.id.as_str()).collect();
                        return Err(Error::new(Code::NotFound, format!("layer {layer:?} has no range {wanted:?}; its ranges are {ids:?}")));
                    }
                }
                let measure_all = t.ranges.len() <= MAX_MEASURED_PARTS;
                for r in t.ranges.iter().filter(|r| range.is_none_or(|wanted| wanted == r.id)) {
                    let span = shape::span(line, &t.text, r.start, r.end);
                    let glyphs: Vec<usize> = span.clusters.iter().flat_map(|c| line.clusters[*c].glyphs.clone()).collect();
                    let ink = if measure_all || range.is_some() { Some(self.ink(canvas, &drawn.mask(Some(&glyphs)))?) } else { None };
                    seen.ranges.push(RangeInspection {
                        id: r.id.clone(),
                        start: r.start,
                        end: r.end,
                        text: shape::slice(&t.text, r.start, r.end),
                        rects: span.rects,
                        whole_clusters: span.whole_clusters,
                        outline_bounds: span.outline_bounds,
                        ink_bounds: ink.and_then(|i| i.0),
                        ink_pixels: ink.map(|i| i.1),
                    });
                }
            }
            (Laid::Vector(doc, paths), Layer::Vector(v)) => {
                seen.line_box = svg::view_rect(doc, v.x, v.y, v.scale);
                seen.outline_bounds = paths.iter().filter(|p| !p.shape.is_empty()).fold(None, |u, p| union(u, p.shape.bounds));
                if let Some(wanted) = path {
                    if !paths.iter().any(|p| p.id == wanted) {
                        let ids: Vec<&str> = paths.iter().take(24).map(|p| p.id.as_str()).collect();
                        return Err(Error::new(Code::NotFound, format!("layer {layer:?} has no path {wanted:?}; its first paths are {ids:?}")));
                    }
                }
                let measure_all = paths.len() <= MAX_MEASURED_PARTS;
                for (index, p) in paths.iter().enumerate().filter(|(_, p)| path.is_none_or(|wanted| wanted == p.id)) {
                    let ink = if measure_all || path.is_some() { Some(self.ink(canvas, &drawn.mask(Some(&[index])))?) } else { None };
                    seen.paths.push(PathInspection {
                        id: p.id.clone(),
                        edited: p.edited,
                        d: (path.is_some() || p.d.len() <= MAX_LISTED_PATH_DATA).then(|| p.d.clone()),
                        d_bytes: p.d.len() as u64,
                        fill: svg::fill_text(p.fill),
                        opacity: p.opacity,
                        fill_rule: if p.even_odd { "evenodd" } else { "nonzero" }.into(),
                        outline_bounds: (!p.shape.is_empty()).then_some(p.shape.bounds),
                        ink_bounds: ink.and_then(|i| i.0),
                        ink_pixels: ink.map(|i| i.1),
                    });
                }
            }
            _ => unreachable!("a layer is laid out as its own kind"),
        }
        seen.clipped = seen.outline_bounds.is_some_and(|o| o.x0 < 0.0 || o.y0 < 0.0 || o.x1 > canvas.width as f64 || o.y1 > canvas.height as f64);
        Ok(seen)
    }

    /// Run any contract request. This is the single entry point the MCP service uses.
    pub fn execute(&mut self, request: Request) -> Result<serde_json::Value> {
        fn out<T: serde::Serialize>(v: T) -> Result<serde_json::Value> {
            Ok(serde_json::to_value(v).expect("results serialise"))
        }
        match request {
            Request::ProjectCreate { project, width, height, frame_rate, audio_rate } => match frame_rate {
                Some(frame_rate) => out(self.project_create_timeline(&project, width, height, frame_rate, audio_rate)?),
                None if audio_rate.is_some() => Err(Error::new(Code::InvalidRequest, "audio_rate needs frame_rate")),
                None => out(self.project_create(&project, width, height)?),
            },
            Request::ProjectStatus { project, revision } => out(self.project_status(&project, revision)?),
            Request::AssetImport { project, path, kind } => out(self.asset_import(&project, &path, kind)?),
            Request::MediaImport { project, path } => out(self.media_import(&project, &path)?),
            Request::BranchCreate { project, name, revision } => out(self.branch_create(&project, &name, revision)?),
            Request::EditApply { project, expected_revision, ops, batch_id, label, branch } => {
                out(self.edit_apply_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision, &ops, batch_id.as_deref(), label.as_deref())?)
            }
            Request::EditUndo { project, expected_revision, branch } => out(self.edit_undo_on(&project, branch.as_deref().unwrap_or(store::MAIN), expected_revision)?),
            Request::HistoryList { project } => out(serde_json::json!({ "revisions": self.history_list(&project)?, "branches": self.branch_list(&project)? })),
            Request::TimelineInspect { project, revision, start, end } => out(self.timeline_inspect(&project, revision, start, end)?),
            Request::RenderRange { project, output, revision, start, end, overwrite, frame_hashes } => out(self.render_range(&project, &output, revision, start, end, overwrite, frame_hashes)?),
            Request::RenderCompare { project, a, b, start, end } => out(self.render_compare(&project, a, b, start, end)?),
            Request::TimelineExport { project, output, revision, overwrite, absolute_media_paths } => out(self.timeline_export(&project, &output, revision, overwrite, absolute_media_paths)?),
            Request::RenderPng { project, output, revision, overwrite } => out(self.render_png(&project, &output, revision, overwrite)?),
            Request::LayerInspect { project, layer, revision, range, path } => out(self.layer_inspect_part(&project, &layer, revision, range.as_deref(), path.as_deref())?),
            Request::ProjectReplay { project } => out(self.project_replay(&project)?),
        }
    }
}
