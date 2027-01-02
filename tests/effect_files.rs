//! Effects as files: WGSL with a manifest, stored in the project by hash and
//! put on clips like the engine's own blur. Needs ffmpeg and a graphics
//! adapter.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::render::GpuFault;
use tomada::{CacheConfig, Code, Effect, Op, ParamValue, Rgb, Stream, Time, Workspace};

const P: &str = "looks.toma";
const W: usize = 128;
const H: usize = 72;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-looks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (source, file) in [
            ("testsrc2=size=128x72:rate=30:duration=3", "busy.mkv"),
            ("color=0x2060c0:size=128x72:rate=30:duration=3", "flat.mkv"),
        ] {
            let status = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-nostdin",
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    source,
                    "-vf",
                    "format=rgb24",
                    "-c:v",
                    "ffv1",
                ])
                .arg(dir.join(file))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }

    /// A workspace of the person who made the effects here.
    fn workspace(&self) -> Workspace {
        self.on("home")
    }

    /// A workspace of another computer, by where it keeps what it allows.
    fn on(&self, home: &str) -> Workspace {
        let mut ws = Workspace::with_cache(
            &self.0,
            CacheConfig {
                dir: Some(self.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap();
        ws.keep_allowed_effects_in(self.0.join(home));
        ws
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(name: &str, version: &str, inputs: &str, params: &str, code: &str) -> String {
    format!(
        "/* tomada effect\n{{ \"name\": \"{name}\", \"version\": \"{version}\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\",\n  \"kind\": \"filter\", \"inputs\": [{inputs}], \"params\": [{params}] }}\n*/\n{code}"
    )
}

const AMOUNT: &str = r#"{ "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.25 }"#;
const TINT: &str = r##"{ "name": "tint", "type": "color", "label": "Tint", "default": "#ff8000" }"##;

/// Mixes the picture towards a colour, in sRGB values as they are.
fn tint(version: &str) -> String {
    file(
        "wash",
        version,
        "\"picture\"",
        &format!("{AMOUNT}, {TINT}"),
        "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    return vec4f(mix(c.rgb, params.tint, params.amount), c.a);\n}\n",
    )
}

fn ops(list: Value) -> Vec<Op> {
    serde_json::from_value(list).unwrap()
}

fn add_clip(id: &str, media: &str, track: u32, start: Time) -> Op {
    Op::AddClip {
        id: Some(id.into()),
        media: media.into(),
        stream: Stream::Video,
        track: Some(track),
        start,
        source_in: Time::ZERO,
        duration: Time::int(2),
        gains: vec![],
        resampler: None,
        framing: None, still: false, clear: false, sound: None, link: None }
}

/// A project with the busy picture as clip `v`. Returns the revision and the hash of the media.
fn project(ws: &mut Workspace) -> (i64, String) {
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let busy = ws.media_import(P, "busy.mkv").unwrap().hash;
    (ws.edit_apply(P, 0, &[add_clip("v", &busy, 0, Time::ZERO)], None, None).unwrap().revision, busy)
}

fn edit(ws: &mut Workspace, list: Value) -> i64 {
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &ops(list), None, None).unwrap().revision
}

fn refused(ws: &mut Workspace, list: Value) -> tomada::Error {
    let head = ws.project_status(P, None).unwrap().revision;
    let e = ws
        .edit_apply(P, head, &ops(list.clone()), None, None)
        .err()
        .unwrap_or_else(|| panic!("taken: {list}"));
    assert_eq!(ws.project_status(P, None).unwrap().revision, head, "a refusal changes nothing");
    e
}

fn frame(ws: &mut Workspace, revision: i64, k: i64) -> Vec<u8> {
    let (_, rgb) = ws.render_frame_pixels(P, Some(revision), k).unwrap();
    assert!(
        rgb == ws.render_frame_pixels_clean(P, Some(revision), k).unwrap().1,
        "the cached frame is the frame drawn from the project alone"
    );
    rgb
}

fn effect(ws: &mut Workspace) -> Effect {
    ws.project_status(P, None)
        .unwrap()
        .state
        .timeline
        .unwrap()
        .clips
        .iter()
        .find(|c| c.id == "v")
        .unwrap()
        .effects[0]
        .clone()
}

fn washed(plain: &[u8], color: [f64; 3], amount: f64) -> Vec<f64> {
    plain.iter().enumerate().map(|(i, v)| *v as f64 + (color[i % 3] - *v as f64) * amount).collect()
}

fn close(got: &[u8], want: &[f64], by: f64) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (*g as f64 - w).abs() <= by)
}

#[test]
fn an_effect_file_draws_what_it_says_with_its_values_and_its_keys() {
    let root = Root::new("draws");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    let plain = frame(&mut ws, made, 10);

    // A file that returns the picture changes no pixel.
    ws.effect_create(
        P,
        Some(&file("same", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n")),
        None,
    )
    .unwrap();
    let same = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "same", "id": "s" }]));
    assert!(frame(&mut ws, same, 10) == plain, "a picture sampled where it lies is the picture");
    edit(&mut ws, json!([{ "op": "remove_effect", "clip": "v", "id": "s" }]));

    let created = ws.effect_create(P, Some(&tint("1")), None).unwrap();
    assert!(
        !created.already && created.older_in_use.is_empty() && created.notes.is_empty() && created.work > 0,
        "{created:?}"
    );
    // The defaults, stored whole with the version.
    let defaults = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "id": "w" }]));
    let e = effect(&mut ws);
    assert_eq!((e.effect.as_str(), e.hash.as_ref(), e.radius), ("wash", Some(&created.hash), None));
    assert_eq!(
        (e.params["amount"].clone(), e.params["tint"].clone()),
        (ParamValue::Number(0.25), ParamValue::Color(Rgb([255.0, 128.0, 0.0])))
    );
    assert!(close(&frame(&mut ws, defaults, 10), &washed(&plain, [255.0, 128.0, 0.0], 0.25), 1.0));

    // One value given, the other kept. Undo and redo reach the same states.
    let before = ws.project_status(P, None).unwrap().state_hash;
    let stronger = edit(
        &mut ws,
        json!([{ "op": "update_effect", "clip": "v", "id": "w", "params": { "amount": 0.75 } }]),
    );
    let after = ws.project_status(P, None).unwrap().state_hash;
    assert!(close(&frame(&mut ws, stronger, 10), &washed(&plain, [255.0, 128.0, 0.0], 0.75), 1.0));
    let undone = ws.edit_undo(P, stronger).unwrap();
    assert_eq!(undone.state_hash, before);
    assert_eq!(ws.edit_redo(P, undone.revision).unwrap().state_hash, after);

    // Keys on a number and on a colour, each read at the frame's own time.
    let keyed = edit(
        &mut ws,
        json!([
            { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "tint", "at": 0, "value": "#000000" },
            { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "tint", "at": 1, "value": "#ffffff" },
            { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "amount", "at": 0, "value": 0 },
            { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "amount", "at": 1, "value": 1, "ease": "ease_in" }
        ]),
    );
    for k in [0, 7, 10, 21, 30, 45] {
        let (p, plain) = ((k as f64 / 30.0).min(1.0), frame(&mut ws, made, k));
        assert!(close(&frame(&mut ws, keyed, k), &washed(&plain, [255.0 * p; 3], p * p), 1.0), "frame {k}");
    }
    // Every frame of a range is the frame asked for alone, cached or not.
    let checked = ws.render_verify(P, Some(keyed), None, None).unwrap();
    assert!(checked.identical, "{checked:?}");
    let compared = ws.render_compare(P, stronger, keyed, None, None).unwrap();
    assert!(!compared.differing_frames.is_empty() && compared.unexpected_frames.is_empty(), "{compared:?}");
    let state = ws.project_status(P, None).unwrap().state_hash;
    assert_eq!(ws.project_replay(P).unwrap().state_hash, state);
    // Removing the effect takes its keys; undoing that brings both back.
    let removed = edit(&mut ws, json!([{ "op": "remove_effect", "clip": "v", "id": "w" }]));
    assert!(frame(&mut ws, removed, 10) == plain);
    assert_eq!(ws.edit_undo(P, removed).unwrap().state_hash, state);

    // The same keys on one param and on another are two pictures, and a comparison expects them to differ.
    let two = AMOUNT.replace("amount", "red") + ", " + &AMOUNT.replace("amount", "blue");
    ws.effect_create(
        P,
        Some(&file(
            "pair",
            "1",
            "\"picture\"",
            &two,
            "fn effect(uv: vec2f) -> vec4f { return vec4f(params.red, 0.0, params.blue, 1.0); }\n",
        )),
        None,
    )
    .unwrap();
    edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "pair", "id": "p" }]));
    let key = |param: &str| json!({ "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "p", "param": param, "at": 0, "value": 1 });
    let red = edit(&mut ws, json!([key("red")]));
    let blue = edit(
        &mut ws,
        json!([{ "op": "clear_keyframes", "clip": "v", "property": "effect", "effect": "p", "param": "red" }, key("blue")]),
    );
    let compared = ws.render_compare(P, red, blue, None, None).unwrap();
    assert!(!compared.differing_frames.is_empty() && compared.unexpected_frames.is_empty(), "{compared:?}");
    edit(&mut ws, json!([{ "op": "remove_effect", "clip": "v", "id": "p" }]));

    for (list, says) in [
        (json!([{ "op": "add_effect", "clip": "v", "effect": "nothing" }]), "effect_list"),
        (json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "radius": 3 }]), "belongs to blur"),
        (
            json!([{ "op": "add_effect", "clip": "v", "effect": "blur", "radius": 3, "params": { "amount": 1 } }]),
            "a blur takes a radius",
        ),
        (json!([{ "op": "add_effect", "clip": "v", "effect": "blur" }]), "needs a radius"),
        (
            json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "params": { "amount": 1.5 } }]),
            "from 0 to 1",
        ),
        (
            json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "params": { "amount": "#ffffff" } }]),
            "is a number",
        ),
        (
            json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "params": { "speed": 1 } }]),
            "has no param",
        ),
        (
            json!([{ "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "amount", "at": 1, "value": 2 }]),
            "from 0 to 1",
        ),
        (
            json!([{ "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "amount", "at": 1, "value": "#ffffff" }]),
            "is a number",
        ),
        (
            json!([{ "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "radius", "at": 1, "value": 2 }]),
            "no param \"radius\"",
        ),
        (
            json!([{ "op": "set_keyframe", "clip": "v", "property": "scale", "at": 1, "value": "#ffffff" }]),
            "is a number",
        ),
        (
            json!([{ "op": "update_effect", "clip": "v", "id": "w", "params": { "amount": 0.75 } }]),
            "changes nothing",
        ),
    ] {
        let e = refused(&mut ws, list.clone());
        assert!(e.code == Code::InvalidOp && e.message.contains(says), "{list}: {e}");
    }
}

#[test]
fn the_stack_keeps_its_order_and_what_is_see_through_shows_what_is_below() {
    let root = Root::new("stack");
    let mut ws = root.workspace();
    let (_, _) = project(&mut ws);
    let flat = ws.media_import(P, "flat.mkv").unwrap().hash;
    ws.effect_create(
        P,
        Some(&file(
            "two_tone",
            "1",
            "\"picture\"",
            "",
            "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    return vec4f(vec3f(step(0.5, luma(c.rgb))), c.a);\n}\n",
        )),
        None,
    )
    .unwrap();
    let first = edit(
        &mut ws,
        json!([{ "op": "add_effect", "clip": "v", "effect": "two_tone", "id": "t" }, { "op": "add_effect", "clip": "v", "effect": "blur", "radius": 12, "id": "b" }]),
    );
    let soft = frame(&mut ws, first, 10);
    let last = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "t", "index": 1 }]));
    let hard = frame(&mut ws, last, 10);
    let between = |rgb: &[u8]| rgb.iter().filter(|v| (10..245).contains(*v)).count();
    assert!(
        between(&soft) > 1000 && between(&hard) == 0,
        "blurred last {}, two tones last {}",
        between(&soft),
        between(&hard)
    );
    // Bypassed, a file is not drawn and the blur is the plain clip's blur.
    let off = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "t", "bypass": true }]));
    let alone = edit(&mut ws, json!([{ "op": "remove_effect", "clip": "v", "id": "t" }]));
    assert!(frame(&mut ws, off, 10) == frame(&mut ws, alone, 10));

    // A hole: the left half is not there, so the track below shows, also
    // under a clip that would hide it, and through opacity.
    ws.effect_create(
        P,
        Some(&file(
            "half",
            "1",
            "\"picture\"",
            "",
            "fn effect(uv: vec2f) -> vec4f {\n    return vec4f(sample(uv).rgb, step(0.5, uv.x));\n}\n",
        )),
        None,
    )
    .unwrap();
    let busy = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips[0].media.clone();
    let head = ws.project_status(P, None).unwrap().revision;
    let two = ws
        .edit_apply(
            P,
            head,
            &[
                Op::RemoveClip { id: "v".into(), alone: false },
                add_clip("under", &flat, 0, Time::ZERO),
                add_clip("v", &busy, 1, Time::ZERO),
            ],
            None,
            None,
        )
        .unwrap()
        .revision;
    let whole = frame(&mut ws, two, 10);
    let below = edit(&mut ws, json!([{ "op": "set_transform", "clip": "v", "opacity": 0 }]));
    let below = frame(&mut ws, below, 10);
    edit(&mut ws, json!([{ "op": "set_transform", "clip": "v", "opacity": 1 }]));
    let holed = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "half" }]));
    let rgb = frame(&mut ws, holed, 10);
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) * 3;
            let want = if x < W / 2 { &below } else { &whole };
            let want = &want[i..i + 3];
            assert!(
                (0..3).all(|c| rgb[i + c].abs_diff(want[c]) <= 1),
                "{x}, {y}: {:?}, not {want:?}",
                &rgb[i..i + 3]
            );
        }
    }
}

