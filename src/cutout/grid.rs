//! Small image operations for cutouts, on planes of floats. The person
//! models see a picture as [`G`] by [`G`] cells, so most work is done there.

/// Cells along each side of the grid a person's mask is kept on.
pub const G: usize = 256;
pub const CELLS: usize = G * G;

/// 0 up to `a`, 1 from `b` on, straight between; `b` may be the smaller.
pub fn ramp(x: f32, a: f32, b: f32) -> f32 {
    ((x - a) / (b - a)).clamp(0.0, 1.0)
}

/// For each output position, the first input it reads and its weights: a
/// triangle filter, widened when shrinking so no input is skipped.
fn weights(from: f32, to: f32, size: usize, out: usize) -> Vec<(usize, Vec<f32>)> {
    let step = (to - from) / out as f32;
    let reach = step.max(1.0);
    (0..out)
        .map(|i| {
            let centre = from + (i as f32 + 0.5) * step - 0.5;
            let first = (centre - reach).ceil().max(0.0) as usize;
            let last = ((centre + reach).floor().max(0.0) as usize).min(size - 1);
            let first = first.min(last);
            let mut w: Vec<f32> = (first..=last).map(|j| (1.0 - (j as f32 - centre).abs() / reach).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            if sum > 0.0 {
                w.iter_mut().for_each(|v| *v /= sum);
            } else {
                w = vec![1.0];
            }
            (first, w)
        })
        .collect()
}

/// A rectangle of a picture, in pixels: left, top, right, bottom.
pub type Rect = (usize, usize, usize, usize);

/// Resizes packed RGB8 pictures, all of one size, to planes. How is worked
/// out once.
pub struct Shrink {
    width: usize,
    across: Vec<(usize, Vec<f32>)>,
    down: Vec<(usize, Vec<f32>)>,
}

impl Shrink {
    /// From `part` of a picture `size` large, in its pixels, to `to`. The
    /// part may reach outside the picture, whose edge then goes on.
    pub fn new(size: (usize, usize), part: (f32, f32, f32, f32), to: (usize, usize)) -> Shrink {
        Shrink {
            width: size.0,
            across: weights(part.0, part.2, size.0, to.0),
            down: weights(part.1, part.3, size.1, to.1),
        }
    }

    /// Three planes one after another, 0 to 255.
    pub fn run(&self, rgb: &[u8]) -> Vec<f32> {
        let (w, h, line) = (self.across.len(), self.down.len(), self.width * 3);
        let mut mixed = vec![0f32; w * h * 3];
        let work = line * self.down.iter().map(|(_, ws)| ws.len()).sum::<usize>();
        in_bands(&mut mixed, w * 3, work, |top, rows| {
            // The rows of the picture are added up whole, which is quick, and then taken across.
            let mut sum = vec![0f32; line];
            for (out, (first, ws)) in rows.chunks_exact_mut(w * 3).zip(&self.down[top..]) {
                sum.fill(0.0);
                for (j, k) in ws.iter().enumerate() {
                    sum.iter_mut().zip(&rgb[(first + j) * line..][..line]).for_each(|(s, v)| *s += *v as f32 * k);
                }
                for (o, (first, ws)) in out.chunks_exact_mut(3).zip(&self.across) {
                    for (p, k) in sum[first * 3..].chunks_exact(3).zip(ws) {
                        o[0] += p[0] * k;
                        o[1] += p[1] * k;
                        o[2] += p[2] * k;
                    }
                }
            }
        });
        let mut out = vec![0f32; w * h * 3];
        for (c, plane) in out.chunks_exact_mut(w * h).enumerate() {
            plane.iter_mut().zip(mixed[c..].iter().step_by(3)).for_each(|(o, v)| *o = *v);
        }
        out
    }
}

/// Part of a packed RGB8 picture `width` wide, resized to `w` by `h`, as
/// three planes one after another, 0 to 255.
pub fn planes(rgb: &[u8], width: usize, part: Rect, w: usize, h: usize) -> Vec<f32> {
    let part = (part.0 as f32, part.1 as f32, part.2 as f32, part.3 as f32);
    Shrink::new((width, rgb.len() / 3 / width), part, (w, h)).run(rgb)
}

/// One plane `sw` by `sh`, read from `part` of it (in its own cells, which
/// may be fractions) and resized to `w` by `h`. Outside the plane is its edge.
pub fn resize(src: &[f32], from: (usize, usize), part: (f32, f32, f32, f32), to: (usize, usize)) -> Vec<f32> {
    let mut out = vec![0f32; to.0 * to.1];
    let rows = Resized::new(src, from, part, to);
    let mut held = Held::new();
    out.chunks_exact_mut(to.0).enumerate().for_each(|(y, row)| rows.row(y, row, &mut held));
    out
}

/// A plane being resized, a row at a time and in any order.
pub struct Resized<'a> {
    src: &'a [f32],
    width: usize,
    /// From one row to the next in `src`.
    stride: usize,
    across: Vec<(usize, Vec<f32>)>,
    down: Vec<(usize, Vec<f32>)>,
}

