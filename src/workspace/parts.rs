//! What an app needs while a hand edits a frame: the frame without some of
//! what is in it, those alone with nothing behind them, and where everything
//! lies.

use std::collections::HashMap;
use std::sync::Arc;

use super::{union, Assets, Drawn, Laid, Workspace};
use crate::contract::*;
use crate::image::{self, Rgba};
use crate::picture::Look;
use crate::{audio, order, pose, shape, store, svg, timeline};

/// Stands for a white still in a state made here. No asset has this hash.
const WHITE: &str = "tomada:white";

/// The still a state made here asks for, when it is not one of the project's.
pub(super) fn still(hash: &str) -> Option<Rgba> {
    (hash == WHITE).then(|| Rgba {
        width: 1,
        height: 1,
        data: Arc::new(vec![255; 4]),
    })
}

fn invalid(what: impl Into<String>) -> Error {
    Error::new(Code::InvalidRequest, what)
}

fn name(item: &DrawnItem) -> &str {
    let (DrawnItem::Layer(id) | DrawnItem::Clip(id)) = item;
    id
}

/// Refuse a name nothing in the state has.
fn known(state: &State, items: &[DrawnItem]) -> Result<()> {
    for item in items {
        let found = match item {
            DrawnItem::Layer(id) => state.layers.iter().any(|l| l.id() == id),
            DrawnItem::Clip(id) => state.timeline.iter().any(|tl| tl.placed.iter().any(|p| p.clip == *id) || tl.clips.iter().any(|c| c.id == *id && c.stream == Stream::Video)),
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
/// stays with either of its clips: that one goes on past its edge, and fades
/// in if it is the one coming in, as it does in the frame.
fn picked(state: &State, keep: impl Fn(&DrawnItem) -> bool) -> State {
    let mut state = state.clone();
    // All of a scene goes with the clip that shows it, its groups and captions too.
    if let Some(tl) = state.timeline.as_mut().filter(|tl| !tl.placed.is_empty()) {
        let (mut gone, all) = (tl.clone(), std::mem::take(&mut tl.placed));
        (tl.placed, gone.placed) = all.into_iter().partition(|p| keep(&DrawnItem::Clip(p.clip.clone())));
        let stays = |id: &str| crate::placed::of(&gone, id).is_none();
        state.layers.retain(|l| stays(l.id()));
        state.layer_groups.retain(|g| stays(&g.group));
        tl.clips.retain(|c| stays(&c.id));
    }
    let films = state.timeline.clone().filter(|tl| !tl.placed.is_empty());
    // What is of a scene that stays, stays.
    let keep = |item: &DrawnItem| films.as_ref().is_some_and(|tl| crate::placed::of(tl, name(item)).is_some()) || keep(item);
    // A scene that something left here follows still lends it its camera, unseen.
    let led = crate::effects::stored::leaders(state.layers.iter().filter(|l| keep(&DrawnItem::Layer(l.id().to_string()))).filter_map(Layer::staging).flat_map(|s| &s.effects).chain(state.layer_groups.iter().flat_map(|g| &g.effects)).chain(state.timeline.iter().flat_map(|tl| &tl.clips).flat_map(|c| &c.effects)));
    let kept = |l: &Layer| keep(&DrawnItem::Layer(l.id().to_string()));
    let led: std::collections::BTreeSet<String> = led.into_iter().chain(crate::hold::leaders(&state).cloned()).collect();
    state.layers.retain(|l| kept(l) || led.contains(l.id()));
    for l in state.layers.iter_mut().filter(|l| !kept(l)) {
        l.staging_mut().into_iter().for_each(|s| s.hidden = true);
    }
    if let Some(tl) = &mut state.timeline {
        tl.clips.retain(|c| c.stream == Stream::Video && keep(&DrawnItem::Clip(c.id.clone())));
        let clips = &tl.clips;
        tl.transitions.retain(|t| [&t.from, &t.to].iter().any(|id| clips.iter().any(|c| c.id == **id)));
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
    if let Some(p) = tl.placed.iter().find(|p| p.clip == *id) {
        let (x1, y1) = (state.canvas.width as f64, state.canvas.height as f64);
        let locked = crate::locks::video_track(tl, p.tracks.0).locked;
        return Ok(ItemBox { kind: None, group: None, bounds: Rect { x0: 0.0, y0: 0.0, x1, y1 }, corners: [[0.0, 0.0], [x1, 0.0], [x1, y1], [0.0, y1]], locked, item });
    }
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
    /// What is drawn at a frame, or of the layers at rest, lowest first: nothing
    /// hidden, off screen, covered or wholly see-through.
    fn seen(&mut self, assets: &mut Assets, state: &State, library: &timeline::Library, frame: Option<i64>) -> Result<Vec<DrawnItem>> {
        let Some(k) = frame else {
            let shown = state.layers.iter().filter(|l| !order::hidden(state, l));
            return Ok(shown.map(|l| DrawnItem::Layer(l.id().to_string())).collect());
        };
        let tl = timeline::of(state)?;
        let stacks = timeline::stacks(tl, library, state.canvas, k, k + 1)?;
        let clear = |clip: usize| timeline::placed_at_frame(tl, clip, library, state.canvas, k).map(|p| p.transform.opacity * p.faded <= 0.0);
        let clear: Vec<&str> = stacks[0]
            .iter()
            .map(|(clip, _)| Ok(clear(*clip)?.then_some(tl.clips[*clip].id.as_str())))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
        let mut order = order::spans(state, library, &stacks, k)?.remove(0).order;
        // How strongly a layer is drawn does not turn on its box, unless it is drawn letter by letter.
        let nowhere = Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 };
        let mut faded = std::collections::HashSet::new();
        let listed: std::collections::HashSet<String> = order.iter().filter_map(|i| if let DrawnItem::Layer(id) = i { Some(id.clone()) } else { None }).collect();
        for l in state.layers.iter().filter(|l| listed.contains(l.id())) {
            let whole = pose::Poser::new(l, nowhere, tl.frame_rate).grouped(state, l).at(k)?.opacity;
            let words = matches!(l, Layer::Text(t) if !t.word_times.is_empty());
            let letters = whole > 0.0 && (words || l.motion().is_some_and(|m| m.opacity.is_some()));
            if whole <= 0.0 || (letters && self.laid_layer(assets, l, state, Some(tl.frame_rate))?.made(frame)?.is_some_and(|p| p.clear())) {
                faded.insert(l.id());
            }
        }
        order.retain(|i| match i {
            DrawnItem::Clip(id) => !clear.contains(&id.as_str()),
            DrawnItem::Layer(id) => !faded.contains(id.as_str()),
        });
        // Of a scene the clip that shows it, once, where the lowest of it is.
        for i in order.iter_mut() {
            if let Some(p) = crate::placed::of(tl, name(i)) {
                *i = DrawnItem::Clip(p.clip.clone());
            }
        }
        let mut told = std::collections::HashSet::new();
        order.retain(|i| tl.placed.iter().all(|p| p.clip != name(i)) || told.insert(name(i).to_string()));
        Ok(order)
    }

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
        self.render_items(project, Some(output), None, revision, frame, items, overwrite, clean)
    }

    /// [`Workspace::render_only`] with a file written only when `output` names
    /// one, and the picture in the reply when `look` says how large.
    #[allow(clippy::too_many_arguments)]
    pub fn render_items(
        &mut self,
        project: &str,
        output: Option<&str>,
        look: Option<&Look>,
        revision: Option<i64>,
        frame: Option<i64>,
        items: &[DrawnItem],
        overwrite: bool,
        clean: bool,
    ) -> Result<Render> {
        let conn = self.open(project)?;
        let (revision, state, state_hash) = self.film(&conn, revision)?;
        let state = crate::placed::seen(state)?;
        known(&state, items)?;
        if frame.is_none() && items.iter().any(|i| matches!(i, DrawnItem::Clip(_))) {
            return Err(invalid("a clip is drawn at a frame: give frame"));
        }
        let library = self.library(&conn)?;
        let canvas = state.canvas;
        let (mut reuse, mut drawn): (Option<Reuse>, bool) = (None, true);
        // Drawn over black and over white: what differs is what shows through.
        let mut over = |ws: &mut Workspace, backdrop: Option<&str>| -> Result<Vec<u8>> {
            let alone = only(&state, items, backdrop);
            let Some(frame) = frame else { return ws.draw(&conn, &alone) };
            Workspace::on_timeline(&state, frame)?;
            let one = ws.frame_of(&conn, &alone, &library, frame, clean)?;
            // The one that had to be drawn speaks for both.
            if reuse.as_ref().is_none_or(|r| r.rendered == 0) {
                (reuse, drawn) = (Some(one.reuse), one.composited);
            }
            Ok(Arc::unwrap_or_clone(one.rgb))
        };
        let black = over(self, None)?;
        let white = over(self, Some(WHITE))?;
        let shown = {
            let mut fonts = std::mem::take(&mut self.fonts);
            let shown = self.seen(&mut Assets::new(&conn, &mut fonts), &state, &library, frame);
            self.fonts = fonts;
            shown?
        };
        let ours = |i: &DrawnItem| items.contains(i);
        let (between, above) = match (shown.iter().position(ours), shown.iter().rposition(ours)) {
            (Some(low), Some(high)) => (shown[low..high].iter().filter(|i| !ours(i)).cloned().collect(), shown[high + 1..].to_vec()),
            _ => Default::default(),
        };
        let (rgba, region) = lifted(canvas, &black, &white);
        // With nothing to show, one clear pixel.
        let (width, height, pixels) = match region {
            Some(r) => (r.x1 - r.x0, r.y1 - r.y0, cut(&rgba, canvas.width, r)),
            None => (1, 1, vec![0; 4]),
        };
        let picture = look.map(|look| crate::picture::of(width, height, &pixels, look)).transpose()?;
        let (path, file_sha256) = match output {
            Some(output) => {
                let png = image::encode_rgba_png(width, height, &pixels)?;
                let path = self.root.write_png(output, &png, overwrite, &self.kept(&conn, project)?)?;
                (path.to_string_lossy().into_owned(), crate::state::sha256_hex(&png))
            }
            None => Default::default(),
        };
        Ok(Render {
            warnings: self.turns_spent(),
            path,
            revision,
            state_hash,
            width,
            height,
            pixels_sha256: crate::state::sha256_hex(&pixels),
            file_sha256,
            picture,
            adapter: if drawn { Some(self.renderer()?.adapter().clone()) } else { None },
            frame,
            reuse,
            region,
            between,
            above,
            clipped: region.is_some_and(|r| r.x0 == 0 || r.y0 == 0 || r.x1 == canvas.width || r.y1 == canvas.height),
        })
    }

    /// How large texts are, before any is placed: laid out as a layer with them would be,
    /// from the start of the baseline. The project is only read.
    pub fn text_sizes(&mut self, project: &str, asked: &[TextAsked]) -> Result<TextSizes> {
        let bad = |i: usize, m: &str| Error::new(Code::InvalidRequest, format!("measure[{i}]: {m}"));
        if asked.is_empty() || asked.len() > MAX_ASKED {
            return Err(Error::new(Code::InvalidRequest, format!("measure takes 1 to {MAX_ASKED} texts, and this has {}", asked.len())));
        }
        for (i, t) in asked.iter().enumerate() {
            if !(1.0..=4096.0).contains(&t.size_px) {
                return Err(bad(i, "size_px must be between 1 and 4096"));
            }
            if t.tracking_px.is_nan() || t.tracking_px.abs() > 1e6 {
                return Err(bad(i, "tracking_px must be within ±1e6"));
            }
            if t.line_height.is_some_and(|h| !(0.1..=10.0).contains(&h)) {
                return Err(bad(i, "line_height must be between 0.1 and 10"));
            }
            if t.fallback.iter().enumerate().any(|(k, f)| *f == t.font || t.fallback[..k].contains(f)) {
                return Err(bad(i, "fallback must not repeat a font"));
            }
            if t.fallback.len() > shape::MAX_FALLBACK {
                return Err(bad(i, &format!("at most {} fallback fonts", shape::MAX_FALLBACK)));
            }
        }
        let conn = self.open(project)?;
        let mut kept = std::mem::take(&mut self.fonts);
        let sizes = Self::sized(&conn, &mut Assets::new(&conn, &mut kept), asked);
        self.fonts = kept;
        Ok(TextSizes { texts: sizes? })
    }

    fn sized(conn: &rusqlite::Connection, assets: &mut Assets, asked: &[TextAsked]) -> Result<Vec<TextSize>> {
        // By what each was called: many texts are mostly in one font.
        let mut known: HashMap<&str, (String, shape::Font)> = HashMap::new();
        let mut letters = crate::letters::Letters::new();
        let mut sizes = Vec::with_capacity(asked.len());
        for (i, t) in asked.iter().enumerate() {
            let within = |e: Error| Error::new(e.code, format!("measure[{i}]: {}", e.message));
            let mut fonts = Vec::new();
            for name in std::iter::once(&t.font).chain(&t.fallback) {
                if !known.contains_key(name.as_str()) {
                    let font = match store::font_asked(conn, name).map_err(within)? {
                        store::FontMeant::Kept { hash, name } => (name, assets.font(&hash).map_err(within)?),
                        store::FontMeant::Bundled { name, bytes } => (name, shape::Font::new(Arc::new(bytes.to_vec())).map_err(within)?),
                    };
                    known.insert(name, font);
                }
                fonts.push(known[name.as_str()].1.clone());
            }
            let mut text = crate::captions::text_at(&t.text, t.size_px, 0.0, 0.0);
            (text.align, text.tracking_px, text.direction) = (Align::Left, t.tracking_px, t.direction);
            (text.number, text.line_height) = (t.number, t.line_height);
            crate::telling::check(&text).and_then(|()| crate::telling::check_new(&text)).map_err(within)?;
            let line = shape::layout_in(&fonts, &crate::telling::at_rest(&text), &mut letters).map_err(within)?;
            sizes.push(TextSize {
                text: t.text.clone(),
                font: known[t.font.as_str()].0.clone(),
                width: line.width,
                next: line.width + t.tracking_px,
                height: line.line_box.y1 - line.line_box.y0,
                ascent: -line.line_box.y0,
                ink: line.outline_bounds,
            });
        }
        Ok(sizes)
    }

    /// Where every layer and clip that shows at `frame` lies, topmost first;
    /// without a frame, every layer at rest. Worked out from outlines, so
    /// nothing is drawn.
    pub fn boxes(&mut self, project: &str, revision: Option<i64>, frame: Option<i64>) -> Result<Boxes> {
        let conn = self.open(project)?;
        let (revision, state, _) = self.film(&conn, revision)?;
        let state = crate::placed::seen_in(state, frame.map(|k| (k, k + 1)))?;
        let canvas = state.canvas;
        let library = if frame.is_some() { self.library(&conn)? } else { Default::default() };
        if let Some(k) = frame {
            Workspace::on_timeline(&state, k)?;
        }
        let mut fonts = std::mem::take(&mut self.fonts);
        let found = self.boxed(&mut Assets::new(&conn, &mut fonts), &state, &library, frame);
        self.fonts = fonts;
        Ok(Boxes {
            revision,
            frame,
            canvas,
            items: found?,
        })
    }

    fn boxed(&mut self, assets: &mut Assets, state: &State, library: &timeline::Library, frame: Option<i64>) -> Result<Vec<ItemBox>> {
        let mut items = self.seen(assets, state, library, frame)?;
        items.reverse();
        let rate = frame.and(state.timeline.as_ref()).map(|tl| tl.frame_rate);
        let layers: HashMap<&str, &Layer> = state.layers.iter().map(|l| (l.id(), l)).collect();
        let mut out = Vec::new();
        for item in items {
            let DrawnItem::Layer(id) = &item else {
                out.push(clip_box(state, library, item, frame.unwrap_or(0))?);
                continue;
            };
            let layer = layers[id.as_str()];
            let drawn = self.laid_layer(assets, layer, state, rate)?;
            out.extend(Self::box_of(&drawn, layer, state, frame)?);
        }
        Ok(out)
    }

    /// Where a layer lies at `frame`, or at rest, as [`Workspace::boxes`] says it. None: nowhere to be seen.
    pub(super) fn box_of(drawn: &Drawn, layer: &Layer, state: &State, frame: Option<i64>) -> Result<Option<ItemBox>> {
        let keyed = drawn.pose(frame.unwrap_or(0))?.filter(|_| frame.is_some());
        if keyed.map_or_else(|| drawn.opacity(), |p| p.opacity) <= 0.0 || keyed.is_some_and(|p| p.flat()) {
            return Ok(None);
        }
        let through = keyed.map_or(svg::IDENTITY, |p| p.map());
        let straight = through[1] == 0.0 && through[2] == 0.0;
        // A motion moves the parts of a layer, and a turned outline is not the box of a turned box.
        let bounds = if ((drawn.rig.is_some() || drawn.figure.is_some() || drawn.telling.is_some()) && frame.is_some()) || !straight {
            let made = match drawn.made(frame) {
                // Too much to work out where nobody looks: then where it lies at rest.
                Err(_) if drawn.figure.is_some() => None,
                made => Some(made?),
            };
            match made.flatten() {
                // Letters that have not begun to appear are nowhere to be seen, though they have a place.
                Some(posed) if posed.clear() => None,
                Some(posed) => posed.bounds(),
                None => drawn.outline().map(|r| pose::map_rect(through, r)),
            }
        } else {
            drawn.outline().map(|r| pose::map_rect(through, r))
        };
        // One on a flat picture in a 3D scene is where the camera sees it.
        let onto = drawn.poser.as_ref().zip(frame).map_or(Ok(None), |(p, k)| p.through(k))?;
        let seen = |r: Rect| onto.as_ref().map_or(Some(r), |m| crate::sheet::cast(m, r));
        let Some((flat, bounds)) = bounds.and_then(|b| Some((b, seen(b)?))) else { return Ok(None) };
        // Clusters set out in depth or by a camera are no longer in the line's box.
        let spread = frame.is_some() && layer.motion().is_some_and(|m| m.depth.is_some() || m.camera.is_some() || m.tracking.is_some());
        let (rest, through) = if spread { (flat, svg::IDENTITY) } else { (drawn.line_box(layer), through) };
        let corners = [(rest.x0, rest.y0), (rest.x1, rest.y0), (rest.x1, rest.y1), (rest.x0, rest.y1)]
            .map(|(x, y)| svg::point(through, x, y))
            .map(|(x, y)| onto.as_ref().map_or(Some([x, y]), |m| crate::sheet::point(m, (x, y)).map(|(x, y)| [x, y])));
        // A corner behind the camera is nowhere: then the box round what is seen.
        let whole = [[bounds.x0, bounds.y0], [bounds.x1, bounds.y0], [bounds.x1, bounds.y1], [bounds.x0, bounds.y1]];
        let corners = if corners.iter().all(Option::is_some) { corners.map(|c| c.expect("each is")) } else { whole };
        let locked = crate::groups::locked(state, layer);
        Ok(Some(ItemBox {
            kind: Some(layer.kind()),
            group: crate::groups::of(layer).map(str::to_string),
            bounds,
            corners,
            locked,
            item: DrawnItem::Layer(layer.id().to_string()),
        }))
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
            Laid::Scene(..) | Laid::Away => None,
            Laid::Vector(_, paths) => paths
                .iter()
                .flat_map(|p| [Some(&p.shape), p.stroke.as_ref().map(|s| &s.shape)])
                .flatten()
                .filter(|s| !s.is_empty())
                .fold(None, |u, s| union(u, s.bounds)),
        }
    }
}
