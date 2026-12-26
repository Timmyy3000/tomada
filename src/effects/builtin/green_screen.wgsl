/* tomada effect
{
  "name": "green_screen",
  "version": "1.1.0",
  "description": "Makes a green or blue screen see-through, so that the tracks below show, and takes the screen's light off what stood before it.",
  "use_when": "A person or thing filmed before an evenly lit green or blue screen. Look at a frame, give key the colour of the screen beside the subject, then set view to matte: white stays, black goes, grey is in between.",
  "fails_when": "Clothes or things of the screen's own colour go with it. A screen with deep folds or shadows needs a higher tolerance, which eats into fine edges; crop what lies outside the screen with set_mask. Metal and glass that mirror the screen go with it: set shade to about 0.6 for dark ones, and reflections to a little more than the width of the hole. For a person without a screen use matte_make.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": ["reflections", 2],
  "params": [
    { "name": "key", "type": "color", "label": "Screen colour", "default": "#00b140" },
    { "name": "tolerance", "type": "number", "label": "Tolerance", "unit": "raise it when some of the screen stays", "min": 0, "max": 0.9, "default": 0.4 },
    { "name": "softness", "type": "number", "label": "Softness", "unit": "of the edge: lower it when the subject is see-through", "min": 0.01, "max": 1, "default": 0.35 },
    { "name": "spill", "type": "number", "label": "Spill removal", "unit": "1 spares yellow; 2 also clears orange, skin and grey", "min": 0, "max": 2, "default": 1 },
    { "name": "shade", "type": "number", "label": "Keep dull colour", "unit": "0 is off; 0.6 keeps what is under 60% as green as the key", "min": 0, "max": 0.95, "default": 0 },
    { "name": "reflections", "type": "number", "label": "Fill reflections", "unit": "pixels: fills holes and gaps up to so wide; 0 is off", "min": 0, "max": 80, "default": 0 },
    { "name": "view", "type": "choice", "label": "View", "choices": ["result", "matte"], "default": "result" }
  ]
}
*/

// The colour without its brightness, as part of the brightest channel: a
// screen in shade is nearly as green as one in light. Very dark parts count
// as grey, since there the colour is only noise.
fn hue(c: vec3f) -> vec2f {
    let y = luma(c);
    return vec2f(0.564 * (c.b - y), 0.713 * (c.r - y)) / max(max(c.r, max(c.g, c.b)), 0.15);
}

// How much of the screen's own light is in a colour: 1 is as much as in the key.
fn green(c: vec3f) -> f32 {
    if (params.key.g >= params.key.b) {
        return (c.g - max(c.r, c.b)) / max(params.key.g - max(params.key.r, params.key.b), 0.02);
    }
    return (c.b - max(c.r, c.g)) / max(params.key.b - max(params.key.r, params.key.g), 0.02);
}

// 0 where the screen is, 1 on the subject. What leans to another colour
// than the screen's counts less by as much.
fn matte(c: vec3f) -> f32 {
    let screen = hue(params.key);
    let here = hue(c);
    let strength = max(dot(screen, screen), 0.0001);
    let along = dot(here, screen) / strength;
    let across = length(here - along * screen) / sqrt(strength);
    var kept = clamp((1.0 - params.tolerance - (along - across)) / params.softness, 0.0, 1.0);
    if (params.shade > 0.0) {
        kept = max(kept, clamp((params.shade - green(c)) / 0.12, 0.0, 1.0));
    }
    return kept;
}

// How far it is to the subject this way, as part of `reflections`. 2: farther than that.
fn toward(uv: vec2f, way: vec2f) -> f32 {
    for (var i = 1; i <= 12; i++) {
        let part = f32(i) / 12.0;
        if (matte(sample(uv + way * part * params.reflections / size).rgb) > 0.5) {
            return part;
        }
    }
    return 2.0;
}

// A mirrored screen has the screen's colour, and only where it is tells them
// apart: it has the subject on both sides, along three of eight lines at least.
// In a corner between an arm and a body fewer lines are closed.
fn enclosed(uv: vec2f) -> f32 {
    var lines = 0.0;
    for (var i = 0; i < 8; i++) {
        let turn = f32(i) * 0.39269908;
        let way = vec2f(cos(turn), sin(turn));
        let there = toward(uv, way);
        if (there <= 1.0) {
            lines += clamp((1.0 - there - toward(uv, -way)) / 0.15 + 1.0, 0.0, 1.0);
        }
    }
    return clamp(lines - 1.5, 0.0, 1.0);
}

fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    // Video keeps colour at half the sharpness of light, so it is read from
    // the pixels round this one too.
    let step = vec2f(1.0, 1.0) / size;
    let round = picture.rgb * 2.0
        + sample(uv + vec2f(step.x, 0.0)).rgb + sample(uv - vec2f(step.x, 0.0)).rgb
        + sample(uv + vec2f(0.0, step.y)).rgb + sample(uv - vec2f(0.0, step.y)).rgb;

    var kept = matte(round / 6.0);
    var filled = 0.0;
    if (params.reflections > 0.0 && kept < 1.0) {
        filled = enclosed(uv) * (1.0 - kept);
        kept = max(kept, filled);
    }
    if (params.view == VIEW_MATTE) {
        return vec4f(vec3f(kept), picture.a);
    }

    // Light of the screen on the subject: as much of its channel as lies over
    // the larger of the other two, or past 1 over their middle, which yellow
    // does by itself. A grey as light as that takes its place.
    let taken = min(params.spill, 1.0);
    let strict = max(params.spill - 1.0, 0.0);
    var c = picture.rgb;
    if (params.key.g >= params.key.b) {
        let over = max(c.g - mix(max(c.r, c.b), 0.5 * (c.r + c.b), strict), 0.0) * taken;
        c = vec3f(c.r, c.g - over, c.b) + vec3f(0.35 * over * kept);
    } else {
        let over = max(c.b - mix(max(c.r, c.g), 0.5 * (c.r + c.g), strict), 0.0) * taken;
        c = vec3f(c.r, c.g, c.b - over) + vec3f(0.07 * over * kept);
    }
    // What the screen was mirrored in is metal or glass: grey, as light as it is there.
    c = mix(c, vec3f(luma(c)), filled);
    return vec4f(c, picture.a * kept);
}
