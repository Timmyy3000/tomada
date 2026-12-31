/* tomada effect
{
  "name": "template",
  "version": "1.0.0",
  "description": "A warm, softly glowing tint that is strongest round one point and slowly breathes.",
  "use_when": "A starting point: copy it, give it a name of its own and change it.",
  "fails_when": "On pictures that are already very bright, where the glow has no room.",
  "kind": "filter",
  "inputs": ["picture", "time"],
  "reach": 12,
  "params": [
    { "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.5 },
    { "name": "tint", "type": "color", "label": "Tint", "default": "#ffb46a" },
    { "name": "centre", "type": "point", "label": "Centre", "unit": "fraction of the picture", "min": 0, "max": 1, "default": { "x": 0.5, "y": 0.5 } },
    { "name": "breathe", "type": "toggle", "label": "Breathe", "default": true },
    { "name": "falloff", "type": "choice", "label": "Falloff", "choices": ["soft", "hard"], "default": "soft" }
  ]
}
*/

// The rest is WGSL. Tomada calls this once for every pixel. uv runs from
// (0, 0) at the picture's top left corner to (1, 1) at its bottom right.
// Return the pixel: sRGB-encoded red, green, blue and straight alpha, 0 to 1.
// On a clip the picture is opaque. On a text or vector layer it is the
// layer's box, and empty round the ink: keep picture.a, as below, or the
// whole frame is painted.
//
// reach says how far from the ink, in pixels, this draws or reads: here the 12
// of blur below. On a layer nothing farther out is drawn. Leave it out to draw
// anywhere on the canvas, which takes longer.
fn effect(uv: vec2f) -> vec4f {
    // sample(uv) reads the picture. Past the edge of a clip's it repeats the
    // edge; round a layer it is empty, or whatever ink reaches there.
    let picture = sample(uv);

    // size is the picture's width and height in pixels.
    let away = (uv - params.centre) * size / size.y;
    var strength = params.amount * light(length(away));
    if (params.breathe) {
        // time is in seconds. It is here because inputs lists it.
        strength *= 0.85 + 0.15 * sin(time * 2.0);
    }

    // Add light in linear colour, as light adds up.
    let glow = to_linear(blur(uv, 12.0).rgb) * to_linear(params.tint) * strength;
    return vec4f(to_srgb(to_linear(picture.rgb) + glow), picture.a);
}

// Helper functions are fine. A choice is compared with PARAM_CHOICE.
fn light(distance: f32) -> f32 {
    if (params.falloff == FALLOFF_HARD) {
        return 1.0 - smoothstep(0.35, 0.4, distance);
    }
    return exp(-4.0 * distance * distance);
}

// Also here to call: load(vec2i) for one exact pixel, random(vec2f),
// noise(vec2f), luma(vec3f), premultiply(vec4f), unpremultiply(vec4f), and
// seed, a number of its own for each use, when inputs lists "seed".
// "soft": 40 in the manifest, or the name of a number param, gives soft(uv):
// the picture blurred that wide, smoothly and fast. Give reach as well.
// "past_edge": true, with a reach, lets a clip's effect draw outside the clip.
// "kind": "transition" draws one picture from the two at a cut: before(uv) and
// after(uv) take the place of sample(uv), and progress runs from 0 to 1. Return
// before(uv) at 0 and after(uv) at 1. It has no time, reach or soft.
// "camera" in inputs: the effect sees through the camera of a 3D scene, which
// add_effect names with follow. ray(uv) is the direction of a pixel from
// camera.eye, and seen(place) the uv of a place in the scene.
// Not allowed: bindings, storage, entry points and overrides.
// Loops count with constants: for (var i = 0; i < 16; i++) { … }. Leave one
// early with if (…) { break; }.
