/* tomada effect
{
  "name": "glow",
  "version": "1.0.0",
  "description": "Light that spreads from words, graphics or the bright parts of a picture, over what lies behind and beside them.",
  "use_when": "Making a title feel lit, like neon or a screen: keep the words light and give the light a colour with tint. On footage, letting windows, lamps and highlights bloom: set threshold to about 0.6, so that only the bright parts glow.",
  "fails_when": "On dark words there is no light to spread; soft_shadow in white puts a light edge round them. A large radius with a high strength turns to fog and takes the contrast from small type.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": "radius",
  "soft": "radius",
  "params": [
    { "name": "radius", "type": "number", "label": "Radius", "unit": "pixels", "min": 0, "max": 150, "default": 40 },
    { "name": "strength", "type": "number", "label": "Strength", "unit": "times: 0 is no light", "min": 0, "max": 4, "default": 1 },
    { "name": "tint", "type": "color", "label": "Tint", "default": "#ffffff" },
    { "name": "threshold", "type": "number", "label": "Threshold", "unit": "how light a part must be to glow: 0 is all of it", "min": 0, "max": 1, "default": 0 }
  ]
}
*/

fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    let light = soft(uv);

    var amount = light.a * params.strength;
    if (params.threshold > 0.0) {
        amount *= smoothstep(params.threshold - 0.1, params.threshold + 0.1, luma(light.rgb));
    }
    // Thin ink leaves little when it is spread this far, so beside it the light
    // is raised; over the picture itself it only lifts what is there.
    amount = mix(1.0 - exp(-3.0 * amount), 0.4 * amount, picture.a);

    // Light adds up and never passes white, as when two pictures are screened.
    let glow = clamp(light.rgb * params.tint * amount, vec3f(0.0), vec3f(1.0));
    let ink = picture.rgb * picture.a;
    let lit = ink + glow * (1.0 - ink);
    let alpha = picture.a + (1.0 - picture.a) * max(glow.r, max(glow.g, glow.b));
    return unpremultiply(vec4f(lit, alpha));
}