#[test]
fn a_layer_below_a_clip_shows_through_the_holes_its_effect_makes() {
    let root = Root::new("below");
    let mut ws = root.workspace();
    let (_, busy) = project(&mut ws);
    std::fs::write(
        root.0.join("card.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 72"><path d="M0 0h128v72h-128z" fill="#00ff00"/></svg>"##,
    )
    .unwrap();
    let svg = ws.asset_import(P, "card.svg", tomada::AssetKind::Svg).unwrap().hash;
    let hole = file(
        "hole",
        "1",
        "\"picture\"",
        AMOUNT,
        "fn effect(uv: vec2f) -> vec4f {\n    return vec4f(sample(uv).rgb, step(params.amount, uv.x));\n}\n",
    );
    ws.effect_create(P, Some(&hole), None).unwrap();
    let head = ws.project_status(P, None).unwrap().revision;
    let two = ws.edit_apply(P, head, &[add_clip("top", &busy, 1, Time::ZERO)], None, None).unwrap().revision;
    let whole = frame(&mut ws, two, 10);
    // The layer lies between the clips: the hole in the upper one shows it, not the lower clip.
    let holed = edit(
        &mut ws,
        json!([
            { "op": "add_vector", "id": "card", "svg": svg, "x": 0, "y": 0, "below_track": 1 },
            { "op": "add_effect", "clip": "top", "effect": "hole", "id": "h", "params": { "amount": 0.5 } }
        ]),
    );
    let split_at = |rgb: &[u8], at: usize| {
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            let want = if i % W < at { &[0, 255, 0] } else { &whole[i * 3..i * 3 + 3] };
            assert!(
                px.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 1),
                "{}, {}: {px:?}, not {want:?}",
                i % W,
                i / W
            );
        }
    };
    split_at(&frame(&mut ws, holed, 10), W / 2);
    assert!(ws.render_verify(P, Some(holed), None, None).unwrap().identical);

    // An easing that runs past its key stays inside the param's range.
    let bright = file(
        "level",
        "1",
        "\"picture\"",
        AMOUNT,
        "fn effect(uv: vec2f) -> vec4f {\n    return vec4f(vec3f(params.amount * 0.5), 1.0);\n}\n",
    );
    ws.effect_create(P, Some(&bright), None).unwrap();
    let sprung = edit(
        &mut ws,
        json!([
            { "op": "remove_effect", "clip": "top", "id": "h" },
            { "op": "add_effect", "clip": "top", "effect": "level", "id": "l" },
            { "op": "set_keyframes", "clip": "top", "property": "effect", "effect": "l", "param": "amount", "keys": [
                { "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 1, "ease": "spring" }] }
        ]),
    );
    let levels: Vec<u8> = (0..31).map(|k| frame(&mut ws, sprung, k)[0]).collect();
    assert_eq!(levels.iter().max(), levels.last(), "{levels:?}");
    assert!(
        levels[..30].iter().filter(|v| **v == levels[30]).count() > 2,
        "it did run past its key: {levels:?}"
    );
}

/// A card of one colour, 40 x 20, as a vector layer at 30, 20, over the flat clip.
fn card(root: &Root, ws: &mut Workspace) -> (i64, Vec<u8>) {
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let flat = ws.media_import(P, "flat.mkv").unwrap().hash;
    std::fs::write(
        root.0.join("card.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0h40v20h-40z" fill="#ff8040"/></svg>"##,
    )
    .unwrap();
    let svg = ws.asset_import(P, "card.svg", tomada::AssetKind::Svg).unwrap().hash;
    let bare = ws.edit_apply(P, 0, &[add_clip("v", &flat, 0, Time::ZERO)], None, None).unwrap().revision;
    let below = frame(ws, bare, 10);
    let made = edit(ws, json!([{ "op": "add_vector", "id": "card", "svg": svg, "x": 30, "y": 20 }]));
    (made, below)
}

fn at(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = (y * W + x) * 3;
    [rgb[i], rgb[i + 1], rgb[i + 2]]
}

fn near(got: [u8; 3], want: [f64; 3], by: f64) -> bool {
    (0..3).all(|c| (got[c] as f64 - want[c]).abs() <= by)
}

#[test]
fn an_effect_on_a_layer_sees_its_box_and_follows_it() {
    let root = Root::new("layer");
    let mut ws = root.workspace();
    let (made, below) = card(&root, &mut ws);
    let plain = frame(&mut ws, made, 10);
    ws.effect_create(
        P,
        Some(&file("same", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n")),
        None,
    )
    .unwrap();
    let same = edit(&mut ws, json!([{ "op": "add_effect", "layer": "card", "effect": "same", "id": "s" }]));
    assert!(frame(&mut ws, same, 10) == plain, "a layer sampled where it lies is the layer");
    edit(&mut ws, json!([{ "op": "remove_effect", "layer": "card", "id": "s" }]));

    // uv runs over the card, and empty stays empty round it.
    ws.effect_create(
        P,
        Some(&file(
            "run",
            "1",
            "\"picture\"",
            AMOUNT,
            "fn effect(uv: vec2f) -> vec4f {\n    return vec4f(uv, params.amount, sample(uv).a);\n}\n",
        )),
        None,
    )
    .unwrap();
    let ran = edit(&mut ws, json!([{ "op": "add_effect", "layer": "card", "effect": "run", "id": "r" }]));
    let rgb = frame(&mut ws, ran, 10);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = ((x as f64 + 0.5 - 30.0) / 40.0, (y as f64 + 0.5 - 20.0) / 20.0);
            let inside = (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v);
            let want = if inside {
                [u * 255.0, v * 255.0, 63.75]
            } else {
                at(&below, x, y).map(f64::from)
            };
            assert!(near(at(&rgb, x, y), want, 1.0), "{x}, {y}: {:?}, not {want:?}", at(&rgb, x, y));
        }
    }
    // Turned a quarter, moved and drawn twice as large, the picture turns with it; the opacity comes last.
    let posed = edit(
        &mut ws,
        json!([
            { "op": "set_keyframes", "layer": "card", "property": "rotation", "keys": [{ "at": 0, "value": 90, "ease": "linear" }] },
            { "op": "set_keyframes", "layer": "card", "property": "scale", "keys": [{ "at": 0, "value": 1.5, "ease": "linear" }] },
            { "op": "set_keyframes", "layer": "card", "property": "position", "keys": [{ "at": 0, "value": { "x": 40, "y": 26 }, "ease": "linear" }] },
            { "op": "set_keyframes", "layer": "card", "property": "opacity", "keys": [{ "at": 0, "value": 0.5, "ease": "linear" }] },
            { "op": "set_keyframes", "layer": "card", "property": "effect", "effect": "r", "param": "amount", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 1, "ease": "linear" }] }
        ]),
    );
    let rgb = frame(&mut ws, posed, 15);
    // Its middle is at 60, 36. A quarter turn clockwise takes right to down: x = 60 - 1.5 (v - 10), y = 36 + 1.5 (u - 20).
    let mut seen = 0;
    for y in 8..64 {
        for x in 46..74 {
            let (u, v) = ((((y as f64 + 0.5 - 36.0) / 1.5) + 20.0) / 40.0, (10.0 - (x as f64 + 0.5 - 60.0) / 1.5) / 20.0);
            if (0.05..0.95).contains(&u) && (0.05..0.95).contains(&v) {
                let under = at(&below, x, y).map(f64::from);
                let want = [u * 255.0, v * 255.0, 127.5];
                let want = [0, 1, 2].map(|c| (want[c] + under[c]) / 2.0);
                assert!(near(at(&rgb, x, y), want, 1.5), "{x}, {y}: {:?}, not {want:?}", at(&rgb, x, y));
                seen += 1;
            }
        }
    }
    assert!(seen > 1000);
    let state = ws.project_status(P, None).unwrap().state_hash;
    assert!(ws.render_verify(P, Some(posed), None, None).unwrap().identical);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, state);
    // Undo and redo of every layer effect op reach the same states.
    for list in [
        json!([{ "op": "update_effect", "layer": "card", "id": "r", "bypass": true }]),
        json!([{ "op": "add_effect", "layer": "card", "effect": "blur", "radius": 9, "index": 0 }]),
        json!([{ "op": "remove_effect", "layer": "card", "id": "r" }]),
        json!([{ "op": "remove_layer", "id": "card" }]),
        json!([{ "op": "remove_keyframe", "layer": "card", "property": "effect", "effect": "r", "param": "amount", "at": 1 }]),
    ] {
        let done = edit(&mut ws, list.clone());
        let after = ws.project_status(P, None).unwrap().state_hash;
        let undone = ws.edit_undo(P, done).unwrap();
        assert_eq!(undone.state_hash, state, "{list}");
        let redone = ws.edit_redo(P, undone.revision).unwrap();
        assert_eq!(redone.state_hash, after, "{list}");
        ws.edit_undo(P, redone.revision).unwrap();
    }
    for (list, says) in [
        (json!([{ "op": "add_effect", "layer": "card", "clip": "v", "effect": "run" }]), "not both"),
        (json!([{ "op": "add_effect", "effect": "run" }]), "needs clip"),
        (
            json!([{ "op": "add_effect", "layer": "card", "effect": "run", "id": "r" }]),
            "already has an effect",
        ),
        (
            json!([{ "op": "add_effect", "layer": "card", "effect": "run", "params": { "amount": 3 } }]),
            "from 0 to 1",
        ),
        (
            json!([{ "op": "set_keyframe", "layer": "card", "property": "effect", "effect": "r", "param": "amount", "at": 1, "value": 3 }]),
            "from 0 to 1",
        ),
        (
            json!([{ "op": "set_keyframe", "layer": "card", "property": "effect", "effect": "x", "param": "amount", "at": 1, "value": 1 }]),
            "no effect",
        ),
        (
            json!([{ "op": "set_keyframe", "layer": "card", "property": "effect", "effect": "r", "param": "speed", "at": 1, "value": 1 }]),
            "no param",
        ),
        (json!([{ "op": "update_effect", "layer": "nobody", "id": "r", "bypass": true }]), "no layer"),
    ] {
        let e = refused(&mut ws, list.clone());
        assert!(e.code == Code::InvalidOp && e.message.contains(says), "{list}: {e}");
    }
    // Trusted here, not elsewhere; and the sheet shows it on the layer itself.
    assert_eq!(
        root.on("elsewhere").render_frame_pixels(P, Some(posed), 15).unwrap_err().code,
        Code::EffectNotAllowed
    );
    let sheet = ws.effect_test_on(P, "run", "card.png", None, Some("card"), false).unwrap();
    assert!(sheet.warnings.is_empty() && !sheet.cells[0].blank, "{sheet:?}");
    ws.effect_create(
        P,
        Some(&file(
            "filled",
            "1",
            "\"picture\"",
            "",
            "fn effect(uv: vec2f) -> vec4f { return vec4f(sample(uv).rgb, 1.0); }\n",
        )),
        None,
    )
    .unwrap();
    let sheet = ws.effect_test_on(P, "filled", "filled.png", None, Some("card"), false).unwrap();
    assert!(sheet.warnings.iter().any(|w| w.contains("paints where the layer is empty")), "{sheet:?}");
}

