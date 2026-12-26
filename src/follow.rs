//! A point of a video followed from frame to frame, for a layer that is to
//! stick to it. `set_layer` with `follow` is measured once, before the edit,
//! and stored as position keys beside what they were measured from: nothing
//! is looked for while a frame is drawn.
//!
//! What is followed is the small piece of picture round the point. In each
//! frame it is looked for near where it should be by now, as it looked in the
//! frame before; then it is held against the piece as it was at first, so that
//! small errors do not add up. How alike the two are says how sure the place is.

/// What to send for a clip that is to follow a point: only a group with it in can.
/// `within`: the group it is in already.
pub(crate) fn instead(clip: &str, within: Option<&str>, follow: &serde_json::Value) -> String {
    let group = within.map_or_else(|| clip.to_string(), |g| format!("{g}/{clip}"));
    let first = serde_json::json!({ "op": "group_range", "group": group, "clips": [clip] });
    let then = serde_json::json!({ "op": "set_group", "group": group, "follow": follow });
    let inside = if within.is_none() { format!(". If the clip is in a group already, name the new one inside that, as in \"its group/{clip}\"") } else { String::new() };
    format!("a clip follows a point in a group of its own. Send this in one edit: {first} and this in the next: {then}{inside}")
}

/// Frames are made smaller by a whole number until they are at most this wide.
const WIDEST: usize = 960;
/// Alike, from -1 to 1: under this the point is lost, or has slid off to something else.
const LOST: f32 = 0.6;
const SLID: f32 = 0.2;
/// Under this, compared with the first piece, the place is worth a look.
const DOUBT: f32 = 0.5;
/// So sure of the first piece, its place is taken and not that of the frame before.
const SURE: f32 = 0.8;
/// As alike as this, another place near the first is the same to look at.
const REPEATS: f32 = 0.85;

/// How light a frame is, made smaller.
pub struct Grey {
    width: usize,
    height: usize,
    /// How many pixels of the frame one of these is wide.
    pub by: usize,
    light: Vec<f32>,
}

impl Grey {
    pub fn new(rgb: &[u8], width: usize, height: usize) -> Grey {
        let by = width.div_ceil(WIDEST).max(1);
        let (w, h) = ((width / by).max(1), (height / by).max(1));
        let mut light = vec![0.0f32; w * h];
        for y in 0..(h * by).min(height) {
            let row = &rgb[y * width * 3..][..width * 3];
            let out = &mut light[y / by * w..][..w];
            for (x, px) in row.chunks_exact(3).take(w * by).enumerate() {
                out[x / by] += 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
            }
        }
        let share = 1.0 / (by * by) as f32;
        light.iter_mut().for_each(|v| *v *= share);
        Grey { width: w, height: h, by, light }
    }

    fn at(&self, x: isize, y: isize) -> f32 {
        let (x, y) = (x.clamp(0, self.width as isize - 1) as usize, y.clamp(0, self.height as isize - 1) as usize);
        self.light[y * self.width + x]
    }

    /// The piece `r` pixels round a point, without its brightness and contrast.
    /// Between pixels it is mixed; past the edge the edge goes on.
    fn piece(&self, (x, y): (f64, f64), r: isize) -> Piece {
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = ((x - left) as f32, (y - top) as f32);
        let (left, top) = (left as isize, top as isize);
        let mut light = Vec::with_capacity(((2 * r + 1) * (2 * r + 1)) as usize);
        for dy in -r..=r {
            for dx in -r..=r {
                let (px, py) = (left + dx, top + dy);
                let upper = self.at(px, py) * (1.0 - fx) + self.at(px + 1, py) * fx;
                let lower = self.at(px, py + 1) * (1.0 - fx) + self.at(px + 1, py + 1) * fx;
                light.push(upper * (1.0 - fy) + lower * fy);
            }
        }
        let mean = light.iter().sum::<f32>() / light.len() as f32;
        light.iter_mut().for_each(|v| *v -= mean);
        let strength = light.iter().map(|v| v * v).sum::<f32>().sqrt();
        light.iter_mut().for_each(|v| *v /= strength.max(1e-3));
        Piece { deviation: strength / (light.len() as f32).sqrt(), light }
    }

    fn holds(&self, (x, y): (f64, f64)) -> bool {
        x >= 0.0 && y >= 0.0 && x <= self.width as f64 - 1.0 && y <= self.height as f64 - 1.0
    }
}

#[derive(Clone)]
struct Piece {
    light: Vec<f32>,
    /// In levels of 255.
    deviation: f32,
}

