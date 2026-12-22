# Effects as files

An effect file is a look written in WGSL with a manifest of its parameters. An agent writes one, stores it in the project, sees it on a sheet, puts it on a clip and changes it, all without a new build of the engine. New in contract 0.39.0.

This version draws filters of one full-size pass on video clips. Transitions, generators, several passes and reading the backdrop have their place in the format and are refused with `unsupported` until the engine draws them.

## From nothing to a look

```jsonc
effect_read   { "effect": "template" }                          // a commented file to start from
effect_create { "project": "film.toma", "source": "/* tomada effect …" }   // or "path": "effects/dusk.wgsl"
effect_test   { "project": "film.toma", "effect": "dusk", "output": "dusk.png", "clip": "shot" }
edit_apply    { "project": "film.toma", "expected_revision": 4, "ops": [
  { "op": "add_effect", "clip": "shot", "effect": "dusk", "id": "d", "params": { "amount": 0.6, "tint": "#ffb46a" } },
  { "op": "set_keyframe", "clip": "shot", "property": "effect", "effect": "d", "param": "amount", "at": 0, "value": 0 },
  { "op": "set_keyframe", "clip": "shot", "property": "effect", "effect": "d", "param": "amount", "at": 1, "value": 0.6, "ease": "smooth" } ] }
```

To change it, edit the text and call `effect_create` again. That stores a new version; clips keep the one they have until `update_effect` with `"effect": "dusk"` gives them the newest, with their values and keys.

## The file

One `.wgsl` file. Its first comment is the manifest, in JSON; the rest is the code.

```wgsl
/* tomada effect
{
  "name": "wash",
  "version": "1.0.0",
  "description": "Mixes the picture towards one colour.",
  "use_when": "Tying shots of different light together, or sinking a picture behind type.",
  "fails_when": "Above about 0.6 the picture loses its contrast.",
  "kind": "filter",
  "inputs": ["picture"],
  "params": [
    { "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.25 },
    { "name": "tint", "type": "color", "label": "Tint", "default": "#ff8000" }
  ]
}
*/
fn effect(uv: vec2f) -> vec4f {
    let c = sample(uv);
    return vec4f(mix(c.rgb, params.tint, params.amount), c.a);
}
```

| Field | |
| --- | --- |
| `name` | 1 to 48 of `a-z 0-9 _`, starting with a letter. Tomada's own names, such as `blur` and `glow`, are taken. |
| `version` | 1 to 32 characters, such as `1.0.0`. It is for people; the hash of the file is what a project goes by. |
| `description`, `use_when`, `fails_when` | What it does, when to reach for it and when not to. 1 to 600 characters each. |
| `derived_from` | Optional: what it was made from. |
| `kind` | `filter`. |
| `inputs` | `picture`, and `time` or `seed` if the code reads them. Only what is listed is there. |
| `params` | Up to 16. See below. |
| `passes` | Optional. One pass, `{ "function": "effect" }`, is the default. |

| Param `type` | Besides `name` and `label` | In the code | Keys |
| --- | --- | --- | --- |
| `number` | `unit`, `min`, `max`, `default` | `f32` | yes |
| `color` (or `colour`) | `default`, `#rrggbb` | `vec3f`, sRGB-encoded, 0 to 1 | yes |
| `point` | `unit`, `min`, `max` for x and y, `default` `{ "x", "y" }` | `vec2f` | yes |
| `toggle` | `default` | `bool` | no |
| `choice` | `choices`, `default` | `u32`, compared with a constant: `params.falloff == FALLOFF_HARD` | no |

## The code

Write one function that takes `uv: vec2f` and returns `vec4f`. It is called for every pixel. `uv` runs from (0, 0) at the picture's top left corner to (1, 1) at its bottom right. Return red, green and blue as sRGB-encoded values and straight alpha, each 0 to 1. Values outside are cut off; a value that is not a number is drawn as 0. Tomada writes the bindings, the entry point and these:

