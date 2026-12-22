//! What an app needs while a hand edits a frame: the frame without some of
//! what is in it, those alone with nothing behind them, and where everything
//! lies.

use std::collections::HashMap;

use super::{union, Drawn, Laid, Workspace};
use crate::contract::*;
use crate::image::{self, Rgba};
use crate::{audio, order, pose, store, svg, timeline};

/// Stands for a white still in a state made here. No asset has this hash.
const WHITE: &str = "tomada:white";

/// The still a state made here asks for, when it is not one of the project's.
pub(super) fn still(hash: &str) -> Option<Rgba> {
    (hash == WHITE).then(|| Rgba {
        width: 1,
        height: 1,
        data: vec![255; 4],
    })
}

fn invalid(what: impl Into<String>) -> Error {
    Error::new(Code::InvalidRequest, what)
}

/// Refuse a name nothing in the state has.
fn known(state: &State, items: &[DrawnItem]) -> Result<()> {
    for item in items {
        let found = match item {
            DrawnItem::Layer(id) => state.layers.iter().any(|l| l.id() == id),
            DrawnItem::Clip(id) => state.timeline.iter().flat_map(|tl| &tl.clips).any(|c| c.id == *id && c.stream == Stream::Video),
        };
        if !found {
            let (kind, id) = match item {
                DrawnItem::Layer(id) => ("layer", id),
                DrawnItem::Clip(id) => ("video clip", id),
            };
            return Err(Error::new(Code::NotFound, format!("there is no {kind} {id:?} at this revision")));
        }
    }
    Ok(())
}

/// The state with only the layers and video clips `keep` says. A dissolve
/// goes with either of its clips.
fn picked(state: &State, keep: impl Fn(&DrawnItem) -> bool) -> State {
    let mut state = state.clone();
    state.layers.retain(|l| keep(&DrawnItem::Layer(l.id().to_string())));
    if let Some(tl) = &mut state.timeline {
        tl.clips.retain(|c| c.stream == Stream::Video && keep(&DrawnItem::Clip(c.id.clone())));
        let clips = &tl.clips;
        tl.transitions.retain(|t| [&t.from, &t.to].iter().all(|id| clips.iter().any(|c| c.id == **id)));
    }
    state
}

/// The state without `items`, as if they were hidden.
pub(super) fn without(state: &State, items: &[DrawnItem]) -> Result<State> {
    known(state, items)?;
    Ok(picked(state, |item| !items.contains(item)))
}

/// `items` alone, on `backdrop`.
fn only(state: &State, items: &[DrawnItem], backdrop: Option<&str>) -> State {
    let mut state = picked(state, |item| items.contains(item));
    state.background = backdrop.map(str::to_string);
    if let Some(tl) = &mut state.timeline {
        tl.captions = None;
    }
    state
}

