// All colour maths happens on sRGB-encoded 8-bit values (no linearisation).
// Targets are *Unorm, never *Srgb.

// ---------- background: source rectangle scaled to fill, bilinear, clamped ----------

struct Bg {
    crop: vec4<f32>, // x, y, w, h in source pixels
    out_size: vec4<f32>, // w, h, unused, unused
};
@group(0) @binding(0) var<uniform> bg: Bg;
@group(0) @binding(1) var src_tex: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(vi & 1u) * 4 - 1);
    let y = f32(i32(vi >> 1u) * 4 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_bg(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // pos.xy is the destination pixel centre. Map it into the crop and take the
    // four nearest texels by hand so weights are exact on every adapter.
    let scale = bg.crop.zw / bg.out_size.xy;
    let lo = bg.crop.xy;
    let hi = bg.crop.xy + bg.crop.zw - vec2<f32>(1.0, 1.0);
    let s = clamp(bg.crop.xy + pos.xy * scale - vec2<f32>(0.5, 0.5), lo, hi);
    let i0 = floor(s);
    let f = s - i0;
    let i1 = min(i0 + vec2<f32>(1.0, 1.0), hi);
    let a = textureLoad(src_tex, vec2<i32>(i32(i0.x), i32(i0.y)), 0);
    let b = textureLoad(src_tex, vec2<i32>(i32(i1.x), i32(i0.y)), 0);
    let c = textureLoad(src_tex, vec2<i32>(i32(i0.x), i32(i1.y)), 0);
    let d = textureLoad(src_tex, vec2<i32>(i32(i1.x), i32(i1.y)), 0);
    let top = mix(a, b, f.x);
    let bot = mix(c, d, f.x);
    return vec4<f32>(mix(top, bot, f.y).rgb, 1.0);
}

// ---------- plate: a picture of a given size, scaled, turned and moved ----------
//
// The fragment maps its pixel centre back into the untransformed picture,
// whose own pixels run from (0, 0) to its width and height. Inside, it takes the four nearest source texels by hand, as the
// background does. At the picture's edge, alpha is how much of the pixel the
// edge leaves covered, so a turned or half-pixel edge is smooth and an edge
// on a pixel boundary is exact.

struct Plate {
    back: vec4<f32>, // canvas offset -> picture offset: row one (x, y), row two (z, w)
    centres: vec4<f32>, // where the picture's centre is drawn: x, y; the centre of the picture in its own pixels: z, w
    sizes: vec4<f32>, // source w, h; picture w, h
    look: vec4<f32>, // scale, opacity, unused, unused
};
@group(0) @binding(0) var<uniform> plate: Plate;
@group(0) @binding(1) var plate_tex: texture_2d<f32>;

@fragment
fn fs_plate(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = pos.xy - plate.centres.xy;
    let q = vec2<f32>(plate.back.x * d.x + plate.back.y * d.y, plate.back.z * d.x + plate.back.w * d.y) + plate.centres.zw;
    // Distance inside the nearest edge, in output pixels.
    let inside = min(min(q.x, plate.sizes.z - q.x), min(q.y, plate.sizes.w - q.y)) * plate.look.x;
    let cover = clamp(inside + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        discard;
    }
    let hi = plate.sizes.xy - vec2<f32>(1.0, 1.0);
    let s = clamp(q * (plate.sizes.xy / plate.sizes.zw) - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
    let i0 = floor(s);
    let f = s - i0;
    let i1 = min(i0 + vec2<f32>(1.0, 1.0), hi);
    let a = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i0.y)), 0);
    let b = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i0.y)), 0);
    let c = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i1.y)), 0);
    let e = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i1.y)), 0);
    let top = mix(a, b, f.x);
    let bot = mix(c, e, f.x);
    return vec4<f32>(mix(top, bot, f.y).rgb, cover * plate.look.y);
}

