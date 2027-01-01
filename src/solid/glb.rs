//! Reads what a scene needs from a .glb: triangles, their materials and pictures.
//! Every place in the file is checked before it is read, so a broken file is an error and never a crash.
//! It runs nothing, follows no link and makes no more than the limits below, whatever the file says.

use std::sync::Arc;

use serde_json::Value;

use super::math::{add, cross, moved, mul, point, scaled, sub, times, M4, ONE};
use super::mesh::Mesh;

/// What a scene may still take, all its parts together.
#[derive(Clone)]
pub struct Room {
    pub triangles: usize,
    /// Corners of models, whether or not a triangle uses them.
    pub corners: usize,
    /// Things to draw.
    pub pieces: usize,
    /// Pixels to unpack from files.
    pub unpacked: u64,
}

impl Default for Room {
    fn default() -> Room {
        Room { triangles: super::MAX_TRIANGLES, corners: 3 * super::MAX_TRIANGLES, pieces: 1_000, unpacked: 400_000_000 }
    }
}

pub struct Pic {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Part {
    /// The name of its material in the file: see [`File::material`].
    pub material: String,
    pub mesh: Mesh,
    pub base: [f64; 4],
    /// It isn't solid all over, if that is asked for: see [`super::draw::Clear`].
    pub clear: Option<f64>,
    pub metal: f64,
    pub rough: f64,
    pub glow: [f64; 3],
    /// Colour, roughness and metal, bumps, glow: places in the file's list of pictures.
    pub pics: [Option<usize>; 4],
}

/// Longest description, nodes with their children, deepest nesting.
const MAX_JSON: usize = 3 << 20;
const MAX_NODES: usize = 10_000;
const MAX_DEPTH: usize = 64;
/// Longest side of a picture in the file, and the longest one is used at.
const MAX_SIDE: u32 = 8192;
pub const USED_SIDE: u32 = 2048;
/// Longest name of a material, in characters.
pub const MAX_NAME: usize = 100;
/// Farthest from the middle a corner may be, in the file's units.
const MAX_FAR: f64 = 1.0e6;

fn num(v: &Value, key: &str) -> Option<usize> {
    v.get(key)?.as_u64().map(|n| n as usize)
}
fn floats<const N: usize>(v: &Value, or: [f64; N]) -> [f64; N] {
    // Its length first: a list of millions may be named by thousands of nodes.
    let list: Vec<f64> = v.as_array().filter(|a| a.len() == N).map(|a| a.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect()).unwrap_or_default();
    list.try_into().unwrap_or(or)
}

fn share(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

struct File<'a> {
    json: Value,
    bin: &'a [u8],
    /// Triangles and corners that may still come.
    triangles: std::cell::Cell<usize>,
    corners: std::cell::Cell<usize>,
    pieces: usize,
}

/// Take `n` of what is left, if there is that much.
fn take(left: &std::cell::Cell<usize>, n: usize) -> Option<()> {
    left.set(left.get().checked_sub(n)?);
    Some(())
}

impl File<'_> {
    fn view(&self, i: usize) -> Option<&[u8]> {
        let v = self.json["bufferViews"].get(i)?;
        if num(v, "buffer")? != 0 { return None; }
        let from = num(v, "byteOffset").unwrap_or(0);
        self.bin.get(from..from.checked_add(num(v, "byteLength")?)?)
    }

