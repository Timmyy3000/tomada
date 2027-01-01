//! Captions that follow the voice: the spoken word in a colour, on a box, or
//! words that come one by one, anywhere on the picture. Needs a graphics adapter.

mod alike;

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Request, Workspace};

const P: &str = "film.toma";
const W: usize = 640;
const H: usize = 360;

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
    /// Four seconds of grey, and a cue that knows when its words are spoken: at frames 10, 15, 20 and 25.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-caption-looks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Studio { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.edit(json!([
            { "op": "add_vector", "id": "grey", "path": "M0 0H640V360H0Z", "fill": "#606060", "start": 0, "duration": 4 },
            { "op": "add_cue", "id": "c", "start": 1, "end": 3, "text": "one two\nthree four", "words": [0, "1/2", 1, "3/2"] },
            { "op": "set_caption_style", "size": 60, "weight": 700 },
        ]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn style(&mut self, mut fields: Value) -> Value {
        fields["op"] = json!("set_caption_style");
        self.edit(json!([fields]))
    }

    fn cues(&mut self) -> Vec<Value> {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["timeline"]["captions"]["cues"].as_array().unwrap().clone()
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }
}

/// The box round the pixels for which `is` holds: x0, y0, x1, y1.
fn bounds(is: impl Fn(usize) -> bool) -> Option<[usize; 4]> {
    let mut b: Option<[usize; 4]> = None;
    for i in (0..W * H).filter(|i| is(3 * i)) {
        let (x, y) = (i % W, i / W);
        b = Some(b.map_or([x, y, x, y], |[a, c, d, e]| [a.min(x), c.min(y), d.max(x), e.max(y)]));
    }
    b
}

fn of(pixels: &[u8], rgb: [u8; 3]) -> Option<[usize; 4]> {
    bounds(|i| pixels[i..][..3] == rgb)
}

fn differ(a: &[u8], b: &[u8]) -> Option<[usize; 4]> {
    bounds(|i| alike::differs(&a[i..][..3], &b[i..][..3]))
}

const LIT: [u8; 3] = [0xff, 0xd6, 0x0a];

#[test]
fn only_the_spoken_word_changes() {
    let mut s = Studio::new("colour");
    let plain = s.frame(12);
    s.style(json!({ "look": "color" }));
    let words: Vec<Vec<u8>> = [10, 15, 20, 25].map(|k| s.frame(k)).into();
    let lit: Vec<[usize; 4]> = words.iter().map(|w| of(w, LIT).expect("one is lit")).collect();
    // From left to right in the first line, and then in the second.
    assert!(lit[0][2] < lit[1][0] && lit[0][3] < lit[2][1] && lit[2][2] < lit[3][0], "{lit:?}");
    for (w, l) in words.iter().zip(&lit) {
        let [x0, y0, x1, y1] = differ(w, &plain).unwrap();
        assert!(x0 + 3 >= l[0] && x1 <= l[2] + 3 && y0 + 3 >= l[1] && y1 <= l[3] + 3, "nothing else is otherwise: {l:?}, {:?}", [x0, y0, x1, y1]);
    }
    // Until the next one, and the last to the end.
    assert!(s.frame(14) == words[0] && s.frame(29) == words[3]);
    // An export is what a frame shows.
    let hashes = s.call("render_range", json!({ "output": "film.mkv", "frame_hashes": true })).unwrap()["frame_hashes"].clone();
    for k in [9, 12, 17, 22, 28] {
        let one = s.call("render_png", json!({ "output": "one.png", "frame": k, "overwrite": true })).unwrap();
        assert_eq!(hashes[k as usize], one["pixels_sha256"], "frame {k}");
    }
}

#[test]
fn a_box_lies_behind_the_word_and_no_word_moves() {
    let mut s = Studio::new("box");
    s.style(json!({ "look": "box", "highlight": "#1040ff", "outline_width": 4 }));
    let (first, second) = (s.frame(10), s.frame(15));
    let (a, b) = (of(&first, [0x10, 0x40, 0xff]).unwrap(), of(&second, [0x10, 0x40, 0xff]).unwrap());
    assert!(a[2] < b[0] + 8 && a[1] == b[1] && a[3] == b[3], "{a:?} {b:?}");
    // Its letters are white on blue. On yellow they are nearly black.
    s.style(json!({ "highlight": null }));
    assert!(of(&s.frame(10), [0x11; 3]).is_some());
    // The second line is as it was.
    let [_, _, _, y] = differ(&first, &second).unwrap();
    // But for the soft shadow of the box over it.
    let below = of(&s.frame(20), LIT).unwrap();
    assert!(y < (below[1] + below[3]) / 2, "{y} {below:?}");
}

#[test]
fn words_come_when_they_are_spoken() {
    let mut s = Studio::new("pop");
    let plain = s.frame(12);
    s.style(json!({ "look": "pop" }));
    let one = of(&s.frame(14), [255; 3]).unwrap();
    let all = s.frame(29);
    assert!(all == plain, "in the end all of them are there, in their places");
    let whole = of(&plain, [255; 3]).unwrap();
    assert!(one[0] >= whole[0] && one[2] < 320 && one[3] < 300, "{one:?} of {whole:?}");
    // The first frame of a word shows it already, and not yet as it will be.
    let (now, before) = (s.frame(15), s.frame(14));
    assert!(now != before && now != s.frame(17));
    s.style(json!({ "highlight": "#ffd60a" }));
    assert!(of(&s.frame(18), LIT).unwrap()[0] > one[2]);
    // In any order.
    let ahead: Vec<_> = (8..32).map(|k| s.frame(k)).collect();
    for k in (8..32).rev() {
        assert!(s.frame(k) == ahead[k as usize - 8]);
    }
}