// The whole picture made smaller: each pixel is the mean of what it covers, by how much of that.
@fragment
fn fs_area(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let ratio = plate.sizes.xy / plate.sizes.zw;
    let low = floor(pos.xy) * ratio;
    let high = min(low + ratio, plate.sizes.xy);
    var sum = vec3<f32>(0.0);
    var all = 0.0;
    for (var y = floor(low.y); y < high.y; y += 1.0) {
        for (var x = floor(low.x); x < high.x; x += 1.0) {
            let part = (min(high.x, x + 1.0) - max(low.x, x)) * (min(high.y, y + 1.0) - max(low.y, y));
            sum += textureLoad(plate_tex, vec2<i32>(i32(x), i32(y)), 0).rgb * part;
            all += part;
        }
    }
    return vec4<f32>(sum / all, 1.0);
}

// The same for a picture with alpha, premultiplied: what effect files leave.
// The pipeline blends it as premultiplied source-over.
@fragment
fn fs_plate_alpha(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = pos.xy - plate.centres.xy;
    let q = vec2<f32>(plate.back.x * d.x + plate.back.y * d.y, plate.back.z * d.x + plate.back.w * d.y) + plate.centres.zw;
    let inside = min(min(q.x, plate.sizes.z - q.x), min(q.y, plate.sizes.w - q.y)) * plate.look.x;
    let cover = clamp(inside + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        discard;
    }
    let hi = plate.sizes.xy - vec2<f32>(1.0, 1.0);
    let s = clamp(q * (plate.sizes.xy / plate.sizes.zw) - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
    let i0 = floor(s);
    let f = s - i0;
    let i1 = min(i0 + vec2<f32>(1.0, 1.0), hi);
    let a = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i0.y)), 0);
    let b = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i0.y)), 0);
    let c = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i1.y)), 0);
    let e = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i1.y)), 0);
    return mix(mix(a, b, f.x), mix(c, e, f.x), f.y) * (cover * plate.look.y);
}

// Either of them at every moment of an open shutter: the mean of what they
// would be, premultiplied. `plate` is as above but for where it lies, which is
// two of `at` for each moment: how a canvas offset goes back into the picture,
// and then where the picture's centre is drawn and its scale.
struct Moving {
    plate: Plate,
    count: vec4<f32>, // how many moments; 1 when the picture has an alpha
    at: array<vec4<f32>, 128>,
};
@group(0) @binding(0) var<uniform> moving: Moving;

@fragment
fn fs_plate_moving(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = moving.plate;
    let hi = p.sizes.xy - vec2<f32>(1.0, 1.0);
    let n = i32(moving.count.x);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < n; k = k + 1) {
        let back = moving.at[k * 2];
        let lies = moving.at[k * 2 + 1];
        let d = pos.xy - lies.xy;
        let q = vec2<f32>(back.x * d.x + back.y * d.y, back.z * d.x + back.w * d.y) + p.centres.zw;
        let inside = min(min(q.x, p.sizes.z - q.x), min(q.y, p.sizes.w - q.y)) * lies.z;
        let cover = clamp(inside + 0.5, 0.0, 1.0);
        if (cover <= 0.0) {
            continue;
        }
        let s = clamp(q * (p.sizes.xy / p.sizes.zw) - vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), hi);
        let i0 = floor(s);
        let f = s - i0;
        let i1 = min(i0 + vec2<f32>(1.0, 1.0), hi);
        let a = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i0.y)), 0);
        let b = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i0.y)), 0);
        let c = textureLoad(plate_tex, vec2<i32>(i32(i0.x), i32(i1.y)), 0);
        let e = textureLoad(plate_tex, vec2<i32>(i32(i1.x), i32(i1.y)), 0);
        let texel = mix(mix(a, b, f.x), mix(c, e, f.x), f.y);
        sum = sum + vec4<f32>(texel.rgb, select(1.0, texel.a, moving.count.y > 0.5)) * cover;
    }
    return sum * (p.look.y / f32(n));
}

// ---------- coverage accumulation: exact signed area per edge ----------
//
// Each instance is one line segment of a flattened outline. Its quad spans from
// the segment's left extent to the right edge of the layer's tile. The fragment
// adds the signed area of the pixel that lies to the right of the segment.
// Summed over a closed outline that is the winding-weighted area coverage.
//
// Quad and segment are relative to the tile's top-left corner, and the fragment
// works in the same tile-local pixel coordinates. Only the whole-pixel atlas
// origin places the tile, so coverage does not depend on where a tile is packed.

