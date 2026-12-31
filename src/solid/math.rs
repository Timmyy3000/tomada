//! The little linear algebra a scene needs. Matrices are columns, as the shaders take them.
//! Its sine is the engine's own, so that a place is the same bits on every machine.

use crate::motion::sin_turns;

pub type V3 = [f64; 3];
pub type M4 = [[f64; 4]; 4];

pub const ONE: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn times(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-12 { times(a, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

/// Of an angle in degrees.
pub fn sine(degrees: f64) -> f64 {
    sin_turns(degrees / 360.0)
}
pub fn cosine(degrees: f64) -> f64 {
    sin_turns(degrees / 360.0 + 0.25)
}

/// The angle in degrees, from -180 to 180, whose sine and cosine are in this proportion.
pub fn degrees(sine: f64, cosine: f64) -> f64 {
    let long = (sine * sine + cosine * cosine).sqrt();
    if long < 1e-30 {
        return 0.0;
    }
    // Within a quarter turn first, then halved until the first terms of the series are all of it.
    let (s, c) = (sine / long, cosine / long);
    let mut t = s / (1.0 + c.abs());
    (0..3).for_each(|_| t /= 1.0 + (1.0 + t * t).sqrt());
    let q = t * t;
    let series = (0..10).rev().fold(0.0, |sum, k| 1.0 / (2 * k + 1) as f64 - q * sum);
    let within = 16.0 * t * series * 180.0 / std::f64::consts::PI;
    match (c < 0.0, s < 0.0) {
        (false, _) => within,
        (true, false) => 180.0 - within,
        (true, true) => -180.0 - within,
    }
}

pub fn mul(a: M4, b: M4) -> M4 {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}
pub fn point(m: M4, p: V3) -> V3 {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}
pub fn moved(x: f64, y: f64, z: f64) -> M4 {
    let mut m = ONE;
    m[3] = [x, y, z, 1.0];
    m
}
pub fn scaled(x: f64, y: f64, z: f64) -> M4 {
    let mut m = ONE;
    (m[0][0], m[1][1], m[2][2]) = (x, y, z);
    m
}
/// Turned by so many degrees about an axis: 0 is x, 1 is y, 2 is z.
pub fn turned(axis: usize, degrees: f64) -> M4 {
    let (s, c) = (sine(degrees), cosine(degrees));
    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut m = ONE;
    (m[a][a], m[a][b], m[b][a], m[b][b]) = (c, s, -s, c);
    m
}
/// The two directions across `d`.
pub fn across(d: V3) -> (V3, V3) {
    beside(d, if d[1].abs() > 0.99 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] })
}
/// The same, the second as near to `up` as it can be.
pub fn beside(d: V3, up: V3) -> (V3, V3) {
    let u = unit(cross(up, d));
    (u, cross(d, u))
}
pub fn looking(eye: V3, at: V3) -> M4 {
    seen_by(eye, at, across(unit(sub(eye, at))))
}
/// What a camera sees that has these two directions to the right and up in its picture.
pub fn seen_by(eye: V3, at: V3, (u, v): (V3, V3)) -> M4 {
    let back = unit(sub(eye, at));
    let row = |a: V3| [a[0], a[1], a[2], -dot(a, eye)];
    let rows = [row(u), row(v), row(back), [0.0, 0.0, 0.0, 1.0]];
    std::array::from_fn(|c| std::array::from_fn(|r| rows[r][c]))
}
/// Depth goes from 0 at `near` to 1 at `far`.
pub fn perspective(fov_y: f64, aspect: f64, near: f64, far: f64) -> M4 {
    let f = cosine(fov_y / 2.0) / sine(fov_y / 2.0);
    [[f / aspect, 0.0, 0.0, 0.0], [0.0, f, 0.0, 0.0], [0.0, 0.0, far / (near - far), -1.0], [0.0, 0.0, near * far / (near - far), 0.0]]
}
pub fn flat(half: f64, near: f64, far: f64) -> M4 {
    [[1.0 / half, 0.0, 0.0, 0.0], [0.0, 1.0 / half, 0.0, 0.0], [0.0, 0.0, 1.0 / (near - far), 0.0], [0.0, 0.0, near / (near - far), 1.0]]
}
/// What `m` does to the directions a surface faces: its cofactors, so that uneven scales keep them right.
pub fn facing(m: M4) -> [V3; 3] {
    let c = |i: usize| [m[i][0], m[i][1], m[i][2]];
    [cross(c(1), c(2)), cross(c(2), c(0)), cross(c(0), c(1))]
}
/// The mirror at a plane through the origin.
pub fn mirror(n: V3) -> M4 {
    let mut m = ONE;
    for c in 0..3 {
        for r in 0..3 {
            m[c][r] -= 2.0 * n[c] * n[r];
        }
    }
    m
}
