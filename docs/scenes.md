# 3D scenes

**Contract 0.68.0.** A 3D scene is a layer: a camera, light, a ground, and things that stand on it. Where there is nothing it is clear, so it lies between footage and titles like any other layer, and has their times, groups, keys, effects and undo.

```json
[
  { "op": "set_scene", "layer": "product", "scene": {
      "camera": { "eye": [0.8, 1.6, 5], "at": [0, 0.5, 0], "fov": 30 },
      "ground": { "kind": "shadow" },
      "parts": { "cup": { "model": "<hash of cup.glb>", "color": "#f3efe6" } } } },
  { "op": "set_layer", "layer": "product", "start": 1, "duration": 4 },
  { "op": "set_keyframes", "layer": "product", "property": "scene", "param": "cup.turn",
    "keys": [{ "at": 0, "value": [0, 0, 0] }, { "at": 4, "value": [0, 180, 0], "ease": "smooth" }] }
]
```

`set_scene` is laid over what the scene is now: what it does not name stays, and `null` takes a part or a value away. `{ "parts": { "cup": { "color": "#1d4ed8" } } }` makes the cup blue. The keys of a part that is taken away go with it. One undo brings back both. `index` beside `layer` is the scene's place in the paint order, from 0, the lowest; a new scene without it is on top.

## What a scene holds

Lengths are in units of the scene's own: y is up, z comes towards the viewer. Models and shapes stand on the ground, y = 0, with their middle at `at`.