/// Source rows already resized across, to be used again for the next row.
pub type Held = Vec<(usize, Vec<f32>)>;

impl<'a> Resized<'a> {
    pub fn new(src: &'a [f32], (sw, sh): (usize, usize), part: (f32, f32, f32, f32), (w, h): (usize, usize)) -> Resized<'a> {
        Resized {
            src,
            width: sw,
            stride: sw,
            across: weights(part.0, part.2, sw, w),
            down: weights(part.1, part.3, sh, h),
        }
    }

    /// The plane's rows lie this far apart in what it is made from.
    pub fn every(mut self, stride: usize) -> Resized<'a> {
        self.stride = stride;
        self
    }

    pub fn row(&self, y: usize, out: &mut [f32], held: &mut Held) {
        let (first, ws) = &self.down[y];
        held.retain(|(q, _)| q >= first && *q < first + ws.len());
        out.fill(0.0);
        for (j, k) in ws.iter().enumerate() {
            let at = held.iter().position(|(q, _)| *q == first + j).unwrap_or_else(|| {
                let line = &self.src[(first + j) * self.stride..][..self.width];
                held.push((
                    first + j,
                    self.across.iter().map(|(f, ws)| line[*f..].iter().zip(ws).map(|(v, k)| v * k).sum()).collect(),
                ));
                held.len() - 1
            });
            out.iter_mut().zip(&held[at].1).for_each(|(o, v)| *o += v * k);
        }
    }
}

/// Work on the rows of a picture `w` wide on several threads, a band of rows
/// each, when there is `work` enough: the numbers to go through. `band` is
/// given the first row and the rows.
pub fn in_bands<T: Send>(rows: &mut [T], w: usize, work: usize, band: impl Fn(usize, &mut [T]) + Sync) {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8).min(work / 200_000);
    if threads < 2 {
        return band(0, rows);
    }
    let each = (rows.len() / w).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, part) in rows.chunks_mut(each * w).enumerate() {
            let band = &band;
            scope.spawn(move || band(i * each, part));
        }
    });
}

fn turned(v: &[f32]) -> Vec<f32> {
    let mut out = vec![0f32; CELLS];
    for by in (0..G).step_by(16) {
        for bx in (0..G).step_by(16) {
            for y in by..by + 16 {
                for x in bx..bx + 16 {
                    out[x * G + y] = v[y * G + x];
                }
            }
        }
    }
    out
}

/// Run `down`, which works down the columns a whole row at a time, on the
/// columns and then on the rows.
fn both_ways(v: &[f32], down: impl Fn(&[f32]) -> Vec<f32>) -> Vec<f32> {
    turned(&down(&turned(&down(v))))
}

fn row(v: &[f32], y: i64) -> &[f32] {
    let y = y.clamp(0, G as i64 - 1) as usize;
    &v[y * G..(y + 1) * G]
}

