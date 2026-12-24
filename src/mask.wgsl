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
// Only of the pipelines that take more than two.
@group(0) @binding(3) var three: texture_2d<f32>;
@group(0) @binding(4) var four: texture_2d<f32>;
@group(0) @binding(5) var five: texture_2d<f32>;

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
    behind: vec4<f32>, // how much of the soft background shows; 1 for it alone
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

fn seen(pos: vec2<f32>, plate: Plate) -> Seen {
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
    let s = seen(pos.xy, plate);
    return vec4<f32>(s.color.rgb, s.cover);
}

// For what effect files leave: it has an alpha of its own, premultiplied.
@fragment
fn fs_masked_alpha(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let s = seen(pos.xy, plate);
    return s.color * s.cover;
}

// ---------- the background without what the mask shows ----------

// The picture on a grid of the target's size, faded out where the mask shows:
// a.xy one over the target's size, a.z the margin, a.w 1 to invert, b.x how many
// samples across each pixel is the mean of.
@fragment
fn fs_apart(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let margin = vec2<f32>(m.a.z, m.a.z);
    let grid = vec2<f32>(textureDimensions(two)) - 2.0 * margin;
    let n = i32(m.b.x);
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < n; y = y + 1) {
        for (var x = 0; x < n; x = x + 1) {
            let at = (floor(pos.xy) + (vec2<f32>(f32(x), f32(y)) + 0.5) / f32(n)) * m.a.xy;
            let shown = between(two, at * grid + margin);
            let v = select(shown, 1.0 - shown, m.a.w > 0.5);
            // Gone where a tenth of it shows: nothing of the person fills the place they leave.
            // Multiplied by its alpha, which counts as its weight: what is clear has no colour.
            let color = mixed(one, at * vec2<f32>(textureDimensions(one)));
            sum = sum + color * (1.0 - smoothstep(0.0, 0.1, v));
        }
    }
    return sum / f32(n * n);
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
// from the wide blur of the small picture `two`, a.x times smaller, and past that
// of `three`, smaller again by a.y, which reaches everywhere. Alpha 0: there is
// nothing but what the mask shows.
@fragment
fn fs_fill(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = pos.xy / m.a.x;
    let s = textureLoad(one, vec2<i32>(pos.xy), 0) + mixed(two, at) * 0.01 + mixed(three, at / m.a.y) * 0.0001;
    return vec4<f32>(s.rgb / max(s.a, 0.000000001), clamp(s.a / 0.00000001, 0.0, 1.0));
}

// A picture before its own background, which was made soft. Premultiplied.
fn before(pos: vec2<f32>, plate: Plate) -> vec4<f32> {
    let d = pos - plate.centres.xy;
    let q = vec2<f32>(plate.back.x * d.x + plate.back.y * d.y, plate.back.z * d.x + plate.back.w * d.y) + plate.centres.zw;
    let inside = min(min(q.x, plate.sizes.z - q.x), min(q.y, plate.sizes.w - q.y)) * plate.look.x;
    let cover = clamp(inside + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        return vec4<f32>(0.0);
    }
    let shown = between(two, q * plate.grid.xy + vec2<f32>(plate.grid.z, plate.grid.z));
    let a = clamp(select(shown, 1.0 - shown, plate.grid.w > 0.5), 0.0, 1.0);
    let part = q / plate.sizes.zw;
    // `four` is the picture as it was, `one` with the colours of its edge cleaned: those are
    // for before a new background, and at the start of a focus pull it is still the old one.
    let as_it_is = mixed(four, part * plate.sizes.xy);
    let filled = mixed(three, part * vec2<f32>(textureDimensions(three)));
    let behind = mix(as_it_is, vec4<f32>(filled.rgb, 1.0) * as_it_is.a, filled.a);
    if (plate.behind.y > 0.5) {
        // What the mask shows is left out however little the rest is blurred.
        return mix(as_it_is, behind, max(plate.behind.x, clamp(a * 10.0, 0.0, 1.0))) * (cover * plate.look.y);
    }
    return mix(as_it_is, mix(behind, mixed(one, part * plate.sizes.xy), a), plate.behind.x) * (cover * plate.look.y);
}

@fragment
fn fs_before(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return before(pos.xy, plate);
}

// ---------- the same at every moment of an open shutter ----------
//
// The mean of what they would be, premultiplied: see shaders.wgsl.

struct Moving {
    plate: Plate,
    count: vec4<f32>, // how many moments; 1 when the picture has an alpha
    at: array<vec4<f32>, 128>,
};
@group(0) @binding(0) var<uniform> moving: Moving;

// The plate where it lies at moment `k`.
fn moved(k: i32) -> Plate {
    let lies = moving.at[k * 2 + 1];
    var p = moving.plate;
    p.back = moving.at[k * 2];
    p.centres = vec4<f32>(lies.xy, p.centres.zw);
    p.look = vec4<f32>(lies.z, p.look.y, 0.0, 0.0);
    return p;
}

