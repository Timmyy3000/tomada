//! How large a text is, asked before any layer has it.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";

struct Stage {
    ws: Workspace,
    root: PathBuf,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Stage {
    fn new(name: &str) -> Stage {
        let dir = std::env::temp_dir().join(format!("tomada-text-size-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root };
        s.call("project_create", json!({ "width": 1280, "height": 720 })).unwrap();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn measure(&mut self, texts: Value) -> Vec<Value> {
        self.call("layer_inspect", json!({ "measure": texts })).unwrap()["texts"].as_array().unwrap().clone()
    }

    fn refused(&mut self, args: Value, code: Code, needle: &str) {
        let e = self.call("layer_inspect", args).unwrap_err();
        assert!(e.code == code && e.message.contains(needle), "{e}");
    }
}

fn close(a: &Value, b: f64) {
    let a = a.as_f64().unwrap();
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

/// The numbers are those of the layer that is then made, and asking changed nothing.
#[test]
fn a_text_measures_as_its_layer_will() {
    let mut s = Stage::new("same");
    let asked = json!([
        { "text": "Tomada", "font": "DM Sans 700", "size_px": 120 },
        { "text": "AV office", "font": "DM Sans 400", "size_px": 48.5, "tracking_px": 3 },
        { "text": "שלום", "font": "DM Sans 700", "fallback": ["Noto Sans 700"], "size_px": 60 }
    ]);
    // Hebrew is in neither: said, with which of the texts it is.
    s.refused(json!({ "measure": asked }), Code::InvalidOp, "measure[2]");
    let asked = json!([asked[0], asked[1], { "text": "{number} km", "number": { "value": 1111.5, "decimals": 1, "separator": "," }, "font": "DM Sans 700", "size_px": 60 }, { "text": "Cut the film\nnot corners", "line_height": 1.5, "font": "DM Sans 700", "size_px": 60 }, { "text": "Ωmega", "font": "DM Sans 700", "fallback": ["Noto Sans 700"], "size_px": 60 }]);
    let before = s.call("project_status", json!({ "detail": "full" })).unwrap();
    let sizes = s.measure(asked.clone());
    assert_eq!(s.call("project_status", json!({ "detail": "full" })).unwrap(), before);
    assert_eq!(sizes[0]["font"], "DMSans-700.ttf");

    let ops: Vec<Value> = asked.as_array().unwrap().iter().enumerate().map(|(i, t)| {
        let mut op = t.clone();
        for (k, v) in [("op", json!("add_text")), ("id", json!(format!("t{i}"))), ("x", json!(100)), ("y", json!(300))] {
            op[k] = v;
        }
        op
    }).collect();
    s.call("edit_apply", json!({ "expected_revision": 0, "ops": ops })).unwrap();
    for (i, size) in sizes.iter().enumerate() {
        let seen = s.call("layer_inspect", json!({ "layer": format!("t{i}") })).unwrap();
        let n = |v: &Value| v.as_f64().unwrap();
        close(&size["width"], n(&seen["shaping"]["width"]));
        close(&size["height"], n(&seen["line_box"]["y1"]) - n(&seen["line_box"]["y0"]));
        close(&size["ascent"], 300.0 - n(&seen["line_box"]["y0"]));
        for (edge, from) in [("x0", 100.0), ("x1", 100.0), ("y0", 300.0), ("y1", 300.0)] {
            assert!((n(&size["ink"][edge]) + from - n(&seen["outline_bounds"][edge])).abs() < 1e-3, "{edge} of {size} in {seen}");
        }
    }
    // Its digits have the room of the widest, which a plain number doesn't give them.
    let plain = s.measure(json!([{ "text": "1,111.5 km", "font": "DM Sans 700", "size_px": 60 }]));
    assert!(sizes[2]["width"].as_f64().unwrap() > plain[0]["width"].as_f64().unwrap() + 20.0);
    // Now the project has the fonts, and says the same of them, by hash too.
    assert_eq!(s.measure(asked), sizes);
    let font = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["layers"][0]["font"].clone();
    assert_eq!(s.measure(json!([{ "text": "Tomada", "font": font, "size_px": 120 }]))[0], sizes[0]);
}

/// Words placed by their widths lie as the whole line does.
#[test]
fn a_word_starts_where_the_one_before_it_ends() {
    let mut s = Stage::new("words");
    let at = |text: &str| json!({ "text": text, "font": "DM Sans 700", "size_px": 80 });
    let sizes = s.measure(json!([at("Cut "), at("Cut"), at("the film"), at("Cut the film"), at(" ")]));
    let width = |i: usize| sizes[i]["width"].as_f64().unwrap();
    assert!(width(0) > width(1) + 5.0);
    assert!((width(0) + width(2) - width(3)).abs() < 0.5);
    assert!(sizes[4].get("ink").is_none() && width(4) > 0.0);

    // With tracking too, which the line has between two letters and not after its last: seen in the box round the letters too.
    for tracking in [0.0, 3.0, 20.0, -4.0] {
        let at = |text: &str| json!({ "text": text, "font": "DM Sans 700", "size_px": 96, "tracking_px": tracking });
        let sizes = s.measure(json!([at("CUT "), at("THE"), at("CUT THE")]));
        let n = |i: usize, what: &str| sizes[i][what].as_f64().unwrap();
        assert!((n(0, "next") + n(1, "width") - n(2, "width")).abs() < 1e-3, "{tracking}: {sizes:?}");
        let right = |i: usize| sizes[i]["ink"]["x1"].as_f64().unwrap();
        assert!((n(0, "next") + right(1) - right(2)).abs() < 0.05, "{tracking}: {sizes:?}");
    }
}

#[test]
fn what_cannot_be_measured_is_refused() {
    let mut s = Stage::new("refused");
    let one = |field: &str, value: Value| {
        let mut t = json!({ "text": "a", "font": "DM Sans 700", "size_px": 40 });
        t[field] = value;
        json!({ "measure": [t] })
    };
    s.refused(json!({ "measure": [] }), Code::InvalidRequest, "1 to 64");
    s.refused(json!({ "measure": vec![one("text", json!("a"))["measure"][0].clone(); 65] }), Code::InvalidRequest, "1 to 64");
    s.refused(one("size_px", json!(0)), Code::InvalidRequest, "size_px");
    s.refused(one("tracking_px", json!(1e7)), Code::InvalidRequest, "tracking_px");
    s.refused(one("line_height", json!(0)), Code::InvalidRequest, "line_height");
    s.refused(one("font", json!("Nothing Sans")), Code::InvalidOp, "Nothing Sans");
    s.refused(one("text", json!("")), Code::InvalidOp, "measure[0]");
    s.refused(one("text", json!("{number} km")), Code::InvalidOp, "the layer has no number");
    s.refused(one("number", json!({ "value": 1 })), Code::InvalidOp, "holds {number} once");
    s.refused(one("fallback", json!(["DM Sans 700"])), Code::InvalidRequest, "must not repeat");
    let mut with = one("text", json!("a"));
    with["layer"] = json!("title");
    s.refused(with, Code::InvalidRequest, "in no layer yet");
}