impl Piece {
    fn alike(&self, other: &Piece) -> f32 {
        self.light.iter().zip(&other.light).map(|(a, b)| a * b).sum()
    }
}

/// Where the point is in a frame, in pixels of the frame, and how alike the
/// piece round it is to the first.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub x: f64,
    pub y: f64,
    pub alike: f32,
}

impl Seen {
    pub fn doubtful(&self) -> bool {
        self.alike < DOUBT
    }
}

#[derive(Clone)]
pub struct Follower {
    first: Piece,
    last: Piece,
    r: isize,
    at: (f64, f64),
    going: (f64, f64),
    /// How many frames it has looked like something else.
    slid: usize,
    /// Close by it looks the same again, so one can be taken for the other.
    pub repeats: bool,
}

impl Follower {
    /// Start at a point of a frame, in its pixels. `None`: there is nothing
    /// round it to go by, such as plain sky.
    pub fn new(frame: &Grey, x: f64, y: f64) -> Option<Follower> {
        let by = frame.by as f64;
        let at = ((x + 0.5) / by - 0.5, (y + 0.5) / by - 0.5);
        let r = (frame.width.min(frame.height) / 6).clamp(4, 20) as isize;
        let first = frame.piece(at, r);
        if first.deviation < 2.5 {
            return None;
        }
        // As far as it is looked for, but for the place itself.
        let reach = (frame.width as isize / 40).max(6);
        let far = (r / 4).max(3);
        let places = (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy))).filter(|(dx, dy)| dx.abs() > far || dy.abs() > far);
        let repeats = places.into_iter().any(|(dx, dy)| first.alike(&frame.piece((at.0 + dx as f64, at.1 + dy as f64), r)) > REPEATS);
        Some(Follower { last: first.clone(), first, r, at, going: (0.0, 0.0), slid: 0, repeats })
    }

    /// The best place within `reach` steps of `round`, and how alike it is there.
    fn look(&self, frame: &Grey, what: &Piece, round: (f64, f64), reach: isize, step: f64) -> ((f64, f64), f32) {
        let side = (2 * reach + 1) as usize;
        let mut all = Vec::with_capacity(side * side);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                all.push(what.alike(&frame.piece((round.0 + dx as f64 * step, round.1 + dy as f64 * step), self.r)));
            }
        }
        let best = (0..all.len()).fold(0, |a, b| if all[b] > all[a] { b } else { a });
        let (i, j) = (best % side, best / side);
        // Between the steps: the top of the curve through the best and its two neighbours.
        let top = |k: usize, along: usize| {
            if k == 0 || k + 1 == side {
                return 0.0;
            }
            let (a, b, c) = (all[best - along] as f64, all[best] as f64, all[best + along] as f64);
            let bend = a - 2.0 * b + c;
            if bend < -1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 }
        };
        let off = |k: usize, along: usize| (k as f64 - reach as f64 + top(k, along)) * step;
        ((round.0 + off(i, 1), round.1 + off(j, side)), all[best])
    }

    /// Find it in the next frame, or the one before when going back. `None`: it is lost.
    pub fn next(&mut self, frame: &Grey) -> Option<Seen> {
        let guess = (self.at.0 + self.going.0, self.at.1 + self.going.1);
        let reach = (frame.width as f64 / 40.0).max(6.0);
        let step = (self.r as f64 / 5.0).max(1.0);
        let (near, _) = self.look(frame, &self.last, guess, (reach / step).ceil() as isize, step);
        let (by_last, like_last) = self.look(frame, &self.last, near, step.ceil() as isize, 1.0);
        let (by_first, like_first) = self.look(frame, &self.first, by_last, 3, 1.0);
        let place = if like_first > SURE { by_first } else { by_last };
        self.slid = if like_first < SLID { self.slid + 1 } else { 0 };
        if like_last.max(like_first) < LOST || self.slid >= 3 || !frame.holds(place) {
            return None;
        }
        let way = (place.0 - self.at.0, place.1 - self.at.1);
        self.going = ((self.going.0 + way.0) / 2.0, (self.going.1 + way.1) / 2.0);
        self.at = place;
        self.last = frame.piece(place, self.r);
        let by = frame.by as f64;
        Some(Seen { x: (place.0 + 0.5) * by - 0.5, y: (place.1 + 0.5) * by - 0.5, alike: like_first })
    }
}