/// A clip is framed, then its effects, then its mask, then its transform; a
/// layer below it, with an effect of its own, shows where the mask hides it.
#[test]
fn a_mask_an_effect_and_a_layer_with_an_effect_meet_in_one_frame() {
    let root = Root::new("mask");
    let mut ws = root.workspace();
    let (_, below) = card(&root, &mut ws);
    let busy = ws.media_import(P, "busy.mkv").unwrap().hash;
    let fill = "fn effect(uv: vec2f) -> vec4f { return vec4f(params.amount, 0.0, 0.5, sample(uv).a); }\n";
    ws.effect_create(P, Some(&file("fill", "1", "\"picture\"", AMOUNT, fill)), None).unwrap();
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[add_clip("top", &busy, 1, Time::ZERO)], None, None).unwrap();
    // The mask shows the clip's left 64 pixels. The card spans 30 to 70 and 20 to 40.
    let made = edit(
        &mut ws,
        json!([
            { "op": "set_layer", "layer": "card", "below_track": 1 },
            { "op": "add_effect", "layer": "card", "effect": "fill", "id": "l", "params": { "amount": 1 } },
            { "op": "add_effect", "clip": "top", "effect": "fill", "id": "c" },
            { "op": "set_mask", "clip": "top", "mask": { "path": "M0 0h64v72h-64z" } },
            { "op": "set_keyframes", "clip": "top", "property": "effect", "effect": "c", "param": "amount", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }] },
            { "op": "set_keyframes", "clip": "top", "property": "mask", "param": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": 30, "y": 0 } }] }
        ]),
    );
    for k in [0, 10, 20] {
        let rgb = frame(&mut ws, made, k);
        let (level, edge) = (k as f64 / 30.0 * 255.0, k as usize);
        assert!(
            near(at(&rgb, edge + 5, 50), [level, 0.0, 127.5], 1.0),
            "frame {k}: the clip's effect, inside its mask: {:?}",
            at(&rgb, edge + 5, 50)
        );
        assert!(near(at(&rgb, edge + 40, 30), [level, 0.0, 127.5], 1.0), "frame {k}: over the layer too");
        assert!(
            near(at(&rgb, 100, 50), at(&below, 100, 50).map(f64::from), 1.0),
            "frame {k}: the clip below, outside the mask"
        );
        if edge + 64 < 68 {
            assert!(
                near(at(&rgb, 68, 30), [255.0, 0.0, 127.5], 1.0),
                "frame {k}: the layer with its own effect, outside the mask"
            );
        }
    }
    assert!(ws.render_verify(P, Some(made), None, None).unwrap().identical);
    // The sheet tries an effect on the whole picture, whatever the mask shows of it.
    ws.effect_create(
        P,
        Some(&file("same", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n")),
        None,
    )
    .unwrap();
    let masked = std::fs::read(ws.effect_test(P, "same", "masked.png", Some("top"), false).unwrap().path).unwrap();
    edit(&mut ws, json!([{ "op": "set_mask", "clip": "top", "mask": null }]));
    assert!(masked == std::fs::read(ws.effect_test(P, "same", "whole.png", Some("top"), false).unwrap().path).unwrap());

    // An update that changes nothing is left out of a batch, and takes nothing with it.
    let head = ws.project_status(P, None).unwrap().revision;
    let both = json!([{ "op": "update_effect", "layer": "card", "id": "l", "params": { "amount": 1 } }, { "op": "update_effect", "clip": "top", "id": "c", "bypass": false }, { "op": "set_transform", "clip": "top", "scale": 0.5 }]);
    let done = ws.edit_apply(P, head, &ops(both), None, None).unwrap();
    assert_eq!((done.ops.len(), done.notes.len()), (1, 2), "{:?}", done.notes);
    let state = ws.project_status(P, None).unwrap().state;
    assert_eq!(state.layers[0].staging().unwrap().effects.len(), 1);
    assert_eq!(state.timeline.unwrap().clips.iter().find(|c| c.id == "top").unwrap().effects.len(), 1);
    let e = refused(
        &mut ws,
        json!([{ "op": "set_keyframe", "layer": "card", "property": "mask", "param": "feather", "at": 0, "value": 3 }]),
    );
    assert!(e.message.contains("a layer has no mask"), "{e}");
}

/// Over a source that shows one picture for a whole second, nothing but the
/// value that is keyed or edited tells two frames apart, so each has to be in
/// the key a kept frame is found by.
#[test]
fn every_value_of_an_effect_and_a_mask_is_in_the_frame_key() {
    let root = Root::new("keys");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=128x72:rate=1:duration=3",
            "-c:v",
            "ffv1",
        ])
        .arg(root.0.join("still.mkv"))
        .status()
        .unwrap();
    assert!(status.success());
    let still = ws.media_import(P, "still.mkv").unwrap().hash;
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[Op::RemoveClip { id: "v".into(), alone: false }, add_clip("s", &still, 0, Time::ZERO)], None, None)
        .unwrap();
    ws.effect_create(P, Some(&tint("1")), None).unwrap();
    let rest = edit(
        &mut ws,
        json!([
            { "op": "add_effect", "clip": "s", "effect": "wash", "id": "c" },
            { "op": "add_effect", "layer": "card", "effect": "wash", "id": "l" },
            { "op": "set_mask", "clip": "s", "mask": { "path": "M0 0h100v72h-100z" } }
        ]),
    );
    let held: Vec<Vec<u8>> = (0..5).map(|k| frame(&mut ws, rest, k)).collect();
    assert!(held.iter().all(|f| *f == held[0]), "nothing moves until something is keyed");
    let keys = json!([{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }]);
    for (what, key) in [
        (
            "an effect of a clip",
            json!({ "op": "set_keyframes", "clip": "s", "property": "effect", "effect": "c", "param": "amount", "keys": keys }),
        ),
        (
            "an effect of a layer",
            json!({ "op": "set_keyframes", "layer": "card", "property": "effect", "effect": "l", "param": "amount", "keys": keys }),
        ),
        (
            "a mask",
            json!({ "op": "set_keyframes", "clip": "s", "property": "mask", "param": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": 28, "y": 0 } }] }),
        ),
    ] {
        let keyed = edit(&mut ws, json!([key]));
        // `frame` holds each against one drawn without the cache.
        let frames: Vec<Vec<u8>> = [2, 9, 16, 23].iter().map(|k| frame(&mut ws, keyed, *k)).collect();
        assert!(frames.windows(2).all(|w| w[0] != w[1]), "{what}");
        assert!(ws.render_verify(P, Some(keyed), None, Some(Time::int(1))).unwrap().identical, "{what}");
        ws.edit_undo(P, keyed).unwrap();
    }
    for (what, change) in [
        (
            "the shape of a mask",
            json!({ "op": "set_mask", "clip": "s", "mask": { "path": "M0 0h60v72h-60z" } }),
        ),
        (
            "a mask turned inside out",
            json!({ "op": "set_mask", "clip": "s", "mask": { "path": "M0 0h100v72h-100z", "invert": true } }),
        ),
        (
            "a value of a clip's effect",
            json!({ "op": "update_effect", "clip": "s", "id": "c", "params": { "amount": 0.9 } }),
        ),
        (
            "a value of a layer's effect",
            json!({ "op": "update_effect", "layer": "card", "id": "l", "params": { "tint": "#0000ff" } }),
        ),
    ] {
        let changed = edit(&mut ws, json!([change]));
        assert!(frame(&mut ws, changed, 0) != held[0], "{what}");
        ws.edit_undo(P, changed).unwrap();
    }
}

/// A film of graphics alone: nothing but the effect tells one frame from the next.
#[test]
fn a_layers_effect_moves_on_in_every_frame_and_in_the_cache() {
    let root = Root::new("graphics");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    ws.effect_create(P, Some(&grain()), None).unwrap();
    let made = edit(
        &mut ws,
        json!([{ "op": "remove_clip", "id": "v" }, { "op": "set_layer", "layer": "card", "duration": 1 }, { "op": "add_effect", "layer": "card", "effect": "speckle", "id": "g" }]),
    );
    let frames: Vec<Vec<u8>> = (0..4).map(|k| frame(&mut ws, made, k)).collect();
    assert!(frames.windows(2).all(|w| w[0] != w[1]));
    assert!(ws.render_verify(P, Some(made), None, None).unwrap().identical);
    // Its time counts from when it appears: later on the timeline, the same frames.
    let later = edit(&mut ws, json!([{ "op": "set_layer", "layer": "card", "start": "1/2" }]));
    assert!((0..4).all(|k| frame(&mut ws, later, 15 + k) == frames[k as usize]));
}

/// What a shadow under words needs: to draw past the ink, to see ink that is
/// off the canvas, and to stay on its layer in the drawing order.
#[test]
fn a_shadow_falls_outside_the_ink_also_from_off_the_canvas() {
    let root = Root::new("shadow");
    let mut ws = root.workspace();
    let (_, below) = card(&root, &mut ws);
    ws.effect_create(P, Some(&file("drop", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    let shade = sample(uv - vec2f(10.0, 8.0) / size).a * (1.0 - c.a);\n    return vec4f(c.rgb * step(0.5, c.a), c.a + shade);\n}\n")), None).unwrap();
    let on = edit(&mut ws, json!([{ "op": "add_effect", "layer": "card", "effect": "drop", "id": "d" }]));
    let rgb = frame(&mut ws, on, 10);
    assert!(
        near(at(&rgb, 75, 40), [0.0; 3], 1.0)
            && near(at(&rgb, 32, 45), at(&below, 32, 45).map(f64::from), 0.0)
            && near(at(&rgb, 40, 25), [255.0, 128.0, 64.0], 1.0)
    );
    // The card is wholly off the left edge; its shadow is not.
    let off = edit(&mut ws, json!([{ "op": "update_vector", "id": "card", "x": -41, "y": 20 }]));
    let rgb = frame(&mut ws, off, 10);
    assert!(near(at(&rgb, 5, 35), [0.0; 3], 1.0), "{:?}", at(&rgb, 5, 35));
    // A blur on a layer spreads past its ink and is the same as the motion's blur.
    let blurred = edit(
        &mut ws,
        json!([{ "op": "remove_effect", "layer": "card", "id": "d" }, { "op": "update_vector", "id": "card", "x": 30 }, { "op": "add_effect", "layer": "card", "effect": "blur", "radius": 12, "id": "b" }]),
    );
    let ours = frame(&mut ws, blurred, 10);
    let motion = edit(
        &mut ws,
        json!([{ "op": "remove_effect", "layer": "card", "id": "b" }, { "op": "set_motion", "layer": "card", "motion": { "blur": { "base": 4 } } }]),
    );
    let theirs = frame(&mut ws, motion, 10);
    assert!(ours.iter().zip(&theirs).all(|(a, b)| a.abs_diff(*b) <= 1) && ours != below);
}

/// The same effect twice, but for what it says of its reach.
fn halo(name: &str, reach: &str) -> String {
    let spread = r#"{ "name": "spread", "type": "number", "label": "Spread", "unit": "px", "min": 0, "max": 20, "default": 8 }"#;
    let code = "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    let shade = blur(uv - vec2f(6.0, 4.0) / size, params.spread).a;\n    return vec4f(c.rgb * c.a, max(c.a, shade));\n}\n";
    file(name, "1", "\"picture\"", spread, code).replacen("\"params\"", &format!("{reach}\"params\""), 1)
}

const ANYWHERE: &str = "";
const SAID: &str = "\"reach\": [\"spread\", 6], ";
const SHORT: &str = "\"reach\": 3, ";

/// Give effect `e` the version of the halo that says this of its reach, and draw.
fn reaching(ws: &mut Workspace, target: (&str, &str), source: &str) -> Vec<u8> {
    let hash = ws.effect_create(P, Some(source), None).unwrap().hash;
    let r = edit(ws, json!([{ "op": "update_effect", target.0: target.1, "id": "e", "effect": hash }]));
    frame(ws, r, 10)
}

/// Drawing only where an effect says it reaches leaves every pixel as it is
/// drawn over the whole canvas; and one that says too little is cut, in a
/// frame as on the sheet.
#[test]
fn a_reach_saves_work_and_changes_no_pixel() {
    let root = Root::new("reach");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    ws.effect_create(P, Some(&halo("halo", ANYWHERE)), None).unwrap();
    let svg = ws.asset_import(P, "card.svg", tomada::AssetKind::Svg).unwrap().hash;
    edit(
        &mut ws,
        json!([
            { "op": "add_vector", "id": "other", "svg": svg, "x": 60, "y": 50 },
            { "op": "add_effect", "layer": "other", "effect": "blur", "radius": 9, "id": "b" },
            { "op": "add_effect", "layer": "card", "effect": "halo", "id": "e" }
        ]),
    );
    let places = [
        json!({ "position": { "x": 30, "y": 20 }, "scale": 1, "rotation": 0 }),
        // Turned and larger; half off each edge; and wholly off, with its halo still in.
        json!({ "position": { "x": 47.3, "y": 30.6 }, "scale": 1.7, "rotation": 37 }),
        json!({ "position": { "x": -21, "y": -9 }, "scale": 1, "rotation": 0 }),
        json!({ "position": { "x": -42, "y": 20 }, "scale": 1, "rotation": 0 }),
        json!({ "position": { "x": 100, "y": 60 }, "scale": 3, "rotation": -80 }),
    ];
    let mut cut = 0;
    for place in &places {
        let keys: Vec<Value> = ["position", "scale", "rotation"]
            .iter()
            .map(|p| json!({ "op": "set_keyframes", "layer": "card", "property": p, "keys": [{ "at": 0, "value": place[p] }] }))
            .collect();
        edit(&mut ws, json!(keys));
        let mut drawn = Vec::new();
        for blurred in [false, true] {
            if blurred {
                edit(
                    &mut ws,
                    json!([{ "op": "add_effect", "layer": "card", "effect": "blur", "radius": 7, "id": "after" }]),
                );
            }
            drawn.extend([SAID, SHORT, ANYWHERE].map(|reach| reaching(&mut ws, ("layer", "card"), &halo("halo", reach))));
        }
        edit(&mut ws, json!([{ "op": "remove_effect", "layer": "card", "id": "after" }]));
        assert!(drawn[0] == drawn[2] && drawn[3] == drawn[5], "{place}");
        cut += (drawn[1] != drawn[2]) as u32;
    }
    assert!(cut >= 4, "a reach that is too small shows: {cut}");

    // On the sheet, over a clip's or a test picture as over the layer itself.
    for (reach, layer, says) in [
        (SAID, None, false),
        (SHORT, None, true),
        (SAID, Some("card"), false),
        (SHORT, Some("card"), true),
        (ANYWHERE, None, false),
    ] {
        let hash = ws.effect_create(P, Some(&halo("halo", reach)), None).unwrap().hash;
        let seen = ws.effect_test_on(P, &hash, "reach.png", None, layer, true).unwrap();
        let cut = |c: &tomada::EffectCell| c.cut_pixels > 0;
        assert_eq!(seen.cells.iter().any(cut), says, "{reach} {layer:?}: {:?}", seen.cells);
        assert_eq!(seen.warnings.iter().any(|w| w.contains("its reach")), says, "{:?}", seen.warnings);
        if layer.is_none() && reach != ANYWHERE {
            let labels: Vec<&str> = seen.cells.iter().filter(|c| c.row == "on a mark").map(|c| c.label.as_str()).collect();
            assert_eq!(labels, ["defaults", "spread 0", "spread 20"]);
        }
    }
    for (reach, says) in [("-1", "0 to 1024"), ("\"size\"", "\"size\""), ("[]", "1 to 8"), ("[[1]]", "1 to 8")] {
        let e = ws.effect_create(P, Some(&halo("bad", &format!("\"reach\": {reach}, "))), None).unwrap_err();
        assert!(e.code == Code::InvalidEffect && e.message.contains(says), "{e}");
    }
}

/// A reach that is told truly is followed however long it is: here past the
/// room there is round the canvas, on a layer drawn much larger.
#[test]
fn a_long_reach_on_a_large_layer_has_no_edge() {
    let root = Root::new("long-reach");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, 1600, 40, Time::int(30), None).unwrap();
    std::fs::write(
        root.0.join("dot.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><path d="M0 0h4v4h-4z" fill="#ffffff"/></svg>"##,
    )
    .unwrap();
    let svg = ws.asset_import(P, "dot.svg", tomada::AssetKind::Svg).unwrap().hash;
    // A bar that runs 300 of its own pixels to the right of the ink.
    let code = "fn effect(uv: vec2f) -> vec4f {\n    let p = uv * size;\n    if (p.x > 0.0 && p.x < 300.0 && p.y > 0.0 && p.y < 4.0) { return vec4f(1.0); }\n    return vec4f(0.0);\n}\n";
    let source = file("bar", "1", "\"picture\"", "", code).replacen("\"params\"", "\"reach\": 300, \"params\"", 1);
    ws.effect_create(P, Some(&source), None).unwrap();
    let r = edit(
        &mut ws,
        json!([
            { "op": "add_vector", "id": "dot", "svg": svg, "x": 20, "y": 16, "start": 0, "duration": 1 },
            { "op": "set_keyframes", "layer": "dot", "property": "scale", "keys": [{ "at": 0, "value": 4 }] },
            { "op": "add_effect", "layer": "dot", "effect": "bar", "id": "b" }
        ]),
    );
    let rgb = frame(&mut ws, r, 5);
    let lit: Vec<usize> = (0..1600).filter(|x| rgb[(18 * 1600 + x) * 3] > 128).collect();
    assert!(lit.len() == 1200 && lit[1199] == lit[0] + 1199, "{} from {:?}", lit.len(), lit.first());
}

/// What a frame leaves out must not have been needed: an effect that looks
/// farther than it says is told so, also where all it draws is in reach.
#[test]
fn an_effect_that_reads_past_its_reach_is_told() {
    let root = Root::new("misread");
    let mut ws = root.workspace();
    project(&mut ws);
    let far = r#"{ "name": "far", "type": "number", "label": "Far", "unit": "px", "min": 0, "max": 40, "default": 0 }"#;
    let code = "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    return vec4f(sample(uv + vec2f(params.far, 0.0) / size).a * c.rgb, c.a);\n}\n";
    for (reach, says) in [("4", vec!["far 40"]), ("\"far\"", vec![])] {
        let source = file("looks", "1", "\"picture\"", far, code).replacen("\"params\"", &format!("\"reach\": {reach}, \"params\""), 1);
        let hash = ws.effect_create(P, Some(&source), None).unwrap().hash;
        let seen = ws.effect_test_on(P, &hash, "misread.png", None, None, true).unwrap();
        let told: Vec<&str> = seen
            .cells
            .iter()
            .filter(|c| c.row == "on a mark" && c.misread_pixels > 0)
            .map(|c| c.label.as_str())
            .collect();
        assert_eq!(told, says, "{reach}: {:?}", seen.cells);
        assert!(seen.cells.iter().all(|c| c.cut_pixels == 0));
        assert_eq!(
            seen.warnings.iter().any(|w| w.contains("farther away than its reach")),
            !says.is_empty(),
            "{:?}",
            seen.warnings
        );
    }
}

/// A stored file this engine cannot read is no fault of the file when a newer
/// engine has written to the project.
#[test]
fn an_effect_of_a_newer_engine_is_said_to_be_that() {
    let root = Root::new("newer");
    let mut ws = root.workspace();
    project(&mut ws);
    ws.effect_create(P, Some(&tint("1")), None).unwrap();
    drop(ws);
    let later = tint("2").replacen("\"params\"", "\"swirl\": 3, \"params\"", 1);
    let db = rusqlite::Connection::open(root.0.join(P)).unwrap();
    let hash = tomada::state::sha256_hex(later.as_bytes());
    db.execute("UPDATE effects SET source = ?1, hash = ?2", [&later, &hash]).unwrap();
    for (by, code) in [("0.47.0", Code::InvalidEffect), ("9.0.0", Code::NewerFormat)] {
        db.execute("UPDATE meta SET value = ?1 WHERE key = 'written_by'", [by]).unwrap();
        let mut ws = root.workspace();
        let e = ws.effect_read("wash", Some(P)).unwrap_err();
        assert!(e.code == code && e.message.contains("swirl"), "{by}: {e}");
        let e = refused(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "id": "w" }]));
        assert!(e.code == code && e.message.contains("swirl"), "{by}: {e}");
    }
}

/// The same for a clip: one drawn larger than the canvas and turned is worked
/// out only where it shows.
#[test]
fn what_a_clip_does_not_show_is_not_worked_out() {
    let root = Root::new("clip-reach");
    let mut ws = root.workspace();
    project(&mut ws);
    let halo = |reach: &str| halo("halo", reach).replace("max(c.a, shade)", "c.a * (0.5 + 0.4 * sample(uv + vec2f(params.spread) / size).r)");
    ws.effect_create(P, Some(&halo(ANYWHERE)), None).unwrap();
    edit(
        &mut ws,
        json!([
            { "op": "add_effect", "clip": "v", "effect": "blur", "radius": 5, "id": "a" },
            { "op": "add_effect", "clip": "v", "effect": "halo", "id": "e" },
            { "op": "add_effect", "clip": "v", "effect": "blur", "radius": 8, "id": "z" }
        ]),
    );
    for place in [
        json!({ "x": 20.5 }),
        json!({ "scale": 3.1, "rotation": 33, "x": 40.3, "y": -21 }),
        json!({ "scale": 0.4, "x": -60 }),
        json!({ "scale": 1, "x": 5000 }),
    ] {
        let mut op = place.as_object().unwrap().clone();
        op.insert("op".into(), "set_transform".into());
        op.insert("clip".into(), "v".into());
        edit(&mut ws, json!([op]));
        let drawn = [SAID, ANYWHERE].map(|reach| reaching(&mut ws, ("clip", "v"), &halo(reach)));
        assert!(drawn[0] == drawn[1], "{place}");
    }
}

#[test]
fn colour_adjust_does_what_its_names_say() {
    let root = Root::new("colour");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    let plain = frame(&mut ws, made, 10);
    let on = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "color_adjust", "id": "c" }]));
    assert!(frame(&mut ws, on, 10) == plain, "at its defaults it changes nothing");
    let e = effect(&mut ws);
    assert_eq!(e.effect.as_str(), "colour_adjust", "either spelling, one name");
    let linear = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let coded = |v: f64| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    // Each worked out here on its own, for every pixel.
    let mut check = |params: Value, want: &dyn Fn([f64; 3]) -> [f64; 3]| {
        let all = json!({ "exposure": 0, "temperature": 0, "tint": 0, "contrast": 1, "saturation": 1 });
        let mut set = all.as_object().unwrap().clone();
        set.extend(params.as_object().unwrap().clone());
        let made = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "c", "params": set }]));
        let rgb = frame(&mut ws, made, 10);
        for (got, was) in rgb.chunks_exact(3).zip(plain.chunks_exact(3)) {
            let want = want([was[0], was[1], was[2]].map(|v| v as f64 / 255.0)).map(|v| v.clamp(0.0, 1.0) * 255.0);
            assert!(near([got[0], got[1], got[2]], want, 1.0), "{params}: {was:?} became {got:?}, not {want:?}");
        }
    };
    check(json!({ "exposure": 1 }), &|c| c.map(|v| coded(linear(v) * 2.0)));
    check(json!({ "exposure": -2 }), &|c| c.map(|v| coded(linear(v) / 4.0)));
    check(json!({ "contrast": 1.5 }), &|c| c.map(|v| (v - 0.4614) * 1.5 + 0.4614));
    let luma = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    check(json!({ "saturation": 0 }), &|c| [luma(c); 3]);
    check(json!({ "saturation": 1.6 }), &|c| c.map(|v| luma(c) + (v - luma(c)) * 1.6));
    let balance = |t: f64, m: f64| {
        let warm = 1.26 * (0.7 * t).tanh();
        let gain = [warm.exp2(), (-0.25 * m).exp2(), (-warm).exp2()];
        gain.map(|g| g / luma(gain))
    };
    check(json!({ "temperature": -0.6, "tint": -0.5 }), &|c| {
        [0, 1, 2].map(|i| coded(linear(c[i]) * balance(-0.6, -0.5)[i]))
    });

    check(json!({ "temperature": 2.6 }), &|c| [0, 1, 2].map(|i| coded(linear(c[i]) * balance(2.6, 0.0)[i])));

    // Tomada's own is drawn on any computer, and its exact version is in the project.
    let head = ws.project_status(P, None).unwrap().revision;
    let drawn = frame(&mut ws, head, 10);
    let mut other = root.on("elsewhere");
    other.cache_clear();
    assert!(other.render_frame_pixels(P, Some(head), 10).unwrap().1 == drawn);
    let listed = other.effect_list(Some(P)).unwrap().effects;
    let ours: Vec<_> = listed.iter().filter(|e| e.name == "colour_adjust").collect();
    assert_eq!((ours.len(), ours[0].hash.as_ref(), ours[0].used_by.len()), (1, e.hash.as_ref(), 1));
    assert!(other.effect_read("colour_adjust", None).unwrap().source.unwrap().contains("balanced"));
    // Tried before it is in any project, and its name is Tomada's.
    assert!(ws.effect_test(P, "colour_adjust", "c.png", None, false).unwrap().order_independent);
    let source = ws.effect_read("colour_adjust", None).unwrap().source.unwrap();
    assert!(ws.effect_create(P, Some(&source), None).unwrap_err().message.contains("derived_from"));
}

/// Reads the time and its own seed.
fn grain() -> String {
    file("speckle", "1", "\"picture\", \"time\", \"seed\"", AMOUNT, "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    let n = random(floor(uv * size) + vec2f(time * 977.0, seed * 1000.0));\n    return vec4f(mix(c.rgb, vec3f(n), params.amount), c.a);\n}\n")
}

