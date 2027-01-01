//! The pictures of a scene, each no larger than it is seen: halved for as long as a pixel of the film still has more
//! than one of its own. Decided once for all of the layer's time, from where the picture is seen nearest, so its
//! sharpness never changes while it plays. The card would read the same smaller sizes of a larger one: nothing looks
//! different, it only takes less.
//!
//! Where there is no room for all of them the largest are used smaller than that, and the scene says so.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use super::math::{cross, dot, V3};
use super::mesh::Mesh;
use super::shelf::{Files, How, Kind, Leaf};
use super::{glb, invalid, Piece, Shape, WHOLE};
use crate::contract::Result;

/// So many pixels of a picture there are at least for each of the film, along each side.
const SPARE: f64 = 1.5;
/// So many times as many where the sides of a box or a word are seen: one line at the picture's edge is drawn out along
/// them, and the card reads that up to eight times finer, or it would have the colours that lie further in.
const SIDES: f64 = 8.0;
/// Pixels of all pictures of a scene, as large as they are used, and as they are in the files laid on parts.
pub const ROOM: u64 = 80_000_000;
const PACKED: u64 = 400_000_000;

/// One picture of a scene or a model, before it is known how large it is needed.
#[derive(Clone)]
pub struct Print {
    pub file: String,
    pub at: Range<usize>,
    /// What is in it: see [`Leaf::packed`].
    pub name: [u8; 32],
    pub kind: Kind,
    /// As it is in its file.
    pub whole: (u32, u32),
    /// The file, where nobody reads it again.
    pub bytes: Option<Arc<Vec<u8>>>,
    pub halved: u32,
}

impl Print {
    pub fn new(file: &str, bytes: &Arc<Vec<u8>>, at: Range<usize>, kind: Kind, whole: (u32, u32), files: Option<&Arc<Files>>) -> Print {
        use sha2::{Digest, Sha256};
        Print { file: file.into(), name: Sha256::digest(&bytes[at.clone()]).into(), at, kind, whole, bytes: files.is_none().then(|| bytes.clone()), halved: 0 }
    }
    fn how(&self) -> How {
        How { kind: self.kind, halved: self.halved }
    }
    fn pixels(&self) -> u64 {
        let (w, h) = self.how().size(self.whole);
        w as u64 * h as u64
    }
    /// Its pixels as large as it was used before it went by how large it is seen.
    pub fn before(&self) -> u64 {
        Print { halved: 0, bytes: None, ..self.clone() }.pixels()
    }
    /// Whether it can be smaller. Cells stay apart for so many halvings and no more.
    fn more(&self) -> bool {
        let most = if let Kind::Cells(columns, rows) = self.kind { glb::cells(self.whole, columns, rows).1[2] as u32 } else { 31 };
        self.halved < most && self.how().size(self.whole) != (1, 1)
    }
}

/// What the pictures of a scene take, and whether some are smaller than they are seen.
pub struct Kept {
    pub pixels: u64,
    pub smaller: bool,
}

/// How long one pixel of a picture so large is on the surface at most, whichever way it is stretched. On what is
/// `made` here some of the surface has none of the picture, or one line of it drawn out at an edge: that is not asked.
pub fn stretched(mesh: &Mesh, (w, h): (f64, f64), made: bool) -> f64 {
    // A model whose triangles say nothing keeps its pictures.
    let mut most = if made { 0.0f64 } else { -1.0 };
    for t in mesh.index.chunks_exact(3) {
        let v = [0, 1, 2].map(|k| mesh.verts[t[k] as usize].map(|v| v as f64));
        let to = |k: usize| -> (V3, [f64; 2]) { (std::array::from_fn(|i| v[k][i] - v[0][i]), [(v[k][6] - v[0][6]) * w, (v[k][7] - v[0][7]) * h]) };
        let ((a, p), (b, q)) = (to(1), to(2));
        let turn = p[0] * q[1] - p[1] * q[0];
        let area = cross(a, b);
        // Of a triangle that is a line, however large or small the model is made in its file.
        if dot(area, area) <= 1e-24 * dot(a, a) * dot(b, b) {
            continue;
        }
        // A triangle in one colour of its picture, as models have them: that colour has to stay.
        if turn.abs() < 1e-9 {
            if made { continue }
            return f64::INFINITY;
        }
        let way = |x: f64, y: f64| -> V3 { std::array::from_fn(|i| (a[i] * x + b[i] * y) / turn) };
        let (across, down) = (way(q[1], -p[1]), way(-q[0], p[0]));
        // The longer half-axis of what a round pixel becomes.
        let (aa, bb, ab) = (dot(across, across), dot(down, down), dot(across, down));
        most = most.max(((aa + bb + ((aa - bb) * (aa - bb) + 4.0 * ab * ab).sqrt()) / 2.0).sqrt());
    }
    if most < 0.0 { f64::INFINITY } else { most }
}