@fragment
fn fs_masked_moving(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = i32(moving.count.x);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < n; k = k + 1) {
        let s = seen(pos.xy, moved(k));
        sum = sum + vec4<f32>(s.color.rgb, select(1.0, s.color.a, moving.count.y > 0.5)) * s.cover;
    }
    return sum / f32(n);
}

@fragment
fn fs_before_moving(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = i32(moving.count.x);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < n; k = k + 1) {
        sum = sum + before(pos.xy, moved(k));
    }
    return sum / f32(n);
}

// ---------- the edge: which colours meet there ----------
//
// Worked out on a grid no larger than the edge needs. `fs_side` takes what is
// surely on one side of the mask, the Gaussian of shaders.wgsl spreads it over
// the edge, and `fs_spread` makes a colour of it again.

// The picture `one` where the soft mask `two` surely shows, or with a.x 1 surely
// hides: the mean of a.y samples across each pixel. Its weight is the alpha, and
// what is clear in the picture itself has none.
@fragment
fn fs_side(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let v = textureLoad(two, vec2<i32>(pos.xy), 0).r;
    let w = smoothstep(0.75, 0.98, select(v, 1.0 - v, m.a.x > 0.5));
    if (w <= 0.0) {
        return vec4<f32>(0.0);
    }
    let n = i32(m.a.y);
    let to = vec2<f32>(textureDimensions(one)) / vec2<f32>(textureDimensions(two));
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < n; y = y + 1) {
        for (var x = 0; x < n; x = x + 1) {
            sum = sum + mixed(one, (floor(pos.xy) + (vec2<f32>(f32(x), f32(y)) + 0.5) / f32(n)) * to);
        }
    }
    return sum / f32(n * n) * w;
}

// The colour a side has here, further out from the wide blur of the small
// picture `two`, a.x times smaller. Alpha: whether anything of it is near.
@fragment
fn fs_spread(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let s = textureLoad(one, vec2<i32>(pos.xy), 0) + mixed(two, pos.xy / m.a.x) * 0.01;
    return vec4<f32>(s.rgb / max(s.a, 0.000001), smoothstep(0.0002, 0.002, s.a));
}

// The mask `two`, its unsure edge read from the picture `one` instead: how far
// its colour is from that of the black side, `four`, to that of the white one,
// `three`. So hair is as fine as it was filmed, a jump of the mask shows
// less, and nothing of another frame is in it. Where the two sides look alike the mask stays as it is,
// and it goes no further from it than the soft mask `five` leaves open: what is hardly
// shown, such as writing on a wall behind hair, does not come out stronger. a.x: how far.
@fragment
fn fs_refine(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let v = textureLoad(two, vec2<i32>(pos.xy), 0).r;
    let at = pos.xy / vec2<f32>(textureDimensions(two));
    let field = at * vec2<f32>(textureDimensions(five));
    let near = between(five, field);
    if (near <= 0.01 || near >= 0.99) {
        return vec4<f32>(v);
    }
    let white = mixed(three, field);
    let black = mixed(four, field);
    let way = white.rgb - black.rgb;
    let apart = dot(way, way);
    let tell = smoothstep(0.006, 0.04, apart) * white.a * black.a;
    let c = mixed(one, at * vec2<f32>(textureDimensions(one)));
    let seen = clamp(dot(c.rgb / max(c.a, 0.001) - black.rgb, way) / max(apart, 0.001), min(v, smoothstep(0.45, 0.86, near)), max(v, smoothstep(0.14, 0.55, near)));
    // Where the colours do not say, what the mask hardly shows goes: a trace of a sofa beside a hand.
    let sure = v * smoothstep(0.02, 0.25, v);
    return vec4<f32>(mix(v, mix(sure, seen, tell), m.a.x));
}

// The picture `one` without the hidden side's colour `four` where the mask `two`
// is part see-through, `three` being the colour of the side that shows. What
// differs from the mix of the two is the picture's own detail, and stays the
// more, the more shows. a.x: how far; a.y: 1 when the mask is inverted.
@fragment
fn fs_own(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(one, vec2<i32>(pos.xy), 0);
    let at = pos.xy / vec2<f32>(textureDimensions(one));
    let v = between(two, at * vec2<f32>(textureDimensions(two)));
    let a = clamp(select(v, 1.0 - v, m.a.y > 0.5), 0.0, 1.0);
    if (a >= 0.998 || c.a <= 0.001) {
        return c;
    }
    let field = at * vec2<f32>(textureDimensions(three));
    let front = mixed(three, field);
    let back = mixed(four, field);
    // `c` may be multiplied by its alpha; the colours of the sides are not.
    let bare = c.rgb / c.a;
    let old = mix(mix(bare, back.rgb, back.a), front.rgb, a);
    let clean = clamp(front.rgb + a * a * a * (bare - old), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(mix(bare, clean, m.a.x * front.a) * c.a, c.a);
}