#[test]
fn time_belongs_to_the_picture_so_cutting_and_moving_change_no_frame() {
    let root = Root::new("time");
    let mut ws = root.workspace();
    project(&mut ws);
    ws.effect_create(P, Some(&grain()), None).unwrap();
    let made = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "speckle", "id": "a" }]));
    let frames: Vec<Vec<u8>> = (0..60).step_by(6).map(|k| frame(&mut ws, made, k)).collect();
    // The flat part of the picture still changes from frame to frame.
    assert!(frames.windows(2).all(|w| w[0] != w[1]));
    let cut = edit(&mut ws, json!([{ "op": "split_clip", "id": "v", "frame": 30, "new_id": "v2" }]));
    for (i, was) in frames.iter().enumerate() {
        assert!(&frame(&mut ws, cut, i as i64 * 6) == was, "frame {} after a cut", i * 6);
    }
    // Moved, every frame is one the cache holds already, at its new place.
    ws.render_range(P, "a.mkv", Some(made), None, None, false, false).unwrap();
    let moved = edit(
        &mut ws,
        json!([{ "op": "move_clip", "id": "v2", "delta_frames": 30 }, { "op": "move_clip", "id": "v", "delta_frames": 15 }]),
    );
    let run = ws.render_range(P, "b.mkv", Some(moved), None, None, false, false).unwrap();
    assert_eq!((run.reuse.rendered, run.reuse.reused), (0, 60), "{:?}", run.reuse);
    assert!(ws.render_compare(P, cut, moved, None, None).unwrap().unexpected_frames.is_empty());
    // A source slower than the timeline shows one picture for three frames,
    // and the effect still moves on in each, from the cache too.
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=128x72:rate=10:duration=3",
            "-c:v",
            "ffv1",
        ])
        .arg(root.0.join("slow.mkv"))
        .status()
        .unwrap();
    assert!(status.success());
    let slow = ws.media_import(P, "slow.mkv").unwrap().hash;
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[add_clip("s", &slow, 5, Time::ZERO)], None, None).unwrap();
    let slowed = edit(&mut ws, json!([{ "op": "add_effect", "clip": "s", "effect": "speckle", "id": "s" }]));
    let held: Vec<Vec<u8>> = (0..3).map(|k| frame(&mut ws, slowed, k)).collect();
    assert!(held[0] != held[1] && held[1] != held[2]);
    assert!(ws.render_verify(P, Some(slowed), None, None).unwrap().identical);
    edit(&mut ws, json!([{ "op": "remove_clip", "id": "s" }]));
    // Another use of the same file has a seed of its own.
    let other = edit(
        &mut ws,
        json!([{ "op": "remove_effect", "clip": "v", "id": "a" }, { "op": "add_effect", "clip": "v", "effect": "speckle", "id": "b" }]),
    );
    assert!(frame(&mut ws, other, 15) != frames[0]);
}

#[test]
fn a_clip_keeps_its_version_until_it_is_given_another() {
    let root = Root::new("versions");
    let mut ws = root.workspace();
    project(&mut ws);
    let one = ws.effect_create(P, Some(&tint("1")), None).unwrap();
    assert!(ws.effect_create(P, Some(&tint("1").replace('\n', "\r\n")), None).unwrap().already);
    let made = edit(
        &mut ws,
        json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "id": "w", "params": { "amount": 0.5 } }, { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "w", "param": "amount", "at": 1, "value": 0.6 }]),
    );
    let was = frame(&mut ws, made, 10);

    // A second version nobody uses gives way to a third; the first is in use and stays.
    let second = ws.effect_create(P, Some(&tint("2")), None).unwrap();
    assert_eq!(
        second
            .older_in_use
            .iter()
            .map(|u| (u.clip.as_deref().unwrap(), u.id.as_str(), u.hash == one.hash))
            .collect::<Vec<_>>(),
        [("v", "w", true)]
    );
    let third = file("wash", "3", "\"picture\"", &format!("{AMOUNT}, {TINT}, {{ \"name\": \"invert\", \"type\": \"toggle\", \"label\": \"Invert\", \"default\": true }}"), "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    var rgb = mix(c.rgb, params.tint, params.amount);\n    if (params.invert) { rgb = vec3f(1.0) - rgb; }\n    return vec4f(rgb, c.a);\n}\n");
    let third = ws.effect_create(P, Some(&third), None).unwrap();
    let held: Vec<Option<String>> = ws
        .effect_list(Some(P))
        .unwrap()
        .effects
        .into_iter()
        .filter(|e| e.name == "wash")
        .map(|e| e.version)
        .collect();
    assert_eq!(held, [Some("3".to_string()), Some("1".to_string())]);
    assert!(frame(&mut ws, made, 10) == was, "the clip's own version draws as before");

    // Taken by name: the newest, with the values and keys it had, and the new value's default.
    let taken = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "w", "effect": "wash" }]));
    let e = effect(&mut ws);
    assert_eq!(
        (e.hash.as_ref(), &e.params["amount"], &e.params["invert"]),
        (Some(&third.hash), &ParamValue::Number(0.5), &ParamValue::Toggle(true))
    );
    let now = frame(&mut ws, taken, 10);
    assert!(
        now.iter().zip(&was).all(|(a, b)| (*a as i32 + *b as i32 - 255).abs() <= 1),
        "the third version is the first, inverted"
    );
    // And back by hash; undo does the same.
    let back = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "w", "effect": one.hash }]));
    assert!(frame(&mut ws, back, 10) == was);
    let undone = ws.edit_undo(P, back).unwrap().revision;
    assert!(frame(&mut ws, undone, 10) == now);

    // A version without a param that has keys is refused, by name.
    ws.effect_create(
        P,
        Some(&file(
            "wash",
            "4",
            "\"picture\"",
            TINT,
            "fn effect(uv: vec2f) -> vec4f { return vec4f(params.tint, 1.0); }\n",
        )),
        None,
    )
    .unwrap();
    let e = refused(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "w", "effect": "wash" }]));
    assert!(e.message.contains("amount") && e.message.contains("Clear the keys"), "{e}");
    let e = refused(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "w", "effect": "blur" }]));
    assert!(e.message.contains("update_effect takes another version"), "{e}");
}

#[test]
fn a_project_from_elsewhere_draws_its_effects_only_once_allowed() {
    let root = Root::new("trust");
    let mut maker = root.workspace();
    project(&mut maker);
    maker.effect_create(P, Some(&tint("1")), None).unwrap();
    let made = edit(&mut maker, json!([{ "op": "add_effect", "clip": "v", "effect": "wash", "id": "w" }]));
    let drawn = frame(&mut maker, made, 10);
    // Remembered by the next engine on the same computer.
    assert!(frame(&mut root.workspace(), made, 10) == drawn);

    // Another computer: the frame is in the shared cache, and still not shown.
    let mut other = root.on("elsewhere");
    let e = other.render_frame_pixels(P, Some(made), 10).unwrap_err();
    assert!(
        e.code == Code::EffectNotAllowed && e.message.contains("effect_allow") && e.message.contains("wash"),
        "{e}"
    );
    assert_eq!(
        other.render_range(P, "out.mkv", Some(made), None, None, false, false).unwrap_err().code,
        Code::EffectNotAllowed
    );
    assert_eq!(other.effect_test(P, "wash", "sheet.png", None, false).unwrap_err().code, Code::EffectNotAllowed);
    assert!(!root.0.join("out.mkv").exists() && !root.0.join("sheet.png").exists());
    // It can be read, listed, edited, and seen without the effect.
    assert!(other.effect_read("wash", Some(P)).unwrap().source.unwrap().contains("params.tint"));
    assert_eq!(
        other.effect_list(Some(P)).unwrap().effects.iter().find(|e| e.name == "wash").unwrap().allowed,
        Some(false)
    );
    let bypassed = edit(&mut other, json!([{ "op": "update_effect", "clip": "v", "id": "w", "bypass": true }]));
    frame(&mut other, bypassed, 10);
    // Creating the same text again is not the person's word: refused before it is compiled, and nothing is noted.
    let mut asked = root.on("elsewhere");
    let copy = asked.effect_read("wash", Some(P)).unwrap().source.unwrap();
    std::fs::write(root.0.join("copy.wgsl"), &copy).unwrap();
    for again in [
        asked.effect_create(P, Some(&copy), None),
        asked.effect_create(P, Some(&format!("\u{feff}{}", copy.replace('\n', "\r\n"))), None),
        asked.effect_create(P, None, Some("copy.wgsl")),
    ] {
        let e = again.unwrap_err();
        assert!(
            e.code == Code::EffectNotAllowed && e.message.contains("in the Tomada app") && e.message.contains("if you have that tool"),
            "{e}"
        );
    }
    assert!(!asked.gpu_started() && !root.0.join("elsewhere/allowed-effects.txt").exists());
    assert_eq!(asked.render_frame_pixels(P, Some(made), 10).unwrap_err().code, Code::EffectNotAllowed);
    // An effect of one's own is as welcome as ever, and allows no other.
    assert!(!asked.effect_create(P, Some(&grain()), None).unwrap().already);
    assert_eq!(asked.render_frame_pixels(P, Some(made), 10).unwrap_err().code, Code::EffectNotAllowed);
    let allowed = other.effect_allow(P, None).unwrap();
    assert_eq!(allowed.allowed.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["wash"]);
    assert!(frame(&mut other, made, 10) == drawn);
    assert!(other.effect_allow(P, Some("wash")).unwrap().allowed.is_empty(), "already allowed");
    assert!(other.effect_create(P, Some(&copy), None).unwrap().already, "allowed, it can be created again");
    assert!(frame(&mut root.on("elsewhere"), made, 10) == drawn);
}

#[test]
fn a_test_sheet_shows_and_measures_an_effect() {
    let root = Root::new("sheet");
    let mut ws = root.workspace();
    project(&mut ws);
    ws.effect_create(P, Some(&grain()), None).unwrap();
    let seen = ws.effect_test(P, "speckle", "sheet.png", None, false).unwrap();
    let png = tomada::image::decode_png(&std::fs::read(&seen.path).unwrap()).unwrap();
    assert!(png.width > 600 && png.height > 400, "{} x {}", png.width, png.height);
    let rows: Vec<&str> = seen.cells.iter().map(|c| c.row.as_str()).collect();
    assert_eq!(rows, ["defaults", "time", "time", "time", "time", "time", "amount", "amount", "amount"]);
    let labels: Vec<&str> = seen.cells[6..].iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["low 0", "default 0.25", "high 1"]);
    assert!(
        seen.cells[6].mean_change == 0.0 && seen.cells[8].mean_change > seen.cells[7].mean_change && seen.cells[7].mean_change > 1.0,
        "{:?}",
        seen.cells
    );
    assert!(seen.order_independent && seen.ms_per_1080p_frame > 0.0 && seen.warnings.is_empty(), "{seen:?}");
    // On the clip's own picture, at moments across it.
    let on_clip = ws.effect_test(P, "speckle", "clip.png", Some("v"), false).unwrap();
    assert_eq!((on_clip.width, on_clip.height), (W as u32, H as u32));
    assert_eq!(
        on_clip.cells[1..6].iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["0.00 s", "0.47 s", "0.97 s", "1.47 s", "1.97 s"]
    );

    // What is wrong is said, not just drawn.
    ws.effect_create(P, Some(&file("broken", "1", "\"picture\", \"time\"", &format!("{AMOUNT}, {TINT}"), "fn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    let left = sqrt(params.amount - 0.5);\n    return vec4f(c.rgb * left * 3.0, 1.0);\n}\n")), None).unwrap();
    let bad = ws.effect_test(P, "broken", "bad.png", None, false).unwrap();
    let by_label = |label: &str| bad.cells.iter().find(|c| c.label == label).unwrap();
    assert!(
        by_label("low 0").invalid_pixels == (bad.width * bad.height) as u64 && by_label("low 0").blank,
        "{bad:?}"
    );
    assert!(by_label("high 1").invalid_pixels == 0 && by_label("high 1").clipped_pixels > 0, "{bad:?}");
    for says in ["not numbers", "blank picture", "tint changes nothing", "same at every time"] {
        assert!(bad.warnings.iter().any(|w| w.contains(says)), "{says}: {:?}", bad.warnings);
    }
}

#[test]
fn a_lost_card_stops_the_effect_that_was_on_it_until_it_is_tried_again() {
    let root = Root::new("lost");
    let mut ws = root.workspace();
    let (plain, _) = project(&mut ws);
    ws.effect_create(P, Some(&tint("1")), None).unwrap();
    let made = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "wash" }]));
    let drawn = frame(&mut ws, made, 10);
    ws.cache_clear();
    ws.fail_gpu(0, GpuFault::Lost);
    let lost = ws.render_frame_pixels(P, Some(made), 10).unwrap_err();
    assert!(lost.code == Code::GpuLost && lost.message.contains("wash"), "{lost}");
    // Not sent to the card again on its own; everything else is drawn.
    let e = ws.render_frame_pixels(P, Some(made), 10).unwrap_err();
    assert!(e.code == Code::EffectFailed && e.message.contains("effect_test"), "{e}");
    frame(&mut ws, plain, 10);
    ws.effect_test(P, "wash", "again.png", None, false).unwrap();
    assert!(frame(&mut ws, made, 10) == drawn);
}

/// The card fails on a frame without effects while the next, which has one, is
/// about to be drawn: the effect is not blamed, and is drawn when asked again.
#[test]
fn an_effect_does_not_answer_for_the_frame_before_it() {
    let root = Root::new("before");
    let mut ws = root.workspace();
    let (_, busy) = project(&mut ws);
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[add_clip("w", &busy, 0, Time::int(2))], None, None).unwrap();
    ws.effect_create(P, Some(&tint("1")), None).unwrap();
    // The first clip is turned, so its frames are drawn on the card too.
    let made = edit(
        &mut ws,
        json!([{ "op": "set_transform", "clip": "v", "rotation": 10.0 }, { "op": "add_effect", "clip": "w", "effect": "wash" }]),
    );
    // From the last frame of the one to the second of the other.
    let (start, end) = (Time::new(59, 30).unwrap(), Time::new(62, 30).unwrap());
    ws.fail_gpu(0, GpuFault::LostLate);
    let lost = ws.render_range_clean(P, "o.mkv", Some(made), Some(start), Some(end), false, false).unwrap_err();
    assert!(lost.code == Code::GpuLost && !lost.message.contains("wash"), "{lost}");
    assert!(!root.0.join("o.mkv").exists());
    ws.render_range_clean(P, "o.mkv", Some(made), Some(start), Some(end), false, false).unwrap();
}

struct Server {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    stdout: BufReader<std::process::ChildStdout>,
    id: i64,
}

impl Server {
    fn start(root: &Root, env: &[(&str, &str)]) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--no-app", "--root"])
            .arg(&root.0)
            .env("TOMADA_HOME", root.0.join("home"))
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (stdin, stdout) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        let mut server = Server { child, stdin, stdout, id: 0 };
        server.ask(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "looks", "version": "0" } }),
        );
        server
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(
            self.stdin.as_mut().unwrap(),
            "{}",
            json!({ "jsonrpc": "2.0", "id": self.id, "method": method, "params": params })
        )
        .unwrap();
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server ended");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == self.id {
                return reply["result"].clone();
            }
        }
    }

    /// The result, or the error's code and message.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, (String, String)> {
        let r = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let body = r["structuredContent"].clone();
        if r["isError"] == json!(true) {
            return Err((
                body["error"]["code"].as_str().unwrap().into(),
                body["error"]["message"].as_str().unwrap().into(),
            ));
        }
        Ok(body)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// As an agent with nothing but the tools does it: read the example, write a
