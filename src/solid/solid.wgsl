// One look at the scene: one place in the lens, one moment of the shutter, one
// point of the key light and one direction of the sky. A frame is the mean of many.

struct Box { dir: vec4f, u: vec4f, color: vec4f }
struct Look {
    view: mat4x4f, key_view: mat4x4f, sky_view: mat4x4f,
    eye: vec4f,
    key_at: vec4f, key_color: vec4f, key_faces: vec4f,
    sky_dir: vec4f, sky_color: vec4f,
    boxes: array<Box, 6>,
    ground: vec4f, // 0 none, 1 shadow, 2 table; its size, its light, the size of the scene
    ground_color: vec4f, // and the part of the picture's height the looks are drawn at
    middle: vec4f, // of the scene, and the part of the picture's width
    count: vec4f, // boxes, share of the frame, exposure, whether this is the mirror image
    // Places in this look's share of the key light, and of the sky: how far to the side each is seen in the
    // map of what the light meets, for one of its depth between that and what is lit.
    share: array<vec4f, 4>,
    depths: vec4f, // of both maps: see `lit`
    turns: vec4f, // for each of 16 orders, which one this look is in it: four to a number, six bits each
}
struct Thing {
    model: mat4x4f,
    face0: vec4f, face1: vec4f, face2: vec4f,
    base: vec4f,
    make: vec4f, // metal, rough, clear coat, screen
    glow: vec4f, // and whether its picture is laid over its colour
    pics: vec4f, // colour, rough and metal, bumps, glow
    sheet: vec4f, // columns and rows of cells in its picture, how many it has gone on; how brightly a copy's own colour glows
    cells: vec4f, // the part of its place a cell fills, across and down, and how small they may be read
    clear: vec4f, // 0 solid, -1 as clear as its picture, -2 the same all over, else how much of it there has to be where it
    // isn't cut out; which of those it is, how much of a grain it has, and how much there is of all of it
}
// Where one of its copies is within it.
struct Copy {
    @location(3) x: vec4f, @location(4) y: vec4f, @location(5) z: vec4f,
    @location(6) color: vec4f, // and whether it has one
    @location(7) cell: vec2f, // and what tells it from the copies round it
}
fn put(c: Copy, p: vec3f) -> vec4f { let at = vec4f(p, 1.0); return vec4f(dot(c.x, at), dot(c.y, at), dot(c.z, at), 1.0); }
@group(0) @binding(0) var<uniform> look: Look;
@group(1) @binding(0) var<uniform> thing: Thing;
@group(2) @binding(0) var smooth_s: sampler;
@group(2) @binding(1) var pic_base: texture_2d<f32>;
@group(2) @binding(2) var pic_make: texture_2d<f32>;
@group(2) @binding(3) var pic_bump: texture_2d<f32>;
@group(2) @binding(4) var pic_glow: texture_2d<f32>;
@group(3) @binding(0) var key_depth: texture_depth_2d;
@group(3) @binding(1) var sky_depth: texture_depth_2d;
@group(3) @binding(2) var nearer: sampler_comparison;
@group(3) @binding(3) var mirrored: texture_2d<f32>;

struct Out {
    @builtin(position) clip: vec4f,
    @location(0) at: vec3f,
    @location(1) faces: vec3f,
    @location(2) uv: vec2f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) cell: vec3f, // its column and row; of what is clear the order it goes by
}