#[test]
fn a_caption_stands_anywhere_and_stays_on_the_picture() {
    let mut s = Studio::new("place");
    let middle = |b: [usize; 4]| ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2);
    for look in [Value::Null, json!("color")] {
        s.style(json!({ "position": { "x": 300, "y": 120 }, "look": look, "highlight": "#ffffff" }));
        let (x, y) = middle(of(&s.frame(12), [255; 3]).unwrap());
        assert!(x.abs_diff(300) < 6 && y.abs_diff(120) < 14, "{x} {y}");
        for (at, corner) in [(json!({ "x": -500, "y": -500 }), 0), (json!({ "x": 9000, "y": 9000 }), 1)] {
            s.style(json!({ "position": at }));
            let b = of(&s.frame(12), [255; 3]).unwrap();
            assert!(b[0] >= 32 && b[2] <= 608 && b[1] >= 18 && b[3] <= 342, "{b:?}");
            assert!(if corner == 0 { b[0] < 50 && b[1] < 60 } else { b[2] > 590 && b[3] > 300 }, "{b:?}");
        }
    }
    s.style(json!({ "position": "top" }));
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [{ "op": "set_caption_style", "position": { "x": 1e9, "y": 0 } }] })).unwrap_err();
    assert!(e.message.contains("not on any canvas"), "{e}");
}

#[test]
fn words_go_with_their_cue() {
    let mut s = Studio::new("cue");
    let words = |s: &mut Studio| s.cues()[0].get("words").cloned().unwrap_or_default();
    assert_eq!(words(&mut s), json!(["0", "1/2", "1", "3/2"]));
    s.edit(json!([{ "op": "update_cue", "id": "c", "text": "one too\nthree four" }]));
    assert_eq!(words(&mut s), json!(["0", "1/2", "1", "3/2"]));
    s.edit(json!([{ "op": "update_cue", "id": "c", "start": "3/2" }]));
    assert_eq!(words(&mut s), json!(["0", "0", "1/2", "1"]));
    s.edit(json!([{ "op": "take_out", "stretches": [[0, 1]], "clips": [] }]));
    assert_eq!((words(&mut s), s.cues()[0]["start"].clone()), (json!(["0", "0", "1/2", "1"]), json!("1/2")));
    // Two halves of a cue, each with its own.
    s.edit(json!([{ "op": "update_cue", "id": "c", "end": 1, "text": "one too", "words": [0, 0] }, { "op": "add_cue", "id": "d", "start": 1, "end": 2, "text": "three four", "words": [0, "1/2"] }]));
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [{ "op": "update_cue", "id": "d", "words": [0] }] })).unwrap_err();
    assert!(e.message.contains("2 words and 1 times"), "{e}");
    // What is only a guess is said once.
    let note = |done: Value| done["notes"].to_string().contains("no times for their words");
    assert!(!note(s.style(json!({ "look": "color" }))));
    assert!(note(s.edit(json!([{ "op": "add_cue", "id": "e", "start": 2, "end": 3, "text": "typed by hand" }]))));
    assert!(!note(s.style(json!({ "size": 50 }))));
    // One cue without the look of the track.
    s.edit(json!([{ "op": "set_caption_style", "look": "box" }, { "op": "set_caption_style", "cue": "d", "look": "none" }]));
    assert!(of(&s.frame(12), LIT).is_none() && of(&s.frame(7), LIT).is_some());
    // An app that knows nothing of words sends the track whole.
    let mut track = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["timeline"]["captions"].clone();
    for c in track["cues"].as_array_mut().unwrap() {
        c.as_object_mut().unwrap().remove("words");
    }
    track["cues"][1]["text"] = json!("three four five");
    s.edit(json!([{ "op": "set_captions", "captions": track }]));
    assert_eq!((words(&mut s), s.cues()[1]["words"].clone()), (json!(["0", "0"]), json!(["0", "1/2", "3/4"])));
    s.edit(json!([{ "op": "set_caption_style", "cue": "d", "reset": true }, { "op": "update_cue", "id": "d", "text": "three four", "words": [0, "1/2"] }]));
    // Words of the film's clock are refused, and a cut end is told.
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [{ "op": "update_cue", "id": "d", "words": [1, 2] }] })).unwrap_err();
    assert!(e.message.contains("not from the film's"), "{e}");
    assert!(s.edit(json!([{ "op": "update_cue", "id": "d", "end": "5/4" }]))["notes"].to_string().contains("after it ends"));
    s.edit(json!([{ "op": "update_cue", "id": "d", "end": 2 }]));
    // Without a look a cue is drawn as ever, whether it knows or not.
    s.style(json!({ "look": null }));
    let known = s.frame(12);
    s.edit(json!([{ "op": "update_cue", "id": "d", "words": [] }]));
    assert!(s.frame(12) == known);
}