/// look, be told where it is wrong, fix it, see it, use it, reuse it.
#[test]
fn an_agent_makes_a_look_over_mcp() {
    let root = Root::new("agent");
    let mut s = Server::start(&root, &[]);
    s.call("project_create", json!({ "project": P, "width": W, "height": H, "frame_rate": 30 }))
        .unwrap();
    let media = s.call("media_import", json!({ "project": P, "path": "busy.mkv" })).unwrap()["hash"].clone();
    s.call(
        "edit_apply",
        json!({ "project": P, "expected_revision": 0, "ops": [{ "op": "add_clip", "id": "v", "media": media, "stream": "video", "start": 0, "duration": 2 }] }),
    )
    .unwrap();
    let template = s.call("effect_read", json!({ "effect": "template" })).unwrap()["source"]
        .as_str()
        .unwrap()
        .to_string();
    let mine = template.replace("\"name\": \"template\"", "\"name\": \"dusk\"");
    let wrong = mine.replace("let picture = sample(uv);", "let picture = smaple(uv);");
    let line = 1 + wrong.lines().position(|l| l.contains("smaple(uv)")).unwrap();
    let (code, message) = s.call("effect_create", json!({ "project": P, "source": wrong })).unwrap_err();
    assert!(
        code == "invalid_effect" && message.starts_with(&format!("line {line}: ")) && message.contains("smaple"),
        "{code}: {message}"
    );
    // From a file in the library, which effect_list shows before it is in the project.
    std::fs::create_dir(root.0.join("effects")).unwrap();
    std::fs::write(root.0.join("effects/dusk.wgsl"), &mine).unwrap();
    std::fs::write(root.0.join("effects/half_done.wgsl"), "fn effect").unwrap();
    let listed = s.call("effect_list", json!({ "project": P })).unwrap();
    let seen: Vec<(&str, &str)> = listed["effects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap(), e["origin"].as_str().unwrap()))
        .collect();
    assert_eq!(
        seen,
        [
            ("blur", "built_in"),
            ("colour_adjust", "built_in"),
            ("glow", "built_in"),
            ("soft_shadow", "built_in"),
            ("block_wipe", "built_in"),
            ("green_screen", "built_in"),
            ("sparks", "built_in"),
            ("grade", "built_in"),
            ("impact", "built_in"),
            ("whoosh", "built_in"),
            ("rise", "built_in"),
            ("heartbeat", "built_in"),
            ("phone", "built_in"),
            ("filter", "built_in"),
            ("room", "built_in"),
            ("dusk", "library"),
            ("half_done", "library")
        ]
    );
    assert!(listed["effects"][16]["problem"].as_str().unwrap().contains("manifest"));
    let created = s.call("effect_create", json!({ "project": P, "path": listed["effects"][15]["path"] })).unwrap();
    assert_eq!((&created["name"], created["params"].as_array().unwrap().len()), (&json!("dusk"), 5));
    let sheet = s
        .call("effect_test", json!({ "project": P, "effect": "dusk", "output": "dusk.png", "clip": "v" }))
        .unwrap();
    // How long a frame takes is up to the card: the one of GitHub's Macs is shared, and now and then over what is said without a word.
    let warned = sheet["warnings"].as_array().unwrap().iter().any(|w| !cfg!(target_os = "macos") || !w.as_str().unwrap().starts_with("one 1080p frame takes"));
    assert!(!warned && sheet["order_independent"] == json!(true), "{sheet}");
    let added = s
        .call(
            "edit_apply",
            json!({ "project": P, "expected_revision": 1, "ops": [
        { "op": "add_effect", "clip": "v", "effect": "dusk", "id": "d", "params": { "falloff": "hard", "breathe": false, "centre": { "x": 0.2, "y": 0.4 } } },
        { "op": "set_keyframe", "clip": "v", "property": "effect", "effect": "d", "param": "centre", "at": 1, "value": { "x": 0.8, "y": 0.4 } }] }),
        )
        .unwrap();
    assert_eq!(
        added["ops"][0],
        json!({ "op": "add_effect", "clip": "v", "effect": "dusk", "hash": created["hash"], "params": { "amount": 0.5, "breathe": false, "centre": { "x": 0.2, "y": 0.4 }, "falloff": "hard", "tint": "#ffb46a" }, "id": "d", "index": 0 })
    );
    let png = s.call("render_png", json!({ "project": P, "output": "f.png", "frame": 10 })).unwrap();
    assert_eq!(png["reuse"]["rendered"], json!(1));
    // One bad file in the library hides none of the others, and is told of when it is the one asked for.
    std::fs::write(root.0.join("effects/a_binary.wgsl"), [0xffu8, 0xfe, 0x00, 0x80]).unwrap();
    std::fs::write(root.0.join("effects/b_huge.wgsl"), "/".repeat(200_000)).unwrap();
    assert_eq!(s.call("effect_read", json!({ "effect": "dusk" })).unwrap()["source"], json!(mine));
    assert_eq!(s.call("effect_read", json!({ "effect": "half_done" })).unwrap()["source"], json!("fn effect"));
    assert_eq!(s.call("effect_read", json!({ "effect": "nowhere" })).unwrap_err().0, "not_found");
    assert_eq!(s.call("effect_read", json!({ "effect": "b_huge" })).unwrap_err().0, "invalid_effect");
    assert_eq!(s.call("effect_read", json!({ "effect": "a_binary" })).unwrap_err().0, "io");
    // Read back from the project, it is the file, to copy into another one.
    assert_eq!(s.call("effect_read", json!({ "effect": "dusk", "project": P })).unwrap()["source"], json!(mine));
    // The copy for someone else carries the effect.
    s.call("project_export", json!({ "project": P, "output": "Handoff" })).unwrap();
    let copy = s.call("effect_list", json!({ "project": "Handoff/Handoff.toma" })).unwrap();
    assert!(copy["effects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "dusk" && e["hash"] == created["hash"]));
}

/// A few words can make the reader of WGSL ask for more memory than there is,
/// before anything can look at them. The library is read without being asked.
#[test]
fn text_that_eats_memory_costs_one_file() {
    let root = Root::new("memory");
    std::fs::create_dir(root.0.join("effects")).unwrap();
    let effect = "fn effect(uv: vec2f) -> vec4f { return sample(uv); }\n";
    let bomb = |name: &str, code: &str| {
        std::fs::write(
            root.0.join(format!("effects/{name}.wgsl")),
            file(name, "1", "\"picture\"", "", &format!("{code}\n{effect}")),
        )
        .unwrap()
    };
    bomb("a_large_number", "const X = -array<f32, 4000000000u>();");
    // No large number in sight.
    bomb("b_product", "const N = 65536u * 60000u;\nconst X = -array<f32, N>();");
    bomb("c_deep", &format!("const D = {}1{};", "(".repeat(20_000), ")".repeat(20_000)));
    std::fs::write(root.0.join("effects/fine.wgsl"), tint("1")).unwrap();
    let mut s = Server::start(&root, &[]);
    let listed = s.call("effect_list", json!({})).unwrap();
    let of = |name: &str| {
        listed["effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name || e["path"] == format!("effects/{name}.wgsl"))
            .unwrap_or_else(|| panic!("{name}: {listed}"))
            .clone()
    };
    for (name, says) in [("a_large_number", "256 MB"), ("b_product", "256 MB"), ("c_deep", "nested too deep")] {
        assert!(of(name)["problem"].as_str().is_some_and(|p| p.contains(says)), "{name}: {}", of(name));
    }
    assert!(of("wash")["problem"].is_null() && of("wash")["hash"].is_string());
    s.call("project_create", json!({ "project": P, "width": W, "height": H, "frame_rate": 30 }))
        .unwrap();
    let (code, _) = s
        .call("effect_create", json!({ "project": P, "path": "effects/a_large_number.wgsl" }))
        .unwrap_err();
    assert_eq!(code, "invalid_effect");
    s.call("effect_create", json!({ "project": P, "path": "effects/fine.wgsl" })).unwrap();
}

/// An effect that never ends cannot be stored. Were one to get past the
/// check, the call that draws it fails in time, and the engine, the project
/// and every other frame are as they were. Only ever run on a processor:
/// llvmpipe has no watchdog of its own, so nothing but the engine can stop
/// it, and no graphics card is put at risk.
// Only a build for tests can be asked to leave the guards out.
#[cfg_attr(not(debug_assertions), ignore)]
#[test]
fn an_endless_effect_costs_one_call() {
    let endless = file("endless", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f {\n    var x = uv.x;\n    loop {\n        x = fract(x * 1.7 + 0.1);\n        if (x > 2.0) { break; }\n    }\n    return vec4f(x);\n}\n");
    let root = Root::new("endless");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    let refused = ws.effect_create(P, Some(&endless), None).unwrap_err();
    assert!(
        refused.code == Code::InvalidEffect && refused.message.starts_with("line 7: this loop has no fixed end"),
        "{refused}"
    );
    drop(ws);

    let mut s = Server::start(
        &root,
        &[
            ("TOMADA_ADAPTER", "llvmpipe"),
            ("TOMADA_TEST_UNBOUNDED_EFFECTS", "1"),
            ("TOMADA_EFFECT_LIMIT_MS", "1500"),
        ],
    );
    match s.call("effect_create", json!({ "project": P, "source": endless })) {
        Err((_, message)) if message.contains("no usable graphics adapter") => return eprintln!("skipped: no llvmpipe here"),
        created => created.unwrap(),
    };
    let on = s
        .call(
            "edit_apply",
            json!({ "project": P, "expected_revision": made, "ops": [{ "op": "add_effect", "clip": "v", "effect": "endless", "id": "e" }] }),
        )
        .unwrap()["revision"]
        .clone();
    let png = |name: &str, revision: &Value| json!({ "project": P, "output": name, "frame": 10, "revision": revision, "clean": true });
    let start = Instant::now();
    let (code, message) = s.call("render_png", png("never.png", &on)).unwrap_err();
    assert!(
        code == "effect_failed" && message.contains("endless") && message.contains("1.5 s"),
        "{code}: {message}"
    );
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    assert!(!root.0.join("never.png").exists());
    // It is not tried again, and the engine goes on: the project, and frames the card draws.
    let start = Instant::now();
    assert_eq!(s.call("render_png", png("never.png", &on)).unwrap_err().0, "effect_failed");
    assert!(start.elapsed() < Duration::from_secs(1));
    let small = s.call("edit_apply", json!({ "project": P, "expected_revision": on, "ops": [{ "op": "update_effect", "clip": "v", "id": "e", "bypass": true }, { "op": "set_transform", "clip": "v", "scale": 0.5 }] })).unwrap()["revision"].clone();
    let drawn = s.call("render_png", png("after.png", &small)).unwrap();
    assert!(drawn["adapter"]["name"].as_str().unwrap().contains("llvmpipe"), "{drawn}");
    let replay = s.call("project_replay", json!({ "project": P })).unwrap();
    assert_eq!(replay["head_revision"], small);
    // The server ends when its input does, though the card is still busy.
    s.stdin = None;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = s.child.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the server did not end");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{status}");
}

/// A film with a 3D scene over a dissolve, graded as a whole, and an engine that draws it on a processor with
/// `env`: the engine, the film's revision, and a try at one frame of it. `None`: no such driver here.
fn graded(root: &Root, env: &[(&str, &str)], more: &[(&str, &str)]) -> Option<(Server, i64)> {
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    let clip = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.iter().find(|c| c.id == "v").unwrap().clone();
    drop(ws);
    let env: Vec<(&str, &str)> = [("TOMADA_ADAPTER", "llvmpipe")].into_iter().chain(env.iter().copied()).collect();
    let mut s = Server::start(root, &env);
    let ball = json!({ "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 }, "parts": { "ball": { "shape": "ball", "color": "#e02020" } } });
    let ops = json!([
        { "op": "split_clip", "id": "v", "at": clip.start.plus(clip.duration.over(Time::int(2)).unwrap()).unwrap(), "new_id": "w" },
        { "op": "add_transition", "transition": "dissolve", "from": "v", "to": "w", "before": "1/2", "after": "1/2" },
        { "op": "set_scene", "layer": "product", "scene": ball },
        { "op": "group_range", "group": "film", "clips": ["v", "w"], "layers": ["product"] },
        { "op": "add_effect", "group": "film", "effect": "grade", "id": "g", "params": { "shadows": "#4f7a94" } }
    ]);
    let mut head = match s.call("edit_apply", json!({ "project": P, "expected_revision": made, "ops": ops })) {
        Ok(done) => done["revision"].as_i64().unwrap(),
        Err(e) => panic!("{e:?}"),
    };
    for (name, code) in more {
        match s.call("effect_create", json!({ "project": P, "source": file(name, "1", "\"picture\"", "", code) })) {
            Err((_, message)) if message.contains("no usable graphics adapter") => return None,
            created => created.unwrap(),
        };
        let on = json!([{ "op": "add_effect", "clip": "v", "effect": name, "id": name }]);
        head = s.call("edit_apply", json!({ "project": P, "expected_revision": head, "ops": on })).unwrap()["revision"].as_i64().unwrap();
    }
    match draws(&mut s, head, 1) {
        Err((_, message)) if message.contains("no usable graphics adapter") => None,
        _ => Some((s, head)),
    }
}

fn draws(s: &mut Server, revision: i64, frame: i64) -> Result<Value, (String, String)> {
    s.call("render_png", json!({ "project": P, "output": format!("{revision}-{frame}.png"), "frame": frame, "revision": revision, "clean": true, "overwrite": true }))
}

const PLAIN: &str = "fn effect(uv: vec2f) -> vec4f { return sample(uv) * 0.9; }\n";

/// One frame that took long switched `grade` off for the rest of a render of hours. A limit no
/// frame can keep shows it: Tomada's own effects have none, and are not switched off by it.
#[test]
fn our_own_effects_are_never_switched_off_for_being_slow() {
    let root = Root::new("own-slow");
    let Some((mut s, head)) = graded(&root, &[("TOMADA_EFFECT_LIMIT_MS", "1")], &[]) else { return eprintln!("skipped: no llvmpipe here") };
    for frame in [20, 21] {
        draws(&mut s, head, frame).unwrap_or_else(|e| panic!("frame {frame}: {e:?}"));
    }
    let root = Root::new("own-held-up");
    let Some((mut s, head)) = graded(&root, &[("TOMADA_EFFECT_LIMIT_MS", "100"), ("TOMADA_TEST_SLOW", "grade:400")], &[]) else { return };
    for frame in [20, 21] {
        draws(&mut s, head, frame).unwrap_or_else(|e| panic!("frame {frame}: {e:?}"));
    }
}

/// What a scene, clips and other effects of the frame take is not the time of an agent's effect.
// Only a build for tests can be held up.
#[cfg_attr(not(debug_assertions), ignore)]
#[test]
fn an_effect_does_not_answer_for_the_time_of_others() {
    for slow in ["others:2500", "grade:2500"] {
        let root = Root::new(&format!("innocent-{}", &slow[..5]));
        let Some((mut s, head)) = graded(&root, &[("TOMADA_EFFECT_LIMIT_MS", "1500"), ("TOMADA_TEST_SLOW", slow)], &[("dimmer", PLAIN)]) else { return eprintln!("skipped: no llvmpipe here") };
        let start = Instant::now();
        draws(&mut s, head, 20).unwrap_or_else(|e| panic!("{slow}: {e:?}"));
        assert!(start.elapsed() > Duration::from_millis(2400), "{slow}: it was held up, {:?}", start.elapsed());
    }
}

/// A frame that never comes is given up, and no effect is switched off for it.
#[cfg_attr(not(debug_assertions), ignore)]
#[test]
fn a_frame_that_never_comes_is_no_effects_fault() {
    let root = Root::new("never-comes");
    let env = [("TOMADA_TEST_WHOLE_MS", "3000"), ("TOMADA_TEST_SLOW", "grade:6000")];
    let Some((mut s, head)) = graded(&root, &env, &[("dimmer", PLAIN)]) else { return eprintln!("skipped: no llvmpipe here") };
    // Each time the same: it is tried again.
    for _ in 0..2 {
        let start = Instant::now();
        let (code, message) = draws(&mut s, head, 20).unwrap_err();
        assert!(code == "render" && message.contains("was given up") && !message.contains("dimmer") && !message.contains("grade"), "{code}: {message}");
        assert!(start.elapsed() > Duration::from_secs(2), "{:?}", start.elapsed());
    }
}

/// wgpu stops waiting after a minute and says that all is done. An endless effect whose limit is longer must
/// not come through by that. Takes over a minute: run it by name after a change to how the card is waited for.
#[ignore]
#[test]
fn an_endless_effect_does_not_outlast_the_wait_of_wgpu() {
    let root = Root::new("outlasts");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    drop(ws);
    let endless = file("endless", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f {\n    var x = uv.x;\n    loop {\n        x = fract(x * 1.7 + 0.1);\n        if (x > 2.0) { break; }\n    }\n    return vec4f(x);\n}\n");
    let mut s = Server::start(&root, &[("TOMADA_ADAPTER", "llvmpipe"), ("TOMADA_TEST_UNBOUNDED_EFFECTS", "1"), ("TOMADA_EFFECT_LIMIT_MS", "66000")]);
    s.call("effect_create", json!({ "project": P, "source": endless })).unwrap();
    let on = json!([{ "op": "add_effect", "clip": "v", "effect": "endless", "id": "e" }]);
    let head = s.call("edit_apply", json!({ "project": P, "expected_revision": made, "ops": on })).unwrap()["revision"].as_i64().unwrap();
    let start = Instant::now();
    let (code, message) = draws(&mut s, head, 10).unwrap_err();
    assert!(code == "effect_failed" && message.contains("66.0 s"), "{code}: {message}");
    assert!((66..80).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
}

/// And one that does take too long is stopped as before, it alone, whatever else is in the frame.
#[cfg_attr(not(debug_assertions), ignore)]
#[test]
fn the_effect_that_takes_too_long_is_stopped_and_no_other() {
    let root = Root::new("guilty");
    let env = [("TOMADA_EFFECT_LIMIT_MS", "1000"), ("TOMADA_TEST_SLOW", "heavy:4000")];
    let Some((mut s, head)) = graded(&root, &env, &[("dimmer", PLAIN), ("heavy", PLAIN)]) else { return eprintln!("skipped: no llvmpipe here") };
    // Already refused by the first try: at once, and with its name alone.
    let start = Instant::now();
    let (code, message) = draws(&mut s, head, 20).unwrap_err();
    assert!(code == "effect_failed" && message.contains("heavy") && message.contains("1.0 s") && !message.contains("dimmer") && !message.contains("grade"), "{code}: {message}");
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    // The same frame without it has the other two.
    let light = s.call("edit_apply", json!({ "project": P, "expected_revision": head, "ops": [{ "op": "update_effect", "clip": "v", "id": "heavy", "bypass": true }] })).unwrap()["revision"].as_i64().unwrap();
    draws(&mut s, light, 20).unwrap();
}

/// A loop that is stopped as it runs is told of by the render it is in, each
/// time, and not kept in the cache as if nothing were wrong. A look of its own
/// that returns the same odd alpha is not taken for one.
#[cfg_attr(not(debug_assertions), ignore)]
#[test]
fn a_render_says_which_effect_ran_out_of_turns() {
    let root = Root::new("turns");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    drop(ws);
    let turning = file("turning", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f {\n    var c = sample(uv);\n    for (var i = 0.0; i < 100.0; i += 1.0) { if (uv.x < 0.5) { break; } c.r += 0.001; }\n    return c;\n}\n");
    let odd = file(
        "odd",
        "1",
        "\"picture\"",
        "",
        "fn effect(uv: vec2f) -> vec4f { return vec4f(sample(uv).rgb, -1000.0); }\n",
    );
    let mut s = Server::start(&root, &[("TOMADA_ADAPTER", "llvmpipe"), ("TOMADA_TEST_EFFECT_TURNS", "20")]);
    match s.call("effect_create", json!({ "project": P, "source": turning })) {
        Err((_, message)) if message.contains("no usable graphics adapter") => return eprintln!("skipped: no llvmpipe here"),
        created => created.unwrap(),
    };
    s.call("effect_create", json!({ "project": P, "source": odd })).unwrap();
    let seen = s.call("effect_test", json!({ "project": P, "effect": "odd", "output": "odd.png" })).unwrap();
    assert!(
        seen["cells"][0]["endless_pixels"].is_null() && seen["cells"][0]["clipped_pixels"].as_u64() > Some(0),
        "{seen}"
    );
    let on = s
        .call(
            "edit_apply",
            json!({ "project": P, "expected_revision": made, "ops": [
                { "op": "add_effect", "clip": "v", "effect": "colour_adjust", "id": "c" },
                { "op": "add_effect", "clip": "v", "effect": "turning", "id": "t" }
            ] }),
        )
        .unwrap()["revision"]
        .clone();
    let told = |reply: &Value| {
        let all = reply["warnings"].as_array().cloned().unwrap_or_default();
        let of: Vec<&str> = all.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("did not end")).collect();
        assert!(of.len() < 2 && of.iter().all(|w| w.contains("\"turning\"")), "{reply}");
        of.len() == 1
    };
    for name in ["one.png", "two.png"] {
        let reply = s.call("render_png", json!({ "project": P, "output": name, "frame": 10 })).unwrap();
        let png = tomada::image::decode_png(&std::fs::read(root.0.join(name)).unwrap()).unwrap();
        let px = |x: usize| &png.data[(20 * W + x) * 4..][..3];
        assert!(px(W - 5) == [255, 0, 255] && px(5) != [255, 0, 255], "{name}");
        assert!(told(&reply), "{name}: {reply}");
    }
    let range = json!({ "project": P, "output": "range.mkv", "start": 0, "end": "1/5" });
    assert!(told(&s.call("render_range", range).unwrap()));
    // Without it nothing is said.
    s.call(
        "edit_apply",
        json!({ "project": P, "expected_revision": on, "ops": [{ "op": "update_effect", "clip": "v", "id": "t", "bypass": true }] }),
    )
    .unwrap();
    assert!(!told(
        &s.call("render_png", json!({ "project": P, "output": "three.png", "frame": 10 })).unwrap()
    ));
}

/// A helper that nobody is left to end, ends by itself.
#[test]
fn a_helper_ends_without_its_engine() {
    use std::process::{Command, Stdio};
    let start = Instant::now();
    let mut helper = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
        .arg("--check-effect")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // Its input stays open, as when what it reads takes for ever.
    let _held = helper.stdin.take();
    let status = loop {
        if let Some(status) = helper.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(30) {
            helper.kill().unwrap();
            panic!("still there");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(4));
}

/// `soft` is the engine's own Gaussian, on a clip and round a layer.
#[test]
fn a_soft_copy_is_the_blur() {
    let root = Root::new("soft");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    let source = file("softly", "1", "\"picture\"", "", "fn effect(uv: vec2f) -> vec4f { return soft(uv); }\n").replacen(
        "\"params\"",
        "\"reach\": 12, \"soft\": 12, \"params\"",
        1,
    );
    ws.effect_create(P, Some(&source), None).unwrap();
    edit(
        &mut ws,
        json!([{ "op": "set_keyframes", "layer": "card", "property": "rotation", "keys": [{ "at": 0, "value": 30 }] }]),
    );
    for on in [json!({ "layer": "card" }), json!({ "clip": "v" })] {
        let drawn = [json!({ "effect": "softly" }), json!({ "effect": "blur", "radius": 12 })].map(|effect| {
            let mut op = json!({ "op": "add_effect", "id": "s" });
            for part in [&on, &effect] {
                op.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());
            }
            let r = edit(&mut ws, json!([op]));
            let rgb = frame(&mut ws, r, 10);
            let mut op = json!({ "op": "remove_effect", "id": "s" });
            op.as_object_mut().unwrap().extend(on.as_object().unwrap().clone());
            edit(&mut ws, json!([op]));
            rgb
        });
        assert!(drawn[0].iter().zip(&drawn[1]).all(|(a, b)| a.abs_diff(*b) <= 1), "{on}");
    }
}

/// A soft copy stops growing at the widest blur there is, and that is said.
#[test]
fn a_soft_copy_at_its_widest_is_told() {
    let root = Root::new("widest");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    let warned = |ws: &mut Workspace| {
        ws.effect_test_on(P, "glow", "w.png", None, Some("card"), true)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("stops growing"))
    };
    assert!(!warned(&mut ws));
    // Its default radius of 40 fits at 1.3 times, though its largest would not.
    edit(
        &mut ws,
        json!([{ "op": "set_keyframes", "layer": "card", "property": "scale", "keys": [{ "at": 0, "value": 1.3 }] }]),
    );
    assert!(!warned(&mut ws));
    edit(
        &mut ws,
        json!([{ "op": "set_keyframes", "layer": "card", "property": "scale", "keys": [{ "at": 0, "value": 6 }] }]),
    );
    assert!(warned(&mut ws));
}

/// Light beside the ink in its colour, and a shadow where it is said to fall.
#[test]
fn glow_and_soft_shadow_draw_round_words_and_pictures() {
    let root = Root::new("ready");
    let mut ws = root.workspace();
    let (_, below) = card(&root, &mut ws);
    let sum = |c: [u8; 3]| c.iter().map(|v| *v as i32).sum::<i32>();
    let on = edit(
        &mut ws,
        json!([{ "op": "add_effect", "layer": "card", "effect": "glow", "id": "g", "params": { "radius": 12 } }]),
    );
    let lit = frame(&mut ws, on, 10);
    // The card is 40 x 20 at 30, 20, orange.
    assert!(sum(at(&lit, 74, 30)) > sum(at(&below, 74, 30)) + 30 && at(&lit, 110, 60) == at(&below, 110, 60));
    let (glow, was) = (at(&lit, 74, 30), at(&below, 74, 30));
    assert!(
        glow[0] as i32 - was[0] as i32 > glow[2] as i32 - was[2] as i32,
        "light of the ink's colour: {was:?} to {glow:?}"
    );
    let none = edit(
        &mut ws,
        json!([{ "op": "update_effect", "layer": "card", "id": "g", "params": { "strength": 0 } }]),
    );
    let still = frame(&mut ws, none, 10);
    assert!(at(&still, 74, 30) == at(&below, 74, 30) && near(at(&still, 50, 30), [255.0, 128.0, 64.0], 1.0));

    let shadow = json!({ "radius": 9, "offset": { "x": 6, "y": 8 }, "opacity": 1 });
    let on = edit(
        &mut ws,
        json!([{ "op": "remove_effect", "layer": "card", "id": "g" }, { "op": "add_effect", "layer": "card", "effect": "soft_shadow", "id": "s", "params": shadow }]),
    );
    let shaded = frame(&mut ws, on, 10);
    assert!(sum(at(&shaded, 55, 42)) * 2 < sum(at(&below, 55, 42)) && at(&shaded, 55, 15) == at(&below, 55, 15));
    assert!(near(at(&shaded, 50, 30), [255.0, 128.0, 64.0], 1.0));

    // The same behind a clip that is smaller than the frame, turned or not: past its edge.
    let light = ws.media_import(P, "flat.mkv").unwrap().hash;
    let busy = ws.media_import(P, "busy.mkv").unwrap().hash;
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[add_clip("small", &busy, 1, Time::ZERO)], None, None).unwrap();
    assert!(!light.is_empty());
    for rotation in [0, 25] {
        let plain = edit(
            &mut ws,
            json!([{ "op": "remove_effect", "layer": "card", "id": "s" }, { "op": "set_transform", "clip": "small", "scale": 0.4, "x": 12, "rotation": rotation }]),
        );
        let bare = frame(&mut ws, plain, 10);
        let shadow = json!({ "radius": 30, "offset": { "x": 0, "y": 30 }, "opacity": 1 });
        let on = edit(
            &mut ws,
            json!([{ "op": "add_effect", "clip": "small", "effect": "soft_shadow", "id": "s", "params": shadow }]),
        );
        let shaded = frame(&mut ws, on, 10);
        // Its middle is at 76, 36, and it is 51 x 29; the shadow falls 12 pixels lower.
        assert!(
            sum(at(&shaded, 76, 57)) + 60 < sum(at(&bare, 76, 57)),
            "{rotation}: {:?} {:?}",
            at(&shaded, 76, 57),
            at(&bare, 76, 57)
        );
        let inside = [(76, 36), (70, 32), (84, 40)];
        assert!(inside.iter().all(|(x, y)| near(at(&shaded, *x, *y), at(&bare, *x, *y).map(f64::from), 2.0)));
        assert!(at(&shaded, 5, 5) == at(&bare, 5, 5));
        edit(
            &mut ws,
            json!([{ "op": "remove_effect", "clip": "small", "id": "s" }, { "op": "add_effect", "layer": "card", "effect": "soft_shadow", "id": "s" }]),
        );
    }
}

/// Every effect that comes with the engine keeps to what it says of itself.
#[test]
fn the_ready_made_effects_pass_their_own_test() {
    let root = Root::new("own");
    let mut ws = root.workspace();
    project(&mut ws);
    for name in ["glow", "soft_shadow", "block_wipe", "green_screen", "sparks"] {
        let seen = ws.effect_test(P, name, "own.png", None, true).unwrap();
        assert!(seen.warnings.iter().all(|w| w.contains("ms; Tomada's own")), "{name}: {:?}", seen.warnings);
        assert!(
            seen.cells.iter().all(|c| c.cut_pixels + c.misread_pixels + c.invalid_pixels == 0),
            "{name}: {:?}",
            seen.cells
        );
    }
}

/// A film with `below` on the lowest track and a thing before a screen above it.
fn before_a_screen(root: &Root, ws: &mut Workspace, screen: &str, more: &str) -> i64 {
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("color={screen}:size=128x72:rate=30:duration=3,format=rgb24,drawbox=x=40:y=20:w=40:h=30:color=0xd08040:t=fill{more}"))
        .args(["-c:v", "ffv1"])
        .arg(root.0.join("screen.mkv"))
        .status()
        .unwrap();
    assert!(made.success());
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let below = ws.media_import(P, "flat.mkv").unwrap().hash;
    let screen = ws.media_import(P, "screen.mkv").unwrap().hash;
    ws.edit_apply(P, 0, &[add_clip("below", &below, 0, Time::ZERO), add_clip("v", &screen, 1, Time::ZERO)], None, None).unwrap().revision
}

#[test]
fn a_green_or_blue_screen_goes_and_what_stands_before_it_stays() {
    // The second is in shade and paler than the colour asked for.
    for (screen, key) in [("0x00b140", "#00b140"), ("0x1c7038", "#00b140"), ("0x1030c0", "#0047bb")] {
        let root = Root::new(&format!("screen-{screen}"));
        let mut ws = root.workspace();
        before_a_screen(&root, &mut ws, screen, "");
        let on = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "green_screen", "id": "k", "params": { "key": key } }]));
        let seen = frame(&mut ws, on, 10);
        for (x, y) in [(3, 3), (20, 40), (120, 60)] {
            assert!(near(at(&seen, x, y), [32.0, 96.0, 192.0], 2.0), "{screen} at {x}, {y}: {:?}", at(&seen, x, y));
        }
        assert!(near(at(&seen, 60, 35), [208.0, 128.0, 64.0], 2.0), "{screen}: {:?}", at(&seen, 60, 35));
        let matte = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "k", "params": { "view": "matte" } }]));
        let matte = frame(&mut ws, matte, 10);
        assert_eq!((at(&matte, 3, 3), at(&matte, 60, 35)), ([0; 3], [255; 3]), "{screen}");
    }
}

