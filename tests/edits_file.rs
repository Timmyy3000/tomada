//! Edits that a client hands over as a file: the same as typed ones, and no way
//! to read what is not theirs.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{mcp, Time, Workspace};

const P: &str = "film.toma";

struct Desk {
    dir: PathBuf,
    root: PathBuf,
    ws: Workspace,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Desk {
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-edits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root/work")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let root = dir.join("root");
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), None).unwrap();
        Desk { dir, root, ws }
    }

    fn file(&self, name: &str, holds: impl AsRef<[u8]>) {
        std::fs::write(self.root.join(name), holds).unwrap();
    }

    /// As a client calls it: the reply, or the error's code and words.
    fn call(&mut self, args: Value) -> Result<Value, (String, String)> {
        let reply = mcp::handle(&mut self.ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "edit_apply", "arguments": args } })).unwrap();
        let body = reply["result"]["structuredContent"].clone();
        match body.get("error") {
            Some(e) => Err((e["code"].as_str().unwrap().into(), e["message"].as_str().unwrap().into())),
            None => Ok(body),
        }
    }

    fn from_file(&mut self, name: &str) -> Result<Value, (String, String)> {
        let head = self.head();
        self.call(json!({ "project": P, "expected_revision": head, "ops_file": name }))
    }

    fn head(&mut self) -> i64 {
        self.ws.project_status(P, None).unwrap().head_revision
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }
}

fn bar(id: &str, x: i64) -> Value {
    json!({ "op": "add_vector", "id": id, "path": "M0 0H90V20H0Z", "fill": "#ff0000", "x": x, "y": 5, "start": 0, "duration": 2 })
}

#[test]
fn a_file_is_the_same_edit_as_its_list_typed() {
    let ops = json!([
        bar("a", 0), bar("b", 100),
        { "op": "set_moment", "id": "m", "at": 1 },
        // `id` for the layer, and a time that hangs on a moment: as a client may write them.
        { "op": "set_keyframes", "id": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": { "moment": "m" }, "value": 1 }] }
    ]);
    let mut typed = Desk::new("typed");
    let one = typed.call(json!({ "project": P, "expected_revision": 0, "ops": ops, "label": "Bars" })).unwrap();
    let mut filed = Desk::new("filed");
    // Also with the mark some editors begin a file with.
    filed.file("work/ops.json", format!("\u{feff}{}", serde_json::to_string_pretty(&ops).unwrap()));
    let two = filed.call(json!({ "project": P, "expected_revision": 0, "ops_file": "work/ops.json", "label": "Bars" })).unwrap();
    assert_eq!(one, two);
    assert_eq!(typed.hash(), filed.hash());

    // A repeat is the first answer, and with other content it is refused, as ever.
    let again = |file: &str| json!({ "project": P, "expected_revision": 1, "ops_file": file, "batch_id": "k" });
    filed.file("more.json", json!([bar("c", 200)]).to_string());
    let first = filed.call(again("more.json")).unwrap();
    assert_eq!(filed.call(again("more.json")).unwrap()["retried"], true);
    filed.file("more.json", json!([bar("d", 200)]).to_string());
    assert_eq!(filed.call(again("more.json")).unwrap_err().0, "batch_conflict");
    assert_eq!(filed.head(), first["revision"]);

    // One of the two, and not both.
    assert!(filed.call(json!({ "project": P, "expected_revision": 2, "ops": [bar("e", 0)], "ops_file": "more.json" })).unwrap_err().1.contains("not both"));
    assert!(filed.call(json!({ "project": P, "expected_revision": 2 })).unwrap_err().1.contains("ops_file"));
}

#[test]
fn all_of_it_or_none() {
    let mut d = Desk::new("none");
    let before = d.hash();
    // The third is no operation, and the second one refers to nothing.
    d.file("a.json", json!([bar("a", 0), bar("b", 0), { "op": "set_layer", "layer": "a", "start": 1.5 }]).to_string());
    let e = d.from_file("a.json").unwrap_err();
    assert!(e.0 == "invalid_request" && e.1.contains("ops[2] (set_layer), start: a time is an integer or a fraction") && e.1.contains("Nothing was committed"), "{e:?}");
    d.file("b.json", json!([bar("a", 0), { "op": "set_layer", "layer": "nobody", "start": 1 }]).to_string());
    assert!(d.from_file("b.json").unwrap_err().1.contains("ops[1]"));
    assert_eq!((d.hash(), d.head()), (before, 0));
}

/// Whatever is wrong with it, a file is not quoted: it may be somebody's key ring.
#[test]
fn a_wrong_file_is_not_quoted() {
    let mut d = Desk::new("quoted");
    let s = "hunter2";
    let cases: Vec<(String, &str)> = vec![
        (format!("{s} = 1"), "not JSON at line 1, column 1"),
        (format!("[\n  {{ \"op\": \"{s}\n"), "not JSON at line 3, column 0"),
        (json!({ "password": s }).to_string(), "a list"),
        (json!(s).to_string(), "a list"),
        (json!([s]).to_string(), "ops[0] is no operation"),
        (json!([{ s: s }]).to_string(), "ops[0] is no operation"),
        (json!([bar("a", 0), { "op": s }]).to_string(), "ops[1] is no operation"),
        (json!([{ "op": "set_fade", "clip": "a", s: 1 }]).to_string(), "ops[0] (set_fade): a field that is not known here, expected"),
        (json!([{ "op": "set_fade", "clip": "a", format!("x`, expected {s}"): 1 }]).to_string(), "ops[0] (set_fade): a field that is not known here, expected"),
        (json!([{ "op": "set_fade", "clip": [s] }]).to_string(), "(set_fade), clip: something else than belongs there, expected a string"),
        (json!([{ "op": "set_fade", "clip": "a", "fade_in": s }]).to_string(), "(set_fade), fade_in: it is not a time"),
        (json!([{ "op": "set_fade", "clip": "a", "fade_in": format!("a\" is not {s}") }]).to_string(), "(set_fade), fade_in: it is not a time"),
        (json!([{ "op": "set_fade", "clip": s, "id": "b" }]).to_string(), "two different things"),
        (json!([{ "op": "move_clip" }]).to_string(), "(move_clip): missing field `id`"),
        (json!([{ "op": "add_effect", "clip": "a", "effect": format!("{s} {s}") }]).to_string(), "(add_effect), effect: it is not a name"),
        (json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 1 }, { "at": 1, "value": [[s]], "ease": s }] }]).to_string(), "(set_keyframes), keys[1]: "),
        (json!([{ "op": "set_keyframes", "clip": "a", "property": s, "keys": [] }]).to_string(), "(set_keyframes), property: a word that is not known here, expected"),
        (json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "on": s, "keys": [{ "at": 0, "value": 1 }] }]).to_string(), "hangs on a moment"),
    ];
    for (holds, says) in cases {
        d.file("ops.json", &holds);
        let (code, message) = d.from_file("ops.json").unwrap_err();
        assert_eq!(code, "invalid_request", "{holds}: {message}");
        assert!(message.contains(says) && message.contains("ops.json"), "{holds}: {message}");
        assert!(!message.contains("hunter"), "{holds}: {message}");
    }
    assert_eq!(d.head(), 0);
}