| | |
| --- | --- |
| `params.<name>` | The value now, keys included. |
| `size` | The picture's width and height in pixels: canvas pixels at the size the clip's framing gives. |
| `time` | Seconds, when `inputs` lists it: the source's own time, so cutting, trimming or moving a clip changes no picture. |
| `seed` | A number from 0 up to 1, when `inputs` lists it: different for each use of the effect, by its id. |
| `sample(uv)` | The picture there, between its nearest pixels. Past an edge, the edge. |
| `load(at: vec2i)` | One exact pixel. |
| `blur(uv, radius)` | The picture softened over `radius` pixels, from 32 samples. Smooth to about 16; for more, put the `blur` effect before this one in the stack. |
| `noise(p)`, `random(p)` | Smooth and rough noise, 0 to 1, always the same for the same `p`. |
| `luma(rgb)` | How light a colour looks. |
| `to_linear(rgb)`, `to_srgb(rgb)` | For adding light as light adds up. |
| `premultiply(c)`, `unpremultiply(c)` | |

Helper functions, constants, structs and private variables of your own are fine. Names with `tomada_` in them are Tomada's.

Alpha below 1 lets the tracks below show, also under a clip that would otherwise hide them. The picture ends where the clip's does: an effect cannot draw past the clip's own rectangle.

**Loops** count with constants: `for (var i = 0; i < 32; i++)`. The start, the end and the step are constants, nothing else changes `i`, and a loop takes at most 1024 turns. To stop at a parameter, leave early: `if (f32(i) > params.radius) { break; }`. `while`, `loop` and an end that is not a constant are refused.

**Work**: counting every loop at its longest and every value by its size, 16 bytes to an operation, one pixel may take 100,000 operations. `effect_create` returns the count as `work`. One `sample` is about 80, so 64 of them come to about 5,400.

**Not allowed**: bindings, storage, workgroup memory, entry points, overrides, any one variable over 16 KB, and more than 64 KB of variables held at once. The file is at most 64 KB.

An error names the line in your file: ``line 14: no definition in scope for identifier: `smaple` ``.

## Seeing it

`effect_test` writes one PNG: before and after at the defaults, across time, and each parameter low, at its default and high. It uses a test picture with a smooth sky, skin, deep shadow, strong colours and fine lines, or with `clip` that clip's own picture at five moments. See-through parts lie on grey squares.

| In the reply | |
| --- | --- |
| `cells` | For every picture: `mean_change` in levels of 255, `blank`, `invalid_pixels` and `clipped_pixels`. |
| `ms_per_1080p_frame` | The time the card takes to draw it once at 1920 × 1080, without upload and readback. |
| `order_independent` | Pictures drawn again in the opposite order were the same, bit for bit. |
| `warnings` | What to look at first: values that are not numbers, a blank picture, a parameter that changes nothing. Empty when nothing stood out. |

## In a project

- The file is stored in the project under the SHA-256 of its text, with line endings made `\n`. A clip's effect holds that hash and the value of every parameter, so a project draws the same with any later version of the file around. `effect_create` is not an edit; `add_effect` and `update_effect` are.
- Storing a version drops older ones of the same name that no revision ever used. A project holds at most 256.
- Effects apply in the order of the stack, blurs included. They draw on the picture at its framed size, before the clip's transform.
- `effect_list` shows `blur`, the `.wgsl` files in the workspace's `effects` folder (`library`) and those in the project, with who uses them. `effect_read` returns a file's text. To use a library file, give its path to `effect_create`.
- The frame cache takes in the file's hash, its values, and the time and seed when it reads them. A moved clip still finds its frames.
- `project_export` carries the files along. An engine older than 0.39.0 answers `newer_format` for a project that uses one.

## Safety

- **Nothing endless is stored.** Every loop's bound is worked out from the checked code, not from its text, and checked again when a project is opened somewhere else.
- **A time limit.** A frame with effect files may take 5 seconds on a graphics card and 60 on a processor. It is drawn on a thread of its own; past the limit the call fails with `effect_failed`, the engine starts a new renderer for the next one, and the project and every other frame are as they were.
- **Not twice.** An effect that ran out of time, or was being drawn when the card stopped (`gpu_lost`), is not drawn again until `effect_test` has drawn it or the engine starts anew.
- **Projects from someone else.** An effect file runs only on a computer where it was made with `effect_create` or allowed with `effect_allow`. Until then a render that needs it fails with `effect_not_allowed`, also when the frame is in the cache; the project can be read and edited, and the effect bypassed. What is allowed is kept by hash in `allowed-effects.txt` in the per-user Tomada folder, not in the project.
- An effect file reads the picture it is given and nothing else: no files, no network, no other clip.

A graphics driver that crashes the process it runs in still ends the engine. The project file is safe, as it is after any crash.