    /// Numbers of an accessor, `wide` to an item.
    fn read(&self, i: usize, wide: usize) -> Option<Vec<f64>> {
        let a = self.json["accessors"].get(i)?;
        let count = num(a, "count")?;
        let of = match a["type"].as_str()? { "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, _ => return None };
        let size = match num(a, "componentType")? { 5120 | 5121 => 1, 5122 | 5123 => 2, 5125 | 5126 => 4, _ => return None };
        if of != wide || a.get("sparse").is_some() { return None; }
        let view = num(a, "bufferView")?;
        let bytes = self.view(view)?.get(num(a, "byteOffset").unwrap_or(0)..)?;
        let stride = num(&self.json["bufferViews"][view], "byteStride").unwrap_or(of * size);
        let (kind, normal) = (num(a, "componentType")?, a["normalized"].as_bool().unwrap_or(false));
        // All of it is there, so what is set aside for it is no more than the file is long.
        let last = count.checked_sub(1)?.checked_mul(stride)?.checked_add(of * size)?;
        if stride == 0 || last > bytes.len() { return None; }
        let mut out = Vec::with_capacity(count * wide);
        for k in 0..count {
            let item = bytes.get(k.checked_mul(stride)?..)?.get(..of * size)?;
            for c in item.chunks_exact(size) {
                let (v, most) = match kind {
                    5120 => (c[0] as i8 as f64, 127.0),
                    5121 => (c[0] as f64, 255.0),
                    5122 => (i16::from_le_bytes([c[0], c[1]]) as f64, 32767.0),
                    5123 => (u16::from_le_bytes([c[0], c[1]]) as f64, 65535.0),
                    5125 => (u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64, 1.0),
                    _ => (f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64, 1.0),
                };
                let v = if normal { v / most } else { v };
                if !v.is_finite() { return None; }
                out.push(v);
            }
        }
        Some(out)
    }

    /// What a material goes by: its name in the file, or `material-` and its place there. `none`: a part without one.
    fn material(&self, at: Option<usize>) -> String {
        let Some(at) = at else { return "none".into() };
        let name: String = self.json["materials"].get(at).and_then(|m| m["name"].as_str()).unwrap_or_default().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
        if name.trim().is_empty() { format!("material-{at}") } else { name }
    }

    fn part(&self, prim: &Value, place: M4) -> Option<Part> {
        if num(prim, "mode").unwrap_or(4) != 4 { return None; }
        let has = |name: &str| num(&prim["attributes"], name);
        // Counted before anything is read: many nodes may name the same long list.
        let long = |i: usize| num(self.json["accessors"].get(i)?, "count");
        let corners = long(has("POSITION")?)?;
        take(&self.corners, corners)?;
        take(&self.triangles, num(prim, "indices").map_or(Some(corners), long)? / 3)?;
        let at = self.read(has("POSITION")?, 3)?;
        let count = at.len() / 3;
        let index: Vec<u32> = match num(prim, "indices") {
            Some(i) => self.read(i, 1)?.iter().map(|v| *v as u32).collect(),
            None => (0..count as u32).collect(),
        };
        if index.len() % 3 != 0 || index.iter().any(|i| *i as usize >= count) { return None; }
        let three = |v: &[f64], i: usize| [v[3 * i], v[3 * i + 1], v[3 * i + 2]];
        let facing = match has("NORMAL").filter(|n| long(*n) == Some(count)).and_then(|n| self.read(n, 3)) {
            Some(n) => n,
            None => {
                let mut n = vec![0.0; at.len()];
                for t in index.chunks_exact(3) {
                    let [a, b, c] = [0, 1, 2].map(|k| three(&at, t[k] as usize));
                    let face = cross(sub(b, a), sub(c, a));
                    t.iter().for_each(|i| (0..3).for_each(|k| n[3 * *i as usize + k] += face[k]));
                }
                n
            }
        };
        let uv = has("TEXCOORD_0").filter(|n| long(*n) == Some(count)).and_then(|n| self.read(n, 2)).unwrap_or_else(|| vec![0.0; 2 * count]);
        let turn = super::math::facing(place);
        let mut mesh = Mesh { index, ..Default::default() };
        for i in 0..count {
            let n = three(&facing, i);
            let there = point(place, three(&at, i));
            if !there.iter().all(|v| v.abs() <= MAX_FAR) { return None; }
            mesh.push(there, (0..3).fold([0.0; 3], |s, k| add(s, times(turn[k], n[k]))), [uv[2 * i], uv[2 * i + 1]]);
        }
        let look = num(prim, "material").and_then(|m| self.json["materials"].get(m)).unwrap_or(&Value::Null);
        let pbr = &look["pbrMetallicRoughness"];
        let pic = |t: &Value| num(t, "index").and_then(|t| self.json["textures"].get(t)).and_then(|t| num(t, "source"));
        Some(Part {
            material: self.material(num(prim, "material")),
            mesh,
            base: floats(&pbr["baseColorFactor"], [1.0; 4]).map(share),
            clear: match look["alphaMode"].as_str() {
                Some("BLEND") => Some(super::draw::Clear::EVEN),
                // Where there is less of it than that, it is cut out.
                Some("MASK") => Some(look["alphaCutoff"].as_f64().unwrap_or(0.5)).filter(|least| *least > 0.0),
                _ => None,
            },
            metal: share(pbr["metallicFactor"].as_f64().unwrap_or(1.0)),
            rough: share(pbr["roughnessFactor"].as_f64().unwrap_or(1.0)),
            glow: floats(&look["emissiveFactor"], [0.0; 3]).map(share),
            pics: [pic(&pbr["baseColorTexture"]), pic(&pbr["metallicRoughnessTexture"]), pic(&look["normalTexture"]), pic(&look["emissiveTexture"])],
        })
    }

    fn walk(&self, node: usize, over: M4, depth: usize, left: &mut usize, out: &mut Vec<Part>) -> Option<()> {
        // A node that holds itself would go on for ever.
        *left = left.checked_sub(1)?;
        if depth > MAX_DEPTH { return None; }
        let n = self.json["nodes"].get(node)?;
        let own = if n.get("matrix").is_some() {
            let m: [f64; 16] = floats(&n["matrix"], [0.0; 16]);
            std::array::from_fn(|c| std::array::from_fn(|r| m[4 * c + r]))
        } else {
            let (t, [x, y, z, w], s) = (floats(&n["translation"], [0.0; 3]), floats(&n["rotation"], [0.0, 0.0, 0.0, 1.0]), floats(&n["scale"], [1.0; 3]));
            let turn = [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0],
                [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0],
                [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ];
            mul(mul(moved(t[0], t[1], t[2]), turn), scaled(s[0], s[1], s[2]))
        };
        let place = mul(over, own);
        if let Some(mesh) = num(n, "mesh") {
            for prim in self.json["meshes"].get(mesh)?["primitives"].as_array()? {
                if out.len() >= self.pieces { return None; }
                out.push(self.part(prim, place)?);
            }
        }
        for c in n["children"].as_array().into_iter().flatten() {
            self.walk(c.as_u64()? as usize, place, depth + 1, left, out)?;
        }
        Some(())
    }
}

/// How large a picture is, by what its file says first.
pub fn measured(bytes: &[u8]) -> Option<(u32, u32)> {
    let (width, height) = if bytes.starts_with(&[0xff, 0xd8]) {
        let mut d = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(bytes));
        d.decode_headers().ok()?;
        let (width, height) = d.dimensions()?;
        (u32::try_from(width).ok()?, u32::try_from(height).ok()?)
    } else {
        let r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
        (r.info().width, r.info().height)
    };
    (width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE).then_some((width, height))
}