@vertex fn vs_thing(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f, c: Copy) -> Out { return placed(p, n, uv, c); }
fn placed(p: vec3f, n: vec3f, uv: vec2f, c: Copy) -> Out {
    let at = thing.model * put(c, p);
    let faces = vec3f(dot(c.x.xyz, n), dot(c.y.xyz, n), dot(c.z.xyz, n));
    let columns = max(thing.sheet.x, 1.0);
    let k = (c.cell.x + thing.sheet.z) % (columns * max(thing.sheet.y, 1.0));
    let row = floor((k + 0.5) / columns);
    return Out(look.view * at, at.xyz, thing.face0.xyz * faces.x + thing.face1.xyz * faces.y + thing.face2.xyz * faces.z, uv, c.color, vec3f(k - row * columns, row, (thing.clear.y + c.cell.y) % 16.0));
}
@vertex fn vs_key(@location(0) p: vec3f, c: Copy) -> @builtin(position) vec4f { return look.key_view * thing.model * put(c, p); }
@vertex fn vs_sky(@location(0) p: vec3f, c: Copy) -> @builtin(position) vec4f { return look.sky_view * thing.model * put(c, p); }

// A cell of a sheet: nothing of the cells beside it, however small it is seen.
fn on_sheet(i: Out, dx: vec2f, dy: vec2f) -> vec4f {
    let places = thing.sheet.xy;
    let size = vec2f(textureDimensions(pic_base)) / places;
    let filled = thing.cells.xy;
    // Where it is seen at a slant the looks, each from another point of the pixel, make up for the longer way.
    let ways = vec2f(dot(dx * filled * size, dx * filled * size), dot(dy * filled * size, dy * filled * size));
    let far = max(min(ways.x, ways.y), max(ways.x, ways.y) / 64.0);
    let level = clamp(0.5 * log2(max(far, 1e-12)), 0.0, thing.cells.z);
    // Half a pixel of the smaller picture stays within the cell.
    let edge = min(vec2f(0.5 * exp2(ceil(level))) / size, filled * 0.5);
    // Round a thing a picture goes on past its left end, which is its right one.
    let on = vec2f(select(i.uv.x, i.uv.x + 1.0, i.uv.x < 0.0), i.uv.y);
    return textureSampleLevel(pic_base, smooth_s, (i.cell.xy + clamp(on * filled, edge, filled - edge)) / places, level);
}

// How much of a look's share of a light comes to `at`, which faces `n`. One point of the light alone would draw an
// edge, and a frame as many of them as it has looks. So four lines go to places in that share, and what is in the way of
// one at some height is looked for where the line is at that height: the farther off it is, the softer. A line that was
// under something's top and is over something else at the next height went through its side.
// A draft, which has to be quick, does with the edges.
// `most`: how much nearer to the light, in the map's depth, anything can be. `tilt`: how that depth goes on to the side
// on a surface that faces the light.
fn seen(map: texture_depth_2d, view: mat4x4f, at: vec3f, n: vec3f, to: vec3f, most: f32, tilt: f32, key: bool) -> f32 {
    let c = view * vec4f(at, 1.0);
    let p = c.xyz / c.w;
    let uv = vec2f(p.x, -p.y) * 0.5 + 0.5;
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return 1.0; }
    let size = vec2f(textureDimensions(map));
    var s = 0.0;
    if look.sky_color.w < 0.0 {
        for (var i = 0; i < 4; i++) {
            let o = vec2f(f32(i & 1), f32(i >> 1)) * 1.5 - 0.75;
            s += textureSampleCompareLevel(map, nearer, uv + o / size, p.z);
        }
        return s * 0.25;
    }
    let faces = dot(n, to);
    if faces <= 0.0 { return 0.0; }
    if most <= 0.0 { return 1.0; }
    let side = view[0].xy * n.x + view[1].xy * n.y + view[2].xy * n.z;
    let slope = clamp(side * vec2f(tilt, -tilt) / faces, vec2f(-4.0), vec2f(4.0));
    for (var i = 0; i < 4; i++) {
        let way = select(look.share[i].zw, look.share[i].xy, key);
        let shift = fract(f32(i) * 0.618 + look.sky_color.w);
        var low = 0.0;
        var free = 1.0;
        var before = -1.0;
        for (var j = 0; j < 3; j++) {
            // Finer steps near what is lit, and other ones on every line.
            let up = (f32(j) + shift) * 0.5;
            let high = select(up * up * most, 2.0, j == 2);
            let o = way * (low + min(high, most)) * 0.5;
            let there = textureLoad(map, vec2i(clamp((uv + o) * size, vec2f(0.0), size - 1.0)), 0);
            // Where the map is empty nothing is in the way.
            let d = select(-1.0, p.z + dot(slope, o) - there, there < 1.0);
            if d > 0.0 && d <= high && (d > low || (before > low && before <= high)) { free = 0.0; break; }
            before = d;
            low = high;
        }
        s += free;
    }
    return s * 0.25;
}