/// A thing in shade that is green like the screen, as dark metal before it is.
#[test]
fn what_mirrors_the_screen_dimly_stays_when_asked() {
    let root = Root::new("mirror");
    let mut ws = root.workspace();
    let more = ",drawbox=x=96:y=20:w=16:h=16:color=0x0e4018:t=fill";
    before_a_screen(&root, &mut ws, "0x00b140", more);
    let (screen, dull, thing) = ((3, 3), (104, 28), (45, 25));
    let mut look = |ops: Value| {
        let on = edit(&mut ws, ops);
        frame(&mut ws, on, 10)
    };
    let three = |f: &[u8]| [screen, dull, thing].map(|(x, y)| at(f, x, y));
    let plain = look(json!([{ "op": "add_effect", "clip": "v", "effect": "green_screen", "id": "k", "params": { "key": "#00b140", "view": "matte" } }]));
    assert_eq!(three(&plain), [[0; 3], [0; 3], [255; 3]], "as before");
    let shade = look(json!([{ "op": "update_effect", "clip": "v", "id": "k", "params": { "shade": 0.6 } }]));
    assert_eq!(three(&shade), [[0; 3], [255; 3], [255; 3]], "the dull thing");
}

/// A burst belongs to its layer: it moves with it, and each frame is the same
/// however one comes to it.
#[test]
fn sparks_follow_from_the_seed_and_the_time_alone() {
    let root = Root::new("sparks");
    let mut ws = root.workspace();
    let (_, below) = card(&root, &mut ws);
    // The card is 20 pixels high and lies from row 20 to 40; the sparks fly past it.
    let on = edit(
        &mut ws,
        json!([{ "op": "set_layer", "layer": "card", "start": "1/3" }, { "op": "add_effect", "layer": "card", "effect": "sparks", "id": "s", "params": { "speed": 5, "thickness": 20 } }]),
    );
    assert!(frame(&mut ws, on, 9) == below, "nothing before the layer is there");
    let changed = |f: &[u8]| (0..W * H).filter(|i| (i / W < 20 || i / W > 40) && f[i * 3..i * 3 + 3] != below[i * 3..i * 3 + 3]).count();
    let forward: Vec<Vec<u8>> = (12..20).map(|k| frame(&mut ws, on, k)).collect();
    assert!(changed(&forward[7]) > 40, "{} pixels", changed(&forward[7]));
    ws.cache_clear();
    for k in [19, 12, 15] {
        assert!(frame(&mut ws, on, k) == forward[k as usize - 12], "frame {k}");
    }
    // Half a second later and blue: one edit.
    let later = edit(&mut ws, json!([{ "op": "set_layer", "layer": "card", "start": "5/6" }]));
    assert!(frame(&mut ws, later, 31) == forward[4], "the same burst, 15 frames on");
    let blue = edit(&mut ws, json!([{ "op": "update_effect", "layer": "card", "id": "s", "params": { "color": "#2060ff" } }]));
    let blue = frame(&mut ws, blue, 34);
    let sum = |f: &[u8], c: usize| (0..W * H).filter(|i| i / W > 42).map(|i| f[i * 3 + c] as i64).sum::<i64>();
    assert!(sum(&blue, 2) > sum(&forward[7], 2) && sum(&blue, 0) < sum(&forward[7], 0));
}

/// Sparks fall on a ground, leap up from it and never go below.
#[test]
fn sparks_bounce_on_the_ground() {
    let root = Root::new("ground");
    let mut ws = root.workspace();
    card(&root, &mut ws);
    let bare = edit(&mut ws, json!([{ "op": "remove_layer", "id": "card" }]));
    let below = frame(&mut ws, bare, 10);
    let rows = |f: &[u8]| (0..H).map(|y| (0..W).filter(|x| { let i = (y * W + x) * 3; f[i..i + 3] != below[i..i + 3] }).count()).collect::<Vec<_>>();
    // All of them thrown down, from a sixth of the way.
    let params = json!({ "at": { "x": 0.5, "y": 0.17 }, "direction": 180, "spread": 60, "speed": 0.5, "gravity": 1.5, "life": 3, "thickness": 10 });
    let on = edit(&mut ws, json!([{ "op": "add_vector", "id": "s", "effect": "sparks", "params": params, "duration": 3 }]));
    let through = rows(&frame(&mut ws, on, 24));
    assert!(through[50..].iter().sum::<usize>() > 10, "without one they are past it: {through:?}");
    let on = edit(&mut ws, json!([{ "op": "update_effect", "layer": "s", "id": "s", "params": { "ground": 0.5 } }]));
    let mut leapt = 0;
    for k in [15, 18, 21, 24, 30, 45, 54] {
        let seen = rows(&frame(&mut ws, on, k));
        // The ground is row 36, and the light of a spark on it reaches a little farther.
        assert_eq!(seen[41..].iter().sum::<usize>(), 0, "frame {k}: {seen:?}");
        // By then the slowest have landed.
        leapt += if k >= 24 { seen[..33].iter().sum::<usize>() } else { 0 };
    }
    assert!(leapt > 10, "they leap up from it");
    let there = frame(&mut ws, on, 24);
    ws.cache_clear();
    assert!(frame(&mut ws, on, 24) == there, "each frame by itself");
    // With hardly any weight they leap higher than they ever flew in the air, and none is cut off.
    let light = json!({ "at": { "x": 0.5, "y": 0.95 }, "ground": 0.95, "speed": 1.2, "gravity": 0.05, "life": 6, "count": 200, "thickness": 5 });
    let on = edit(&mut ws, json!([{ "op": "update_effect", "layer": "s", "id": "s", "params": light }]));
    let seen = rows(&frame(&mut ws, on, 48));
    assert!(seen[..9].iter().sum::<usize>() > 3, "{seen:?}");
}