/// Whether a picture says how much of each pixel there is. One that doesn't is solid.
fn has_alpha(bytes: &[u8]) -> bool {
    let Ok(r) = png::Decoder::new(std::io::Cursor::new(bytes)).read_info() else { return false };
    r.info().trns.is_some() || matches!(r.info().color_type, png::ColorType::Rgba | png::ColorType::GrayscaleAlpha)
}

/// How large one of that size is once it is [`small`].
pub fn smaller((mut width, mut height): (u32, u32), side: u32) -> (u32, u32) {
    while width.max(height) > side {
        (width, height) = ((width / 2).max(1), (height / 2).max(1));
    }
    (width, height)
}

/// `most`: the pixels it may have. Its size is known before room is made for it.
pub fn picture(bytes: &[u8], most: u64) -> Option<Pic> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        let limits = zune_jpeg::zune_core::options::DecoderOptions::default().set_max_width(MAX_SIDE as usize).set_max_height(MAX_SIDE as usize).jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(bytes), limits);
        d.decode_headers().ok()?;
        let (width, height) = d.dimensions()?;
        if width as u64 * height as u64 > most { return None; }
        let data = d.decode().ok()?;
        if data.len() != width * height * 4 { return None; }
        return Some(Pic { width: width as u32, height: height as u32, data });
    }
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let (width, height) = (r.info().width, r.info().height);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > most { return None; }
    let mut buf = vec![0; r.output_buffer_size()];
    let f = r.next_frame(&mut buf).ok()?;
    // The first picture of an animated file may be smaller than the file says it is.
    if (f.width, f.height) != (width, height) { return None; }
    buf.truncate(f.buffer_size());
    let data = match f.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some(Pic { width, height, data })
}