// How far from `at` to where the way to a light leaves the scene: nothing stands farther up that way.
fn leaves(at: vec3f, to: vec3f) -> f32 {
    let off = at - look.middle.xyz;
    let b = dot(off, to);
    let room = b * b - dot(off, off) + 2.6 * look.ground.w * look.ground.w;
    return select(0.0, sqrt(max(room, 0.0)) - b, room > 0.0);
}

fn sky(d: vec3f) -> vec3f { return look.sky_color.rgb * mix(0.3, 1.0, smoothstep(-0.15, 0.9, d.y)); }

// How much of the table there is at a place on it, seen as softly as `wide`.
fn table(at: vec3f, wide: f32) -> f32 {
    if look.ground.x < 1.5 { return 0.0; }
    return 1.0 - smoothstep(look.ground.y - wide, look.ground.y + wide, length(at.xz));
}

// What a surface as rough as this sees of the light boxes, the sky and the table that way.
fn around(at: vec3f, r: vec3f, rough: f32) -> vec3f {
    var c = sky(normalize(r + vec3f(0.0, rough * 0.4, 0.0)));
    if r.y < 0.0 && at.y > 0.0 {
        let t = at.y / max(-r.y, 0.02);
        // The farther its edge is, the softer: nothing is so smooth that it draws a line on what it mirrors.
        let wide = 0.04 * look.ground.y + t * (0.12 + rough);
        c = mix(c, look.ground_color.rgb * look.ground.z, table(at + r * t, wide) * smoothstep(0.0, 0.2 + rough * 0.4, -r.y));
    }
    for (var i = 0; i < i32(look.count.x); i++) {
        let b = look.boxes[i];
        let d = dot(r, b.dir.xyz);
        let v = cross(b.dir.xyz, b.u.xyz);
        let p = vec2f(dot(r, b.u.xyz), dot(r, v)) / max(d, 0.05);
        let half = vec2f(b.dir.w, b.u.w);
        // A box seen through a round blur: wide and faint when rough, with as much light in all.
        let k = 1.0 / (b.color.w + 1.6 * rough * rough);
        let s = 0.5 * (tanh(clamp((p + half) * k, vec2f(-8.0), vec2f(8.0))) - tanh(clamp((p - half) * k, vec2f(-8.0), vec2f(8.0))));
        c += b.color.rgb * s.x * s.y * smoothstep(0.02, 0.25, d);
    }
    return c;
}

// The share a surface mirrors of what is round it (Karis' fit).
fn mirrors(f0: vec3f, rough: f32, nv: f32) -> vec3f {
    let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + ab.y;
}

// Khronos' neutral tone curve: colours below the shoulder stay what they are.
fn toned(light: vec3f) -> vec3f {
    var c = light * look.count.z;
    let x = min(c.r, min(c.g, c.b));
    c -= select(0.04, x - 6.25 * x * x, x < 0.08);
    let peak = max(c.r, max(c.g, c.b));
    if peak < 0.76 { return c; }
    let top = 1.0 - 0.0576 / (peak - 0.52);
    c *= top / peak;
    return mix(c, vec3f(top), 1.0 - 1.0 / (0.15 * (peak - top) + 1.0));
}