#[test]
fn it_is_read_inside_the_root_alone() {
    let mut d = Desk::new("walls");
    let ops = json!([bar("a", 0)]).to_string();
    std::fs::write(d.dir.join("outside.json"), &ops).unwrap();
    d.file("notes.txt", &ops);
    std::fs::create_dir(d.root.join("folder.json")).unwrap();
    let absolute = d.dir.join("outside.json").to_string_lossy().into_owned();
    for (path, code) in [("../outside.json", "unsafe_path"), (&absolute, "unsafe_path"), ("work/../../outside.json", "unsafe_path"), ("notes.txt", "unsafe_path"), ("folder.json", "unsafe_path"), ("", "unsafe_path"), ("nothing.json", "not_found"), ("//server/share/ops.json", "unsafe_path")] {
        assert_eq!(d.from_file(path).unwrap_err().0, code, "{path}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(d.dir.join("outside.json"), d.root.join("link.json")).unwrap();
        symlink(&d.dir, d.root.join("out")).unwrap();
        symlink("/dev/zero", d.root.join("zero.json")).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(d.root.join("pipe.json")).status().unwrap().success());
        for path in ["link.json", "out/outside.json", "zero.json", "pipe.json"] {
            assert_eq!(d.from_file(path).unwrap_err().0, "unsafe_path", "{path}");
        }
        // A link that stays inside is followed, as for other files.
        d.file("work/real.json", &ops);
        symlink(d.root.join("work/real.json"), d.root.join("inside.json")).unwrap();
        d.from_file("inside.json").unwrap();
    }
    // Four megabytes and no more.
    let four = 4 << 20;
    let long = |bytes: usize| format!("{}{}", json!([bar("long", 0)]), " ".repeat(bytes - json!([bar("long", 0)]).to_string().len()));
    d.file("long.json", long(four + 1));
    assert!(d.from_file("long.json").unwrap_err().1.contains("larger than 4 MB"));
    d.file("long.json", long(four));
    d.from_file("long.json").unwrap();
}