/// A soft blur of about `sigma` cells.
pub fn blur(v: &[f32], sigma: f32) -> Vec<f32> {
    if sigma < 2.0 {
        let r = (sigma * 3.0).ceil() as i64;
        let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
        let sum: f32 = k.iter().sum();
        return both_ways(v, |v| {
            let mut out = vec![0f32; CELLS];
            for (y, o) in out.chunks_exact_mut(G).enumerate() {
                for (j, k) in k.iter().enumerate() {
                    let k = k / sum;
                    o.iter_mut().zip(row(v, y as i64 + j as i64 - r)).for_each(|(o, v)| *o += v * k);
                }
            }
            out
        });
    }
    // Three running means come close to the same shape at any size.
    let r = ((((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round() as i64).clamp(1, G as i64 / 2);
    both_ways(v, |v| {
        let mut v = v.to_vec();
        for _ in 0..3 {
            let mut out = vec![0f32; CELLS];
            let mut sum = [0f64; G];
            for y in -r..=r {
                sum.iter_mut().zip(row(&v, y)).for_each(|(s, v)| *s += *v as f64);
            }
            for (y, o) in out.chunks_exact_mut(G).enumerate() {
                let y = y as i64;
                for (((o, s), new), old) in o.iter_mut().zip(&mut sum).zip(row(&v, y + r + 1)).zip(row(&v, y - r)) {
                    *o = (*s / (2 * r + 1) as f64).max(0.0) as f32;
                    *s += *new as f64 - *old as f64;
                }
            }
            v = out;
        }
        v
    })
}

/// The means within `r` pixels each way of `N` planes `w` by `h`, whose
/// edges go on outside them. `row` gives row `y` of all of them, one after
/// another. Done together, a few rows at a time, which keeps them at hand.
pub fn box_means<const N: usize>(w: usize, h: usize, r: usize, row: impl Fn(usize, &mut [f32]) + Sync) -> Vec<f32> {
    let share = 1.0 / (2 * r + 1) as f32;
    let mut out = vec![0f32; w * h * N];
    in_bands(&mut out, w * N, w * h * N * (2 * r + 1), |top, rows| {
        // The rows a mean is made of, already taken across, by their number.
        let span = 2 * r + 1;
        let (mut plain, mut wide, mut across) = (vec![0f32; w * N], vec![0f32; w + 2 * r], vec![0f32; w * N * span]);
        let mut held = vec![usize::MAX; span];
        for (y, out) in rows.chunks_exact_mut(w * N).enumerate().map(|(i, o)| (top + i, o)) {
            out.fill(0.0);
            for d in 0..span {
                let q = (y + d).saturating_sub(r).min(h - 1);
                let slot = &mut across[q % span * w * N..][..w * N];
                if held[q % span] != q {
                    held[q % span] = q;
                    row(q, &mut plain);
                    for (line, slot) in plain.chunks_exact(w).zip(slot.chunks_exact_mut(w)) {
                        wide[..r].fill(line[0]);
                        wide[r..r + w].copy_from_slice(line);
                        wide[r + w..].fill(line[w - 1]);
                        slot.fill(0.0);
                        for d in 0..span {
                            slot.iter_mut().zip(&wide[d..]).for_each(|(o, v)| *o += v * share);
                        }
                    }
                }
                out.iter_mut().zip(&*slot).for_each(|(o, v)| *o += v * share);
            }
        }
    });
    out
}

/// The largest value within `r` cells each way.
pub fn dilate(v: &[f32], r: usize) -> Vec<f32> {
    both_ways(v, |v| {
        let mut out = v.to_vec();
        for (y, o) in out.chunks_exact_mut(G).enumerate() {
            for j in y.saturating_sub(r)..(y + r + 1).min(G) {
                o.iter_mut().zip(row(v, j as i64)).for_each(|(o, v)| *o = if *v > *o { *v } else { *o });
            }
        }
        out
    })
}

/// The smallest value within `r` cells each way. The picture's edge takes nothing away.
pub fn erode(v: &[f32], r: usize) -> Vec<f32> {
    let flipped: Vec<f32> = v.iter().map(|v| -v).collect();
    dilate(&flipped, r).into_iter().map(|v| -v).collect()
}

/// Up to `n` cells deepest inside `inside`, well apart, as their centres.
pub fn deep(inside: impl Fn(usize) -> bool, n: usize) -> Vec<(f32, f32)> {
    // Distance to the nearest cell outside, the picture's edge counting as outside.
    let mut d = vec![0f32; CELLS];
    let get = |d: &[f32], x: i64, y: i64| {
        if x < 0 || y < 0 || x >= G as i64 || y >= G as i64 {
            0.0
        } else {
            d[y as usize * G + x as usize]
        }
    };
    for i in 0..CELLS {
        if inside(i) {
            let (x, y) = ((i % G) as i64, (i / G) as i64);
            d[i] = (get(&d, x - 1, y) + 1.0)
                .min(get(&d, x, y - 1) + 1.0)
                .min(get(&d, x - 1, y - 1) + 1.4)
                .min(get(&d, x + 1, y - 1) + 1.4);
        }
    }
    for i in (0..CELLS).rev() {
        if d[i] > 0.0 {
            let (x, y) = ((i % G) as i64, (i / G) as i64);
            d[i] = d[i]
                .min(get(&d, x + 1, y) + 1.0)
                .min(get(&d, x, y + 1) + 1.0)
                .min(get(&d, x + 1, y + 1) + 1.4)
                .min(get(&d, x - 1, y + 1) + 1.4);
        }
    }
    let mut out = Vec::new();
    while out.len() < n {
        let best = (0..CELLS).fold(0, |b, i| if d[i] > d[b] { i } else { b });
        if d[best] < 2.5 {
            break;
        }
        let (cx, cy, r) = ((best % G) as f32, (best / G) as f32, (d[best] * 1.5).max(14.0));
        out.push((cx + 0.5, cy + 0.5));
        for (i, d) in d.iter_mut().enumerate() {
            let (dx, dy) = ((i % G) as f32 - cx, (i / G) as f32 - cy);
            if dx * dx + dy * dy < r * r {
                *d = 0.0;
            }
        }
    }
    out
}

/// The separate pieces of the cells where `on` holds, corners touching.
pub fn pieces(on: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; CELLS];
    let mut out = Vec::new();
    for start in 0..CELLS {
        if seen[start] || !on(start) {
            continue;
        }
        seen[start] = true;
        let mut piece = vec![start];
        let mut next = 0;
        while next < piece.len() {
            let (x, y) = (piece[next] % G, piece[next] / G);
            next += 1;
            for ny in y.saturating_sub(1)..(y + 2).min(G) {
                for nx in x.saturating_sub(1)..(x + 2).min(G) {
                    let i = ny * G + nx;
                    if !seen[i] && on(i) {
                        seen[i] = true;
                        piece.push(i);
                    }
                }
            }
        }
        out.push(piece);
    }
    out
}

/// The box round the cells where `on` holds, right and bottom exclusive.
pub fn bounds(on: impl Fn(usize) -> bool) -> Option<Rect> {
    (0..CELLS).filter(|i| on(*i)).fold(None, |b, i| {
        let (x, y) = (i % G, i / G);
        let (x0, y0, x1, y1) = b.unwrap_or((x, y, x + 1, y + 1));
        Some((x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resized_picture_keeps_its_places_and_its_level() {
        // Left half red, right half blue, 40 by 20.
        let rgb: Vec<u8> = (0..800).flat_map(|i| if i % 40 < 20 { [200, 0, 0] } else { [0, 0, 100] }).collect();
        for (w, h) in [(10, 5), (80, 40), (32, 32)] {
            let p = planes(&rgb, 40, (0, 0, 40, 20), w, h);
            assert!((p[w / 4] - 200.0).abs() < 0.01 && p[2 * w * h + w / 4].abs() < 0.01, "{w}x{h}");
            assert!((p[2 * w * h + w * h - 1] - 100.0).abs() < 0.01, "{w}x{h}");
            let red: f32 = p[..w * h].iter().sum::<f32>() / (w * h) as f32;
            assert!((red - 100.0).abs() < 1.0, "{w}x{h}: {red}");
        }
        let right = planes(&rgb, 40, (20, 0, 40, 20), 8, 8);
        assert!(right[7].abs() < 0.01 && (right[2 * 64 + 7] - 100.0).abs() < 0.01);
    }

    #[test]
    fn means_are_of_the_pixels_around_whatever_the_threads() {
        let (w, h) = (700, 401);
        let v: Vec<f32> = (0..w * h).map(|i| (i * 7919 % 1000) as f32).collect();
        let means = box_means::<2>(w, h, 2, |y, out| {
            out[..w].copy_from_slice(&v[y * w..][..w]);
            out[w..].iter_mut().zip(&v[y * w..]).for_each(|(o, v)| *o = v * 2.0);
        });
        for (x, y) in [(0, 0), (1, 1), (350, 200), (699, 400), (3, 399), (640, 51), (12, 100), (500, 101)] {
            let at = |x: i64, y: i64| v[y.clamp(0, h as i64 - 1) as usize * w + x.clamp(0, w as i64 - 1) as usize];
            let want = (-2..=2)
                .flat_map(|b| (-2..=2).map(move |a| (a, b)))
                .map(|(a, b)| at(x as i64 + a, y as i64 + b))
                .sum::<f32>()
                / 25.0;
            let row = &means[y * w * 2..];
            assert!(
                (row[x] - want).abs() < 0.01 && (row[w + x] - want * 2.0).abs() < 0.02,
                "{x},{y}: {} {want}",
                row[x]
            );
        }
    }

    #[test]
    fn the_deepest_cells_are_the_middles_of_the_parts() {
        let part = |x0: usize, i: usize| (x0..x0 + 41).contains(&(i % G)) && (100..141).contains(&(i / G));
        let found = deep(|i| part(20, i) || part(150, i), 2);
        assert_eq!(found.len(), 2);
        assert!(
            found.iter().any(|p| (p.0 - 40.5).abs() < 2.0) && found.iter().any(|p| (p.0 - 170.5).abs() < 2.0),
            "{found:?}"
        );
        assert_eq!(pieces(|i| part(20, i) || part(150, i)).len(), 2);
        assert_eq!(bounds(|i| part(20, i)), Some((20, 100, 61, 141)));
    }

    #[test]
    fn blurs_keep_the_level_and_grow_with_sigma() {
        let dot: Vec<f32> = (0..CELLS).map(|i| if i == 128 * G + 128 { 1.0 } else { 0.0 }).collect();
        for sigma in [1.0f32, 4.0, 12.0] {
            let b = blur(&dot, sigma);
            assert!((b.iter().sum::<f32>() - 1.0).abs() < 0.01);
            let var: f32 = b.iter().enumerate().map(|(i, v)| v * ((i % G) as f32 - 128.0).powi(2)).sum();
            assert!((var.sqrt() / sigma - 1.0).abs() < 0.12, "{sigma}: {}", var.sqrt());
        }
    }
}