// Light that comes straight from the key box's point and the sky's direction, each with its shadow.
// `flat_n`: how the surface itself lies, without what a picture of bumps makes of it, as the shadow maps have it.
fn lit(at: vec3f, n: vec3f, flat_n: vec3f) -> vec4f {
    let to = look.key_at.xyz - at;
    let far = dot(to, to);
    let l = to / sqrt(far);
    let off = at + flat_n * 0.004 * look.ground.w;
    let key = max(dot(n, l), 0.0) * max(dot(-l, look.key_faces.xyz), 0.0) * look.key_at.w / far;
    // The key light's map has its depth as one over the distance, the sky's as the distance.
    let away = sqrt(far);
    let part = clamp(leaves(off, l) / away, 0.0, 0.9);
    let deep = dot(vec3f(look.key_view[0].w, look.key_view[1].w, look.key_view[2].w), off) + look.key_view[3].w;
    let key_seen = seen(key_depth, look.key_view, off, flat_n, l, look.depths.y / deep * part / (1.0 - part), look.depths.x / away, true);
    let open = seen(sky_depth, look.sky_view, off, flat_n, look.sky_dir.xyz, leaves(off, look.sky_dir.xyz) * look.depths.w, look.depths.z, false);
    let from_sky = 2.0 * max(dot(n, look.sky_dir.xyz), 0.0) * open;
    return vec4f(look.key_color.rgb * key * key_seen / 3.14159 + look.sky_color.rgb * from_sky, 0.35 + 0.65 * mix(key_seen, open, 0.5));
}

// What is half clear is there in half of the looks, whatever is before or behind it. Which ones goes by one of 16 orders:
// see `ORDERS`.
fn is_there(i: Out) -> bool {
    var pic: vec4f;
    let du1 = dpdx(i.uv); let du2 = dpdy(i.uv);
    if thing.sheet.x > 0.0 { pic = on_sheet(i, du1, du2); } else { pic = textureSample(pic_base, smooth_s, i.uv); }
    // Of a part with a picture laid on it only that is there.
    var much = 1.0;
    if thing.clear.x > -1.5 { much = pic.a * thing.base.a * select(1.0, 0.0, thing.glow.w > 0.0 && i.uv.x < -5.0); }
    if thing.clear.x > 0.0 { much = select(0.0, 1.0, much >= thing.clear.x); }
    much *= thing.clear.w;
    let n = look.key_faces.w;
    let which = u32(i.cell.z + 0.5);
    let nth = f32((u32(look.turns[which / 4u]) >> (6u * (which % 4u))) & 63u);
    let grain = (fract(52.9829189 * fract(dot(floor(i.clip.xy), vec2f(0.06711056, 0.00583715)))) - 0.5) * thing.clear.z;
    return much * n > nth + 0.5 + grain;
}
@fragment fn fs_clear(i: Out) -> @location(0) vec4f {
    // What is dropped comes last: the pixels beside it still go by it.
    let there = is_there(i);
    let c = shaded(i);
    if !there { discard; }
    return c;
}
// Its shadow has the same holes.
@vertex fn vs_key_clear(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f, c: Copy) -> Out {
    var o = placed(p, n, uv, c); o.clip = look.key_view * vec4f(o.at, 1.0); return o;
}
@vertex fn vs_sky_clear(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f, c: Copy) -> Out {
    var o = placed(p, n, uv, c); o.clip = look.sky_view * vec4f(o.at, 1.0); return o;
}
@fragment fn fs_hole(i: Out) {
    if !is_there(i) { discard; }
}