struct AccOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) seg: vec4<f32>,
    @location(1) @interpolate(flat) origin: vec2<f32>, // tile's atlas x, y (whole pixels)
};

struct Atlas {
    size: vec4<f32>, // atlas w, h, out w, out h
};
@group(0) @binding(0) var<uniform> atlas: Atlas;

fn corner(vi: u32, rect: vec4<f32>) -> vec2<f32> {
    let cx = select(rect.x, rect.z, (vi & 1u) == 1u);
    let cy = select(rect.y, rect.w, (vi & 2u) == 2u);
    return vec2<f32>(cx, cy);
}

@vertex
fn vs_acc(@builtin(vertex_index) vi: u32,
          @location(0) rect: vec4<f32>,
          @location(1) seg: vec4<f32>,
          @location(2) origin: vec2<f32>) -> AccOut {
    let p = corner(vi, rect) + origin;
    var o: AccOut;
    o.pos = vec4<f32>(p.x / atlas.size.x * 2.0 - 1.0, 1.0 - p.y / atlas.size.y * 2.0, 0.0, 1.0);
    o.seg = seg;
    o.origin = origin;
    return o;
}

fn ramp_integral(v: f32) -> f32 {
    // Antiderivative of clamp(v, 0, 1).
    if (v <= 0.0) { return 0.0; }
    if (v >= 1.0) { return v - 0.5; }
    return 0.5 * v * v;
}

@fragment
fn fs_acc(i: AccOut) -> @location(0) vec4<f32> {
    let px = floor(i.pos.x) - i.origin.x;
    let py = floor(i.pos.y) - i.origin.y;
    let p0 = i.seg.xy;
    let p1 = i.seg.zw;
    let dy = p1.y - p0.y;
    let ya = clamp(p0.y, py, py + 1.0);
    let yb = clamp(p1.y, py, py + 1.0);
    let xa = p0.x + (p1.x - p0.x) * ((ya - p0.y) / dy);
    let xb = p0.x + (p1.x - p0.x) * ((yb - p0.y) / dy);
    let ga = px + 1.0 - xa;
    let gb = px + 1.0 - xb;
    let lo = min(ga, gb);
    let hi = max(ga, gb);
    var avg: f32;
    if (hi - lo < 1e-4) {
        avg = clamp(0.5 * (lo + hi), 0.0, 1.0);
    } else {
        avg = (ramp_integral(hi) - ramp_integral(lo)) / (hi - lo);
    }
    return vec4<f32>((yb - ya) * avg, 0.0, 0.0, 0.0);
}

// ---------- composite: one quad per layer, straight alpha source-over ----------

struct CompOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) origin: vec4<f32>, // dst x, y, atlas x, y
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) rule: f32, // 0 non-zero winding, 1 even-odd
};

@group(0) @binding(1) var acc_tex: texture_2d<f32>;

@vertex
fn vs_comp(@builtin(vertex_index) vi: u32,
           @location(0) rect: vec4<f32>,
           @location(1) atlas_xy: vec4<f32>,
           @location(2) color: vec4<f32>) -> CompOut {
    let p = corner(vi, rect);
    var o: CompOut;
    o.pos = vec4<f32>(p.x / atlas.size.z * 2.0 - 1.0, 1.0 - p.y / atlas.size.w * 2.0, 0.0, 1.0);
    o.origin = vec4<f32>(rect.xy, atlas_xy.xy);
    o.color = color;
    o.rule = atlas_xy.z;
    return o;
}

@fragment
fn fs_comp(i: CompOut) -> @location(0) vec4<f32> {
    let t = floor(i.pos.xy) - i.origin.xy + i.origin.zw;
    let winding = abs(textureLoad(acc_tex, vec2<i32>(i32(t.x), i32(t.y)), 0).r);
    var cov = min(winding, 1.0);
    if (i.rule > 0.5) {
        // Parity: 0..1 rises, 1..2 falls, and so on.
        let folded = winding - 2.0 * floor(winding * 0.5);
        cov = 1.0 - abs(1.0 - folded);
    }
    return vec4<f32>(i.color.rgb, i.color.a * cov);
}

