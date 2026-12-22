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
    // How far the edge's colours are cleaned; how far to look for them, in
    // picture pixels; how much of the soft background shows; 1 for it alone.
    edge: vec4<f32>,
};
@group(0) @binding(0) var<uniform> plate: Plate;

// The picture where a pixel of the canvas falls in it: its four nearest
// texels mixed, and how much of the pixel is inside its edge and shown.
struct Seen {
    color: vec4<f32>,
    cover: f32,
};

// Texture `t` at `at`, in its own pixels, its four nearest texels mixed.
fn mixed(t: texture_2d<f32>, at: vec2<f32>) -> vec4<f32> {
    let hi = vec2<f32>(textureDimensions(t)) - vec2<f32>(1.0, 1.0);
    let s = clamp(at - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
    let i = floor(s);
    let f = s - i;
    let j = min(i + vec2<f32>(1.0, 1.0), hi);
    let a = textureLoad(t, vec2<i32>(i), 0);
    let b = textureLoad(t, vec2<i32>(vec2<f32>(j.x, i.y)), 0);
    let c = textureLoad(t, vec2<i32>(vec2<f32>(i.x, j.y)), 0);
    let e = textureLoad(t, vec2<i32>(j), 0);
    return mix(mix(a, b, f.x), mix(c, e, f.x), f.y);
}

// The colour `c` at `q` without the old background's part in it, where the
// mask is `a`. What shows in full round it and what is hidden in full round
// it say what the two would mix to; what differs from that is the picture's
// own detail, and stays the more, the more shows.
fn own(q: vec2<f32>, a: f32, c: vec4<f32>) -> vec4<f32> {
    if (plate.edge.x <= 0.0 || a <= 0.002 || a >= 0.998) {
        return c;
    }
    var front = vec4<f32>(0.0);
    var back = vec4<f32>(0.0);
    var fronts = 0.0;
    var backs = 0.0;
    let to_mask = plate.grid.xy;
    let to_picture = plate.sizes.xy / plate.sizes.zw;
    let last = vec2<i32>(textureDimensions(two)) - vec2<i32>(1, 1);
    for (var y = -3; y <= 3; y = y + 1) {
        for (var x = -3; x <= 3; x = x + 1) {
            let p = q + vec2<f32>(f32(x), f32(y)) * (plate.edge.y / 3.0);
            if (p.x < 0.0 || p.y < 0.0 || p.x >= plate.sizes.z || p.y >= plate.sizes.w) {
                continue;
            }
            let shown = textureLoad(two, clamp(vec2<i32>(p * to_mask + vec2<f32>(plate.grid.z)), vec2<i32>(0, 0), last), 0).r;
            let m = clamp(select(shown, 1.0 - shown, plate.grid.w > 0.5), 0.0, 1.0);
            let near = exp(-f32(x * x + y * y) / 6.0);
            let color = textureLoad(one, min(vec2<i32>(p * to_picture), vec2<i32>(plate.sizes.xy) - vec2<i32>(1, 1)), 0);
            let f = near * m * m * m * m;
            let b = near * (1.0 - m) * (1.0 - m) * (1.0 - m) * (1.0 - m);
            front = front + color * f;
            back = back + color * b;
            fronts = fronts + f;
            backs = backs + b;
        }
    }
    // A strand with nothing solid near it keeps its colour.
    if (fronts < 0.0001) {
        return c;
    }
    front = front / fronts;
    back = select(c, back / max(backs, 0.0001), backs >= 0.0001);
    let clean = front + a * a * a * (c - mix(back, front, a));
    let whole = clamp(clean, vec4<f32>(0.0), vec4<f32>(1.0));
    return mix(c, vec4<f32>(min(whole.rgb, vec3<f32>(whole.a)), whole.a), plate.edge.x);
}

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
    return Seen(own(q, mask, mix(mix(a, b, f.x), mix(c, e, f.x), f.y)), cover * plate.look.y * mask);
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

// ---------- the background without what the mask shows ----------

// The picture at a grid of its framed size, faded out where the mask shows:
// a.xy one over the target's size, a.z the margin, a.w 1 to invert.
@fragment
fn fs_apart(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = pos.xy * m.a.xy;
    let margin = vec2<f32>(m.a.z, m.a.z);
    let shown = between(two, at * (vec2<f32>(textureDimensions(two)) - 2.0 * margin) + margin);
    let v = select(shown, 1.0 - shown, m.a.w > 0.5);
    // Gone where a third of it shows: a dark sleeve just outside a tight matte is not smeared.
    let color = mixed(one, at * vec2<f32>(textureDimensions(one)));
    return vec4<f32>(color.rgb, 1.0) * (1.0 - smoothstep(0.0, 0.3, v));
}

// The mean of a.x by a.x pixels.
@fragment
fn fs_small(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = i32(m.a.x);
    let size = vec2<i32>(textureDimensions(one));
    let corner = vec2<i32>(pos.xy) * n;
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < n; y = y + 1) {
        for (var x = 0; x < n; x = x + 1) {
            sum = sum + textureLoad(one, min(corner + vec2<i32>(x, y), size - vec2<i32>(1, 1)), 0);
        }
    }
    return sum / f32(n * n);
}

// What was blurred, made whole again; deep in the gap, where nothing reached,
// from the wide blur of the small picture `two`, a.x times smaller.
@fragment
fn fs_fill(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let s = textureLoad(one, vec2<i32>(pos.xy), 0) + mixed(two, pos.xy / m.a.x) * 0.01;
    return vec4<f32>(s.rgb / max(s.a, 0.000001), 1.0);
}

// A picture before its own background, which was made soft. Premultiplied.
@group(0) @binding(3) var three: texture_2d<f32>;

@fragment
fn fs_before(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = pos.xy - plate.centres.xy;
    let q = vec2<f32>(plate.back.x * d.x + plate.back.y * d.y, plate.back.z * d.x + plate.back.w * d.y) + plate.centres.zw;
    let inside = min(min(q.x, plate.sizes.z - q.x), min(q.y, plate.sizes.w - q.y)) * plate.look.x;
    let cover = clamp(inside + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        return vec4<f32>(0.0);
    }
    let shown = between(two, q * plate.grid.xy + vec2<f32>(plate.grid.z, plate.grid.z));
    let a = clamp(select(shown, 1.0 - shown, plate.grid.w > 0.5), 0.0, 1.0);
    let part = q / plate.sizes.zw;
    let as_it_is = mixed(one, part * plate.sizes.xy);
    let behind = mixed(three, part * vec2<f32>(textureDimensions(three))) * as_it_is.a;
    let made = select(mix(behind, own(q, a, as_it_is), a), behind, plate.edge.w > 0.5);
    return mix(as_it_is, made, plate.edge.z) * (cover * plate.look.y);
}