@fragment fn fs_thing(i: Out) -> @location(0) vec4f { return shaded(i); }
fn shaded(i: Out) -> vec4f {
    // The table mirrors what is on it, not itself.
    if look.count.w > 0.0 && i.at.y < 0.0 { discard; }
    let v = normalize(look.eye.xyz - i.at);
    let dp1 = dpdx(i.at); let dp2 = dpdy(i.at);
    let du1 = dpdx(i.uv); let du2 = dpdy(i.uv);
    var n = normalize(i.faces);
    // The side that is looked at.
    let g = cross(dp1, dp2);
    n = select(-n, n, dot(n, g) * dot(g, v) >= 0.0);
    let bends = dot(dpdx(n), dpdx(n)) + dot(dpdy(n), dpdy(n));
    let smooth_n = n;
    let bump = textureSample(pic_bump, smooth_s, i.uv).xyz * 2.0 - 1.0;
    if thing.pics.z > 0.0 {
        let a = cross(dp2, n); let b = cross(n, dp1);
        let t = a * du1.x + b * du2.x; let s = a * du1.y + b * du2.y;
        let m = max(max(dot(t, t), dot(s, s)), 1e-20);
        // Which way round depends on whether the picture lies mirrored on screen.
        let way = select(-1.0, 1.0, dot(cross(dp1, dp2), n) > 0.0);
        n = normalize((t * bump.x - s * bump.y) * way / sqrt(m) + n * bump.z);
    }
    var pic: vec4f;
    if thing.sheet.x > 0.0 { pic = on_sheet(i, du1, du2); } else { pic = textureSample(pic_base, smooth_s, i.uv); }
    // Far outside of the picture is what has none of it.
    // What is clear isn't there at all, instead of showing the part's colour.
    let over = select(pic.a, 1.0, thing.clear.x > 0.0 || thing.clear.x == -1.0) * thing.glow.w * select(0.0, 1.0, i.uv.x > -5.0);
    let own = mix(thing.base.rgb, i.color.rgb, i.color.a);
    let base = mix(own * mix(vec3f(1.0), pic.rgb, thing.pics.x), pic.rgb * (1.0 - thing.make.w), over);
    let make = mix(vec3f(1.0), textureSample(pic_make, smooth_s, i.uv).rgb, thing.pics.y);
    let glow = mix(thing.glow.rgb, i.color.rgb * thing.sheet.w, i.color.a * select(0.0, 1.0, thing.sheet.w > 0.0)) * mix(mix(vec3f(1.0), textureSample(pic_glow, smooth_s, i.uv).rgb, thing.pics.w), pic.rgb * over, thing.glow.w);
    let metal = thing.make.x * make.b;
    // Where a surface bends within a pixel its light is spread, or it would sparkle.
    let a = pow(clamp(thing.make.y * make.g, 0.045, 1.0), 2.0);
    let rough = sqrt(sqrt(min(a * a + min(bends, 0.18), 1.0)));

    let nv = clamp(dot(n, v), 0.001, 1.0);
    let light = lit(i.at, n, smooth_n);
    let r = reflect(-v, n);
    // Some light comes back up from the table, more the nearer it is.
    let below = clamp(0.5 - 0.5 * n.y, 0.0, 1.0) * table(i.at, 0.05 * look.ground.y) * look.ground_color.rgb * look.ground.z * 0.75 / (1.0 + 1.5 * max(i.at.y, 0.0) / look.ground.w);
    var soft = light.rgb + below + look.sky_color.rgb * 0.06;
    for (var k = 1; k < i32(look.count.x); k++) {
        let b = look.boxes[k];
        soft += b.color.rgb * 4.0 * b.dir.w * b.u.w * max(dot(n, b.dir.xyz), 0.0) / 3.14159 * light.a;
    }
    let f0 = mix(vec3f(0.04), base, metal);
    var c = base * (1.0 - metal) * soft + around(i.at, r, rough) * mirrors(f0, rough, nv) * light.a + glow;
    if thing.make.z > 0.0 {
        let cv = clamp(dot(smooth_n, v), 0.001, 1.0);
        let f = mirrors(vec3f(0.04), 0.05, cv).x * thing.make.z;
        c = c * (1.0 - f) + around(i.at, reflect(-v, smooth_n), 0.05) * f * light.a;
    }
    let screen = thing.make.w;
    return vec4f(max(mix(toned(c), glow, screen) + toned(c - glow) * screen, vec3f(0.0)), 1.0);
}