/// Which of these places, at even times, are needed so that straight lines
/// between them come within `near` of all the others.
pub fn needed(places: &[(f64, f64, f64)], near: f64) -> Vec<usize> {
    let mut keep = vec![false; places.len()];
    let mut open = vec![(0, places.len().saturating_sub(1))];
    if let (Some(first), true) = (keep.first_mut(), !places.is_empty()) {
        *first = true;
    }
    if let Some(last) = keep.last_mut() {
        *last = true;
    }
    while let Some((a, b)) = open.pop() {
        let off = |i: usize| {
            let ((t0, x0, y0), (t1, x1, y1), (t, x, y)) = (places[a], places[b], places[i]);
            let p = (t - t0) / (t1 - t0);
            (x - x0 - (x1 - x0) * p).hypot(y - y0 - (y1 - y0) * p)
        };
        let Some(worst) = (a + 1..b).max_by(|i, j| off(*i).total_cmp(&off(*j))).filter(|i| off(*i) > near) else { continue };
        keep[worst] = true;
        open.extend([(a, worst), (worst, b)]);
    }
    (0..places.len()).filter(|i| keep[*i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A patterned card on a patterned ground, `w` x `h`, with its middle there, all of it drawn `by` times as large.
    fn scene(w: usize, h: usize, (cx, cy): (f64, f64), covered: bool, by: f64) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                let (x, y) = (x as f64 / by, y as f64 / by);
                let (dx, dy) = (x - cx, y - cy);
                let ground = 110.0 + 25.0 * (x * 0.21).sin() * (y * 0.17).cos();
                // Nothing in it comes again within the card: what repeats evenly has no one place.
                let card = 128.0 + 60.0 * (dx * 0.31 + 0.4).sin() * (dy * 0.23 - 0.8).cos() + 40.0 * (dx * 0.13 + dy * 0.19).sin();
                let v = if !covered && dx.abs() < 22.0 && dy.abs() < 22.0 { card } else { ground };
                out.extend([v as u8; 3]);
            }
        }
        out
    }

    #[test]
    fn a_point_is_followed_to_a_part_of_a_pixel_and_let_go_when_it_is_gone() {
        for (w, h, by) in [(320, 180, 1.0), (1920, 1080, 2.0)] {
            let way = |k: usize| (90.0 + 2.3 * k as f64 + 6.0 * (k as f64 * 0.4).sin(), 80.0 + 0.7 * k as f64);
            let grey = |k: usize, covered| Grey::new(&scene(w, h, way(k), covered, by), w, h);
            let off = (4.0, -3.0);
            let mut f = Follower::new(&grey(0, false), (way(0).0 + off.0) * by, (way(0).1 + off.1) * by).unwrap();
            assert!(!f.repeats);
            for k in 1..if w > 1000 { 12 } else { 40 } {
                let seen = f.next(&grey(k, false)).unwrap_or_else(|| panic!("lost at {k}"));
                let away = (seen.x - (way(k).0 + off.0) * by).hypot(seen.y - (way(k).1 + off.1) * by);
                // Half a pixel of the size it is looked at.
                assert!(away < 0.5 * by && !seen.doubtful(), "{w}, frame {k}: {away} pixels off, {seen:?}");
            }
            let last = if w > 1000 { 12 } else { 40 };
            let gone = (last..last + 4).take_while(|k| f.next(&grey(*k, true)).is_some()).count();
            assert!(gone < 3, "it is not looked for in the ground for long");
        }
    }

    #[test]
    fn a_plain_place_is_nothing_to_go_by() {
        let plain = Grey::new(&[90; 200 * 100 * 3], 200, 100);
        assert!(Follower::new(&plain, 50.0, 50.0).is_none());
        let fence: Vec<u8> = (0..320 * 180).flat_map(|i| [if i % 320 % 12 < 5 { 200 } else { 60 }; 3]).collect();
        assert!(Follower::new(&Grey::new(&fence, 320, 180), 160.0, 90.0).unwrap().repeats);
    }

    #[test]
    fn only_the_keys_that_say_something_are_kept() {
        let places: Vec<(f64, f64, f64)> = (0..100).map(|i| (i as f64, if i < 50 { 0.0 } else { (i - 50) as f64 * 3.0 }, 7.0)).collect();
        let kept = needed(&places, 0.3);
        assert_eq!(kept, [0, 50, 99]);
        assert_eq!((needed(&[], 0.3), needed(&places[..1], 0.3), needed(&places[..2], 0.3)), (vec![], vec![0], vec![0, 1]));
    }
}