/// Halved until it is no larger than it is used at.
pub fn small(mut p: Pic, side: u32) -> Pic {
    while p.width.max(p.height) > side {
        p = p.half();
    }
    p
}

/// Of colours that are multiplied by their alpha, as a decoded frame's are, those they were.
pub fn straight(mut p: Pic) -> Pic {
    for c in p.data.chunks_exact_mut(4).filter(|c| !matches!(c[3], 0 | 255)) {
        let a = c[3] as u32;
        c[..3].iter_mut().for_each(|v| *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8);
    }
    p
}

/// With the colours round them in its clear pixels, which would else be a dark line round what it shows
/// where it is drawn between pixels or smaller.
pub fn filled(mut p: Pic) -> Pic {
    if (p.width, p.height) == (1, 1) || p.data.chunks_exact(4).all(|c| c[3] > 0) {
        return p;
    }
    let mut half = p.half();
    let at = |x: u32, y: u32| (y.min(p.height - 1) as usize * p.width as usize + x.min(p.width - 1) as usize) * 4;
    for (i, c) in half.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % half.width * 2, i as u32 / half.width * 2);
        let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)].map(|k| &p.data[k..k + 4]);
        let sum: u32 = four.iter().map(|q| q[3] as u32).sum();
        if sum > 0 {
            (0..3).for_each(|i| c[i] = (four.iter().map(|q| q[i] as u32 * q[3] as u32).sum::<u32>() / sum) as u8);
        }
        c[3] = (sum > 0) as u8 * 255;
    }
    let half = filled(half);
    for (i, c) in p.data.chunks_exact_mut(4).enumerate().filter(|(_, c)| c[3] == 0) {
        let (x, y) = ((i as u32 % p.width / 2).min(half.width - 1), (i as u32 / p.width / 2).min(half.height - 1));
        c[..3].copy_from_slice(&half.data[(y as usize * half.width as usize + x as usize) * 4..][..3]);
    }
    p
}

impl Room {
    /// Take off what a model that is known takes. False, and nothing is taken, when there is not that much.
    pub fn takes(&mut self, what: &Room) -> bool {
        let left = (|| {
            Some(Room {
                triangles: self.triangles.checked_sub(what.triangles)?,
                corners: self.corners.checked_sub(what.corners)?,
                pieces: self.pieces.checked_sub(what.pieces)?,
                unpacked: self.unpacked.checked_sub(what.unpacked)?,
            })
        })();
        left.map(|left| *self = left).is_some()
    }

    /// What was taken since it was this.
    pub fn less(&self, now: &Room) -> Room {
        Room { triangles: self.triangles - now.triangles, corners: self.corners - now.corners, pieces: self.pieces - now.pieces, unpacked: self.unpacked - now.unpacked }
    }
}

