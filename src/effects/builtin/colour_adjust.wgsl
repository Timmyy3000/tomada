/* tomada effect
{
  "name": "colour_adjust",
  "version": "1.2.0",
  "description": "Exposure, white balance, contrast and saturation of a picture. Everything at its default changes nothing.",
  "use_when": "Making a shot lighter or darker, warmer or cooler, taking a colour cast off skin or white, matching two shots, or calming colour behind type. A temperature of 0.4 warms an ordinary shot; one that looks blue needs 1 to 1.5. For skin that is too red: tint a little below 0, temperature a little below 0 if it is also orange, then saturation a little below 1.",
  "fails_when": "Bringing back what the camera lost: highlights already white and shadows already black have no detail to show. Strong values band smooth skies in 8-bit footage. It works on the whole picture, not on one colour or one place.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": 0,
  "params": [
    { "name": "exposure", "type": "number", "label": "Exposure", "unit": "stops: 1 is twice the light", "min": -4, "max": 4, "default": 0 },
    { "name": "temperature", "type": "number", "label": "Temperature", "unit": "below 0 blue; 0.4 warms, a shot that looks blue needs 1-1.5", "min": -3, "max": 3, "default": 0 },
    { "name": "tint", "type": "number", "label": "Tint", "unit": "green below 0, magenta above", "min": -1, "max": 1, "default": 0 },
    { "name": "contrast", "type": "number", "label": "Contrast", "unit": "times: 1 is unchanged, 0 is flat grey", "min": 0, "max": 2, "default": 1 },
    { "name": "saturation", "type": "number", "label": "Saturation", "unit": "times: 1 is unchanged, 0 is black and white", "min": 0, "max": 2, "default": 1 }
  ]
}
*/

// In the order a camera and a colourist work: light first, on linear values,
// then the look, on the values the eye reads. Each step is left out while it
// changes nothing, so a neutral effect returns the picture to the bit.
fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    var c = picture.rgb;
    if (params.exposure != 0.0 || params.temperature != 0.0 || params.tint != 0.0) {
        // Up to one and a quarter stops each way for red against blue, a quarter for green.
        // Warmth is steep at first and eases off: a bluish room needs about 1 to look warm.
        let warm = 1.26 * tanh(0.7 * params.temperature);
        let gain = exp2(vec3f(warm, -0.25 * params.tint, -warm));
        // White changes its colour and not how light it is.
        let balanced = gain / dot(gain, vec3f(0.2126, 0.7152, 0.0722));
        c = to_srgb(to_linear(c) * balanced * exp2(params.exposure));
    }
    if (params.contrast != 1.0) {
        // About the middle grey of a photograph, 18% of the light.
        c = (c - 0.4614) * params.contrast + 0.4614;
    }
    if (params.saturation != 1.0) {
        c = mix(vec3f(luma(c)), c, params.saturation);
    }
    return vec4f(c, picture.a);
}