// The same with a gradient. `color` holds where in `ink_tex` it begins, and an
// opacity. There are first the two rows of the map from the tile's own pixels
// to the gradient's numbers, each with a fourth: 1 for a radial one, and how it
// goes on past its ends (0 not, 1 there and back, 2 again); then the way from
// where it begins to where it ends, and both radii; how many stops; and each
// stop as its place and its colour, straight alpha.
@group(0) @binding(2) var ink_tex: texture_2d<f32>;

fn ink_at(i: i32) -> vec4<f32> {
    return textureLoad(ink_tex, vec2<i32>(i & 1023, i >> 10u), 0);
}

@fragment
fn fs_shade(i: CompOut) -> @location(0) vec4<f32> {
    let local = floor(i.pos.xy) - i.origin.xy;
    let t0 = local + i.origin.zw;
    let winding = abs(textureLoad(acc_tex, vec2<i32>(i32(t0.x), i32(t0.y)), 0).r);
    var cov = min(winding, 1.0);
    if (i.rule > 0.5) {
        let folded = winding - 2.0 * floor(winding * 0.5);
        cov = 1.0 - abs(1.0 - folded);
    }
    if (cov <= 0.0) {
        discard;
    }
    let at = i32(i.color.x);
    let rx = ink_at(at);
    let ry = ink_at(at + 1);
    let way = ink_at(at + 2);
    let n = i32(ink_at(at + 3).x);
    let q = vec3<f32>(local + vec2<f32>(0.5, 0.5), 1.0);
    let p = vec2<f32>(dot(rx.xyz, q), dot(ry.xyz, q));
    var t = 0.0;
    if (rx.w < 0.5) {
        t = dot(p, way.xy) / dot(way.xy, way.xy);
    } else {
        // The largest circle through it on the way from the first to the last.
        let dr = way.w - way.z;
        let a = dot(way.xy, way.xy) - dr * dr;
        let b = dot(p, way.xy) + way.z * dr;
        let c = dot(p, p) - way.z * way.z;
        var one = 0.0;
        var two = 0.0;
        if (abs(a) < 1e-6 * dr * dr) {
            if (b == 0.0) {
                discard;
            }
            one = c / (2.0 * b);
            two = one;
        } else {
            let root = b * b - a * c;
            if (root < 0.0) {
                discard;
            }
            one = (b + sqrt(root)) / a;
            two = (b - sqrt(root)) / a;
        }
        t = max(one, two);
        if (way.z + t * dr < 0.0) {
            t = min(one, two);
            if (way.z + t * dr < 0.0) {
                discard;
            }
        }
    }
    if (ry.w < 0.5) {
        t = clamp(t, 0.0, 1.0);
    } else if (ry.w < 1.5) {
        t = 1.0 - abs(t - 2.0 * floor(t * 0.5) - 1.0);
    } else {
        t = t - floor(t);
    }
    // The first stop past it, by halves.
    var low = 0;
    var high = n;
    for (var k = 0; k < 9; k = k + 1) {
        if (low >= high) {
            break;
        }
        let middle = (low + high) / 2;
        if (ink_at(at + 4 + middle * 2).x <= t) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    var color = ink_at(at + 5 + clamp(low, 0, n - 1) * 2);
    if (low >= n) {
        color = ink_at(at + 5 + (n - 1) * 2);
    } else if (low > 0) {
        let before = ink_at(at + 4 + (low - 1) * 2).x;
        let after = ink_at(at + 4 + low * 2).x;
        color = mix(ink_at(at + 5 + (low - 1) * 2), color, (t - before) / (after - before));
    }
    return vec4<f32>(color.rgb, color.a * i.color.a * cov);
}

// ---------- blur: one direction of a separable Gaussian ----------
//
// A blurred layer is first composited alone into a float texture with
// premultiplied alpha, as large as what it can show and as far round that as
// the blur reads, so ink just outside the picture still spreads into it. Two passes of this shader
// blur it across and then down. Taps are loaded texel by texel with weights
// worked out on the CPU, so no sampler filtering is involved.

struct Blur {
    step: vec4<f32>, // x step, y step, radius in taps, 1 to repeat the edge pixels past the edge
    size: vec4<f32>, // texture w, h, unused, unused
    weights: array<vec4<f32>, 49>, // weight of tap i at [i / 4][i % 4]
};
@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;

@fragment
fn fs_blur(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(i32(floor(pos.x)), i32(floor(pos.y)));
    let step = vec2<i32>(i32(blur.step.x), i32(blur.step.y));
    let radius = i32(blur.step.z);
    let size = vec2<i32>(i32(blur.size.x), i32(blur.size.y));
    var sum = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    for (var i = -radius; i <= radius; i = i + 1) {
        var q = p + step * i;
        if (q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y) {
            // Outside the texture there is no ink, or the edge goes on.
            if (blur.step.w < 0.5) {
                continue;
            }
            q = clamp(q, vec2<i32>(0, 0), size - vec2<i32>(1, 1));
        }
        let k = u32(abs(i));
        sum = sum + textureLoad(blur_tex, q, 0) * blur.weights[k / 4u][k % 4u];
    }
    return sum;
}

// ---------- paste: a blurred layer over the picture ----------

struct Paste {
    margin: vec4<f32>, // layer texel of canvas pixel (0, 0): x, y; opacity (only when faded); unused
};
@group(0) @binding(0) var<uniform> paste: Paste;
@group(0) @binding(1) var layer_tex: texture_2d<f32>;

@fragment
fn fs_paste(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let t = floor(pos.xy) + paste.margin.xy;
    // Premultiplied; the pipeline blends it as source-over.
    return textureLoad(layer_tex, vec2<i32>(i32(t.x), i32(t.y)), 0);
}

// The same for a layer with effects, whose opacity comes last.
@fragment
fn fs_paste_faded(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let t = floor(pos.xy) + paste.margin.xy;
    return textureLoad(layer_tex, vec2<i32>(i32(t.x), i32(t.y)), 0) * paste.margin.z;
}

// ---------- smear: a layer drawn alone, at every moment of an open shutter ----------

struct Smear {
    margin: vec4<f32>, // layer texel of canvas pixel (0, 0): x, y; opacity; how many moments
    // Two for each moment: the rows of the map from the canvas to where the layer was drawn.
    at: array<vec4<f32>, 128>,
};
@group(0) @binding(0) var<uniform> smear: Smear;

// The layer there. Outside its texture there is no ink.
fn ink(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(layer_tex));
    if (p.x < 0 || p.y < 0 || p.x >= size.x || p.y >= size.y) {
        return vec4<f32>(0.0);
    }
    return textureLoad(layer_tex, p, 0);
}