/// Gives the pieces their pictures, as large as they are needed. `pixels`: what a length of 1 of each part has where it
/// is seen largest.
pub fn laid(pieces: &mut BTreeMap<String, Vec<Piece>>, prints: &mut [Print], pixels: &BTreeMap<String, f64>, files: Option<&Arc<Files>>) -> Result<Kept> {
    let million = |n: u64| format!("{:.1}", n as f64 / 1e6);
    let packed: u64 = prints.iter().filter(|p| !matches!(p.kind, Kind::Model | Kind::Clear)).map(|p| p.whole.0 as u64 * p.whole.1 as u64).sum();
    if packed > PACKED {
        return Err(invalid(format!("the pictures of the scene have {} million pixels in their files, and at most {} million can be read for one scene. Save them no larger than they are seen, or put many small ones into one sheet: see sheet and copies", million(packed), PACKED / 1_000_000)));
    }
    // How many pixels of the film one of each picture covers at most.
    let mut covers = vec![0.0f64; prints.len()];
    let mut sides = covers.clone();
    for (name, made) in pieces.iter() {
        for q in made {
            for (k, long) in q.prints.iter().zip(q.spans).filter_map(|(k, long)| Some((k.as_ref()?, long))) {
                let one = long * q.place[0][0] * pixels[name];
                let one = if one.is_nan() { f64::INFINITY } else { one };
                covers[*k] = covers[*k].max(one);
                sides[*k] = sides[*k].max(if q.deep * q.place[0][0] * pixels[name] > 1.0 { one * SIDES / SPARE } else { one });
            }
        }
    }
    // How often each may be halved for its front alone. Its sides may ask for more: they get it
    // where there is room for all, and there is in every scene that an engine from before had room for.
    let mut fronts = Vec::new();
    for ((p, covers), sides) in prints.iter_mut().zip(covers).zip(sides) {
        // What it has lost already as it is never used larger.
        let used = p.how().size(p.whole);
        let least = if let Kind::Cells(..) = p.kind { 1.0 } else { p.whole.0 as f64 / used.0 as f64 };
        let mut upto = |covers: f64| {
            while p.more() && covers * least * f64::from(1u32 << (p.halved + 1).min(31)) * SPARE <= 1.0 {
                p.halved += 1;
            }
            p.halved
        };
        let careful = upto(sides);
        fronts.push(upto(covers));
        p.halved = careful;
    }
    let sum = |prints: &[Print]| prints.iter().map(Print::pixels).sum::<u64>();
    if sum(prints) > ROOM {
        prints.iter_mut().zip(fronts).for_each(|(p, front)| p.halved = front);
    }
    let mut all = sum(prints);
    let mut smaller = false;
    while all > ROOM {
        let Some(largest) = prints.iter_mut().filter(|p| p.more()).max_by_key(|p| p.pixels()) else {
            return Err(invalid(format!("the pictures of the scene are {} million pixels as small as they can be, and {} million fit. Use fewer cells in the sheets, or fewer sheets", million(all), ROOM / 1_000_000)));
        };
        all -= largest.pixels();
        largest.halved += 1;
        all += largest.pixels();
        smaller = true;
    }
    let leaves = prints.iter().map(|p| match (files, &p.bytes) {
        (Some(files), _) => Ok(Leaf::packed(files, &p.file, p.name, p.at.clone(), p.how(), p.whole)),
        (None, Some(bytes)) => p.how().unpacked(&bytes[p.at.clone()]).map(|pic| Leaf::there(Arc::new(pic))).ok_or_else(|| invalid("a picture of the scene is not a PNG or JPEG that can be used")),
        (None, None) => Err(invalid("a picture of the scene has no file")),
    });
    let leaves = leaves.collect::<Result<Vec<_>>>()?;
    for q in pieces.values_mut().flatten().filter(|q| q.prints.iter().any(Option::is_some)) {
        let halved: String = q.prints.iter().flatten().map(|k| format!(" {}", prints[*k].halved)).collect();
        let mut cells = q.shape.cells;
        if let (true, Some(k)) = (cells != WHOLE, q.prints[0]) {
            cells[2] -= prints[k].halved as f64;
        }
        q.shape = Arc::new(Shape { key: format!("{} at{halved}", q.shape.key), mesh: q.shape.mesh.clone(), pics: q.prints.map(|k| Some(leaves[k?].clone())), passing: false, cells, repeats: q.shape.repeats });
    }
    Ok(Kept { pixels: all, smaller })
}
