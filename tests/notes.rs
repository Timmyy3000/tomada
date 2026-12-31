//! What `edit_apply` says of an edit that may not do what was meant, and
//! refusals that name what is wrong. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, Time, Workspace};

const P: &str = "film.toma";

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-notes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        for (file, input, codec) in [("film.mkv", "color=c=blue:s=64x36:r=30:d=2", "ffv1"), ("tone.wav", "sine=frequency=330:sample_rate=48000:duration=4", "pcm_s16le")] {
            let args = ["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", input, "-c", codec, file];
            assert!(Command::new("ffmpeg").current_dir(&root).args(args).status().expect("run ffmpeg").success());
        }
        let mut ws = Workspace::new(&root).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), None).unwrap();
        Studio { ws, root, head: 0 }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn import(&mut self, file: &str) -> String {
        self.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string()
    }

    /// The notes of an edit.
    fn edit(&mut self, ops: Value) -> Vec<String> {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done.get("notes").map(|n| serde_json::from_value(n.clone()).unwrap()).unwrap_or_default()
    }

    fn refused(&mut self, ops: Value) -> String {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert_eq!(e.code, Code::InvalidOp);
        e.message
    }
}

fn bar(id: &str, more: Value) -> Value {
    let mut op = json!({ "op": "add_vector", "id": id, "path": "M58.5 0H200V40H58.5Z", "fill": "#ffffff", "start": 0, "duration": 4 });
    more.as_object().unwrap().iter().for_each(|(k, v)| op[k] = v.clone());
    op
}

fn places(layer: &str, keys: &[(i64, f64, f64)]) -> Value {
    json!({ "op": "set_keyframes", "layer": layer, "property": "position", "keys": keys.iter().map(|(at, x, y)| json!({ "at": at, "value": { "x": x, "y": y } })).collect::<Vec<_>>() })
}

#[test]
fn a_shape_moved_off_its_place_by_its_first_keys_is_told() {
    let mut s = Studio::new("place");
    // Its x is how far the path is moved; the layer's own is where its corner then is.
    let said = s.edit(json!([bar("half", json!({})), places("half", &[(0, 0.0, 0.0), (1, 0.0, -20.0)])]));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("layer \"half\" stood at x 58.5, y 0 and its first position key puts it 58.5 px from there"), "{said:?}");
    // It is said once. One that comes to rest in its place, or starts from there, is as was meant.
    assert_eq!(s.edit(json!([places("half", &[(0, 5.0, 5.0)])])), [""; 0]);
    assert_eq!(s.edit(json!([bar("in", json!({})), places("in", &[(0, -300.0, 0.0), (1, 58.5, 0.0)])])), [""; 0]);
    let set = |at: i64, x: f64| json!({ "op": "set_keyframe", "layer": "one", "property": "position", "at": at, "value": { "x": x, "y": 0 } });
    assert_eq!(s.edit(json!([bar("one", json!({})), set(0, -300.0), set(1, 58.5)])), [""; 0], "the whole edit counts, not its first op");
    // Many at once are a few lines.
    let ops: Vec<Value> = (0..9).flat_map(|i| [bar(&format!("b{i}"), json!({})), places(&format!("b{i}"), &[(0, 0.0, 0.0)])]).collect();
    let said = s.edit(json!(ops));
    assert!(said.len() == 3 && said[2].ends_with("(so it is with 6 more)"), "{said:?}");
}