@fragment
fn fs_smear(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = i32(smear.margin.w);
    let at = vec3<f32>(pos.xy, 1.0);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < n; k = k + 1) {
        let s = vec2<f32>(dot(smear.at[k * 2].xyz, at), dot(smear.at[k * 2 + 1].xyz, at)) + smear.margin.xy - vec2<f32>(0.5, 0.5);
        let i = floor(s);
        let f = s - i;
        let p = vec2<i32>(i);
        sum = sum + mix(mix(ink(p), ink(p + vec2<i32>(1, 0)), f.x), mix(ink(p + vec2<i32>(0, 1)), ink(p + vec2<i32>(1, 1)), f.x), f.y);
    }
    return sum * (smear.margin.z / f32(n));
}

// ---------- sheet: a flat picture that lies in a 3D scene, as the scene's camera sees it ----------

struct Sheet {
    head: vec4<f32>, // opacity; how many moments; the most looks of a pixel at one; how often the picture is halved
    // Three for each moment: the rows of the map from the canvas to the texels of the picture. The last is one
    // over how far away it is there, and 1 at the nearest that is drawn.
    at: array<vec4<f32>, 192>,
};
@group(0) @binding(0) var<uniform> sheet: Sheet;
// The picture halved once, three and five times, below each other, and two, four and six times.
@group(0) @binding(2) var odd_tex: texture_2d<f32>;
@group(0) @binding(3) var even_tex: texture_2d<f32>;