impl Pic {
    /// Half as wide and high, each pixel the mean of four.
    pub fn half(&self) -> Pic {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let long = self.width as usize * 4;
        let row = |y: u32| &self.data[y.min(self.height - 1) as usize * long..][..long];
        let mut data = vec![0; width as usize * height as usize * 4];
        // For each frame of a video on a surface: whole rows, so that the compiler makes many pixels at once.
        for (y, out) in data.chunks_exact_mut(width as usize * 4).enumerate() {
            let (above, below) = (row(2 * y as u32), row(2 * y as u32 + 1));
            if self.width == 1 {
                (0..4).for_each(|c| out[c] = ((above[c] as u16 + below[c] as u16 + 1) / 2) as u8);
                continue;
            }
            for ((out, a), b) in out.chunks_exact_mut(4).zip(above.chunks_exact(8)).zip(below.chunks_exact(8)) {
                (0..4).for_each(|c| out[c] = ((a[c] as u16 + a[c + 4] as u16 + b[c] as u16 + b[c + 4] as u16 + 2) / 4) as u8);
            }
        }
        Pic { width, height, data }
    }
}

type Read = (Vec<Part>, Vec<Option<Arc<Pic>>>);

/// The parts of the scene in the file, and its pictures. What they take is taken off `room`.
pub fn read(bytes: &[u8], room: &mut Room) -> Result<Read, String> {
    let (parts, images) = open(bytes, room)?;
    let mut pics = Vec::new();
    for image in images {
        pics.push(match image {
            None => None,
            Some(i) => {
                let pic = picture(&bytes[i.at], u64::MAX).map(|p| small(p, USED_SIDE)).filter(|p| (p.width, p.height) == smaller(i.whole, USED_SIDE));
                Some(Arc::new(pic.ok_or(UNUSABLE)?))
            }
        });
    }
    Ok((parts, pics))
}

const UNUSABLE: &str = "a picture in it is not a PNG or JPEG that can be used, or the pictures of the scene are too large together";

/// A picture in a file: where, and how large it is there.
pub struct Image {
    pub at: std::ops::Range<usize>,
    pub whole: (u32, u32),
}

/// [`read`], with the pictures only found and measured.
pub fn open(bytes: &[u8], room: &mut Room) -> Result<(Vec<Part>, Vec<Option<Image>>), String> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if bytes.get(..4) != Some(b"glTF") || word(4) != Some(2) { return Err("it is not a .glb of version 2; save the model as one binary glTF file".into()); }
    let long = word(12).ok_or("it is cut off")?;
    if long > MAX_JSON {
        return Err(format!("its description is over {} MB", MAX_JSON >> 20));
    }
    let json = bytes.get(20..20 + long).ok_or("it is cut off")?;
    let bin = word(20 + long).and_then(|n| bytes.get(28 + long..28 + long + n)).unwrap_or(&[]);
    let json: Value = serde_json::from_slice(json).map_err(|_| "its description cannot be read")?;
    // What a reader must know to show it at all.
    if let Some(needs) = json["extensionsRequired"].as_array().and_then(|e| e.iter().filter_map(Value::as_str).find(|e| *e != "KHR_mesh_quantization")) {
        return Err(format!("it needs {}, which is not supported; save it without compression", needs.chars().filter(|c| c.is_ascii_graphic()).take(40).collect::<String>()));
    }
    let file = File { json, bin, triangles: room.triangles.into(), corners: room.corners.into(), pieces: room.pieces };
    let scene = num(&file.json, "scene").unwrap_or(0);
    let (mut parts, mut left) = (Vec::new(), MAX_NODES);
    for n in file.json["scenes"][scene]["nodes"].as_array().ok_or("no scene in it")? {
        n.as_u64().and_then(|n| file.walk(n as usize, ONE, 0, &mut left, &mut parts)).ok_or_else(|| format!("a part of it cannot be read, or the scene has more triangles, corners or pieces than there is room for"))?;
    }
    if parts.is_empty() {
        return Err("it has no triangles".into());
    }
    // Only the pictures that are used, one after the other.
    (room.triangles, room.corners, room.pieces) = (file.triangles.get(), file.corners.get(), room.pieces - parts.len());
    let mut pics = Vec::new();
    let mut alphas = Vec::new();
    for (i, image) in file.json["images"].as_array().into_iter().flatten().enumerate().take(256) {
        let used = parts.iter().any(|p| p.pics.contains(&Some(i)));
        let found = num(image, "bufferView").and_then(|v| file.view(v)).filter(|_| used);
        pics.push(match found {
            None => None,
            Some(found) => {
                let whole = measured(found).ok_or(UNUSABLE)?;
                if has_alpha(found) {
                    alphas.push(i);
                }
                room.unpacked = room.unpacked.checked_sub(whole.0 as u64 * whole.1 as u64).ok_or(UNUSABLE)?;
                let from = found.as_ptr() as usize - bytes.as_ptr() as usize;
                Some(Image { at: from..from + found.len(), whole })
            }
        });
    }
    // Many programs call every material clear, also those that nothing makes so.
    let whole = |p: &Part| p.clear.is_some_and(|least| p.base[3] == 1.0 && least <= 1.0) && !p.pics[0].is_some_and(|i| alphas.contains(&i));
    parts.iter_mut().filter(|p| whole(p)).for_each(|p| p.clear = None);
    Ok((parts, pics))
}