#[test]
fn a_layer_no_frame_shows_is_told() {
    let mut s = Studio::new("unseen");
    let fade = |keys: Value| json!({ "op": "set_group", "group": "page", "keyframes": [{ "property": "opacity", "keys": keys }] });
    let group = json!({ "group": "page" });
    assert_eq!(s.edit(json!([bar("a", group.clone()), fade(json!([{ "at": 0, "value": 1 }, { "at": 3, "value": 1 }, { "at": 4, "value": 0 }]))])), [""; 0]);
    // The group's last key holds, and a later layer in it is never there.
    let late = json!({ "group": "page", "start": 5, "duration": 2 });
    let said = s.edit(json!([bar("late", late.clone())]));
    assert!(said.len() == 1 && said[0].contains("layer \"late\" is never visible: the opacity keys of group \"page\" are at 0") && said[0].contains("from 5 s on"), "{said:?}");
    assert_eq!(s.edit(json!([{ "op": "set_layer", "layer": "late", "duration": 3 }])), [""; 0], "said once");
    // A key that brings the group back shows it again; without that key it is told once more.
    assert_eq!(s.edit(json!([fade(json!([{ "at": 0, "value": 1 }, { "at": 4, "value": 0 }, { "at": 6, "value": 1 }]))])), [""; 0]);
    let said = s.edit(json!([fade(json!([{ "at": 0, "value": 1 }, { "at": 4, "value": 0 }]))]));
    assert!(said.len() == 1 && said[0].contains("\"late\""), "{said:?}");
    // Its own keys count from its start. Hidden on purpose is not told.
    let own = |id: &str, keys: Value| json!({ "op": "set_keyframes", "layer": id, "property": "opacity", "keys": keys });
    assert_eq!(s.edit(json!([bar("x", json!({ "start": 1, "duration": 1 })), own("x", json!([{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }]))])), [""; 0]);
    let said = s.edit(json!([own("x", json!([{ "at": 0, "value": 0 }, { "at": 2, "value": 0 }, { "at": 3, "value": 1 }]))]));
    assert!(said.len() == 1 && said[0].contains("its opacity keys are at 0"), "{said:?}");
    assert!(s.edit(json!([bar("clear", json!({ "opacity": 0 }))]))[0].contains("its opacity is 0"));
    assert_eq!(s.edit(json!([bar("hid", late), { "op": "set_layer", "layer": "hid", "hidden": true }])), [""; 0]);
    // Past the end of the film, with no end of its own.
    let said = s.edit(json!([{ "op": "add_vector", "id": "after", "path": "M0 0H9V9Z", "start": 60 }]));
    assert!(said.len() == 1 && said[0].contains("starts at 60 s, and there is no frame for it"), "{said:?}");
}

#[test]
fn a_word_that_does_not_come_is_told() {
    let mut s = Studio::new("words");
    let font = s.call("asset_import", json!({ "path": "DM Sans", "kind": "font" })).unwrap()["hash"].clone();
    let line = |id: &str, times: Value| json!({ "op": "add_text", "id": id, "text": "one {number} three", "number": { "separator": " ", "value": 1250 }, "font": font, "size_px": 40, "x": 10, "y": 80, "start": 1, "duration": 3, "word_times": times });
    assert_eq!(s.edit(json!([line("a", json!([0, 1, 2]))])), [""; 0]);
    assert_eq!(s.edit(json!([line("b", json!([0, 1, "7/2"]))])), ["layer \"b\": word 3 comes at 7/2 s, and the layer ends 3 s after it appears"]);
    assert_eq!(s.edit(json!([line("c", json!([0, 1, 2, 2]))])), ["layer \"c\": word_times has 4 times and the text 3 words"]);
}

