// Helpers every effect file can call. Colours are sRGB-encoded with straight
// alpha, 0 to 1; the textures between passes hold them premultiplied.

fn premultiply(c: vec4f) -> vec4f {
    return vec4f(c.rgb * c.a, c.a);
}

fn unpremultiply(c: vec4f) -> vec4f {
    if (c.a <= 0.0) {
        return vec4f(0.0);
    }
    return vec4f(c.rgb / c.a, c.a);
}

// Where a point of the picture, in its own pixels, lies: on the canvas, for a
// layer as it is moved, scaled and turned. The texture's corner is taken off
// last and from whole numbers, so that nothing changes when the texture is
// another part of the canvas.
fn tomada_there(p: vec2f) -> vec2f {
    let m = tomada_given.there;
    return vec2f(m.x * p.x + m.z * p.y, m.y * p.x + m.w * p.y) + tomada_given.at.xy;
}

// The picture's pixel at a whole position; past the edge, the edge's.
fn load(at: vec2i) -> vec4f {
    let there = floor(tomada_there(vec2f(at) + vec2f(0.5, 0.5))) - tomada_given.corner.xy;
    let held = clamp(there, vec2f(0.0, 0.0), tomada_given.size.zw - vec2f(1.0, 1.0));
    // Past the edge of a clip's picture its edge goes on; round a layer there is nothing.
    let here = select(1.0, 0.0, tomada_given.clock.z > 0.5 && any(held != there));
    return unpremultiply(textureLoad(tomada_picture, vec2i(held), 0) * here);
}

// The picture at uv, (0, 0) its top left corner and (1, 1) its bottom right,
// between the four nearest pixels. Taken by hand so the weights are the same
// on every card, to 1/256 of a pixel.
fn sample(uv: vec2f) -> vec4f {
    let last = tomada_given.size.zw - vec2f(1.0, 1.0);
    let at = round((tomada_there(uv * size) - vec2f(0.5, 0.5)) * 256.0) / 256.0;
    let f = at - floor(at);
    let low = floor(at) - tomada_given.corner.xy;
    let a = clamp(low, vec2f(0.0, 0.0), last);
    let b = clamp(low + vec2f(1.0, 1.0), vec2f(0.0, 0.0), last);
    // How much each side counts. Round a layer, what is outside the texture is nothing.
    let near = (vec2f(1.0, 1.0) - f) * max(vec2f(a == low), vec2f(1.0 - tomada_given.clock.z));
    let far = f * max(vec2f(b == low + vec2f(1.0, 1.0)), vec2f(1.0 - tomada_given.clock.z));
    let p = vec2i(a);
    let q = vec2i(b);
    let top = textureLoad(tomada_picture, p, 0) * near.x + textureLoad(tomada_picture, vec2i(q.x, p.y), 0) * far.x;
    let bottom = textureLoad(tomada_picture, vec2i(p.x, q.y), 0) * near.x + textureLoad(tomada_picture, q, 0) * far.x;
    return unpremultiply(top * near.y + bottom * far.y);
}

// The picture round uv softened over `radius` pixels, from 32 samples on a
// spiral. Smooth to about 16 pixels; past that the samples show.
fn blur(uv: vec2f, radius: f32) -> vec4f {
    var sum = premultiply(sample(uv));
    var total = 1.0;
    var way = vec2f(1.0, 0.0);
    for (var i = 1; i < 32; i++) {
        // On by the golden angle, out by equal areas.
        way = vec2f(way.x * -0.7373688 - way.y * 0.6754903, way.x * 0.6754903 + way.y * -0.7373688);
        let out = sqrt(f32(i) / 31.0);
        let weight = exp(-2.0 * out * out);
        sum += premultiply(sample(uv + way * out * radius / size)) * weight;
        total += weight;
    }
    return unpremultiply(sum / total);
}

// A number from 0 up to 1 that looks random and is always the same for the
// same p. Whole-number arithmetic, so every card gives the same one.
fn random(p: vec2f) -> f32 {
    var v = vec2u(bitcast<u32>(p.x + 0.0), bitcast<u32>(p.y + 0.0));
    v = v * 1664525u + vec2u(1013904223u);
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v = v ^ (v >> vec2u(16u));
    v.x += v.y * 1664525u;
    v.y += v.x * 1664525u;
    v = v ^ (v >> vec2u(16u));
    return f32(v.x >> 8u) / 16777216.0;
}

// Smooth noise from 0 to 1 with one feature per unit of p.
fn noise(p: vec2f) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let w = f * f * (vec2f(3.0, 3.0) - 2.0 * f);
    let top = mix(random(cell), random(cell + vec2f(1.0, 0.0)), w.x);
    let bottom = mix(random(cell + vec2f(0.0, 1.0)), random(cell + vec2f(1.0, 1.0)), w.x);
    return mix(top, bottom, w.y);
}

fn to_linear(c: vec3f) -> vec3f {
    let v = max(c, vec3f(0.0));
    return select(pow((v + 0.055) / 1.055, vec3f(2.4)), v / 12.92, v <= vec3f(0.04045));
}

fn to_srgb(c: vec3f) -> vec3f {
    let v = max(c, vec3f(0.0));
    return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

// How light an sRGB-encoded colour looks, 0 to 1.
fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

fn tomada_finite(v: f32) -> f32 {
    return select(0.0, v, (bitcast<u32>(v) & 0x7f800000u) != 0x7f800000u);
}

@vertex
fn tomada_corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}