/// How the cells of a sheet lie on the card: the part of its place that each fills, across and down, and how
/// often they may be halved before one has something of the next.
pub type Cells = [f64; 3];

/// Longest side of a picture on the card.
const CARD_SIDE: u32 = 8192;

/// The size of a sheet whose cells have a little room between them, and how they lie in it: see [`tiled`].
pub fn cells(whole: (u32, u32), columns: u32, rows: u32) -> ((u32, u32), Cells) {
    let (w, h) = (whole.0 / columns, whole.1 / rows);
    // More cells than it has pixels: there is nothing to keep apart.
    if w == 0 || h == 0 {
        return (whole, [1.0, 1.0, 0.0]);
    }
    let mut levels = (w.min(h) / 4).max(1).ilog2();
    let place = |levels: u32| (w.next_multiple_of(1 << levels), h.next_multiple_of(1 << levels));
    while levels > 0 && (place(levels).0 * columns > CARD_SIDE || place(levels).1 * rows > CARD_SIDE) {
        levels -= 1;
    }
    let (wide, high) = place(levels);
    ((wide * columns, high * rows), [w as f64 / wide as f64, h as f64 / high as f64, levels as f64])
}

/// The cells of a sheet with a little room between them where their size asks for it, filled with what is at
/// their edge. So each has pixels of its own in the smaller sizes too, down to four or so a side: smaller
/// than that it is never read, as the looks at a scene are the mean of it.
pub fn tiled(pic: Pic, columns: u32, rows: u32) -> (Pic, Cells) {
    let (size, cells) = cells((pic.width, pic.height), columns, rows);
    if size == (pic.width, pic.height) {
        return (pic, cells);
    }
    let (w, h) = (pic.width / columns, pic.height / rows);
    let (wide, high) = (size.0 / columns, size.1 / rows);
    let long = pic.width as usize * 4;
    let mut data = Vec::with_capacity((wide * columns) as usize * (high * rows) as usize * 4);
    for y in 0..high * rows {
        let (row, down) = (y / high, (y % high).min(h - 1));
        // Of cells that aren't whole pixels large only the whole ones are taken.
        let from = (row * pic.height).div_ceil(rows) as usize + down as usize;
        let line = &pic.data[from * long..][..long];
        for c in 0..columns {
            let at = (c * pic.width).div_ceil(columns) as usize * 4;
            let cell = &line[at..][..w as usize * 4];
            data.extend_from_slice(cell);
            (w..wide).for_each(|_| data.extend_from_slice(&cell[cell.len() - 4..]));
        }
    }
    (Pic { width: wide * columns, height: high * rows, data }, cells)
}