#[test]
fn a_grade_moves_the_part_of_the_tones_it_names() {
    let root = Root::new("grade");
    let mut ws = root.workspace();
    let (made, _) = project(&mut ws);
    let plain = frame(&mut ws, made, 10);
    let on = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": "grade", "id": "g" }]));
    assert!(frame(&mut ws, on, 10) == plain, "at its defaults it changes nothing");
    let luma = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let teal = [0.0, 96.0 / 255.0, 128.0 / 255.0];
    let on = edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "g", "params": { "shadows": "#006080", "highlight_level": 0.5, "amount": 0.8 } }]));
    for (got, was) in frame(&mut ws, on, 10).chunks_exact(3).zip(plain.chunks_exact(3)) {
        let c = [was[0], was[1], was[2]].map(|v| v as f64 / 255.0);
        let light = luma(c);
        let want = [0, 1, 2].map(|i| {
            let shift = (1.0 - light).powi(2) * 0.5 * (teal[i] - luma(teal)) + light * light * 0.15;
            (c[i] + shift * 0.8).clamp(0.0, 1.0) * 255.0
        });
        assert!(near([got[0], got[1], got[2]], want, 1.0), "{was:?} became {got:?}, not {want:?}");
    }
}

/// A name the engine takes later is still the project's where it was there before.
#[test]
fn a_projects_own_effect_keeps_a_name_the_engine_takes_later() {
    let root = Root::new("own-names");
    let mut ws = root.workspace();
    project(&mut ws);
    for name in ["green_screen", "sparks", "grade"] {
        let own = |version: &str, by: &str| file(name, version, "\"picture\"", AMOUNT, &format!("fn effect(uv: vec2f) -> vec4f {{\n    let c = sample(uv);\n    return vec4f(c.{by}, c.a) * vec4f(vec3f(1.0 - params.amount), 1.0);\n}}\n"));
        let first = ws.effect_create(P, Some(&own("1", "bgr")), None).unwrap();
        let on = edit(&mut ws, json!([{ "op": "add_effect", "clip": "v", "effect": name, "id": "e" }]));
        assert_eq!(effect(&mut ws).hash.as_deref(), Some(first.hash.as_str()), "{name}: the project's, not the engine's");
        let seen = frame(&mut ws, on, 10);
        let mut again = root.workspace();
        again.cache_clear();
        assert!(again.render_frame_pixels(P, Some(on), 10).unwrap().1 == seen, "{name}: the same after opening it again");
        assert!(again.effect_read(name, Some(P)).unwrap().source.unwrap().contains("c.bgr"), "{name}");
        // And its maker can go on with it.
        let second = ws.effect_create(P, Some(&own("2", "grb")), None).unwrap();
        edit(&mut ws, json!([{ "op": "update_effect", "clip": "v", "id": "e", "effect": name }]));
        assert_eq!(effect(&mut ws).hash.as_deref(), Some(second.hash.as_str()), "{name}");
        edit(&mut ws, json!([{ "op": "remove_effect", "clip": "v", "id": "e" }]));
    }
}

/// An effect that draws from nothing has a layer of its own, made and undone in one.
#[test]
fn a_layer_can_be_nothing_but_what_an_effect_draws() {
    let root = Root::new("made");
    let mut ws = root.workspace();
    let (_, busy) = project(&mut ws);
    assert!(!busy.is_empty());
    let half = file("half", "1", "", TINT, "fn effect(uv: vec2f) -> vec4f {\n    return vec4f(params.tint, select(0.0, 0.5, uv.x < 0.5));\n}\n").replace("\"filter\"", "\"generator\"");
    ws.effect_create(P, Some(&half), None).unwrap();
    let bare = ws.project_status(P, None).unwrap().revision;
    let below = frame(&mut ws, bare, 40);
    let made = edit(&mut ws, json!([{ "op": "add_vector", "id": "wash", "effect": "half", "start": 1, "duration": "1/2", "params": { "tint": "#ff0000" } }]));
    assert!(frame(&mut ws, made, 29) == frame(&mut ws, bare, 29) && frame(&mut ws, made, 45) == frame(&mut ws, bare, 45));
    let seen = frame(&mut ws, made, 40);
    for (x, y) in [(3, 3), (60, 70), (30, 40)] {
        let was = at(&below, x, y).map(f64::from);
        assert!(near(at(&seen, x, y), [(was[0] + 255.0) / 2.0, was[1] / 2.0, was[2] / 2.0], 1.5), "{was:?} {:?}", at(&seen, x, y));
        assert_eq!(at(&seen, 127 - x, y), at(&below, 127 - x, y), "the other half");
    }
    // What is stored are ops of their own, and one undo takes both back.
    let undone = ws.edit_undo(P, made).unwrap().revision;
    assert!(ws.project_status(P, None).unwrap().state.layers.is_empty() && frame(&mut ws, undone, 40) == below);
    // A filter has nothing to draw on there; on a shape it has.
    assert!(refused(&mut ws, json!([{ "op": "add_vector", "effect": "glow" }])).message.contains("nothing for \"glow\" to draw on"));
    assert!(refused(&mut ws, json!([{ "op": "add_vector", "path": "M0 0H9V9H0Z", "params": { "radius": 3 } }])).message.contains("params with effect"));
    let lit = edit(&mut ws, json!([{ "op": "add_vector", "id": "bar", "path": "M20 20H60V40H20Z", "effect": "glow", "params": { "radius": 9 } }]));
    let state = ws.project_status(P, None).unwrap().state;
    assert_eq!((state.layers.len(), state.layers[0].staging().unwrap().effects[0].id.as_str()), (1, "bar"));
    assert_eq!(at(&frame(&mut ws, lit, 10), 40, 30), [255; 3]);
}

/// A generator asked at four places of a pixel has as much of an edge as the pixel has, in the same way in every frame. A
/// draft asks in the middle, and is what it would be without.
#[test]
fn a_generator_with_samples_has_smooth_edges() {
    let root = Root::new("samples");
    let mut ws = root.workspace();
    project(&mut ws);
    let bare = ws.project_status(P, None).unwrap().revision;
    // Red up to a third into pixel 64, and from there on nothing, which is green: none of that may be seen.
    let edge = |name: &str, more: &str| file(name, "1", "", "", "fn effect(uv: vec2f) -> vec4f {\n    return select(vec4f(0.0, 1.0, 0.0, 0.0), vec4f(1.0, 0.0, 0.0, 1.0), uv.x * size.x < 64.3);\n}\n").replace("\"filter\"", &format!("\"generator\"{more}"));
    ws.effect_create(P, Some(&edge("rough", "")), None).unwrap();
    ws.effect_create(P, Some(&edge("smooth", ", \"samples\": 4")), None).unwrap();
    let below = frame(&mut ws, bare, 40);
    let on = |ws: &mut Workspace, effect: &str| edit(ws, json!([{ "op": "add_vector", "id": effect, "effect": effect }]));
    let draft = |ws: &mut Workspace, name: &str| {
        ws.execute(serde_json::from_value(json!({ "tool": "render_range", "args": { "project": P, "start": 1, "end": "31/30", "output": name, "scale": 0.5 } })).unwrap()).unwrap();
        Command::new("ffmpeg").current_dir(&root.0).args(["-v", "error", "-i", name, "-map", "0:v", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap().stdout
    };
    let made = on(&mut ws, "rough");
    let rough = frame(&mut ws, made, 40);
    let quick = draft(&mut ws, "rough.mkv");
    ws.edit_undo(P, made).unwrap();
    let made = on(&mut ws, "smooth");
    for k in [40, 41] {
        let (seen, was) = (frame(&mut ws, made, k), frame(&mut ws, bare, k));
        for y in [3, 36, 70] {
            assert_eq!((at(&seen, 63, y), at(&seen, 65, y)), ([255, 0, 0], at(&was, 65, y)));
            let was = at(&was, 64, y).map(f64::from);
            assert!(near(at(&seen, 64, y), [255.0 * 0.25 + was[0] * 0.75, was[1] * 0.75, was[2] * 0.75], 1.5), "{was:?} {:?}", at(&seen, 64, y));
        }
    }
    assert_eq!(at(&rough, 64, 36), at(&below, 64, 36));
    assert!(!quick.is_empty() && draft(&mut ws, "smooth.mkv") == quick, "a draft is the same with and without");
    // A frame that is in no cache, drawn right after the draft of the same still picture.
    let after = ws.render_frame_pixels(P, Some(made), 50).unwrap().1;
    assert!(after == ws.render_frame_pixels_clean(P, Some(made), 50).unwrap().1 && at(&after, 64, 36) != at(&frame(&mut ws, bare, 50), 64, 36), "it leaves nothing for the film");

    // Turned by a quarter and half as large, the edge is level, and goes a quarter into row 36: the topmost place alone is in it.
    let turned = edit(&mut ws, json!([
        { "op": "set_keyframes", "layer": "smooth", "property": "rotation", "keys": [{ "at": 0, "value": 90 }] },
        { "op": "set_keyframes", "layer": "smooth", "property": "scale", "keys": [{ "at": 0, "value": 0.5 }] }
    ]));
    let (seen, was) = (frame(&mut ws, turned, 40), frame(&mut ws, bare, 40));
    assert_eq!((at(&seen, 64, 35), at(&seen, 64, 37)), ([255, 0, 0], at(&was, 64, 37)));
    let below = at(&was, 64, 36).map(f64::from);
    assert!(near(at(&seen, 64, 36), [255.0 * 0.25 + below[0] * 0.75, below[1] * 0.75, below[2] * 0.75], 1.5), "{below:?} {:?}", at(&seen, 64, 36));
}

/// What a sample leaves in Tomada's own values the next does not find, and one that is no number makes no hole.
#[test]
fn each_sample_of_a_pixel_stands_alone() {
    let root = Root::new("samples-alone");
    let mut ws = root.workspace();
    project(&mut ws);
    let made = |name: &str, code: &str| file(name, "1", "\"time\", \"seed\"", AMOUNT, code).replace("\"filter\"", "\"generator\", \"samples\": 4");
    // Each sees the time, the size and the amount as they are, and changes them for whoever comes.
    ws.effect_create(P, Some(&made("greedy", "fn effect(uv: vec2f) -> vec4f {\n    let seen = vec4f(params.amount * 2.0, size.x / 256.0, time / 4.0, 1.0);\n    time += 1.0; seed = 0.0; size = size * 2.0; params.amount = 0.0;\n    return seen;\n}\n")), None).unwrap();
    // No number at one of the four places of column 64, and white at the others.
    ws.effect_create(P, Some(&made("holed", "fn effect(uv: vec2f) -> vec4f {\n    let x = uv.x * size.x - 64.0;\n    let bad = x > 0.8 && x < 1.0;\n    let none = select(1.0, 0.0, bad);\n    return vec4f(1.0, 1.0, 1.0, none / none);\n}\n")), None).unwrap();
    let on = edit(&mut ws, json!([{ "op": "add_vector", "id": "greedy", "effect": "greedy", "start": 0, "duration": 2 }]));
    let px = frame(&mut ws, on, 30);
    assert!(near(at(&px, 60, 30), [127.5, 127.5, 63.75], 1.5), "{:?}", at(&px, 60, 30));
    let bare = ws.edit_undo(P, on).unwrap().revision;
    let below = at(&frame(&mut ws, bare, 30), 64, 30).map(f64::from);
    let on = edit(&mut ws, json!([{ "op": "add_vector", "id": "holed", "effect": "holed" }]));
    let px = frame(&mut ws, on, 30);
    assert_eq!(at(&px, 70, 30), [255; 3]);
    assert!(near(at(&px, 64, 30), below.map(|b| 255.0 * 0.75 + b * 0.25), 1.5), "{below:?} {:?}", at(&px, 64, 30));
}

/// A group that fades keeps its light on the film: no frame differs in kind
/// from the one before.
#[test]
fn a_blend_goes_on_while_its_group_fades() {
    let root = Root::new("fading");
    let mut ws = root.workspace();
    let (_, busy) = project(&mut ws);
    assert!(!busy.is_empty());
    let bare = ws.project_status(P, None).unwrap().revision;
    for blend in ["add", "multiply"] {
        let made = edit(
            &mut ws,
            json!([
                { "op": "add_vector", "id": "a", "path": "M20 10H100V60H20Z", "fill": "#404040", "group": "g" },
                { "op": "add_vector", "id": "b", "path": "M60 5H70V65H60Z", "fill": "#a0a0a0", "group": "g" },
                { "op": "set_layer", "layer": "a", "blend": blend },
                { "op": "set_group", "group": "g", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 1 }, { "at": 2, "value": 0 }] }] } ]),
        );
        for k in [0i64, 1, 20, 40] {
            let (below, seen) = (frame(&mut ws, bare, k), frame(&mut ws, made, k));
            let faded = 1.0 - k as f64 / 60.0;
            let (was, s) = (at(&below, 30, 30).map(|v| v as f64 / 255.0), 64.0 / 255.0);
            let want = was.map(|b| if blend == "add" { b + s * faded } else { b * (1.0 - faded + s * faded) }.min(1.0) * 255.0);
            assert!(near(at(&seen, 30, 30), want, 1.6), "{blend}, frame {k}: {:?}, not {want:?}", at(&seen, 30, 30));
        }
        edit(&mut ws, json!([{ "op": "remove_group", "group": "g" }]));
    }
}

/// Each blend is the sum it is known by, on the picture and inside a group
/// that is drawn as one, whose own effect changes nothing.
#[test]
fn a_blend_says_how_a_layer_lies_on_what_is_below() {
    let root = Root::new("blends");
    let mut ws = root.workspace();
    let (_, busy) = project(&mut ws);
    assert!(!busy.is_empty());
    let bare = ws.project_status(P, None).unwrap().revision;
    let below = frame(&mut ws, bare, 10);
    let on = edit(
        &mut ws,
        json!([{ "op": "add_vector", "id": "card", "path": "M20 10H100V60H20Z", "fill": "#6040c0", "opacity": 0.75 }]),
    );
    let plain = frame(&mut ws, on, 10);
    let ink = [0x60, 0x40, 0xc0].map(|v| v as f64 / 255.0);
    let mut hashes = std::collections::HashSet::from([ws.project_status(P, None).unwrap().state_hash]);
    for grouped in [false, true] {
        if grouped {
            edit(&mut ws, json!([{ "op": "group_range", "group": "all", "clips": ["v"], "layers": ["card"] }, { "op": "add_effect", "group": "all", "effect": "grade", "id": "g" }]));
        }
        for (blend, sum) in [
            ("add", (|b, s, a| b + s * a) as fn(f64, f64, f64) -> f64),
            ("screen", |b, s, a| b + s * a - b * s * a),
            ("multiply", |b, s, a| b * (1.0 - a) + b * s * a),
            ("normal", |b, s, a| b * (1.0 - a) + s * a),
        ] {
            let made = edit(&mut ws, json!([{ "op": "set_layer", "layer": "card", "blend": blend }]));
            hashes.insert(ws.project_status(P, None).unwrap().state_hash);
            let seen = frame(&mut ws, made, 10);
            for (x, y) in [(25, 15), (60, 35), (95, 55), (5, 5), (110, 40)] {
                let was = at(&below, x, y).map(|v| v as f64 / 255.0);
                let inside = x > 20 && x < 100;
                let want = [0, 1, 2].map(|i| if inside { sum(was[i], ink[i], 0.75).min(1.0) * 255.0 } else { was[i] * 255.0 });
                assert!(near(at(&seen, x, y), want, 1.5), "{blend}, in a group: {grouped}, at {x}, {y}: {:?}, not {want:?}", at(&seen, x, y));
            }
            ws.cache_clear();
            assert!(frame(&mut ws, made, 10) == seen, "{blend}: the same drawn again");
            if blend == "normal" && !grouped {
                assert!(seen == plain, "normal is as it was");
            }
        }
    }
    assert_eq!(hashes.len(), 8, "a blend is part of the state, and normal is as if it was never set");
    // Undo brings the blend before back.
    let add = edit(&mut ws, json!([{ "op": "set_layer", "layer": "card", "blend": "add" }]));
    ws.edit_undo(P, add).unwrap();
    assert!(ws.project_status(P, None).unwrap().state.layers[0].staging().unwrap().blend.is_normal());
    assert!(refused(&mut ws, json!([{ "op": "set_layer", "layer": "card", "blend": "normal" }])).message.contains("changes nothing"));
}

/// Two clips that meet at 2 s, and what is needed to name them.
fn cut(ws: &mut Workspace) -> i64 {
    let (_, busy) = project(ws);
    let flat = ws.media_import(P, "flat.mkv").unwrap().hash;
    assert_ne!(busy, flat);
    let head = ws.project_status(P, None).unwrap().revision;
    ws.edit_apply(P, head, &[add_clip("w", &flat, 0, Time::int(2))], None, None).unwrap().revision
}