| | |
| --- | --- |
| `camera` | `eye` and `at`, points; left out, everything is in view. `fov`, 1 to 120 degrees from top to bottom, 30 by default. `blur`, how wide the lens is open: 0 keeps all sharp, 0.02 is a soft background for things about 1 high. `at` is what is sharp. `roll` (contract 0.85.0), degrees the picture is turned to the right: see [straight down](#straight-down-and-over-the-top). |
| `light` | A photo studio: `strength` (1), `color`, and `turn`, degrees it is turned round the scene. A large light up on the left casts the shadows. |
| `ground` | `kind`: `none`, `shadow` (the shadow alone, on what is below the layer) or `table`, a round slab that glows and mirrors a little, with `size`, from its middle to its edge, and `color`. |
| `parts` | Up to 64, each by a name of its own. [One part can be at thousands of places](#one-part-at-many-places). |

A part is exactly one of these:

| | |
| --- | --- |
| `model` | The hash of a `.glb` from `asset_import` with `kind` `model`. Its longest side is made 1. |
| `word`, `font` | Up to 64 characters, one em being 1, `depth` deep. The font by name, as in `add_text`, or by hash. It has to have every character: an edit that sets a word it can't write is refused and names them. |
| `outline` | SVG path data, `depth` deep. A hole goes round the other way than what it is in, as always in SVG. Its longest side is made 1. |
| `profile` | 2 to 256 points `[radius, height]`, turned round the upright axis: a cup, a vase, a lamp. |
| `shape`, `size` | `box`, `ball` or `cylinder`, so wide, high and deep. |

And each has `at`, `turn` (degrees: tipped about the axis to the right, turned about the upright one, rolled about the one to the viewer), `scale`, `color`, `metal`, `rough` and `coat` from 0 to 1, `glow` from 0 to 10, and [`opacity`](#what-is-clear) above 0 and up to 1. `round` is the radius of the edges, `corner` that of a box's four upright ones. `picture`, the hash of an imported PNG, lies over the part's `color`, which shows where the picture is clear, or with [`clear`](#what-is-clear) what lies behind; with `glow` it is a screen, shown as it is. [`video`](#a-video-on-a-surface) goes there instead.

- **On a box, word or outline** it covers the front and the back.
- **On one side of a box** (contract 0.99.0): `side` is `front`, `back`, `left`, `right`, `top` or `bottom`, as the box stands before it is turned, left and right being the viewer's. The picture or video is on that side alone, and the others have the part's colour. It is upright seen from outside, and goes as far as the middle of a round edge: a large `round` or `corner` takes a little off its borders. On `top` its lower edge is the one near the viewer, so a page that lies on a table is `{ "shape": "box", "size": [0.7, 0.01, 1], "picture": "<hash>", "side": "top" }`.
- **On a ball, cylinder or profile** it covers the front half of the outside, as seen from the front: as wide as the part at its widest and as high as all of it. So a PNG of the part's own proportions isn't stretched, and a logo needs clear room round it. Nothing of it is inside a cup, on a lid or at the back.
- **`wrap`: true** takes it all the way round one of these, with its middle in front and its ends meeting at the back. A label that isn't stretched is 3.14 times the part's width wide, and as high as its side.

**`turn` is `[tip, turn, roll]`, and the last is done first:** the part is rolled as it faces the viewer, then tipped forwards or back, and then turned about the upright axis. All of it goes round `at`, where the part stands: the middle of its lower side. A page that lies flat, with its front up and its top away from the viewer:

```json
{ "shape": "box", "size": [1, 1.4, 0.02], "at": [0, 0.01, 0], "turn": [-90, 0, 0] }
```

With `[-90, 0, 30]` it still lies flat and is turned by 30 degrees on the table, to the left as seen from above. A word that lies on it has the same `turn`. With keys each of the three numbers goes its own way from key to key, so turn a lying page with one of them only.

A `color` on a model stands for all of the model's own colours and is multiplied with its picture.

**Single materials of a model** (contract 0.74.0) are changed by their names: `asset_import` answers with `materials`, the names the file has.

```json
{ "op": "set_scene", "layer": "product", "scene": { "parts": { "cup": {
    "materials": { "Porcelain": { "color": "#1d4ed8", "rough": 0.2 } } } } } }
```

Each takes `color`, `metal`, `rough` and `glow`, and goes before what the part says of itself. A material without a name is `material-0`, `material-1` and so on, by its place in the file; `none` is what has no material. An unknown name is refused, with those there are. They take no keys.

## One part at many places

**Contract 0.89.0.** `copies` draws a part at many places instead of one: a wall of pictures, a wheel of thousands, a crowd of dots. The graphics card keeps the part once and is told the places, so 4,000 copies are one thing to draw, not 4,000. The part's own `at`, `turn`, `scale` and their keys move all of them together. Exactly one of these says where they are:

| | |
| --- | --- |
| `grid` | `count` `[to the right, up, to the back]` and `step` `[x, y, z]`, from the middle of one to the middle of the next. The lowest row stands at the part's `at`. The first is at the top left, the next to its right, then the next row below. |
| `ring` | `count` copies round an axis through `at`, `radius` away from it. `axis` `y`, a carousel (the default), `x`, a wheel that rolls towards the viewer, or `z`, a clock. `along` beside each other along the axis at each place, `step` apart: a wheel of rows. `arc`, 360 by default: less goes only so far round, with its middle in front. `face`: `out` (the default), `in`, or `same`, all as the part is. Round `z` it is their top that points out or in. |
| `places` | A list of up to 5,000, each with `at` and, as needed, `turn`, `scale`, `color` and `cell`. |

`colors`, up to 256, are taken in turn, one for each copy. A place's own `color` goes before them, and both before the part's.

```json
{ "op": "set_scene", "layer": "wheel", "scene": {
    "camera": { "eye": [0.6, 0.8, 8.2], "at": [0, 0, 0], "fov": 38 },
    "parts": { "wheel": {
      "shape": "box", "size": [0.09, 0.44, 0.002], "round": 0,
      "picture": "<hash of sheet.png>", "sheet": { "columns": 60, "rows": 65 },
      "copies": { "ring": { "axis": "x", "count": 39, "along": 100, "radius": 3, "step": 0.1 } } } } } }
```

These are 3,900 pictures. Keys on `wheel.turn` from `[0, 0, 0]` to `[360, 0, 0]` turn the wheel once.

**A picture of its own for each.** `sheet` says that the part's `picture` or `video` is many small ones of the same size, `columns` beside each other and `rows` below each other. Copy after copy shows the next one, counted from 0 at the top left, to the right and then down, and from the first again when they are used up.

- **`cell`** is how many cells all copies have gone on, and takes keys: `wheel.cell` from 0 to 30 in one second goes on 30 times. Its whole part counts, so let its keys go evenly.
- **`frames`** is how many cells one after the other belong to one copy, for pictures that move: with 12 the first copy shows cells 0 to 11 over and over, the second 12 to 23.
- Without `copies` one part goes through the cells, as a flip book does.
- With a video as the sheet every copy plays its own part of it: one file of 8 by 8 small films is a wall of 64 screens, and counts as one video.
- Nothing of a neighbour shows at a cell's edge.
- A picture that is a sheet is used at up to 8192 pixels a side, other pictures at up to 4096, a video at up to 2048. Cells are laid a few pixels apart for that, so a sheet takes a little more than its own pixels; one that is nearly 8192 pixels wide and has cells of an uneven size may shimmer from afar. Make it as fine as it is seen: 3,900 pictures of 64 by 36 are 9 million pixels.

A scene holds 20,000 copies, those of all its parts together, and draws 4,000,000 triangles, each as often as it has copies. Against the 1,000,000 of the scene a part counts once. For small flat pictures take a `box` with `round` 0.

## Keys

`property` is `scene`, and `param` names the thing and its value: `camera.eye`, `camera.at`, `camera.fov`, `camera.blur`, `camera.roll`, `light.strength`, `light.turn`, `light.color`, `ground.color`, and of a part `at`, `turn`, `scale`, `color`, `metal`, `rough`, `coat`, `glow` and, with a `sheet`, `cell`. Points and turns are three numbers, `[x, y, z]`. Times and easings are those of every key, [moments](moments.md) too.

The layer's own keys of position, scale, rotation and opacity move the finished picture on the canvas. It is drawn at the size it then has, so it stays sharp. [`set_shutter`](effects-keyframes-transitions.md#motion-blur) on the layer blurs what moves in the scene; what the layer's own keys move is not blurred with it.

## Straight down, and over the top

The world's up is up in the picture, and a camera that looks straight down has none. So within about 8 degrees of there the picture is carried along the camera's way, and doesn't jump. While the camera stands still, so does the picture.

- **From a slant to straight above,** the picture stays as it was on the way: what was far is at the top. Down again on the same side, it is level all the way. Down on another side, it turns level on the way there, by about 40 degrees from straight above at the latest, or where the camera stops before.
- **Over the top** and down on the far side the picture is upside down, as from a crane that goes over backwards. To come down the right way up, turn it on the way: keys of `camera.roll` from 0 to 180, over as long as you like. An edit that leaves a camera upside down says so in its notes, and from when on. A camera that goes past the middle by more than about 1.5 degrees turns level by itself on its way down.
- **Round above** the scene the picture turns with the camera, and less the nearer the camera is to the middle.
- **A camera that looks straight down all the time** has the scene's front, z, at the top. With `roll` 180 it is at the bottom, as after a move from the front. For a street seen from above, turn it with `roll` until the street lies as you want it.
- After a cut to quite another view, by a key with `hold`, the picture is level again.

A camera that never comes that near is held level, as ever. How it is held comes from the keys of `camera.eye` and `camera.at` and the time alone, so a frame is the same alone and in a range.

## Effects in the same space

An effect file of yours can see through this camera, for rain, dust or an endless floor round the parts: it lists `camera` in its `inputs`, and `follow` names the scene. See [the camera of a 3D scene](effect-files.md#the-camera-of-a-3d-scene).

## What is clear

Contract 0.105.0. With `"clear": true` on a part, what lies behind it shows where the part is clear: letters on a window, a sign with a soft edge, a leaf cut out of a picture.

```json
{ "op": "set_scene", "layer": "shop", "scene": { "parts": {
  "sign": { "shape": "box", "size": [1.6, 0.6, 0.01], "round": 0, "picture": "<hash>", "clear": true, "at": [0, 1, 0] } } } }
```

- **Of a part with a `picture` or `video`** only that is there, as clear as it is. Sides that have none of it aren't drawn, and the edit says so: a box with a `side`, the back of a ball without `wrap`, the lids of a cylinder.
- **Glass** takes no picture: `opacity` under 1 makes any part see-through all over, on every side, such as `{ "shape": "box", "color": "#7dd3fc", "opacity": 0.3, "coat": 1 }`. It multiplies what a picture or model with `clear` has, and takes no keys. **A label on glass** is a second part: a flat clear box just in front.
- **Of a model** each material is as its file says: solid, half clear (`BLEND`) or cut out (`MASK`). `asset_import` names those that aren't solid in `clear_materials`, and an edit says so when they are drawn as solid as the rest.
- **Parts behind each other** come out right in any order, and shadows and mirror images are as clear as the part.
- **It has 32 steps,** with a fine grain between them. **A draft has 8 and no grain:** a pane of 30 % is there to 25 % in it, and soft edges show bands. The film and a `render_png` have it right.
- **Not shown:** light bent or coloured on its way through.

## Texts and drawings at a place in the scene

**Contract 0.100.0.** A text, a drawing or a group of them holds on to a point of a scene, and goes with its camera. It is worked out for every frame, so a new camera move takes it along:

```json
{ "op": "set_layer", "layer": "price", "follow": { "scene": "ad", "at": [0.4, 1.2, 0] } }
```

| | |
| --- | --- |
| `scene` | A layer made with `set_scene`, there before this in the same edit or an earlier one. |
| `at` | The point `[x, y, z]`. The layer's anchor is on it, which `set_layer` sets: its middle by default, and of a group that of the canvas. |
| `unit` | How many canvas pixels of the layer are 1 in the scene. Left out, it is worked out so that the layer has its own size when it first shows, and is stored. |
| `turn` | **Contract 0.999.0.** It lies in the scene, turned `[x, y, z]` degrees as a part's `turn`. `[-90, 0, 0]` is flat, as on a table. Left out, it is a sign that always faces the viewer. |

`set_group` takes the same for a group as one. `null` lets go, and the layer is back where it was. Something that follows a clip has to lose the position keys measured for that first. It is the `follow` that also takes [a point of a clip](moving-graphics.md): one of the two at a time.

- **Without `turn` it faces the viewer always,** level in the picture, and is as sharp as any layer at every size.
- **Its own keys work on top,** in its own pixels: `position` moves it from its place, as far as it is from the layer's `x` and `y`, which do not count otherwise. `scale` and `rotation` go about the anchor. The groups round it move what comes of that, and keys on the scene's layer take it along.
- **Effects of a layer** grow with it. Those of a group work on the finished picture of the group, as ever.
- **`set_shutter`** on it blurs what the camera's way makes of it too.
- **It is drawn over the scene,** or wherever it is in the order of the layers. A part that is nearer to the camera does not hide it. What has to go behind something is a `word` or `outline` part of the scene.
- **Behind the camera** nothing of it is drawn.
- **A hidden scene** goes on lending its camera. To hide both, put them in a group. Before the scene begins and after it ends the camera stands as at its first or last moment.
- **A scene that something holds on to** can't be removed alone: let go first, or remove both in one edit.
- A group that holds on has only texts and drawings in it, and nothing in it holds on by itself.

**With `turn` it is a sheet that lies there,** seen in perspective as a part would be:

```json
{ "op": "set_layer", "layer": "terms", "follow": { "scene": "ad", "at": [0, 0.01, 0.4], "turn": [-90, 0, 0] } }
```

- Its own keys and all its effects, such as a shadow or glow, are on the sheet and lie with it. A group is one sheet with all its layers on it, and its effects are done to the finished picture. Nothing else can lie between its layers in the order of the film.
- **Seen from behind** it is mirrored, as print on glass. Exactly from its edge it is nothing. What reaches past the camera ends there.
- **It has no light on it:** it keeps its colour, where a `word` part next to it is lit and in shadow. It throws no shadow either.
- **Small print at a very flat angle can't be read,** as on a real table: a line 5 pixels high in the picture is one, however sharp it is. Turn the camera up, or make it larger.
- It stays calm as the camera goes: far and flat parts are the mean of all that a pixel covers there.

`layer_inspect` with `frame` says in `pose.held` where the point is on the canvas and how large that makes the layer. `at` is `null` behind the camera.

## A video on a surface

**Contract 0.74.0.** A film on a phone, a screen or a poster: a part made here takes a `video` where it would take a `picture`.

```json
{ "op": "set_scene", "layer": "ad", "scene": { "parts": { "screen": {
    "shape": "box", "size": [0.9, 1.6, 0.03], "corner": 0.08, "glow": 1,
    "video": { "media": "<hash of film.mp4>", "from": 12, "start": "3/2", "speed": "1/2", "end": "hold" } } } } }
```

| | |
| --- | --- |
| `media` | A video from `media_import`. It stays the file it is, as a clip's does: `project_export` copies it along, and when it is missing that is said by its name. |
| `from` | The second of the file it begins with. 0 by default. |
| `start` | When it begins, in seconds after the layer appears. Until then its first frame stands still. 0 by default. |
| `speed` | From 1/100 to 100 times as fast. 1 by default. |
| `end` | `hold`, its last frame stays, or `loop`, from `from` on again. |

Times and the speed are whole numbers or fractions, such as `"3/2"`. With `glow` 1 the video is a lit screen, shown as it is; without, a printed picture in the light of the scene. It keeps its shape and fills the front, so what is over at its sides is cut off. On a ball, cylinder or profile it lies where a picture does, with `wrap` too.

`layer_inspect` says of each such part at which second its file is over (`video_end`, counted as `from` is) and when it stands still for good (`video_stops`, seconds after the layer appears). Of a model it lists the `materials` with the file's own values.

- **Its sound** is not heard. Put the file's `audio` stream on the timeline as a clip, with the same start.
- **For a screen of a model,** lay a thin box on it: a model has its own pictures.
- **At most 16 in a scene.** Each is read by a program of its own, which takes 60 to 180 MB of memory. Up to 4 may be of any size, and each is used at up to 2048 pixels a side. More than 4 may have 33 million pixels a frame together in their files, as many as four in 4K or 16 in 1080p, and share 19 million pixels as they are used: from the tenth on 1080p is used at half its width and height, and 720p always at its own. A sheet, or one with transparency, keeps its size.
- **A wall of more screens** is one video with the small films beside each other, as a [`sheet`](#one-part-at-many-places) on copies of one part. It counts as one: `ffmpeg` with `xstack` or `tile` makes it.
- One with transparency shows the part's `color` where it is clear, or with [`clear`](#what-is-clear) what lies behind.
- Not yet: other speeds on the way, backwards, keys on these values, and a `start` that hangs on a moment.
- Which frame of the file shows is worked out from the project and the frame's time, as for a clip. In a preview that can't keep up frames are left out.
- `replace_media` changes clips. If a scene shows the old file too, the notes name it: `set_scene` with the new `media`.

## How it is drawn

A frame is the mean of 32 simple looks at the scene. Each is taken from another point of the lens and the pixel, with another part of the key light and another part of the sky. A look follows four lines to its part of each, so the shadows of all looks run into each other. So shadows are soft, corners are darker where less light comes, edges are smooth, and nothing is noisy. It isn't path tracing: things mirror the studio and the table, not each other, and light goes straight through what is [clear](#what-is-clear). [Drafts](reference.md#a-smaller-quicker-draft), and a preview below full quality while it plays or is scrubbed, have fewer looks and quicker shadows, in which you can see faint edges.

- **Always the same.** Which looks are taken depends on their number alone, and what is seen on the project and the frame's time. A frame is the same in any order, alone, in a range, and after a restart. As with every other frame, that holds for the same graphics card and driver, but for the 1 of 255 that a pixel can be off [in 4K](reference.md#rendering-profile).
- **Preview and export are one picture.** While playing at full quality, frames are left out when the card can't keep up, as with other heavy frames; none is drawn with fewer looks.
- **Each look is a piece of work of its own** for the graphics card, so other programs get their turn in between.
- A scene that stands still is drawn once.
- **Pictures and triangles stay on the graphics card** from frame to frame, also when a frame shows several scenes: up to 1.5 GB of what the last frames used, and 256 MB of what was used before. The editor's preview keeps more on a card with memory of its own: up to 1 GB, for what was used before and for the film's other scenes, which it makes ready while it rests. On a card that has once had too little memory it is 256 MB in all, until Tomada is started again; where the scenes made ready were too much, only making them ready ends.

**Speed.** With `TOMADA_TIMING=1` the engine says how long one look takes, as `card: one look at a 3D scene`; a frame takes 32 of them. It hasn't been measured on a graphics card yet. Without one, a look at 1080p takes between a tenth and a third of a second with Mesa's software renderer on Linux. With the one of Windows, on four processor cores, it takes about a quarter of a second, and two thirds with a table: 8 and 21 seconds a frame. Another program that draws at the same time can double that.

## Models

A `.glb` of glTF 2.0: triangles with their materials' colour, metal, roughness, bumps and glow, and PNG or JPEG pictures inside the file. The model is stored in the project, so it goes where the project goes.

- At most 16 MB a file. How much a scene takes of all its models: [below](#how-much-a-scene-holds).
- One model in several places is read and kept once.
- Refused: compressed geometry (Draco, meshopt), KTX2 pictures, sparse accessors.
- Not shown: animation, skins and morphs, lights and cameras in the file, glass that is only said to let light through (`KHR_materials_transmission`). Clear materials are shown solid without [`clear`](#what-is-clear).

**A file from somewhere else** can only be refused. Every place in it is checked before it is read, what it asks for is counted before room is made, nothing in it is run, and links to other files or the web aren't followed.

## How much a scene holds

| | For all parts of a scene together |
| --- | --- |
| Triangles | 1,000,000, and 3,000,000 corners of models, in 1,000 pieces. With copies 4,000,000 are drawn, each as often as it has copies. |
| Pictures | 80 million pixels, as large as they are used. In the files of the pictures you lay on parts 400 million, and as many in those of models. A picture in a model may have 8192 pixels a side and is used at up to 2048, a `picture` of your own at up to 4096, a sheet at up to 8192. |
| Copies | 20,000. |

**What is made here is as fine as it is seen.** Balls, cylinders, profiles, words, outlines and round edges have as many triangles as their largest size in the film asks for: nothing lies more than a sixth of a pixel off. A ball half as high as the picture has about 20,000, one of 10 pixels about 300. It is worked out from the size of the film, the camera, and the keys of the camera, the part and the layer, once for all of the layer's time, so nothing changes on the way. Models keep their triangles.

**Pictures are as large as they are seen,** those of models too: one is halved, once or more, while a pixel of the film still has at least one and a half of its own where the picture is seen nearest. So 41 photographs of 1800 by 1200 on one wall take about a tenth of the room, and one that a camera flies close to keeps its size, all the time the layer is there. On a box without `side`, a word or an outline whose sides are seen it keeps up to eight pixels for one of the film, as those show its edge drawn out, for as long as all pictures have room so.

**When it is full** a scene is drawn all the same, if its shapes can be made coarser: round things are a little less round then, and the largest pictures a little softer. The reply to the edit says so, and what to do. From half of anything on it says how much is used. `layer_inspect` has all of it in `scene_use`: what is used, and what is left. Only what doesn't fit as coarse as it can be is refused, and the parts with the most triangles are named.

## Not yet

A text or drawing that goes behind a part, one that holds on to a part that moves, animation inside models, lights of your own, light that glass bends, and one part held by another. Render people, liquids and full realism in a 3D program such as Blender, and import the clip.

An engine before 0.68.0 answers `newer_format` to a project that has a scene, and one before 0.74.0 to one with a video in it or one that changes single materials, and one before 0.85.0 to one with a `roll`, and one before 0.89.0 to one with copies or a sheet, and one before 0.99.0 to one with a picture on a named `side`, and one before 0.105.0 to one with a part that is `clear` or has an `opacity` (Tomada 0.9.11 is the last that can't open it). A scene that is larger than an engine before 0.94.0 has room for, with more than 4 videos or 1,000,000 triangles as they were counted then, says so in the project (`large`, which Tomada sets itself), and is refused by those in the same way. So does one whose pictures an engine before 0.96.0 has no room for, as it used them larger than they are seen (`more_pictures`). And one before 0.100.0 to one with a layer or group that holds on to a point of a scene. And one before 0.999.0 to one in which such a layer or group has a `turn`. That goes for a project that once had one, too, as its history still has it. One that has none is stored as before.