#[test]
fn sound_that_outlasts_the_picture_is_told() {
    let mut s = Studio::new("sound");
    let (film, tone) = (s.import("film.mkv"), s.import("tone.wav"));
    let clip = |id: &str, media: &str, stream: &str, start: i64, duration: &str| json!({ "op": "add_clip", "id": id, "media": media, "stream": stream, "start": start, "duration": duration });
    // Sound alone is no film with a black end.
    assert_eq!(s.edit(json!([clip("m", &tone, "audio", 0, "401/200")])), [""; 0]);
    // Less than a frame of it makes none, and the film ends with the picture.
    assert_eq!(s.edit(json!([clip("v", &film, "video", 0, "2")])), [""; 0]);
    let seen = s.call("timeline_inspect", json!({})).unwrap();
    assert_eq!((&seen["frames"], &seen["duration"], &seen["samples"]), (&json!(60), &json!("2"), &json!(96_000)));
    assert_eq!(seen["warnings"], json!(["the last sound goes on for 240 samples after the last frame of the picture, less than a frame: the film ends with the picture, at 2.000 s, and those are left out"]));
    let made = s.call("render_range", json!({ "output": "all.mkv" })).unwrap();
    assert_eq!((&made["end_frame"], &made["end_sample"], &made["warnings"]), (&json!(60), &json!(96_000), &seen["warnings"]));
    let sound = s.call("render_audio", json!({ "output": "all.wav" })).unwrap();
    assert_eq!((&sound["end_sample"], &sound["warnings"]), (&json!(96_000), &seen["warnings"]));
    let said = s.edit(json!([{ "op": "trim_clip", "id": "m", "edge": "end", "to": "61/30" }]));
    assert_eq!(said, ["the sound of clip \"m\" ends at 61/30 s and the last picture at 2 s: the last frame is black (1)"]);
    assert_eq!(s.edit(json!([{ "op": "trim_clip", "id": "m", "edge": "end", "to": 3 }])), [""; 0], "said once");
    assert_eq!(s.edit(json!([{ "op": "trim_clip", "id": "m", "edge": "end", "to": 2 }])), [""; 0]);
    let said = s.call("edit_apply", json!({ "expected_revision": s.head, "batch_id": "k", "ops": [{ "op": "trim_clip", "id": "m", "edge": "end", "to": 3 }] })).unwrap();
    assert!(said["notes"][0].as_str().unwrap().ends_with("the last frames are black (30)"), "{said}");
    // Asked again under its key it says the same.
    let again = s.call("edit_apply", json!({ "expected_revision": s.head, "batch_id": "k", "ops": [{ "op": "trim_clip", "id": "m", "edge": "end", "to": 3 }] })).unwrap();
    assert_eq!((&again["notes"], &again["retried"]), (&said["notes"], &json!(true)));
}

#[test]
fn a_refusal_names_the_file_the_time_and_the_property() {
    let mut s = Studio::new("refused");
    let (film, tone) = (s.import("film.mkv"), s.import("tone.wav"));
    for (media, stream, what) in [(&tone, "audio", "the audio of \"tone.wav\" ends at 4 s"), (&film, "video", "the video of \"film.mkv\" ends at 2")] {
        let said = s.refused(json!([{ "op": "add_clip", "media": media, "stream": stream, "start": 0, "source_in": "11077/1000", "duration": 1 }]));
        assert!(said.contains(what) && said.contains("source_in is 11077/1000 s") && !said.contains("shorten"), "{said}");
    }
    let said = s.refused(json!([{ "op": "add_clip", "media": tone, "stream": "audio", "start": 0, "source_in": 3, "duration": 2 }]));
    assert!(said.contains("shorten the clip to at most 1 s"), "{said}");
    s.edit(json!([bar("a", json!({ "group": "g" })), { "op": "add_clip", "id": "v", "media": film, "stream": "video", "start": 0, "duration": 2 }]));
    let twice = json!([{ "at": "1/2", "value": 1 }, { "at": 0, "value": 1 }, { "at": "1/2", "value": 0 }]);
    for op in [
        json!({ "op": "set_keyframes", "layer": "a", "property": "opacity", "keys": twice }),
        json!({ "op": "set_keyframes", "clip": "v", "property": "opacity", "keys": twice }),
        json!({ "op": "set_group", "group": "g", "keyframes": [{ "property": "opacity", "keys": twice }] }),
    ] {
        let said = s.refused(json!([op]));
        assert!(said.contains("two opacity keys at one time, 1/2 s"), "{said}");
    }
}