// The table: glass with light in it, darker where things stand in its way, with their mirror image.
@fragment fn fs_table(i: Out) -> @location(0) vec4f {
    if length(i.at.xz) > look.ground.y { discard; }
    let v = normalize(look.eye.xyz - i.at);
    let light = lit(i.at, vec3f(0.0, 1.0, 0.0), vec3f(0.0, 1.0, 0.0));
    let f = 0.05 + 0.6 * pow(1.0 - clamp(v.y, 0.0, 1.0), 4.0);
    let m = textureLoad(mirrored, vec2i(i.clip.xy), 0);
    let own = toned(look.ground_color.rgb * (0.62 * light.rgb + look.ground.z * 0.4));
    return vec4f(own * (1.0 - m.a * f) + m.rgb * f, 1.0);
}

// The shadow alone: how much of the light that would come here is kept away, as black that lets the rest through.
@fragment fn fs_shadow(i: Out) -> @location(0) vec4f {
    let n = vec3f(0.0, 1.0, 0.0);
    let even = vec3f(0.33);
    let to = look.key_at.xyz - i.at;
    let far = dot(to, to);
    let l = to / sqrt(far);
    let key = max(l.y, 0.0) * max(dot(-l, look.key_faces.xyz), 0.0) * look.key_at.w / far * dot(look.key_color.rgb, even) / 3.14159;
    let above = dot(look.sky_color.rgb, even);
    let open = key + above * 2.0 * look.sky_dir.y;
    let kept = max(open - dot(lit(i.at, n, n).rgb, even), 0.0) / max(key + above, 1e-4);
    let away = length(i.at.xz - look.middle.xz) / look.ground.w;
    return vec4f(0.0, 0.0, 0.0, clamp(kept * 0.75 * (1.0 - smoothstep(3.5, 5.5, away)), 0.0, 1.0));
}

struct Full { @builtin(position) clip: vec4f }
@vertex fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    return Full(vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0));
}
@group(1) @binding(0) var sum: texture_2d<f32>;
@fragment fn fs_add(i: Full) -> @location(0) vec4f { return textureLoad(sum, vec2i(i.clip.xy), 0) * look.count.y; }

// To what the compositor takes: encoded colours times alpha, with a grain below one step so that no bands show.
@fragment fn fs_out(i: Full) -> @location(0) vec4f {
    var c = textureLoad(sum, vec2i(i.clip.xy), 0);
    let parts = vec2f(look.middle.w, look.ground_color.w);
    if any(parts < vec2f(1.0)) {
        // A draft: what lies between the four pixels round it.
        let last = vec2i(textureDimensions(sum)) - 1;
        let at = i.clip.xy * parts - 0.5;
        let p = vec2i(floor(at));
        let f = at - floor(at);
        let a = clamp(p, vec2i(0), last);
        let b = clamp(p + 1, vec2i(0), last);
        c = mix(mix(textureLoad(sum, a, 0), textureLoad(sum, vec2i(b.x, a.y), 0), f.x), mix(textureLoad(sum, vec2i(a.x, b.y), 0), textureLoad(sum, b, 0), f.x), f.y);
    }
    let a = clamp(c.a, 0.0, 1.0);
    let l = clamp(c.rgb / max(a, 1e-5), vec3f(0.0), vec3f(1.0));
    let e = select(1.055 * pow(l, vec3f(1.0 / 2.4)) - 0.055, l * 12.92, l < vec3f(0.0031308));
    let grain = fract(52.9829189 * fract(dot(floor(i.clip.xy), vec2f(0.06711056, 0.00583715)))) - 0.5;
    return vec4f(clamp(e * a + grain / 255.0 * a, vec3f(0.0), vec3f(a)), a);
}