/// A transition by an effect file: it starts and ends on the clips' own
/// pictures, moves on in every frame, and is an edit like any other.
#[test]
fn block_wipe_opens_the_next_picture() {
    let root = Root::new("wipe");
    let mut ws = root.workspace();
    let bare = cut(&mut ws);
    let refused_with = |ws: &mut Workspace, op: Value, says: &str| {
        let e = refused(ws, json!([op]));
        assert!(e.message.contains(says), "{says}: {e}");
    };
    let add = |name: &str, params: Value| json!({ "op": "add_transition", "transition": name, "from": "v", "to": "w", "before": "1/2", "after": "1/2", "id": "t", "params": params });
    refused_with(&mut ws, add("glow", json!({})), "no transition but a filter");
    refused_with(&mut ws, add("swirl", json!({})), "has no effect \"swirl\"");
    refused_with(&mut ws, add("block_wipe", json!({ "blocks": 400 })), "blocks is a number from 1 to 40");
    refused_with(&mut ws, add("dissolve", json!({ "blocks": 4 })), "a dissolve has no hash or params");
    refused_with(&mut ws, json!({ "op": "add_effect", "clip": "v", "effect": "block_wipe" }), "add_transition");
    let on = edit(&mut ws, json!([add("block_wipe", json!({ "blocks": 6, "scatter": 0.5 }))]));
    let stored = ws.project_status(P, None).unwrap().state.timeline.unwrap().transitions[0].clone();
    assert!(stored.hash.is_some() && stored.params.len() == 4 && stored.transition.as_str() == "block_wipe");

    // Frames 45 up to 75. Its first is the picture going out, and just past its end is the one coming in.
    let frames: Vec<Vec<u8>> = (44..76).map(|k| frame(&mut ws, on, k)).collect();
    let was = |ws: &mut Workspace, k: i64| frame(ws, bare, k);
    assert!(frames[0] == was(&mut ws, 44) && frames[1] == was(&mut ws, 45) && frames[31] == was(&mut ws, 75));
    let of_next = |rgb: &[u8]| {
        rgb.chunks_exact(3)
            .filter(|px| near([px[0], px[1], px[2]], at(&frames[31], 5, 5).map(f64::from), 3.0))
            .count()
    };
    let counts: Vec<usize> = frames[1..].iter().map(|f| of_next(f)).collect();
    // Few pixels are left to open at either end; between, no frame repeats the one before it.
    let middle = |n: usize| n > 100 && n < 9100;
    assert!(
        counts.windows(2).all(|w| w[1] > w[0] || (w[1] == w[0] && !middle(w[0]))),
        "more of the next picture in every single frame: {counts:?}"
    );
    assert!(counts[15] > W * H / 4 && counts[15] < W * H * 3 / 4);
    assert!(ws.render_verify(P, Some(on), Some(Time::int(1)), Some(Time::int(3))).unwrap().identical);

    // Clips that lie differently are drawn as they lie, with what is below round them.
    let placed = edit(
        &mut ws,
        json!([{ "op": "set_transform", "clip": "w", "scale": 0.5 }, { "op": "set_transform", "clip": "v", "scale": 0.5, "x": 10 }]),
    );
    let small = frame(&mut ws, placed, 60);
    assert!(at(&small, 2, 2) == [0; 3] && at(&small, 125, 70) == [0; 3] && small.iter().any(|v| *v > 100));

    // Changed, undone, taken off, put back.
    let other = edit(&mut ws, json!([{ "op": "update_transition", "id": "t", "params": { "direction": "left" } }]));
    assert!(frame(&mut ws, other, 60) != small);
    let back = ws.edit_undo(P, other).unwrap().revision;
    assert!(frame(&mut ws, back, 60) == small);
    let gone = edit(&mut ws, json!([{ "op": "remove_transition", "id": "t" }]));
    let back = ws.edit_undo(P, gone).unwrap().revision;
    assert!(frame(&mut ws, back, 60) == small);
    let same = ws.render_compare(P, placed, back, None, None).unwrap();
    assert!(same.differing_frames.is_empty() && same.affected_frames.is_empty(), "{same:?}");
    let list = ws.effect_list(Some(P)).unwrap().effects;
    let wipe = list.iter().find(|e| e.name == "block_wipe").unwrap();
    assert_eq!(wipe.used_by[0].transition.as_deref(), Some("t"));
    ws.project_replay(P).unwrap();
}

/// One an agent writes, from a project that came from elsewhere too.
#[test]
fn a_transition_of_ones_own_is_an_effect_file() {
    let root = Root::new("push");
    let mut ws = root.workspace();
    cut(&mut ws);
    let push = |code: &str| file("push", "1", "\"picture\"", "", code).replacen("\"filter\"", "\"transition\"", 1);
    let good = push("fn effect(uv: vec2f) -> vec4f {\n    if (uv.x < 1.0 - progress) { return before(uv + vec2f(progress, 0.0)); }\n    return after(uv - vec2f(1.0 - progress, 0.0));\n}\n");
    ws.effect_create(P, Some(&good), None).unwrap();
    let seen = ws.effect_test(P, "push", "push.png", None, false).unwrap();
    let rows: Vec<&str> = seen.cells.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(rows, ["after", "0%", "25%", "50%", "75%", "100%"]);
    assert!(seen.warnings.is_empty(), "{:?}", seen.warnings);
    let on = edit(
        &mut ws,
        json!([{ "op": "add_transition", "transition": "push", "from": "v", "to": "w", "before": 1, "after": 0 }]),
    );
    // Half way: the picture going out from its middle on the left, the other on the right.
    let (rgb, out) = (frame(&mut ws, on, 45), ws.render_frame_pixels_clean(P, Some(on), 45).unwrap().1);
    assert_eq!(rgb, out);
    let next = frame(&mut ws, on, 70);
    assert!(near(at(&rgb, 100, 30), at(&next, 36, 30).map(f64::from), 1.0));
    drop(ws);
    // Another computer has not allowed it.
    let mut other = root.on("elsewhere");
    let e = other.render_frame_png(P, "no.png", Some(on), 45, true).unwrap_err();
    assert!(e.code == Code::EffectNotAllowed && e.message.contains("transition"), "{e}");
    other.render_frame_png(P, "yes.png", Some(on), 10, true).unwrap();

    let mut ws = root.workspace();
    let bad = push("fn effect(uv: vec2f) -> vec4f { return mix(before(uv), after(uv), 0.2 + 0.5 * progress); }\n").replace("\"push\"", "\"jumpy\"");
    ws.effect_create(P, Some(&bad), None).unwrap();
    let seen = ws.effect_test(P, "jumpy", "jumpy.png", None, false).unwrap();
    assert_eq!(seen.warnings.iter().filter(|w| w.contains("jumps")).count(), 2, "{:?}", seen.warnings);
    // One that is right at its defaults only.
    let by = r#"{ "name": "by", "type": "number", "label": "By", "unit": "fraction", "min": 0, "max": 1, "default": 1 }, { "name": "way", "type": "choice", "label": "Way", "choices": ["a", "b"], "default": "a" }"#;
    let code = "fn effect(uv: vec2f) -> vec4f { var p = progress * params.by; if (params.way == WAY_B) { p = 0.5; } return mix(before(uv), after(uv), p); }\n";
    let source = file("partly", "1", "\"picture\"", by, code).replacen("\"filter\"", "\"transition\"", 1);
    ws.effect_create(P, Some(&source), None).unwrap();
    let seen = ws.effect_test(P, "partly", "partly.png", None, false).unwrap();
    let said: Vec<&String> = seen.warnings.iter().filter(|w| w.contains("jumps")).collect();
    assert!(
        said.len() == 2 && said[0].ends_with("starts, at way b") && said[1].ends_with("ends, at by 0, way b"),
        "{said:?}"
    );
}

/// A clip that fills the frame goes to a smaller one, over a graphic below
/// their track: what the blocks open is seen through at once, on every frame.
#[test]
fn a_layer_below_a_transition_shows_where_it_opens() {
    let root = Root::new("below-cut");
    let mut ws = root.workspace();
    cut(&mut ws);
    std::fs::write(
        root.0.join("full.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 72"><path d="M0 0h128v72h-128z" fill="#ff00ff"/></svg>"##,
    )
    .unwrap();
    let svg = ws.asset_import(P, "full.svg", tomada::AssetKind::Svg).unwrap().hash;
    let on = edit(
        &mut ws,
        json!([
            { "op": "add_vector", "id": "under", "svg": svg, "x": 0, "y": 0, "below_track": 0, "start": 0, "duration": 4 },
            { "op": "set_transform", "clip": "w", "scale": 0.3 },
            { "op": "add_transition", "transition": "block_wipe", "from": "v", "to": "w", "before": "1/2", "after": "1/2", "params": { "scatter": 0 } }
        ]),
    );
    let seen = |rgb: &[u8]| rgb.chunks_exact(3).filter(|p| **p == [255, 0, 255]).count();
    let counts: Vec<usize> = (46..76).map(|k| seen(&frame(&mut ws, on, k))).collect();
    assert!(counts[8] > 200 && counts.windows(2).all(|w| w[1] >= w[0]), "{counts:?}");
    // Nothing is black where the graphic belongs.
    let half = frame(&mut ws, on, 60);
    assert_eq!(at(&half, 3, 3), [255, 0, 255]);
}

/// The two sides of a transition are the frames of the plain cut: clips with
/// a mask, effects and transforms, of another size and frame rate.
#[test]
fn each_side_of_a_transition_is_the_plain_cut() {
    let root = Root::new("sides");
    let mut ws = root.workspace();
    project(&mut ws);
    let made = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=200x90:rate=24:duration=3",
            "-c:v",
            "ffv1",
        ])
        .arg(root.0.join("other.mkv"))
        .status()
        .unwrap();
    assert!(made.success());
    let other = ws.media_import(P, "other.mkv").unwrap().hash;
    let head = ws.project_status(P, None).unwrap().revision;
    let later = Op::AddClip {
        id: Some("w".into()),
        media: other,
        stream: Stream::Video,
        track: Some(0),
        start: Time::int(2),
        source_in: Time::new(1, 2).unwrap(),
        duration: Time::int(2),
        gains: vec![],
        resampler: None,
        framing: Some(tomada::Framing::Fit), still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, head, &[later], None, None).unwrap();
    let plain = edit(
        &mut ws,
        json!([
            { "op": "set_mask", "clip": "v", "mask": { "path": "M20 10h70v50h-70z", "feather": 4 } },
            { "op": "add_effect", "clip": "v", "effect": "colour_adjust", "params": { "exposure": 0.5 } },
            { "op": "set_transform", "clip": "v", "rotation": 12, "scale": 0.9 },
            { "op": "add_effect", "clip": "w", "effect": "soft_shadow", "params": { "radius": 9 } },
            { "op": "set_transform", "clip": "w", "scale": 0.6, "x": 14 }
        ]),
    );
    let was: Vec<Vec<u8>> = [45, 52, 59, 60, 67, 74].iter().map(|k| frame(&mut ws, plain, *k)).collect();
    for name in ["before", "after"] {
        let code = format!("fn effect(uv: vec2f) -> vec4f {{ return {name}(uv); }}\n");
        let source = file(&format!("only_{name}"), "1", "\"picture\"", "", &code).replacen("\"filter\"", "\"transition\"", 1);
        ws.effect_create(P, Some(&source), None).unwrap();
    }
    let near_enough = |a: &[u8], b: &[u8]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1);
    let add = |name: &str| json!([{ "op": "add_transition", "id": "t", "transition": name, "from": "v", "to": "w", "before": "1/2", "after": "1/2" }]);
    // Up to the cut the one going out, and from it the one coming in.
    for (name, frames) in [("only_before", [(45, 0), (52, 1), (59, 2)]), ("only_after", [(60, 3), (67, 4), (74, 5)])] {
        let on = edit(&mut ws, add(name));
        for (k, i) in frames {
            assert!(near_enough(&frame(&mut ws, on, k), &was[i]), "{name} at {k}");
        }
        edit(&mut ws, json!([{ "op": "remove_transition", "id": "t" }]));
    }
    // And the one that is shipped starts on it.
    let on = edit(&mut ws, add("block_wipe"));
    assert!(near_enough(&frame(&mut ws, on, 45), &was[0]) && !near_enough(&frame(&mut ws, on, 59), &was[2]));
    assert!(ws.render_verify(P, Some(on), Some(Time::int(1)), Some(Time::int(3))).unwrap().identical);
    // Its id is its seed: another is another picture, and a comparison says so.
    let again = edit(
        &mut ws,
        json!([{ "op": "remove_transition", "id": "t" }, { "op": "add_transition", "id": "u", "transition": "block_wipe", "from": "v", "to": "w", "before": "1/2", "after": "1/2" }]),
    );
    let told = ws.render_compare(P, on, again, None, None).unwrap();
    assert!(!told.differing_frames.is_empty() && told.unexpected_frames.is_empty(), "{told:?}");
}

/// What draws past the edge of a clip goes as far as it says, also farther
/// than there is room round the canvas.
#[test]
fn a_clips_effect_reaches_past_a_thousand_pixels() {
    let root = Root::new("clip-far");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, 1600, 40, Time::int(30), None).unwrap();
    let flat = ws.media_import(P, "flat.mkv").unwrap().hash;
    let clip = Op::AddClip {
        id: Some("v".into()),
        media: flat,
        stream: Stream::Video,
        track: Some(0),
        start: Time::ZERO,
        source_in: Time::ZERO,
        duration: Time::int(1),
        gains: vec![],
        resampler: None,
        framing: Some(tomada::Framing::Fit), still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap();
    let code = "fn effect(uv: vec2f) -> vec4f {\n    let p = uv * size;\n    if (p.x > 0.0 && p.x < 1300.0 && p.y > 0.0 && p.y < size.y) { return vec4f(1.0); }\n    return vec4f(0.0);\n}\n";
    let source = file("bar", "1", "\"picture\"", "", code).replacen("\"params\"", "\"reach\": [1000, 300], \"past_edge\": true, \"params\"", 1);
    ws.effect_create(P, Some(&source), None).unwrap();
    let r = edit(
        &mut ws,
        json!([{ "op": "set_transform", "clip": "v", "x": -700 }, { "op": "add_effect", "clip": "v", "effect": "bar", "id": "b" }]),
    );
    let rgb = frame(&mut ws, r, 5);
    let lit = (0..1600).filter(|x| rgb[(20 * 1600 + x) * 3] > 128).count();
    // It starts at the clip's left edge.
    assert!((1298..=1303).contains(&lit), "{lit}");
}

/// A transition nobody sees holds nothing up, and what is said of one that is
/// drawn can be done with a transition.
#[test]
fn a_transition_is_refused_only_where_it_is_drawn() {
    let root = Root::new("unseen");
    let mut ws = root.workspace();
    cut(&mut ws);
    let source = file(
        "fade",
        "1",
        "\"picture\"",
        "",
        "fn effect(uv: vec2f) -> vec4f { return mix(before(uv), after(uv), progress); }\n",
    )
    .replacen("\"filter\"", "\"transition\"", 1);
    ws.effect_create(P, Some(&source), None).unwrap();
    let on = edit(
        &mut ws,
        json!([{ "op": "add_transition", "transition": "fade", "from": "v", "to": "w", "before": "1/2", "after": "1/2" }]),
    );
    let hidden = edit(&mut ws, json!([{ "op": "set_track", "stream": "video", "track": 0, "hidden": true }]));
    let mut other = root.on("elsewhere");
    let e = other.render_frame_pixels_clean(P, Some(on), 60).unwrap_err();
    assert!(
        e.code == Code::EffectNotAllowed && e.message.contains("remove_transition") && !e.message.contains("bypass"),
        "{e}"
    );
    other.render_frame_pixels_clean(P, Some(hidden), 60).unwrap();
}

/// The first call an agent makes names each effect once, as an edit would take it.
#[test]
fn the_first_call_names_an_effect_once_and_only_what_can_be_used() {
    let root = Root::new("start");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let start = |ws: &mut Workspace| -> Vec<Value> {
        let ask = serde_json::from_value(json!({ "tool": "project_status", "args": { "project": P, "detail": "start" } })).unwrap();
        ws.execute(ask).unwrap()["effects"].as_array().unwrap().clone()
    };
    let own = start(&mut ws).len();
    for i in 0..20 {
        ws.effect_create(P, Some(&tint(&format!("1.0.{i}"))), None).unwrap();
    }
    let listed = start(&mut ws);
    assert_eq!((listed.len(), listed.iter().filter(|e| e["name"] == "wash").count()), (own + 1, 1), "{listed:?}");
    assert!(listed.iter().all(|e| e["use_when"].as_str().is_none_or(|w| w.chars().count() <= 82)), "{listed:?}");
    for i in 0..50 {
        ws.effect_create(P, Some(&tint("2.0.0").replace("\"wash\"", &format!("\"wash{i}\""))), None).unwrap();
    }
    assert_eq!(start(&mut ws).len(), 40);
    // On a computer that has not allowed them only the engine's own are there.
    let mut other = root.on("elsewhere");
    assert_eq!(start(&mut other).len(), own);
}

/// An effect that is not allowed here, on a clip between the frames of a sheet, is no matter for the sheet.
#[test]
fn a_sheet_asks_only_for_the_effects_it_shows() {
    let root = Root::new("sheet");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let media = ws.media_import(P, "busy.mkv").unwrap().hash;
    ws.effect_create(P, Some(&tint("1.0.0")), None).unwrap();
    let edit = ops(json!([
        { "op": "add_clip", "id": "bed", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 3 },
        { "op": "add_clip", "id": "short", "media": media, "stream": "video", "track": 1, "start": 1, "duration": 1 },
        { "op": "add_effect", "clip": "short", "effect": "wash", "id": "w" },
        { "op": "add_vector", "id": "bar", "path": "M0 0H40V20H0Z", "start": 1, "duration": 1 },
        { "op": "add_effect", "layer": "bar", "effect": "wash", "id": "w" },
    ]));
    ws.edit_apply(P, 0, &edit, None, None).unwrap();
    let mut other = root.on("elsewhere");
    let mut sheet = |frames: Value| {
        let ask = serde_json::from_value(json!({ "tool": "render_sheet", "args": { "project": P, "frames": frames } })).unwrap();
        other.execute(ask)
    };
    sheet(json!([0, 29, 60, 80])).unwrap();
    assert_eq!(sheet(json!([0, 45, 80])).unwrap_err().code, Code::EffectNotAllowed);
}
