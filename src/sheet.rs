//! A flat picture that lies in a 3D scene, laid into the frame as the scene's camera sees it.
//!
//! What lies there, a layer or all of a group, is drawn flat first, with its effects, as large as its
//! nearest visible part needs. Each pixel of the frame then looks up where on that picture it is. Where
//! the picture is seen at a flat angle one pixel covers a long strip of it, and it takes the mean of up
//! to [`LOOKS`] places along that strip. The renderer does the sum itself, so all cards come to the same.
//!
//! Nothing nearer to the camera than the scene lets things be is drawn: a sheet that reaches past the
//! camera ends there. From behind it is seen mirrored, as a sheet of glass would be.

use crate::contract::Rect;
use crate::svg::Affine;

/// The rows of a map from a plane to a plane, as a camera sees one: the third value of what comes out divides the others.
pub type M3 = [[f64; 3]; 3];

/// The most places of the flat picture that one pixel is the mean of, at one moment.
pub const LOOKS: usize = 16;
/// How often the flat picture is halved for its far parts, at the most.
pub const HALVES: u32 = 6;

/// The most pixels a flat picture has for what rests on it: four canvases, and less of a very large one.
pub fn most(frame: Rect) -> f64 {
    let canvas = (frame.x1 - frame.x0) * (frame.y1 - frame.y0);
    (4.0 * canvas).min(canvas.max(16_777_216.0))
}

pub fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

pub fn of(m: Affine) -> M3 {
    [[m[0], m[2], m[4]], [m[1], m[3], m[5]], [0.0, 0.0, 1.0]]
}

