// Masks. A mask's opacity is loaded onto the grid of the framed picture, its
// edge moved by the distance to the nearest covered pixel, softened by the
// Gaussian of shaders.wgsl, and used as the opacity of the picture.

struct M {
    a: vec4<f32>,
    b: vec4<f32>,
};
@group(0) @binding(0) var<uniform> m: M;
@group(0) @binding(1) var one: texture_2d<f32>;
@group(0) @binding(2) var two: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(vi & 1u) * 4 - 1), f32(i32(vi >> 1u) * 4 - 1), 0.0, 1.0);
}

// The opacity of texture `t` at `s`, in its own pixels, between its four nearest texels.
fn between(t: texture_2d<f32>, at: vec2<f32>) -> f32 {
    let hi = vec2<f32>(textureDimensions(t)) - vec2<f32>(1.0, 1.0);
    let s = clamp(at - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
    let i = floor(s);
    let f = s - i;
    let j = min(i + vec2<f32>(1.0, 1.0), hi);
    let p = textureLoad(t, vec2<i32>(i), 0).r;
    let q = textureLoad(t, vec2<i32>(vec2<f32>(j.x, i.y)), 0).r;
    let r = textureLoad(t, vec2<i32>(vec2<f32>(i.x, j.y)), 0).r;
    let u = textureLoad(t, vec2<i32>(j), 0).r;
    return mix(mix(p, q, f.x), mix(r, u, f.x), f.y);
}

// a: source pixels per grid pixel; 1 to load what is not covered instead.
@fragment
fn fs_load(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // A mask larger than the grid is averaged over each grid pixel, so what is
    // thinner than one still counts: a sample for every source pixel across it.
    let n = vec2<i32>(clamp(ceil(m.a.xy), vec2<f32>(1.0), vec2<f32>(16.0)));
    var v = 0.0;
    for (var y = 0; y < n.y; y = y + 1) {
        for (var x = 0; x < n.x; x = x + 1) {
            let part = (vec2<f32>(vec2<i32>(x, y)) + vec2<f32>(0.5)) / vec2<f32>(n);
            v = v + between(one, (floor(pos.xy) + part) * m.a.xy);
        }
    }
    v = v / f32(n.x * n.y);
    return vec4<f32>(select(v, 1.0 - v, m.a.z > 0.5));
}

// A covered pixel is its own nearest: offset, its opacity, found.
@fragment
fn fs_seed(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let v = textureLoad(one, vec2<i32>(pos.xy), 0).r;
    return select(vec4<f32>(0.0), vec4<f32>(0.0, 0.0, v, 1.0), v >= 0.5);
}

// The nearest covered pixel any of nine neighbours `a.x` apart knows of. The
// edge of a partly covered pixel lies nearer its middle, by its opacity.
@fragment
fn fs_flood(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let size = vec2<i32>(textureDimensions(one));
    var best = vec4<f32>(0.0);
    var near = 1.0e9;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let step = vec2<i32>(x, y) * i32(m.a.x);
            let q = p + step;
            if (q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y) {
                continue;
            }
            let s = textureLoad(one, q, 0);
            if (s.w < 0.5) {
                continue;
            }
            let d = s.xy + vec2<f32>(step);
            let away = length(d) - s.z;
            if (away < near) {
                near = away;
                best = vec4<f32>(d, s.z, 1.0);
            }
        }
    }
    return best;
}

// Covered up to a.x pixels past the edge. a.y: 1 when what is covered is the outside.
@fragment
fn fs_edge(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let s = textureLoad(one, p, 0);
    var v = textureLoad(two, p, 0).r;
    if (s.w > 0.5) {
        let away = length(s.xy) - (s.z - 0.5);
        v = max(v, clamp(m.a.x - away + 0.5, 0.0, 1.0));
    }
    return vec4<f32>(select(v, 1.0 - v, m.a.y > 0.5));
}

// The plate of shaders.wgsl with the mask's opacity.
struct Plate {
    back: vec4<f32>,
    centres: vec4<f32>,
    sizes: vec4<f32>,
    look: vec4<f32>,
    grid: vec4<f32>, // grid pixels per picture pixel; the margin; 1 to invert
};
@group(0) @binding(0) var<uniform> plate: Plate;

// The picture where a pixel of the canvas falls in it: its four nearest
// texels mixed, and how much of the pixel is inside its edge and shown.
struct Seen {
    color: vec4<f32>,
    cover: f32,
};

fn seen(pos: vec2<f32>) -> Seen {
    let d = pos - plate.centres.xy;
    let q = vec2<f32>(plate.back.x * d.x + plate.back.y * d.y, plate.back.z * d.x + plate.back.w * d.y) + plate.centres.zw;
    let inside = min(min(q.x, plate.sizes.z - q.x), min(q.y, plate.sizes.w - q.y)) * plate.look.x;
    let cover = clamp(inside + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        return Seen(vec4<f32>(0.0), 0.0);
    }
    let shown = between(two, q * plate.grid.xy + vec2<f32>(plate.grid.z, plate.grid.z));
    let mask = clamp(select(shown, 1.0 - shown, plate.grid.w > 0.5), 0.0, 1.0);
    let hi = plate.sizes.xy - vec2<f32>(1.0, 1.0);
    let s = clamp(q * (plate.sizes.xy / plate.sizes.zw) - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
    let i = floor(s);
    let f = s - i;
    let j = min(i + vec2<f32>(1.0, 1.0), hi);
    let a = textureLoad(one, vec2<i32>(i), 0);
    let b = textureLoad(one, vec2<i32>(vec2<f32>(j.x, i.y)), 0);
    let c = textureLoad(one, vec2<i32>(vec2<f32>(i.x, j.y)), 0);
    let e = textureLoad(one, vec2<i32>(j), 0);
    return Seen(mix(mix(a, b, f.x), mix(c, e, f.x), f.y), cover * plate.look.y * mask);
}

@fragment
fn fs_masked(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let s = seen(pos.xy);
    return vec4<f32>(s.color.rgb, s.cover);
}

// For what effect files leave: it has an alpha of its own, premultiplied.
@fragment
fn fs_masked_alpha(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let s = seen(pos.xy);
    return s.color * s.cover;
}
