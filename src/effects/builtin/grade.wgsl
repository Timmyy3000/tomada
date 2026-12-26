/* tomada effect
{
  "name": "grade",
  "version": "1.0.0",
  "description": "Shadows, midtones and highlights, each with a colour and a level of its own. Everything at its default changes nothing.",
  "use_when": "Giving a film one look: put it on the group that holds the whole film. Teal shadows with orange highlights, faded blacks, cold nights. Set each shot right with colour_adjust first.",
  "fails_when": "Repairing a wrong white balance or exposure, which colour_adjust does. Strong colours in the midtones turn skin.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": 0,
  "params": [
    { "name": "shadows", "type": "color", "label": "Shadows", "default": "#808080" },
    { "name": "midtones", "type": "color", "label": "Midtones", "default": "#808080" },
    { "name": "highlights", "type": "color", "label": "Highlights", "default": "#808080" },
    { "name": "shadow_level", "type": "number", "label": "Shadow level", "unit": "darker below 0, lighter above", "min": -1, "max": 1, "default": 0 },
    { "name": "midtone_level", "type": "number", "label": "Midtone level", "unit": "darker below 0, lighter above", "min": -1, "max": 1, "default": 0 },
    { "name": "highlight_level", "type": "number", "label": "Highlight level", "unit": "darker below 0, lighter above", "min": -1, "max": 1, "default": 0 },
    { "name": "amount", "type": "number", "label": "Amount", "unit": "how much of all this", "min": 0, "max": 1, "default": 1 }
  ]
}
*/

// What a part of the tones is moved by: its colour without its brightness,
// so that grey of any lightness is neutral, and its level.
fn moved(tone: vec3f, level: f32) -> vec3f {
    let leaning = tone - vec3f(luma(tone));
    return 0.5 * leaning + vec3f(0.3 * level);
}

fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    let light = clamp(luma(picture.rgb), 0.0, 1.0);
    // The three add up to 1 at every lightness, so there is no step between them.
    let low = (1.0 - light) * (1.0 - light);
    let high = light * light;
    let middle = 1.0 - low - high;
    let shift = low * moved(params.shadows, params.shadow_level)
        + middle * moved(params.midtones, params.midtone_level)
        + high * moved(params.highlights, params.highlight_level);
    return vec4f(picture.rgb + shift * params.amount, picture.a);
}