/// `None`: it has no thickness from here, as a sheet seen from its edge.
pub fn inverse(m: &M3) -> Option<M3> {
    let minor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    let size: f64 = m.iter().map(|r| (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt()).product();
    (det.is_finite() && det.abs() > 1.0e-12 * size && size > 0.0).then(|| std::array::from_fn(|r| std::array::from_fn(|c| minor(c, r) / det)))
}

fn value(m: &M3, (x, y): (f64, f64)) -> [f64; 3] {
    m.map(|r| r[0] * x + r[1] * y + r[2])
}

/// Where a point goes. `None`: it is not before the camera.
pub fn point(m: &M3, p: (f64, f64)) -> Option<(f64, f64)> {
    let [x, y, w] = value(m, p);
    (w > 0.0).then(|| (x / w, y / w))
}

/// How many times longer the longest and the shortest way across a very small circle at `p` become.
fn stretch(m: &M3, p: (f64, f64)) -> (f64, f64) {
    let [x, y, w] = value(m, p);
    let (x, y) = (x / w, y / w);
    let [a, b] = [0, 1].map(|c| (m[0][c] - x * m[2][c]) / w);
    let [c, d] = [0, 1].map(|c| (m[1][c] - y * m[2][c]) / w);
    let (sum, det) = (a * a + b * b + c * c + d * d, (a * d - b * c).abs());
    let long = ((sum + (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt();
    (long, if long > 0.0 { det / long } else { 0.0 })
}

/// How a flat picture lies in one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// From the frame to the flat picture, for each moment of the shutter, or the frame's own time alone. The
    /// third value is one over how far away it is, and 1 at the nearest that is drawn.
    pub back: Vec<M3>,
    /// The box of the flat picture that what lies there rests in.
    pub rest: Rect,
}

/// The corners of what is seen of `rect`, a part of the flat picture, in `frame`: on the flat picture. `m` is the map to the frame.
fn seen(m: &M3, rect: Rect, frame: Rect) -> Vec<(f64, f64)> {
    let [x, y, w] = *m;
    let from = |r: [f64; 3], k: f64| std::array::from_fn::<f64, 3, _>(|i| r[i] + k * w[i]);
    // Each is a line on the flat picture, and what is seen lies where its value is not below 0.
    let near = [w[0], w[1], w[2] - 1.0];
    let sides = [near, from(x, -frame.x0), from(x.map(|v| -v), frame.x1), from(y, -frame.y0), from(y.map(|v| -v), frame.y1)];
    let mut all = vec![(rect.x0, rect.y0), (rect.x1, rect.y0), (rect.x1, rect.y1), (rect.x0, rect.y1)];
    for side in sides {
        let of = |(x, y): (f64, f64)| side[0] * x + side[1] * y + side[2];
        let mut cut = Vec::new();
        for (i, a) in all.iter().enumerate() {
            let b = all[(i + 1) % all.len()];
            let (va, vb) = (of(*a), of(b));
            if va >= 0.0 {
                cut.push(*a);
            }
            if (va >= 0.0) != (vb >= 0.0) {
                let t = va / (va - vb);
                cut.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        all = cut;
    }
    all
}

fn round(points: impl Iterator<Item = (f64, f64)>) -> Option<Rect> {
    points.fold(None, |r: Option<Rect>, (x, y)| Some(r.map_or(Rect { x0: x, y0: y, x1: x, y1: y }, |r| Rect { x0: r.x0.min(x), y0: r.y0.min(y), x1: r.x1.max(x), y1: r.y1.max(y) })))
}

fn both(a: Rect, b: Rect) -> Rect {
    Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }
}

/// The box round where `rect` of the flat picture is seen, in the frame or beside it. `None`: all of it is behind the camera.
pub fn cast(m: &M3, rect: Rect) -> Option<Rect> {
    let anywhere = Rect { x0: -1.0e6, y0: -1.0e6, x1: 1.0e6, y1: 1.0e6 };
    round(seen(m, rect, anywhere).into_iter().filter_map(|p| point(m, p)))
}

/// How the flat picture of something is drawn, which rests in `rect` and lies as `m` says: larger by the first
/// number, and with the second point in the middle of the canvas. `None`: nothing of it is seen.
pub fn drawn(m: &M3, rect: Rect, frame: Rect) -> Option<Affine> {
    let mut all = seen(m, rect, frame);
    if all.len() < 3 {
        // What is made of it, such as a glow or letters on their way, may be seen where it is not itself.
        let (w, h) = ((rect.x1 - rect.x0).max(frame.x1 - frame.x0), (rect.y1 - rect.y0).max(frame.y1 - frame.y0));
        all = seen(m, Rect { x0: rect.x0 - w, y0: rect.y0 - h, x1: rect.x1 + w, y1: rect.y1 + h }, frame);
    }
    let there = round(all.iter().copied()).filter(|_| all.len() >= 3)?;
    let (wide, high) = ((there.x1 - there.x0).max(1.0e-9), (there.y1 - there.y0).max(1.0e-9));
    let long = (frame.x1 - frame.x0).max(frame.y1 - frame.y0);
    let cap = (2.0 * long / wide.max(high)).min((most(frame) / (wide * high)).sqrt());
    let k = all.iter().map(|p| stretch(m, *p).0).fold(0.0, f64::max).min(cap).min(crate::contract::MAX_SCALE);
    let (x, y) = ((there.x0 + there.x1) / 2.0, (there.y0 + there.y1) / 2.0);
    (k.is_finite() && k > 1.0e-6).then(|| [k, 0.0, 0.0, k, (frame.x0 + frame.x1) / 2.0 - k * x, (frame.y0 + frame.y1) / 2.0 - k * y])
}

/// How far the points of `rect` that are seen at first go from one of these moments to the next, all together: the farthest.
pub fn way(all: &[Option<M3>], own: &M3, rect: Rect, frame: Rect) -> f64 {
    let of = |p: (f64, f64)| {
        let places: Vec<Option<(f64, f64)>> = all.iter().map(|m| m.as_ref().and_then(|m| point(m, p).filter(|_| value(m, p)[2] >= 1.0))).collect();
        places.windows(2).filter_map(|w| Some((w[0]?, w[1]?))).map(|(a, b)| (b.0 - a.0).hypot(b.1 - a.1)).sum::<f64>()
    };
    seen(own, rect, frame).into_iter().map(of).fold(0.0, f64::max)
}

impl Sheet {
    fn forth(&self) -> impl Iterator<Item = M3> + '_ {
        self.back.iter().filter_map(inverse)
    }

    /// The part of `rect`, on the flat picture, that is seen in `frame` at any moment.
    pub fn needs(&self, rect: Rect, frame: Rect) -> Option<Rect> {
        self.forth().filter_map(|m| round(seen(&m, rect, frame).into_iter())).reduce(both)
    }

    /// Where in `frame` that part of the flat picture shows.
    pub fn shows(&self, rect: Rect, frame: Rect) -> Option<Rect> {
        self.forth().filter_map(|m| round(seen(&m, rect, frame).into_iter().filter_map(|p| point(&m, p)))).reduce(both)
    }

    /// The most looks one pixel takes at one moment.
    pub fn looks(&self) -> usize {
        (256 / self.back.len().max(1)).clamp(2, LOOKS)
    }

    /// How often the flat picture has to be halved for the far parts of `rect`.
    pub fn halves(&self, rect: Rect, frame: Rect) -> u32 {
        let looks = self.looks() as f64;
        let small = |m: M3| {
            let of = |p: &(f64, f64)| { let (long, short) = stretch(&m, *p); (1.0 / long).max(1.0 / (short * looks)) };
            seen(&m, rect, frame).iter().map(of).fold(1.0, f64::max)
        };
        let most = self.forth().map(small).fold(1.0, f64::max);
        // Less than an eighth of a size smaller is no reason for another.
        ((most.log2() - 0.125).ceil().max(0.0) as u32).min(HALVES)
    }

    /// The same between smaller pictures of both, `m` being the map to those.
    pub fn within(&self, m: Affine) -> Sheet {
        let there = of(m);
        let Some(back) = inverse(&there) else { return self.clone() };
        Sheet { back: self.back.iter().map(|b| mul(&there, &mul(b, &back))).collect(), rest: crate::pose::map_rect(m, self.rest) }
    }

    pub fn bits(&self) -> impl Iterator<Item = u8> + '_ {
        self.back.iter().flatten().flatten().flat_map(|v| v.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Rect = Rect { x0: 0.0, y0: 0.0, x1: 1920.0, y1: 1080.0 };

    /// A floor under a camera that looks level: `down` pixels below the middle is `1000 / down` away.
    fn floor() -> M3 {
        // The point (x, y) of the floor is x to the right and 1000 - y away.
        [[1000.0, -960.0, 960_000.0], [0.0, -540.0, 540_000.0 + 1.0e5], [0.0, -1.0, 1000.0]]
    }

    #[test]
    fn a_map_and_its_inverse_undo_each_other() {
        let m = floor();
        let back = inverse(&m).unwrap();
        for p in [(3.0, 4.0), (-200.0, 900.0), (77.0, -5000.0)] {
            let (x, y) = point(&back, point(&m, p).unwrap()).unwrap();
            assert!((x - p.0).hypot(y - p.1) < 1.0e-6, "{p:?} came back as {x}, {y}");
        }
        assert!(inverse(&[[1.0, 2.0, 0.0], [2.0, 4.0, 0.0], [0.0, 0.0, 1.0]]).is_none(), "from its edge there is nothing to see");
    }

    #[test]
    fn a_sheet_ends_before_the_camera_and_at_the_edge_of_the_frame() {
        // Past y = 999 it is nearer than 1 to the camera.
        let sheet = Sheet { back: vec![inverse(&floor()).unwrap()], rest: FRAME };
        let all = Rect { x0: -5000.0, y0: -5000.0, x1: 5000.0, y1: 5000.0 };
        let needs = sheet.needs(all, FRAME).unwrap();
        assert!(needs.y1 < 999.0 && needs.y1 > 700.0, "{needs:?}");
        let shows = sheet.shows(all, FRAME).unwrap();
        assert!(shows.y0 > 540.0 && (shows.y1 - 1080.0).abs() < 1.0e-6 && shows.x0.abs() < 1.0e-6, "{shows:?}");
        assert!(sheet.needs(Rect { x0: 0.0, y0: 1001.0, x1: 10.0, y1: 2000.0 }, FRAME).is_none(), "behind the camera");
        assert!(sheet.halves(all, FRAME) >= 1, "its far end is much smaller");
    }

    #[test]
    fn a_flat_picture_is_as_large_as_it_shows_and_no_larger_than_so_many_canvases() {
        let straight = |k: f64| of([k, 0.0, 0.0, k, 0.0, 0.0]);
        let rect = Rect { x0: 100.0, y0: 100.0, x1: 500.0, y1: 200.0 };
        assert!((drawn(&straight(0.5), rect, FRAME).unwrap()[0] - 0.5).abs() < 1.0e-9);
        assert_eq!(Sheet { back: vec![straight(1.0)], rest: rect }.halves(rect, FRAME), 0);
        // Of what is large only the part in the frame counts.
        assert!((drawn(&straight(3.0), rect, FRAME).unwrap()[0] - 3.0).abs() < 1.0e-9);
        let near = drawn(&floor(), Rect { x0: -5000.0, y0: 0.0, x1: 5000.0, y1: 998.0 }, FRAME).unwrap();
        assert!(near[0] <= 2.0 * 1920.0 / 1000.0, "{near:?}");
        assert!(drawn(&straight(1.0), Rect { x0: 9000.0, y0: 0.0, x1: 9010.0, y1: 5.0 }, FRAME).is_none());
    }
}