/// The picture that gives `black` over black and `white` over white: RGBA8
/// with straight alpha, and the box round what shows of it.
fn lifted(canvas: Canvas, black: &[u8], white: &[u8]) -> (Vec<u8>, Option<PixelRect>) {
    let mut out = vec![0u8; canvas.width as usize * canvas.height as usize * 4];
    let mut seen: Option<PixelRect> = None;
    let width = canvas.width as usize;
    for (y, ((row, b), w)) in out
        .chunks_exact_mut(width * 4)
        .zip(black.chunks_exact(width * 3))
        .zip(white.chunks_exact(width * 3))
        .enumerate()
    {
        let (mut first, mut last) = (width, 0);
        for (x, ((px, b), w)) in row.chunks_exact_mut(4).zip(b.chunks_exact(3)).zip(w.chunks_exact(3)).enumerate() {
            // What is behind shows through by one part in all three colours.
            let through = (0..3).map(|i| w[i] as i32 - b[i] as i32).sum::<i32>();
            let alpha = 255 - ((through + 1) / 3).clamp(0, 255) as u32;
            if alpha == 0 {
                continue;
            }
            for i in 0..3 {
                px[i] = ((b[i] as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
            px[3] = alpha as u8;
            (first, last) = (first.min(x), x + 1);
        }
        if last > 0 {
            let (y, first, last) = (y as u32, first as u32, last as u32);
            seen = Some(seen.map_or(
                PixelRect {
                    x0: first,
                    y0: y,
                    x1: last,
                    y1: y + 1,
                },
                |s| PixelRect {
                    x0: s.x0.min(first),
                    y0: s.y0,
                    x1: s.x1.max(last),
                    y1: y + 1,
                },
            ));
        }
    }
    (out, seen)
}

fn cut(rgba: &[u8], width: u32, r: PixelRect) -> Vec<u8> {
    let (row, from, to) = (width as usize * 4, r.x0 as usize * 4, r.x1 as usize * 4);
    (r.y0 as usize..r.y1 as usize)
        .flat_map(|y| rgba[y * row + from..y * row + to].iter().copied())
        .collect()
}

/// Where a clip that shows at frame `k` lies.
fn clip_box(state: &State, library: &timeline::Library, item: DrawnItem, k: i64) -> Result<ItemBox> {
    let DrawnItem::Clip(id) = &item else {
        unreachable!("layers have boxes of their own")
    };
    let tl = timeline::of(state)?;
    let index = tl
        .clips
        .iter()
        .position(|c| c.id == *id)
        .ok_or_else(|| Error::new(Code::Corrupt, format!("clip {id:?} is drawn and not on the timeline")))?;
    let p = timeline::placed_at_frame(tl, index, library, state.canvas, k)?;
    let t = p.transform;
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    let centre = (state.canvas.width as f64 / 2.0 + t.x, state.canvas.height as f64 / 2.0 + t.y);
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(u, v)| {
        let (x, y) = (u * p.width * t.scale, v * p.height * t.scale);
        [centre.0 + x * cos - y * sin, centre.1 + x * sin + y * cos]
    });
    let at = |i: usize, pick: fn(f64, f64) -> f64| corners[1..].iter().fold(corners[0][i], |a, c| pick(a, c[i]));
    let bounds = Rect {
        x0: at(0, f64::min),
        y0: at(1, f64::min),
        x1: at(0, f64::max),
        y1: at(1, f64::max),
    };
    let locked = crate::locks::video_track(tl, tl.clips[index].track).locked;
    Ok(ItemBox {
        kind: None,
        group: None,
        bounds,
        corners,
        locked,
        item,
    })
}

impl Workspace {
    /// `items` alone, drawn as they are at `frame` with their effects and
    /// opacity, or layers at rest without one, as a PNG with nothing behind
    /// them, cut to what shows. [`Render::region`] says where on the canvas
    /// it lies.
    #[allow(clippy::too_many_arguments)]
    pub fn render_only(
        &mut self,
        project: &str,
        output: &str,
        revision: Option<i64>,
        frame: Option<i64>,
        items: &[DrawnItem],
        overwrite: bool,
        clean: bool,
    ) -> Result<Render> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = store::replay(&conn, revision)?;
        known(&state, items)?;
        if frame.is_none() && items.iter().any(|i| matches!(i, DrawnItem::Clip(_))) {
            return Err(invalid("a clip is drawn at a frame: give frame"));
        }
        let library = self.library(&conn)?;
        let canvas = state.canvas;
        let (mut reuse, mut drawn) = (None, true);
        // Drawn over black and over white: what differs is what shows through.
        let mut over = |ws: &mut Workspace, backdrop: Option<&str>| -> Result<Vec<u8>> {
            let alone = only(&state, items, backdrop);
            let Some(frame) = frame else { return ws.draw(&conn, &alone) };
            Workspace::on_timeline(&state, frame)?;
            let one = ws.frame_of(&conn, &alone, &library, frame, clean)?;
            if reuse.is_none() {
                (reuse, drawn) = (Some(one.reuse), one.composited);
            }
            Ok(one.rgb)
        };
        let black = over(self, None)?;
        let white = over(self, Some(WHITE))?;
        let (rgba, region) = lifted(canvas, &black, &white);
        // With nothing to show, one clear pixel.
        let (width, height, pixels) = match region {
            Some(r) => (r.x1 - r.x0, r.y1 - r.y0, cut(&rgba, canvas.width, r)),
            None => (1, 1, vec![0; 4]),
        };
        let png = image::encode_rgba_png(width, height, &pixels)?;
        let path = self.root.write_png(output, &png, overwrite, &self.kept(&conn, project)?)?;
        Ok(Render {
            path: path.to_string_lossy().into_owned(),
            revision,
            state_hash,
            width,
            height,
            pixels_sha256: crate::state::sha256_hex(&pixels),
            file_sha256: crate::state::sha256_hex(&png),
            adapter: if drawn { Some(self.renderer()?.adapter().clone()) } else { None },
            frame,
            reuse,
            region,
            clipped: region.is_some_and(|r| r.x0 == 0 || r.y0 == 0 || r.x1 == canvas.width || r.y1 == canvas.height),
        })
    }

    /// Where every layer and clip that shows at `frame` lies, topmost first;
    /// without a frame, every layer at rest. Worked out from outlines, so
    /// nothing is drawn.
    pub fn boxes(&mut self, project: &str, revision: Option<i64>, frame: Option<i64>) -> Result<Boxes> {
        let conn = self.open(project)?;
        let (revision, state, _) = store::replay(&conn, revision)?;
        let canvas = state.canvas;
        let library = if frame.is_some() { self.library(&conn)? } else { Default::default() };
        let mut items: Vec<DrawnItem> = match frame {
            Some(k) => {
                Workspace::on_timeline(&state, k)?;
                let stacks = timeline::stacks(timeline::of(&state)?, &library, canvas, k, k + 1)?;
                order::spans(&state, &library, &stacks, k)?.remove(0).order
            }
            None => state
                .layers
                .iter()
                .filter(|l| !order::hidden(&state, l))
                .map(|l| DrawnItem::Layer(l.id().to_string()))
                .collect(),
        };
        items.reverse();
        let rate = frame.and(state.timeline.as_ref()).map(|tl| tl.frame_rate);
        let layers: HashMap<&str, &Layer> = state.layers.iter().map(|l| (l.id(), l)).collect();
        // Many layers share a font or a drawing: each is read once.
        let mut held: HashMap<String, std::rc::Rc<Vec<u8>>> = HashMap::new();
        let mut asset = |hash: &str| -> Result<std::rc::Rc<Vec<u8>>> {
            if let Some(bytes) = held.get(hash) {
                return Ok(bytes.clone());
            }
            let bytes = std::rc::Rc::new(store::asset_bytes(&conn, hash)?);
            held.insert(hash.to_string(), bytes.clone());
            Ok(bytes)
        };
        let mut out = Vec::new();
        for item in items {
            let DrawnItem::Layer(id) = &item else {
                out.push(clip_box(&state, &library, item, frame.unwrap_or(0))?);
                continue;
            };
            let layer = layers[id.as_str()];
            let drawn = Self::lay_with(&mut asset, layer, &state, rate)?;
            let keyed = drawn.pose(frame.unwrap_or(0))?.filter(|_| frame.is_some());
            if keyed.map_or_else(|| drawn.opacity(), |p| p.opacity) <= 0.0 || keyed.is_some_and(|p| p.flat()) {
                continue;
            }
            let through = keyed.map_or(svg::IDENTITY, |p| p.map());
            let straight = through[1] == 0.0 && through[2] == 0.0;
            // A motion moves the parts of a layer, and a turned outline is not the box of a turned box.
            let bounds = if (drawn.rig.is_some() && frame.is_some()) || !straight {
                match drawn.made(frame)? {
                    Some(posed) => posed.bounds(),
                    None => drawn.outline(),
                }
            } else {
                drawn.outline().map(|r| pose::map_rect(through, r))
            };
            let Some(bounds) = bounds else { continue };
            // Clusters set out in depth or by a camera are no longer in the line's box.
            let spread = frame.is_some() && layer.motion().is_some_and(|m| m.depth.is_some() || m.camera.is_some() || m.tracking.is_some());
            let (rest, through) = if spread { (bounds, svg::IDENTITY) } else { (drawn.line_box(layer), through) };
            let corners = [(rest.x0, rest.y0), (rest.x1, rest.y0), (rest.x1, rest.y1), (rest.x0, rest.y1)]
                .map(|(x, y)| svg::point(through, x, y))
                .map(|(x, y)| [x, y]);
            let locked = crate::groups::locked(&state, layer);
            out.push(ItemBox {
                kind: Some(layer.kind()),
                group: crate::groups::of(layer).map(str::to_string),
                bounds,
                corners,
                locked,
                item,
            });
        }
        Ok(Boxes {
            revision,
            frame,
            canvas,
            items: out,
        })
    }

    /// One embedded asset of the project with its bytes, by its hash.
    pub fn asset_read(&mut self, project: &str, asset: &str) -> Result<AssetContent> {
        let conn = self.open(project)?;
        let info = store::asset_info(&conn, asset)?;
        if info.bytes > store::MAX_ASSET_BYTES {
            return Err(invalid(format!(
                "asset {asset} is {} bytes; at most {} are read",
                info.bytes,
                store::MAX_ASSET_BYTES
            )));
        }
        let bytes = store::asset_bytes(&conn, asset)?;
        // A drawing is text, which an agent can read and change.
        let (text, data) = match (info.kind, String::from_utf8(bytes)) {
            (AssetKind::Svg, Ok(text)) => (Some(text), None),
            (_, Ok(text)) => (None, Some(audio::base64(text.as_bytes()))),
            (_, Err(e)) => (None, Some(audio::base64(e.as_bytes()))),
        };
        Ok(AssetContent { info, text, data })
    }
}

impl Drawn {
    /// How strongly the layer is drawn at rest.
    fn opacity(&self) -> f64 {
        self.stack.as_ref().map_or(self.color[3], |s| s.opacity) as f64
    }

    /// The box round the outlines of the layer at rest.
    fn outline(&self) -> Option<Rect> {
        match &self.laid {
            Laid::Title(l) => l.outline_bounds,
            Laid::Text(l) => l.outline_bounds,
            Laid::Vector(_, paths) => paths
                .iter()
                .flat_map(|p| [Some(&p.shape), p.stroke.as_ref().map(|s| &s.shape)])
                .flatten()
                .filter(|s| !s.is_empty())
                .fold(None, |u, s| union(u, s.bounds)),
        }
    }
}