fn halved(p: vec2<i32>, level: i32) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(layer_tex));
    let own = vec2<i32>(size.x >> u32(level), size.y >> u32(level));
    if (p.x < 0 || p.y < 0 || p.x >= own.x || p.y >= own.y) {
        return vec4<f32>(0.0);
    }
    if (level == 0) {
        return textureLoad(layer_tex, p, 0);
    }
    var top = 0;
    for (var l = level - 2; l > 0; l = l - 2) {
        top = top + (size.y >> u32(l));
    }
    let q = p + vec2<i32>(0, top);
    if ((level & 1) == 1) {
        return textureLoad(odd_tex, q, 0);
    }
    return textureLoad(even_tex, q, 0);
}

fn between_four(s: vec2<f32>, level: i32) -> vec4<f32> {
    let t = s / f32(1i << u32(level)) - vec2<f32>(0.5, 0.5);
    let i = floor(t);
    let f = t - i;
    let p = vec2<i32>(i);
    return mix(mix(halved(p, level), halved(p + vec2<i32>(1, 0), level), f.x), mix(halved(p + vec2<i32>(0, 1), level), halved(p + vec2<i32>(1, 1), level), f.x), f.y);
}

@fragment
fn fs_sheet(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let n = i32(sheet.head.y);
    let at = vec3<f32>(pos.xy, 1.0);
    let size = vec2<f32>(textureDimensions(layer_tex));
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < n; k = k + 1) {
        let a = sheet.at[k * 3];
        let b = sheet.at[k * 3 + 1];
        let c = sheet.at[k * 3 + 2];
        let w = dot(c.xyz, at);
        // Behind the camera, or too near to it.
        if (!(w > 0.0 && w <= 1.0)) {
            continue;
        }
        let s = vec2<f32>(dot(a.xyz, at), dot(b.xyz, at)) / w;
        // What of the picture this pixel covers: how far it goes from here to the next one across, and down.
        let x = (vec2<f32>(a.x, b.x) - s * c.x) / w;
        let y = (vec2<f32>(a.y, b.y) - s * c.y) / w;
        let p = x.x * x.x + y.x * y.x;
        let q = x.x * x.y + y.x * y.y;
        let r = x.y * x.y + y.y * y.y;
        let most = (p + r) * 0.5 + sqrt((p - r) * (p - r) * 0.25 + q * q);
        let long = sqrt(max(most, 1.0e-20));
        let short = abs(x.x * y.y - x.y * y.x) / long;
        if (s.x < -long - 1.0 || s.y < -long - 1.0 || s.x > size.x + long + 1.0 || s.y > size.y + long + 1.0) {
            continue;
        }
        // Along its longer side.
        var along = vec2<f32>(1.0, 0.0);
        if (abs(q) > 1.0e-6 * most) {
            along = normalize(vec2<f32>(most - r, q));
        } else if (r > p) {
            along = vec2<f32>(0.0, 1.0);
        }
        // One that faces the viewer needs one look.
        let looks = clamp(ceil(long / max(short, 1.0) - 0.25), 1.0, sheet.head.z);
        let level = clamp(log2(max(max(short, long / looks), 1.0)), 0.0, sheet.head.w);
        let low = i32(floor(level));
        let part = level - f32(low);
        var mean = vec4<f32>(0.0);
        for (var i = 0; i < i32(looks); i = i + 1) {
            let there = s + along * (((f32(i) + 0.5) / looks - 0.5) * long);
            var seen = between_four(there, low);
            if (part > 0.0) {
                seen = mix(seen, between_four(there, low + 1), part);
            }
            mean = mean + seen;
        }
        sum = sum + mean / looks;
    }
    return sum * (sheet.head.x / f32(n));
}

struct Half {
    at: vec4<f32>, // the rows above the larger picture in its texture, and above the smaller one in its own
};
@group(0) @binding(0) var<uniform> half_of: Half;

@fragment
fn fs_half(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(i32(floor(pos.x)), i32(floor(pos.y)) - i32(half_of.at.y)) * 2 + vec2<i32>(0, i32(half_of.at.x));
    return (textureLoad(layer_tex, p, 0) + textureLoad(layer_tex, p + vec2<i32>(1, 0), 0) + textureLoad(layer_tex, p + vec2<i32>(0, 1), 0) + textureLoad(layer_tex, p + vec2<i32>(1, 1), 0)) * 0.25;
}
