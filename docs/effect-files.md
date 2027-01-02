# Effects as files

An effect file is a look written in WGSL with a manifest of its parameters. An agent writes one, stores it in the project, sees it on a sheet, puts it on a clip and changes it, all without a new build of the engine. New in contract 0.39.0.

This version draws filters and generators, on video clips and on text and vector layers, and transitions between two clips. Several passes of code and reading the backdrop have their place in the format and are refused with `unsupported` until the engine draws them.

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
| `name` | 1 to 48 of `a-z 0-9 _`, starting with a letter. Tomada's own names are taken, also those of effects it does not have yet, such as `film_grain`. The refusal lists them. |
| `version` | 1 to 32 characters, such as `1.0.0`. It is for people; the hash of the file is what a project goes by. |
| `description`, `use_when`, `fails_when` | What it does, when to reach for it and when not to. 1 to 600 characters each. |
| `derived_from` | Optional: what it was made from. |
| `kind` | `filter`, `generator`: see [Generators](#generators), or `transition`: see [Transitions](#transitions). |
| `inputs` | `picture`, and `time`, `seed` or [`camera`](#the-camera-of-a-3d-scene) if the code reads them. Only what is listed is there. |
| `params` | Up to 16. See below. |
| `reach` | Optional: how far from the ink the effect draws, so that only that much of a frame is worked out. See [Reach](#reach). |
| `soft` | Optional: the radius of a blurred copy of the picture, 0 to 192, or the name of a `number` param that stays within that. The code reads it with `soft(uv)`. |
| `past_edge` | Optional, `true` with a `reach`: on a clip, the picture is empty past its edge and the effect can draw there, as a shadow does. |
| `samples` | Optional, `4`, for a [generator](#generators): smooth lines and edges. |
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
| `sample(uv)` | The picture there, between its nearest pixels. Past the edge of a clip, the edge. Round a layer, whatever ink is there, or nothing. |
| `load(at: vec2i)` | One exact pixel. |
| `blur(uv, radius)` | The picture softened over `radius` pixels, from 32 samples. Smooth to about 16; for more, use `soft`. |
| `soft(uv)` | When the manifest has `soft`: the picture blurred by the engine's own Gaussian, smooth at any radius, and quick. It is the same blur as the `blur` effect of that radius. Give `reach` as well, at least that radius. On a layer it grows with the layer's scale, up to 192 canvas pixels; past that it stays as wide while the rest grows. `effect_test` with `layer` warns of it. |
| `noise(p)`, `random(p)` | Smooth and rough noise, 0 to 1, always the same for the same `p`. |
| `luma(rgb)` | How light a colour looks. |
| `to_linear(rgb)`, `to_srgb(rgb)` | For adding light as light adds up. |
| `premultiply(c)`, `unpremultiply(c)` | |

Helper functions, constants, structs and private variables of your own are fine, the variables not in a file with [`samples`](#generators). Names with `tomada_` in them are Tomada's.

Alpha below 1 lets the tracks below show, also under a clip that would otherwise hide them. On a clip the picture ends where the clip's does, unless the manifest says `past_edge`: from that effect on, the stack sees the picture with nothing round it, and draws as far past its edge as the reaches add up to. Not on a clip with a mask, which is laid on after the effects.

**Loops** count with constants: `for (var i = 0; i < 32; i++)`. The start, the end and the step are constants, nothing else changes `i`, the condition and the step read `i` itself and not a copy made before the loop, and a loop takes at most 1024 turns. To stop at a parameter, leave early: `if (f32(i) > params.radius) { break; }`. `while`, `loop` and an end that is not a constant are refused. Count with whole numbers and give the condition nothing but `i` and its end: such a loop costs nothing extra, where any other counts its turns as it runs, which can make a short loop several times slower.

**Work**: counting every loop at its longest and every value by its size, 16 bytes to an operation, one pixel may take 200,000 operations. To index an array held by `let` or `const` with a number worked out in the code copies all of it each time, and doing so twice to one value is refused: put it in a `var` first. `effect_create` returns the count as `work`. One `sample` is about 175, so 64 of them come to about 11,000.

**Not allowed**: `@size` and `@align` that change a struct's layout, bindings, storage, workgroup memory, entry points, overrides, any one variable over 16 KB, more than 64 KB of variables held at once, and an expression or blocks more than 256 deep in each other: give parts of a very long sum names with `let`. The file is at most 64 KB.

An error names the line in your file: ``line 14: no definition in scope for identifier: `smaple` ``.

## The camera of a 3D scene

**Contract 0.95.0.** An effect can see through the camera of a [3D scene](scenes.md): rain that falls round a product, a floor without end below it, dust in the same room. The camera is keyed once, on the scene, and one move moves both.

```wgsl
/* tomada effect
{ "name": "endless_floor", "version": "1.0.0", "description": "A floor of squares at y = 0 that goes on for ever.",
  "use_when": "Below a 3D scene, in its space.", "fails_when": "Alone, without a scene to follow.",
  "kind": "generator", "inputs": ["camera"] }
*/
fn effect(uv: vec2f) -> vec4f {
    let way = ray(uv);
    if (way.y > -0.001) { return vec4f(0.0); }
    let there = camera.eye - way * camera.eye.y / way.y;
    let cell = floor(there.xz);
    let light = 0.35 + 0.2 * abs((cell.x + cell.y) % 2.0);
    return vec4f(vec3f(light), exp(-0.05 * length(there.xz)));
}
```

```jsonc
{ "op": "add_vector", "id": "floor", "effect": "endless_floor", "follow": "product", "index": 0 }
{ "op": "set_keyframes", "layer": "product", "property": "scene", "param": "camera.eye", "keys": [ … ] }   // moves both
```

With `camera` in `inputs` the code has:

| | |
| --- | --- |
| `camera.eye`, `camera.at` | Where the camera is and what it looks at, in the scene's own units, y up. |
| `camera.right`, `camera.up`, `camera.forward` | Its three directions, each one long, with its `roll`. |
| `camera.fov` | Degrees from the top of the picture to the bottom. |
| `ray(uv)` | The direction, one long, from `camera.eye` to what lies at `uv`. |
| `seen(place)` | Where a place of the scene is: its `uv` in `x` and `y`, and in `z` how far in front of the camera, below 0 behind it. |

- **`follow` names the scene,** by its layer, in `add_effect`, `add_vector` or `update_effect`. It takes one: an effect with `camera` is refused without it, and any other with it.
- **It is the camera of that moment of the film,** keys, easings and a camera nobody placed included. Before the scene appears it is where its first key has it, and after the scene is gone it goes on to its last key. A hidden scene still lends its camera.
- **`uv` runs over the picture the effect is on.** It and the scene fit exactly where that is the whole canvas, as with a generator on a layer of its own, and the scene's layer isn't moved or scaled by keys of its own or of a group. An effect's own layer keeps the size the canvas had when it was added: after `set_canvas`, add it again.
- **When the scene is taken away,** the edit is refused and names the effect. Remove the effect or have it follow another scene, in the same edit. A layer keeps its id for good, so a scene can't be renamed away from what follows it. Undo brings both back.
- **The effect learns these numbers and nothing else** of the scene: no part, picture or name.
- `effect_test` has no scene and uses a camera at `[0, 1, 5]` that looks at `[0, 1, 0]`, with `fov` 30.
- `blur` of the scene's lens and its shutter don't reach the effect. A transition can't follow a camera.

An engine before 0.95.0 answers `newer_format` to a project in which an effect follows a scene.

## On words and graphics

`add_effect`, `update_effect`, `remove_effect` and the keyframe operations take `layer` in place of `clip`:

```jsonc
{ "op": "add_effect", "layer": "title", "effect": "word_glow", "id": "g", "params": { "spread": 30 } }
{ "op": "set_keyframe", "layer": "title", "property": "effect", "effect": "g", "param": "spread", "at": "1/2", "value": 0 }
```

- **The picture is the layer's own box**: the line box of text, the viewBox of a vector. `uv` runs over it and `size` is its size at rest. It moves, scales and turns with the layer's keyframes, and lengths in `size` pixels with it, so a shadow turns with its word. The ink itself is drawn at full sharpness first.
- **It is empty round the ink.** Keep the alpha of `sample(uv)`, or the whole frame is painted. `effect_test` with `layer` shows this and warns of it.
- **An effect can draw outside the ink and the box**, as a glow and a shadow do, anywhere on the canvas unless its [reach](#reach) says less, also while the layer has no ink yet. Ink up to 64 pixels off the canvas can still be read, or as far as its reach.
- The layer's motion, its blur included, comes before its effects. Its opacity comes after them, so a layer fades with its glow; letters that fade one by one by motion do so before.
- `time` counts from the moment the layer appears.
- A `blur` spreads past the ink, where on a clip it keeps to the picture.
- Titles (`add_title`) take no effects, and a layer needs a timeline to have them. `layer_inspect` measures the ink without them.

## Reach

Without `reach`, an effect on a layer is worked out for every pixel of the canvas, however small the layer is. Most effects draw only on the ink or a little way round it. One that says how far is drawn only there:

```jsonc
"reach": 0                  // only on the ink, as a change of colour does
"reach": 24                 // up to 24 pixels from it, to any side
"reach": "spread"           // as far as the param spread is now, keys included; a number or a point
"reach": ["spread", 10]     // these added up: a blur of spread, moved by 10
```

- It is a distance in `size` pixels, 0 to 1024 for each number, and grows with the layer's scale. It is followed however long that gets. It says both how far from the ink the effect draws and how far from a pixel it reads. For a shadow, add its offset to the radius of its `blur`.
- **What lies farther out is cut off.** Frames draw the effect in the box round the ink, that much larger. `effect_test` cuts at the same place: it counts what was lost as `cut_pixels`, says `cut off` under the picture and warns. For this it also draws a file with `reach` on two marks with nothing round them, at its defaults and with each number and point at both ends; `layer` tries it on a real layer.
- **What lies farther away than `reach` can be missing**, near an edge of the canvas. `effect_test` draws the middle of the picture a second time with the rest gone, counts the pixels that change as `misread_pixels`, says `reads too far` and warns.
- Leave it out for an effect that paints where there is no ink, such as a plate behind words. Without `reach` the effect is drawn for as long as the layer is on screen, also before its first letter has appeared. With it, it is drawn round the ink there is, and the plate would grow with the letters.
- On a clip there is ink everywhere. There `reach` only saves work where a clip is larger than the canvas, or partly outside it.

## Transitions

```wgsl
/* tomada effect
{ "name": "push", "version": "1.0.0", "description": "The next picture pushes this one out to the left.",
  "use_when": "Moving on to the next step of the same thing.", "fails_when": "In quiet scenes.",
  "kind": "transition", "inputs": ["picture"] }
*/
fn effect(uv: vec2f) -> vec4f {
    if (uv.x < 1.0 - progress) { return before(uv + vec2f(progress, 0.0)); }
    return after(uv - vec2f(1.0 - progress, 0.0));
}
```

```jsonc
{ "op": "add_transition", "transition": "push", "from": "a", "to": "b", "before": "1/4", "after": "1/4" }
{ "op": "update_transition", "id": "tr-5-0", "params": { "blocks": 12 } }   // when it has params
```

- `before(uv)` is the frame with the clip going out, `after(uv)` the one with the clip coming in: each clip as it lies on the canvas, with its effects, mask and transform. Where a clip does not cover the canvas its frame is empty, and what is below shows.
- `progress` runs from 0 to 1 and is worked out for every output frame, so a movement is as smooth as the film. There is no `time`; `seed` is different for each transition.
- **Return `before(uv)` at 0 and `after(uv)` at 1**, or the film jumps. `effect_test` draws a transition between two test pictures at five points, tries each param half way, and warns of a jump at either end, also with each param at its lowest and highest and with each choice.
- Which cut, how long and what an edit does to it is as for a dissolve: see [transitions](effects-keyframes-transitions.md).

## Generators

A generator draws from nothing: sparks, light, a moving background. It takes no `picture`, and none of `reach`, `soft` and `past_edge`; `time` and `seed` as a filter does. What it returns lies over what it is put on, by its alpha.

- On a layer, `uv` runs over the layer's box, and it can draw anywhere on the canvas. `time` counts from the moment the layer appears, so moving the layer's `start` moves all of it.
- On a clip, `time` is the source's own.
- **A layer of its own** (contract 0.63.0): `add_vector` with `effect`, and `params` if you like, but no `svg` or `path`, makes an empty layer as large as the canvas for it. It is stored as an `add_vector` with an empty drawing and an `add_effect` whose `id` is the layer's, so two bursts of one effect differ. Start, length, keys, groups, hide and undo are those of any layer. With `path` or `svg` the effect goes on that shape, and can be a filter too.

```jsonc
{ "op": "add_vector", "id": "burst", "effect": "sparks", "start": 6, "duration": 2, "params": { "at": { "x": 0.4, "y": 0.5 } } }
{ "op": "set_layer", "layer": "burst", "blend": "add" }                                   // light adds up
{ "op": "set_layer", "layer": "burst", "start": "13/2" }                                  // half a second later
{ "op": "update_effect", "layer": "burst", "id": "burst", "params": { "color": "#3a7bff" } }   // and blue
```

- **Smooth lines and edges** (contract 0.102.0): with `"samples": 4` in the manifest the function is asked at four places of each pixel, the same in every frame, and the mean is drawn. For thin lines, rings, grids and hard edges, which are jagged without; what is soft by itself gains nothing. All four count as work, and a heavy effect takes up to four times as long. Drafts, and a preview below full quality, ask at one place. The file has no `var<private>` then: one sample would find in it what another left. What of a sample is no number counts as 0, and the other samples stay.
- **Guard a division whose divisor can be 0,** with `max` or `select`. What is no valid number is clear, but a Mac takes 0 divided by 0 for 1 and may draw that place white.
- **Work everything out from `time` and `seed`.** A frame is drawn by itself, in any order: nothing is kept from the frame before. Where a spark is follows from its number, the seed and the time.

`effect_read` with `sparks` returns one to learn from.

## Built in

| | |
| --- | --- |
| `blur` | A Gaussian, drawn by the engine itself. |
| `colour_adjust` | `exposure` in stops, `temperature` (-3 to 3; 0.4 warms an ordinary shot, one that looks blue needs 1 to 1.5) and `tint` (-1 to 1) for white balance, `contrast` and `saturation` as multiples. At its defaults it changes nothing. For skin that is too red, take `tint` a little below 0, `temperature` too if it is also orange, then `saturation` a little below 1. |
| `glow` | Light round words and graphics, or from the bright parts of footage. `radius`, `strength`, `tint`, and `threshold`: 0 lets all of it glow, about 0.6 only highlights. |
| `soft_shadow` | A shadow behind words and graphics, and behind a clip that is smaller than the frame. `radius`, `offset` with `x` and `y`, `opacity` and `color`; in white, with no offset, a light edge round dark words. |
| `green_screen` | Makes a green or blue screen see-through. `key` is the screen's colour beside the subject, taken from a frame; `tolerance` and `softness` say how much goes and how gradually; `spill` takes the screen's light off the subject. `shade` keeps what is much duller than the screen, such as dark metal and glass that mirror it: at 0.6, what is under about 60% as green as the key. Use the lowest that works: parts of the screen that lie in shadow come back too, and soft edges get harder. It is for a clear green or blue; what mirrors the screen as brightly as it is, such as chrome, can't be told from it. With `view` at `matte`, what stays is white. |
| `sparks` | A generator: one burst from the point `at`, in fractions of the picture, when its layer begins. `color`, `count`, `speed`, `direction` and `spread`, `gravity`, `life`, `thickness`, and `heat`, how white they are at first: at 0 they have their own colour throughout. `ground` is how far down the picture a floor lies that they bounce on, twice and lower each time, or slide along when `gravity` is 0 or less. It is never higher than `at`. |
| `grade` | One look for a film: a colour each for `shadows`, `midtones` and `highlights`, where grey changes nothing, and a level each. On a group it is over everything in it. |
| `block_wipe` | A transition: the next picture opens through a grid of blocks. `blocks` across the frame, `direction` (`right`, `left`, `down`, `up`, `outward`), `scatter` for how far from in order, and `overlap` for how long each takes. |

All but `blur` are effect files like any other: `effect_read` returns one, to learn from or to copy under another name. They need no `effect_create`; the first use copies that exact version into the project, and later engines keep drawing it. They are always allowed. Where a project has an effect of its own by one of these names, the name means that one.

## Seeing it

`effect_test` writes one PNG: before and after at the defaults, across time, and each parameter low, at its default and high. It uses a test picture with a smooth sky, skin, deep shadow, strong colours and fine lines, or with `clip` that clip's own picture at five moments, or with `layer` a text or vector layer drawn alone. See-through parts lie on grey squares.

| In the reply | |
| --- | --- |
| `cells` | For every picture: `mean_change` in levels of 255, `blank`, `invalid_pixels`, `clipped_pixels` and, only when there are some, `endless_pixels`, `cut_pixels`, those drawn past the file's `reach`, and `misread_pixels`, those that need what lies past it. |
| `ms_per_1080p_frame` | The time the card takes to draw it once at 1920 × 1080, without upload and readback. |
| `order_independent` | Pictures drawn again in the opposite order were the same, bit for bit. |
| `warnings` | What to look at first: values that are not numbers, a blank picture, a parameter that changes nothing. Empty when nothing stood out. |

## What it costs

- The time goes with the pixels an effect is drawn on and the samples it takes for each. On layers, `reach` decides the first.
- A layer that stands still is drawn once. While its shapes, its effects and their values stay as they are, the finished layer is laid over each new frame of video, faded or not. A clean render does the same, starting from nothing. An effect that lists `time` is different in every frame, and so is a layer that moves.
- Effects in a stack share two textures, and so do the layers of a frame, so more of them take more time and hardly more memory. Finished layers are kept up to 128 MB, which is seven that fill a 1080p canvas or one at 4K; past that, one that stands still is drawn again.

## In a project

- The file is stored in the project under the SHA-256 of its text, with line endings made `\n`. An effect on a clip or layer holds that hash and the value of every parameter, so a project draws the same with any later version of the file around. `effect_create` is not an edit; `add_effect` and `update_effect` are.
- Storing a version drops older ones of the same name that no revision ever used. A project holds at most 256.
- Effects apply in the order of the stack, blurs included. On a clip they draw on the picture at its framed size; then comes the clip's mask, then its transform.
- `effect_list` shows the built-in ones, the `.wgsl` files in the workspace's `effects` folder (`library`) and those in the project, with who uses them. `effect_read` returns a file's text. To use a library file, give its path to `effect_create`.
- The frame cache takes in the file's hash, its values, and the time and seed when it reads them. A moved clip still finds its frames.
- `project_export` carries the files along. An engine older than 0.39.0 answers `newer_format` for a project that uses one, one older than 0.42.0 for an effect on a layer, one older than 0.47.0 for a transition other than `dissolve`, and one older than 0.102.0 for a file with `samples`, when it has to draw it: Tomada 0.9.10 is the last that opens and edits such a project but draws no frame with the effect.
- Tomada 0.2.0 does not know `reach`, `soft` and `past_edge`. It opens a project whose clips or layers use a file with one of them, `glow`, `soft_shadow` and the newer `colour_adjust` among them, but answers `invalid_effect` when it draws it. The file is sound: a newer Tomada draws it.

## Safety

- **Nothing endless is stored.** Every loop's bound is worked out from the checked code, not from its text, and checked again when a project is opened somewhere else.
- **And none runs on.** Every loop also counts down a budget as it runs, twice what the check allows it, and stops when that is spent. Only a loop that ends at a glance goes without: a whole number from a constant to a constant by a constant step, which nothing else in the code can change. An effect that passed never gets near it. Should one get past the check, its pixels are magenta. The render's `warnings` name the effect, each time, and such a frame is not kept in the cache; `effect_test` counts them as `endless_pixels`. (On a card whose fragment shaders cannot write to a buffer, only `effect_test` says so.)
- **A text is read apart first.** A few words can make the reader of WGSL ask for more memory than there is. The engine's program starts itself as a short-lived helper to read each new text, with 256 MB, 10 seconds and a small stack. What ends the helper is refused as `invalid_effect`, with which of the three it was, and is not tried again until the engine starts anew. That goes also for the files of the library that `effect_list` looks at. A program that uses the engine as a Rust library reads texts itself, unless it calls `effects::apart::check_with`.
- **A time limit.** In each frame an effect file may take 5 seconds on a graphics card. On a processor that draws in its place it may take 60, and up to five times that on a slow one, which is measured with a blur before the first one is drawn. Compiling it may take 60 as well, and up to five times that on a slow processor. Several files in one frame may take six times as much as one together, and at most 10 minutes. Only its own time counts: the clips, layers and 3D scenes of the frame are done before it begins. What the computer sleeps meanwhile does not count. Tomada's own effects have no such limit, for they are known to end. When all the other work of a frame with effect files takes more than 10 minutes, it is given up with the error `render`, and no effect is switched off for it. The frame is drawn on a thread of its own; past an effect's limit the call fails with `effect_failed`, the engine starts a new renderer for the next one, and the project and every other frame are as they were.
- **Not twice.** An effect that ran out of time, or was being drawn when the card stopped (`gpu_lost`), is not drawn again until `effect_test` has drawn it or the engine starts anew. The others in that frame go on. Where it is not known what the card stopped at, all effects of the frame are left out so, Tomada's own too.
- **Projects from another computer**, someone else's or your own. An effect file runs only on a computer where it was made with `effect_create` or allowed by the person, in the app or through `effect_allow`. Until then a render that needs it fails with `effect_not_allowed`, also when the frame is in the cache; the project can be read and edited, and the effect bypassed. What is allowed is kept by hash in `allowed-effects.txt` in the per-user Tomada folder, not in the project.
  `effect_create` with the same text as such a file in the project is refused the same way.
  This stops code nobody has looked at from running unasked. It does not stop an agent that writes a slightly different copy, or creates the text in another project: that counts as made here. What either can do is small: an effect file reads the picture it is given, cannot read files or use the network, and is held to the limits above.
- An effect file reads the picture it is given and nothing else: no files, no network, no other clip.

A graphics driver that crashes the process it runs in still ends the engine. The project file is safe, as it is after any crash.
