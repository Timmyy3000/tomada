/* tomada effect
{
  "name": "soft_shadow",
  "version": "1.0.0",
  "description": "A soft shadow behind words, graphics or a picture that does not fill the frame.",
  "use_when": "Keeping words readable over a busy or light picture, or lifting a card or a smaller picture off what is behind it. In white, with offset at 0, it puts a light edge round dark words.",
  "fails_when": "On a clip that fills the frame there is nothing beside it to fall on. A clip's mask is laid on after it and cuts it off. Over a dark picture a black shadow cannot be seen.",
  "kind": "filter",
  "inputs": ["picture"],
  "reach": ["radius", "offset"],
  "soft": "radius",
  "past_edge": true,
  "params": [
    { "name": "radius", "type": "number", "label": "Softness", "unit": "pixels", "min": 0, "max": 150, "default": 24 },
    { "name": "offset", "type": "point", "label": "Offset", "unit": "pixels to the right and down", "min": -300, "max": 300, "default": { "x": 0, "y": 10 } },
    { "name": "opacity", "type": "number", "label": "Opacity", "unit": "fraction", "min": 0, "max": 1, "default": 0.6 },
    { "name": "color", "type": "color", "label": "Colour", "default": "#000000" }
  ]
}
*/

fn effect(uv: vec2f) -> vec4f {
    let picture = sample(uv);
    let shade = soft(uv - params.offset / size).a * params.opacity * (1.0 - picture.a);
    return unpremultiply(vec4f(picture.rgb * picture.a + params.color * shade, picture.a + shade));
}
