/* tomada effect
{
  "name": "green_screen",
  "version": "1.1.0",
  "description": "Makes a green or blue screen see-through, so that the tracks below show, and takes the screen's light off what stood before it.",
  "use_when": "A person or thing filmed before an evenly lit green or blue screen. Look at a frame, give key the colour of the screen beside the subject, then set view to matte: white stays, black goes, grey is in between.",
  "fails_when": "Clothes or things of the screen's own colour go with it. A screen with deep folds or shadows needs a higher tolerance, which eats into fine edges; crop what lies outside the screen with set_mask. Dark metal and glass that mirror the screen stay with shade, up to 0.6 or so: the lowest that works, for shadows on the screen come back too. What mirrors it as brightly as it is goes. For a person without a screen use matte_make.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": 2,
  "params": [
    { "name": "key", "type": "color", "label": "Screen colour", "default": "#00b140" },
    { "name": "tolerance", "type": "number", "label": "Tolerance", "unit": "raise it when some of the screen stays", "min": 0, "max": 0.9, "default": 0.4 },
    { "name": "softness", "type": "number", "label": "Softness", "unit": "of the edge: lower it when the subject is see-through", "min": 0.01, "max": 1, "default": 0.35 },
    { "name": "spill", "type": "number", "label": "Spill removal", "unit": "1 spares yellow; 2 also clears orange, skin and grey", "min": 0, "max": 2, "default": 1 },
    { "name": "shade", "type": "number", "label": "Keep dull colour", "unit": "0 is off; 0.6 keeps what is under 60% as green as the key", "min": 0, "max": 0.95, "default": 0 },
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

fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    // Video keeps colour at half the sharpness of light, so it is read from
    // the pixels round this one too.
    let step = vec2f(1.0, 1.0) / size;
    let round = picture.rgb * 2.0
        + sample(uv + vec2f(step.x, 0.0)).rgb + sample(uv - vec2f(step.x, 0.0)).rgb
        + sample(uv + vec2f(0.0, step.y)).rgb + sample(uv - vec2f(0.0, step.y)).rgb;

    // 1 is the screen's own colour, 0 no part of it. What leans to another
    // colour counts less by as much.
    let screen = hue(params.key);
    let here = hue(round / 6.0);
    let strength = max(dot(screen, screen), 0.0001);
    let along = dot(here, screen) / strength;
    let across = length(here - along * screen) / sqrt(strength);
    let gone = 1.0 - params.tolerance;
    var kept = clamp((gone - (along - across)) / params.softness, 0.0, 1.0);
    // Dark metal that mirrors the screen has its colour, and far less of it.
    if (params.shade > 0.0) {
        kept = max(kept, clamp((params.shade - max(green(round / 6.0), 0.0)) / 0.12, 0.0, 1.0));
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
    return vec4f(c, picture.a * kept);
}
