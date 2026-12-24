//! SVG files made to hurt: small ones that ask for endless work or memory. Each
//! goes into a server of its own, by import and as a layer, drawn, moved by keys
//! and as a mask. All must be answered soon, with little memory, by a server
//! that goes on. The last test makes such files at random: a few in every run,
//! and for as long as `TOMADA_STRANGERS_MINUTES` says.
//! Needs ffmpeg and a graphics adapter.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// For one call, in the server's own processor time on all cores together: what else the machine does is no
/// matter. Drawing in software takes most of it. And by the clock, for one that hangs.
const SOON: Duration = Duration::from_secs(60);
const EVER: Duration = Duration::from_secs(240);
/// The most memory the server ever held, in MB. One that has drawn a small picture in software holds about 150.
const LITTLE: u64 = 600;

struct Server {
    root: PathBuf,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: i64,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Server {
    fn start(name: &str) -> Server {
        let root = std::env::temp_dir().join(format!("tomada-strangers-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // One that goes wrong must not take the machine with it.
        let mut child = Command::new("sh").args(["-c", "ulimit -v 4000000; exec \"$0\" --root \"$1\" --no-cache", env!("CARGO_BIN_EXE_tomada-mcp")]).arg(&root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut s = Server { root, child, stdin, stdout, next: 0 };
        s.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "strangers", "version": "0" } }));
        s.call("project_create", json!({ "project": "p.toma", "width": 640, "height": 360, "frame_rate": 30 })).unwrap();
        s
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        writeln!(self.stdin, "{}", json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the server ended");
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let body = &reply["result"]["structuredContent"];
        if reply["result"]["isError"] == true { Err(body.to_string()) } else { Ok(body.clone()) }
    }

    /// The processor time it has taken so far.
    fn busy(&self) -> Duration {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.child.id())).unwrap();
        // After the name, which may hold anything: user and system time are the 12th and 13th, in hundredths.
        let ticks: u64 = stat.rsplit_once(')').unwrap().1.split_whitespace().skip(11).take(2).map(|t| t.parse::<u64>().unwrap()).sum();
        Duration::from_millis(10 * ticks)
    }

    /// Megabytes at the most so far.
    fn most(&self) -> u64 {
        let status = std::fs::read_to_string(format!("/proc/{}/status", self.child.id())).unwrap();
        let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap();
        line.trim().trim_end_matches(" kB").trim().parse::<u64>().unwrap() / 1024
    }
}

/// One second of white, for a clip to be masked.
fn film() -> &'static [u8] {
    static MADE: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        let file = std::env::temp_dir().join(format!("tomada-strangers-{}.mkv", std::process::id()));
        let made = Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=white:s=640x360:r=30:d=1,format=gbrp", "-c:v", "ffv1", "-pix_fmt", "bgr0"]).arg(&file).status().expect("run ffmpeg");
        assert!(made.success());
        let bytes = std::fs::read(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        bytes
    });
    &MADE
}

/// What became of a file.
struct Fate {
    /// What the import or the placing said when it was refused.
    said: Option<String>,
    /// The call that took longest, and what it was.
    longest: (Duration, &'static str),
    most: u64,
}

/// Import a file, put it on the canvas, draw it, move it and mask with it.
fn fate(name: &str, svg: &str) -> Fate {
    // One at a time: each draws on all cores.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Server::start(name);
    std::fs::write(s.root.join("a.svg"), svg).unwrap();
    let mut longest = (Duration::ZERO, "");
    let mut timed = |s: &mut Server, what: &'static str, tool: &str, mut args: Value| {
        args["project"] = json!("p.toma");
        let (began, before) = (Instant::now(), s.busy());
        let out = s.call(tool, args);
        let (took, busy) = (began.elapsed(), s.busy() - before);
        longest = longest.max((took, what));
        assert!(busy < SOON && took < EVER, "{name}: {what} took {took:?}, {busy:?} of the processor");
        out
    };
    let mut head = 0;
    let said;
    match timed(&mut s, "import", "asset_import", json!({ "path": "a.svg", "kind": "svg" })) {
        Err(e) => said = Some(e),
        Ok(asset) => {
            let mut edit = |s: &mut Server, what: &'static str, ops: Value| {
                let done = timed(s, what, "edit_apply", json!({ "expected_revision": head, "ops": ops }));
                if let Ok(done) = &done {
                    head = done["revision"].as_i64().unwrap();
                }
                done
            };
            let placed = edit(&mut s, "place", json!([{ "op": "add_vector", "id": "logo", "svg": asset["hash"], "x": 0, "y": 0, "start": 0, "duration": 1 }]));
            said = placed.err();
            let mut moved = false;
            if said.is_none() {
                moved = edit(&mut s, "keys", json!([
                    { "op": "set_keyframes", "layer": "logo", "property": "scale", "keys": [{ "at": 0, "value": 0.3 }, { "at": "1/3", "value": 1 }, { "at": 1, "value": 3 }] },
                    { "op": "set_keyframes", "layer": "logo", "property": "rotation", "keys": [{ "at": "1/3", "value": 0 }, { "at": 1, "value": 40 }] }
                ])).is_ok();
            }
            if said.is_none() {
                // Refused or not, at rest, small, turned and large.
                for (what, frame) in [("a frame", 10), ("a small frame", 1), ("a turned frame", 14), ("a large frame", 28)].into_iter().take(if moved { 4 } else { 1 }) {
                    let _ = timed(&mut s, what, "render_png", json!({ "frame": frame, "output": "f.png", "overwrite": true, "clean": true }));
                }
            }
            std::fs::write(s.root.join("film.mkv"), film()).unwrap();
            let film = s.call("media_import", json!({ "project": "p.toma", "path": "film.mkv" })).unwrap()["hash"].clone();
            let mut edit = |s: &mut Server, what: &'static str, ops: Value| timed(s, what, "edit_apply", json!({ "expected_revision": head, "ops": ops }));
            let masked = edit(&mut s, "mask", json!([{ "op": "add_clip", "id": "v", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 1 }, { "op": "set_mask", "clip": "v", "mask": { "svg": asset["hash"] } }]));
            if masked.is_ok() {
                let _ = timed(&mut s, "a masked frame", "render_png", json!({ "frame": 5, "output": "m.png", "overwrite": true, "clean": true, "without": [{ "layer": "logo" }] }));
            }
        }
    }
    s.call("project_status", json!({ "project": "p.toma" })).expect("it goes on");
    let most = s.most();
    println!("{name}: {} bytes, {} {:.1?}, {most} MB, {:.160}", svg.len(), longest.1, longest.0, said.as_deref().unwrap_or("taken"));
    assert!(most < LITTLE, "{name} took {most} MB");
    Fate { said, longest, most }
}

fn take(name: &str, svg: &str) -> Option<String> {
    fate(name, svg).said
}

fn wrap(inner: &str) -> String {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">{inner}</svg>"##)
}

/// What it says when there is too much to do: in reading the file, and in drawing it.
const READ: &str = "too much work to read";
const WORK: &str = "too much work at this size";
const RECT: &str = r##"<rect width="9" height="9"/>"##;

fn refused(name: &str, svg: &str, needle: &str) {
    let said = take(name, svg).unwrap_or_else(|| panic!("{name} was taken"));
    assert!(said.contains(needle), "{name}: {said:.400}");
}

fn taken(name: &str, svg: &str) {
    let said = take(name, svg);
    assert!(said.is_none(), "{name}: {said:?}");
}

#[test]
fn references_and_styles_come_to_an_end() {
    refused("fallbacks", &wrap(&format!(r##"<rect width="9" height="9" fill="{}red"/>"##, "url(#g) ".repeat(20_000))), "is not supported");
    let many = |selectors: usize, declarations: usize| wrap(&format!("<style>{}{{{}}}</style>{RECT}", vec!["a"; selectors].join(","), "fill:red;".repeat(declarations)));
    refused("declarations", &many(200, 25_000), "declarations");
    taken("selectors", &many(2000, 10_000));
    refused("all", &wrap(&format!("<style>*{{{}}}</style>{}", "fill:red;".repeat(50_000), RECT.repeat(900))), "declarations");
    let classes = |i: usize| format!(r##"<g class="c x{i}"/>"##);
    refused("fits", &wrap(&format!("<style>{}</style>{}{RECT}", ".c{fill:red;stroke:red;opacity:1}".repeat(2000), (0..20_000).map(classes).collect::<String>())), READ);
    // A long value for everything of a class.
    let of = |css: &str| wrap(&format!("<style>.a{{{css}}}</style>{}{RECT}", "<g class=\"a\"/>".repeat(30_000)));
    refused("a transform for a class", &of(&format!("transform:{}", "scale(1)".repeat(40_000))), READ);
    refused("dashes for a class", &of(&format!("stroke-dasharray:{}", "1 ".repeat(150_000))), READ);
}

#[test]
fn clip_paths_are_there_once_and_counted() {
    let shapes = r##"<rect width="1" height="1"/>"##.repeat(100);
    let chained: String = (0..31).map(|i| format!(r##"<clipPath id="c{i}" clip-path="url(#c{})">{shapes}</clipPath>"##, i + 1)).collect();
    let chained = format!("{chained}<clipPath id=\"c31\">{shapes}</clipPath>");
    // As the review had it, and with a place of its own for each group, so that no two are alike.
    let nested = |moved: &str, paths: usize| wrap(&format!("{chained}{}{}{}", format!("<g clip-path=\"url(#c0)\"{moved}>").repeat(29), RECT.repeat(paths), "</g>".repeat(29)));
    take("chained", &nested("", 1000));
    refused("chained and moved", &nested(" transform=\"translate(1)\"", 1000), "clip paths cut the same");
    // One curve as long as they come, used again and again.
    let curve = "c900000 900000 -900000 900000 9 9".repeat(100);
    refused("curves", &wrap(&format!("<path id=\"p\" d=\"M0 0{curve}\"/><clipPath id=\"c\">{}</clipPath><rect width=\"900\" height=\"900\" clip-path=\"url(#c)\"/>", "<use href=\"#p\"/>".repeat(99))), WORK);
    refused("curves again", &wrap(&format!("<path id=\"p\" d=\"M0 0{curve}\"/>{}", "<use href=\"#p\"/>".repeat(99))), WORK);
    // A long transform on a clip path, on a shape that is in many, and on a gradient others take from.
    let long = "scale(1)".repeat(60_000);
    refused("a clip path for many", &wrap(&format!("<clipPath id=\"c\" transform=\"{long}\">{RECT}</clipPath>{}{RECT}", "<g clip-path=\"url(#c)\"/>".repeat(20_000))), READ);
    refused("a shape in many", &wrap(&format!("<defs><rect id=\"r\" width=\"9\" height=\"9\" transform=\"{long}\"/></defs>{}", (0..340).map(|i| format!("<clipPath id=\"c{i}\"><use href=\"#r\"/></clipPath><rect width=\"9\" height=\"9\" clip-path=\"url(#c{i})\"/>")).collect::<String>())), READ);
    refused("a gradient for many", &wrap(&format!("<linearGradient id=\"g\" gradientTransform=\"{}\"><stop/></linearGradient>{}{RECT}", "scale(1)".repeat(20_000), (0..9000).map(|i| format!("<linearGradient id=\"g{i}\" href=\"#g\"/><g fill=\"url(#g{i})\"/>")).collect::<String>())), READ);
    // One clip path of many curves for many paths, each with a stroke.
    let curves: String = (0..3000).map(|i| format!("M{} {}c9 -9 30 40 60 0z", i % 60 * 16, i / 60 * 20)).collect();
    take("many below one clip path", &wrap(&format!("<clipPath id=\"c\"><path d=\"{curves}\"/></clipPath><g clip-path=\"url(#c)\">{}</g>", (0..999).map(|i| format!("<rect x=\"{}\" y=\"{}\" width=\"9\" height=\"9\" stroke=\"red\"/>", i % 40 * 24, i / 40 * 36)).collect::<String>())));
    // The same by masks, each below many groups that have strokes, so that their box is asked for.
    let mask = format!("<mask id=\"m\" fill=\"white\"><path d=\"{curves}\"/></mask>");
    take("many below one mask", &wrap(&format!("{mask}{}", (0..300).map(|i| format!("<g mask=\"url(#m)\"><rect x=\"{}\" y=\"{}\" width=\"99\" height=\"99\" stroke=\"red\"/><rect width=\"9\" height=\"9\"/></g>", i % 20 * 40, i / 20 * 60)).collect::<String>())));
    refused("a mask for many", &wrap(&format!("<mask id=\"m\" fill=\"white\" x=\"{}0\">{RECT}</mask>{}{RECT}", " ".repeat(500_000), "<g mask=\"url(#m)\"/>".repeat(20_000))), READ);
    refused("round corners", &wrap(&format!("<path id=\"p\" stroke=\"red\" stroke-width=\"900000\" stroke-linejoin=\"round\" d=\"M0 0{}\"/>{}", "l9 9l-9 9".repeat(500), "<use href=\"#p\"/>".repeat(99))), WORK);
}

#[test]
fn dashes_and_round_ends_are_counted() {
    let dotted = "<path id=\"p\" d=\"M0 0H1000\" stroke=\"red\" stroke-width=\"2000\" stroke-linecap=\"round\" stroke-dasharray=\"0 .02\"/>";
    refused("round dots", &wrap(dotted), WORK);
    refused("round dots again", &wrap(&format!("{}{}", dotted.replace(".02", "2"), "<use href=\"#p\"/>".repeat(60))), WORK);
    let pattern = "1 ".repeat(200_000);
    refused("a pattern begun anew", &wrap(&format!("<path d=\"{}\" stroke=\"red\" stroke-dashoffset=\"199999\" stroke-dasharray=\"{pattern}\"/>", "M0 0h1".repeat(49_000))), WORK);
}

#[test]
fn namespaces_and_ancestors_are_not_walked_for_ever() {
    let own: String = (0..20_000).map(|i| format!("<g xmlns:n{i}=\"u\">")).collect();
    refused("nested namespaces", &wrap(&format!("{own}{RECT}{}", "</g>".repeat(20_000))), READ);
    let many: String = (0..20_000).map(|i| format!(" xmlns:n{i}=\"u\"")).collect();
    refused("copied namespaces", &wrap(&format!("<g{many}>{}{RECT}</g>", "<g xmlns:m=\"v\"/>".repeat(20_000))), READ);
    let root = format!("{}<svg xmlns=\"urn:x\" viewBox=\"0 0 9 9\">{}{RECT}</svg>", "<!---->".repeat(85_000), "<a/>".repeat(100_000));
    taken("behind many comments", &root);
    // Nested deeper than is drawn, where nothing asks how deep.
    let deep = format!("<defs>{}<use id=\"u\" href=\"#r\"/>{}</defs><rect id=\"r\" width=\"9\" height=\"9\"/>", "<g>".repeat(100_000), "</g>".repeat(100_000));
    taken("deep definitions", &wrap(&deep));
    refused("deep groups", &wrap(&format!("{}{}{RECT}", "<g>".repeat(100_000), "</g>".repeat(100_000))), "nested");
}

#[test]
fn a_star_that_clips_is_worked_out_or_given_up_soon() {
    let star = |n: usize| {
        let point = |i: usize| ((i * (n / 2)) as f64 / n as f64 * std::f64::consts::TAU).sin_cos();
        let points: String = (0..n).map(|i| { let (s, c) = point(i); format!("{:.2},{:.2} ", 500.0 + 500.0 * c, 500.0 + 500.0 * s) }).collect();
        wrap(&format!("<clipPath id=\"c\"><polygon points=\"{points}\"/></clipPath><rect width=\"1000\" height=\"1000\" clip-path=\"url(#c)\"/>"))
    };
    taken("a star", &star(101));
    refused("a large star", &star(1201), WORK);
    refused("a huge star", &star(30_001), WORK);
}

#[test]
fn what_is_read_again_and_again_is_read_once() {
    // Where something stands is worked out for an error only.
    taken("behind a comment", &wrap(&format!("<!--{}-->{}{RECT}", "x".repeat(900_000), "<g/>".repeat(19_000))));
    let long = "x".repeat(600_000);
    let uses = "<use href=\"#a\"/>".repeat(900);
    for (name, inner) in [
        ("an unread attribute", format!("<rect id=\"a\" data-x=\"{long}\" width=\"9\" height=\"9\"/>{uses}")),
        ("many attributes", format!("<rect id=\"a\" {} width=\"9\" height=\"9\"/>{uses}", (0..9000).map(|i| format!("a{i}=\"\" ")).collect::<String>())),
        ("blanks", format!("<g id=\"a\">{}{RECT}</g>{uses}", " ".repeat(900_000))),
        ("comments", format!("<g id=\"a\">{}{RECT}</g>{uses}", "<!---->".repeat(120_000))),
        ("missing references", format!("<!--{long}-->{}", "<path d=\"M0 0H1\" fill=\"url(#no) red\"/>".repeat(900))),
        ("stops", format!("<linearGradient id=\"s\" {}><stop/><stop offset=\"1\"/></linearGradient>{}", (0..9000).map(|i| format!("a{i}=\"\" ")).collect::<String>(), (0..900).map(|i| format!("<linearGradient id=\"g{i}\" href=\"#s\"/><path d=\"M0 0H1\" fill=\"url(#g{i})\"/>")).collect::<String>())),
    ] {
        taken(name, &wrap(&inner));
    }
    refused("endless attributes", &wrap(&format!("<g {}/>{RECT}", (0..50_000).map(|i| format!("a{i}=\"\" ")).collect::<String>())), READ);
    refused("a transform", &wrap(&format!("<g id=\"a\" transform=\"{}\"/>{}{RECT}", "scale(1) ".repeat(60_000), "<use href=\"#a\"/>".repeat(9000))), READ);
    take("dashes", &wrap(&format!("<g stroke=\"red\" stroke-dasharray=\"{}\">{}</g>", "9 ".repeat(300_000), "<path d=\"M0 0H1\"/>".repeat(1000))));
    let entities = |n: usize| format!("<!DOCTYPE svg [{}]>{}", (0..n).map(|i| format!("<!ENTITY e{i} \"\">")).collect::<String>(), wrap(RECT));
    refused("entities", &entities(45_000), "more than 100 entities");
    taken("a few entities", &entities(20));
}

/// Blanks are allowed almost everywhere, and as many as one likes.
#[test]
fn long_blanks_are_passed_once() {
    for (kind, blank) in [("spaces", " "), ("tabs", "\t"), ("lines", "\n"), ("mixed", " \t\r\n")] {
        let long = blank.repeat(900_000 / blank.len());
        taken(&format!("{kind} before ="), &wrap(&format!("<g a{long}=\"x\"/>{RECT}")));
        taken(&format!("{kind} after ="), &wrap(&format!("<g a={long}\"x\"/>{RECT}")));
        taken(&format!("{kind} before the end"), &wrap(&format!("<g a=\"x\"{long}/>{RECT}")));
        refused(&format!("{kind} without end"), &format!("{}<g a{long}", wrap("").replace("</svg>", "")), "well-formed");
        refused(&format!("{kind} and no ="), &wrap(&format!("<g a{long}b=\"x\"/>{RECT}")), "well-formed");
    }
    let long = " ".repeat(150_000);
    let words = "a ".repeat(400_000);
    refused("words without end", &format!("<svg {words}"), "well-formed");
    refused("a value without end", &format!("<svg a=\"{words}"), "well-formed");
    refused("a comment without end", &format!("{}<!--{words}", wrap(RECT)), "well-formed");
    taken("blanks in values", &wrap(&format!("<path transform=\"translate({long}1 2){long}\" stroke=\"red\" stroke-dasharray=\"1{long}2\" d=\"M0 0{long}L9 9\"/>")));
    taken("blanks in lists", &wrap(&format!("<polygon points=\"0 0{long}9 0{long}9 9\"/><rect width=\"{long}9\" height=\"9\"/>")));
    taken("blanks in styles", &wrap(&format!("<style>{long}.a{long}{{{long}fill{long}:red{long};}}</style><rect class=\"a\" width=\"9\" height=\"9\"/>")));
    let entity = format!("<!DOCTYPE svg [<!ENTITY{long}e{long}\"x\"{long}>]>{}", wrap(RECT));
    taken("blanks in an entity", &entity);
}

/// What one drawing may have the card paint is counted too, whatever makes it much.
#[test]
fn painting_ends() {
    let full = "width=\"1000\" height=\"1000\"";
    let g = "<linearGradient id=\"g\"><stop/><stop offset=\"1\" stop-color=\"red\"/></linearGradient>";
    take("many whole pictures", &wrap(&format!("<rect {full} stroke=\"red\"/>").repeat(999)));
    take("many gradients", &wrap(&format!("{g}{}", format!("<rect {full} fill=\"url(#g)\" stroke=\"url(#g)\"/>").repeat(999))));
    take("many faded groups", &wrap(&format!("<g opacity=\".5\"><rect {full}/><rect {full} fill=\"red\"/></g>").repeat(499)));
    take("tall edges", &wrap(&format!("<path d=\"M0 0{}\"/>", "l.1 999l.1 -999".repeat(5000)).repeat(9)));
}

/// Random numbers that are the same everywhere.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % below.max(1)
    }

    /// As often small as large.
    fn many(&mut self, most: usize) -> usize {
        let bits = (usize::BITS - most.leading_zeros()) as usize;
        let up_to = 1usize << (self.next(bits) + 1);
        1 + self.next(up_to.min(most))
    }

    fn of<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.next(all.len())]
    }

    fn number(&mut self) -> String {
        match self.next(8) {
            0 => "0".into(),
            1 => format!(".0{}", self.next(99) + 1),
            2 => format!("{}", self.next(900_000)),
            3 => format!("-{}", self.next(900)),
            _ => format!("{}", self.next(1000)),
        }
    }
}

/// A blank, and now and then a very long one.
fn blank(d: &mut Dice) -> String {
    let n = if d.next(60) == 0 { d.many(300_000) } else { 1 };
    d.of(&[" ", "\t", "\n", " \r\n"]).repeat(n)
}

/// A value with some of its blanks made long.
fn value(d: &mut Dice, name: &str) -> String {
    let plain = tight(d, name);
    if d.next(6) > 0 {
        return plain;
    }
    let mut out = blank(d);
    for (i, word) in plain.split(' ').enumerate() {
        // Between a few words only, wherever they are.
        if i > 0 {
            out += &if d.next(4) == 0 && out.len() < 400_000 { blank(d) } else { " ".into() };
        }
        out += word;
    }
    out + &blank(d)
}

/// Values that are long, or make much of little.
fn tight(d: &mut Dice, name: &str) -> String {
    let most = if d.next(3) == 0 { 40_000 } else { 60 };
    let n = d.many(most);
    let numbers = |d: &mut Dice, n: usize| (0..n).map(|_| d.number()).collect::<Vec<_>>().join(" ");
    match name {
        "transform" | "gradientTransform" => match d.next(3) {
            0 => d.of(&["scale(1)", "translate(1 1)", "rotate(7)"]).repeat(n),
            1 => format!("translate({} {}) rotate({})", d.next(900), d.next(900), d.next(360)),
            _ => format!("scale({}.{})", d.next(4), d.next(9) + 1),
        },
        "stroke-dasharray" => match d.next(3) { 0 => "1 2 ".repeat(n), 1 => format!("0 {}", d.number().trim_start_matches('-')), _ => format!("{} {}", d.next(30), d.next(30) + 1) },
        "stroke-dashoffset" => d.number(),
        "stroke-width" => d.number().trim_start_matches('-').to_string(),
        "stroke-linecap" => d.of(&["round", "square", "butt"]).into(),
        "stroke-linejoin" => d.of(&["round", "bevel", "miter"]).into(),
        "opacity" | "fill-opacity" => format!(".{}", d.next(9)),
        "fill" | "stroke" => { let i = d.next(12); let c = d.of(&["red", "none", "currentColor", "#123456"]).to_string(); if d.next(2) == 0 { format!("url(#g{i})") } else if d.next(5) == 0 { format!("url(#no) {c}") } else { c } }
        "clip-path" => format!("url(#c{})", d.next(12)),
        "mask" => format!("url(#m{})", d.next(12)),
        "clip-rule" | "fill-rule" => d.of(&["evenodd", "nonzero", "inherit"]).into(),
        "class" => (0..n.min(9000)).map(|_| format!("k{}", d.next(20))).collect::<Vec<_>>().join(" "),
        "points" => numbers(d, 2 * n),
        "d" => {
            let mut out = format!("M{} {}", d.next(1000), d.next(1000));
            for _ in 0..n {
                let (c, k) = [("c", 6), ("l", 2), ("q", 4), ("M", 2), ("z", 0), ("h", 1), ("C", 6), ("t", 2)][d.next(8)];
                out += c;
                out += &numbers(d, k);
            }
            out
        }
        _ => d.number().trim_start_matches('-').to_string(),
    }
}

const LOOKS: &[&str] = &["transform", "stroke-dasharray", "stroke-dashoffset", "stroke-width", "stroke-linecap", "stroke-linejoin", "opacity", "fill-opacity", "fill", "stroke", "clip-path", "mask", "clip-rule", "fill-rule", "class"];

fn looks(d: &mut Dice) -> String {
    (0..d.next(6)).map(|_| LOOKS[d.next(LOOKS.len())]).collect::<std::collections::BTreeSet<_>>().into_iter().map(|n| { let (a, b, c) = (blank(d), if d.next(5) == 0 { blank(d) } else { String::new() }, if d.next(5) == 0 { blank(d) } else { String::new() }); format!("{a}{n}{b}={c}\"{}\"", value(d, n)) }).collect()
}

fn shape(d: &mut Dice, id: &str) -> String {
    let more = if d.next(3) == 0 { looks(d) } else { String::new() };
    bare(d, id, &more)
}

fn bare(d: &mut Dice, id: &str, more: &str) -> String {
    match d.next(7) {
        0 | 1 => format!("<path{id} d=\"{}\"{more}/>", value(d, "d")),
        2 => format!("<polygon{id} points=\"{}\"{more}/>", value(d, "points")),
        3 => format!("<circle{id} cx=\"{}\" cy=\"{}\" r=\"{}\"{more}/>", d.next(1000), d.next(1000), d.next(900)),
        _ => format!("<rect{id} x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\"{more}/>", d.next(1000), d.next(1000), d.next(900), d.next(900), d.next(9)),
    }
}

/// One part of a file, and how often it is there.
fn piece(d: &mut Dice, left: usize) -> String {
    let i = d.next(12);
    let one = match d.next(16) {
        0 if d.next(3) == 0 => format!("<style>{}</style>", (0..d.many(200)).map(|_| { let k = d.next(20); let n = LOOKS[d.next(LOOKS.len() - 1)]; format!("{}{}{{{n}{}:{}}}", if d.next(9) == 0 { blank(d) + "/*" + &blank(d) + "*/" } else { String::new() }, [format!(".k{k}"), "g".into(), "*".into(), format!("#u{i}"), format!("path.k{k},rect")][d.next(5)], if d.next(9) == 0 { blank(d) } else { String::new() }, value(d, n)) }).collect::<String>()),
        1 => { let href = if d.next(2) == 0 { format!(" href=\"#g{}\"", i + 1) } else { String::new() }; let t = value(d, "gradientTransform"); format!("<{0}Gradient id=\"g{i}\"{href} gradientTransform=\"{t}\" gradientUnits=\"{1}\">{2}</{0}Gradient>", d.of(&["linear", "radial"]), d.of(&["userSpaceOnUse", "objectBoundingBox"]), "<stop offset=\".5\" stop-color=\"red\"/>".repeat(d.next(300))) }
        2 | 3 => { let next = if d.next(2) == 0 { format!(" clip-path=\"url(#c{})\"", i + 1) } else { String::new() }; let inner: String = (0..d.many(90)).map(|_| { let more = if d.next(9) == 0 { format!(" transform=\"{}\"", value(d, "transform")) } else { String::new() }; if d.next(40) == 0 { format!("<use href=\"#u{}\" x=\"{}\"/>", d.next(12), d.next(900)) } else { bare(d, "", &more) } }).collect(); format!("<clipPath id=\"c{i}\"{next} transform=\"{}\">{inner}</clipPath>", value(d, "transform")) }
        4 => { let s = shape(d, &format!(" id=\"u{i}\"")); format!("<defs>{s}</defs>") }
        5 => { let inner = format!("<use href=\"#u{}\"/>", i + 1).repeat(d.many(40)); format!("<defs><g id=\"u{i}\"{}>{inner}</g></defs>", looks(d)) }
        6 => { let s = shape(d, ""); format!("<symbol id=\"u{i}\">{s}</symbol>") }
        7 => { let deep = d.many(31); let inner = shape(d, "").repeat(d.many(40)); format!("{}{inner}{}", format!("<g{}>", looks(d)).repeat(deep), "</g>".repeat(deep)) }
        8 => format!("<!--{}{}-->", "x".repeat(d.many(300_000)), blank(d)),
        9 => (0..d.many(3000)).map(|k| format!("<g xmlns:n{k}=\"u\" n{k}:a=\"\"/>")).collect(),
        10 => format!("<g {}/>", (0..d.many(6000)).map(|k| format!("a{k}=\"\" ")).collect::<String>()),
        11 => format!("<metadata>{}</metadata>", "<x a=\"b\"/>".repeat(d.many(5000))),
        12 | 13 => {
            let units = [String::new(), format!(" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"0\" width=\"{}\" height=\"900\"", d.next(500), d.next(900)), " x=\"0\" y=\"0\" width=\".7\" height=\"1\"".into(), " maskContentUnits=\"objectBoundingBox\"".into()][d.next(20).min(3) % 4].clone();
            let how = d.of(&["fill=\"white\"", "style=\"mask-type:alpha\"", "fill=\"white\"", "fill=\"#ffe\""]);
            let inner: String = (0..d.many(60)).map(|_| if d.next(4) == 0 { format!("<use href=\"#u{}\"/>", 12) } else { bare(d, "", "") }).collect();
            format!("<mask id=\"m{i}\" {how}{units}>{inner}</mask>")
        }
        _ => shape(d, ""),
    };
    // What names something is there once; what does not, or refers to it, often.
    let often = |d: &mut Dice, s: &str| s.repeat(d.many(3000).min(1 + left / s.len().max(1)));
    match d.next(3) {
        0 if !one.contains(" id=") && !one.contains("<style") => often(d, &one),
        1 => { let refer = match d.next(5) { 3 => { let inner = shape(d, "").repeat(1 + d.next(4)); format!("<g mask=\"url(#m{i})\" stroke=\"{}\">{inner}</g>", d.of(&["red", "none"])) } 0 => format!("<use href=\"#u{i}\"{}/>", looks(d)), 1 => format!("<g{}/>", looks(d)), 2 => { let s = shape(d, ""); s }, _ => format!("<rect width=\"900\" height=\"900\" clip-path=\"url(#c{i})\" fill=\"url(#g{i})\"/>") }; let many = often(d, &refer); one + &many }
        _ => one,
    }
}

fn anything(seed: u64) -> String {
    let mut d = Dice(seed.wrapping_mul(0x9e3779b97f4a7c15) ^ 0x5bd1e995);
    (0..7).for_each(|_| { d.next(2); });
    let most = 1usize << (10 + d.next(11));
    let mut inner = String::new();
    for _ in 0..d.many(24) {
        if inner.len() >= most {
            break;
        }
        let next = piece(&mut d, most - inner.len());
        if inner.len() + next.len() < 1_000_000 {
            inner += &next;
        }
    }
    let looks = looks(&mut d);
    // Whatever is referred to is there: the first that has a name has it.
    let last: String = (0..13).map(|i| format!("<linearGradient id=\"g{i}\"><stop/><stop offset=\"1\" stop-color=\"red\"/></linearGradient><clipPath id=\"c{i}\"><circle cx=\"500\" cy=\"500\" r=\"{}\"/></clipPath><mask id=\"m{i}\"><path fill=\"#fff\" d=\"M0 0H900V{}H0z\"/></mask><defs><path id=\"u{i}\" d=\"M0 0c9 900 900 900 900 0z\"/></defs>", 300 + 30 * i, 90 + 60 * i)).collect();
    inner += &last;
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000"{}>{inner}{RECT}</svg>"##, if looks.len() < 9000 { looks } else { String::new() })
}

#[test]
fn anything_at_random_ends() {
    let minutes: Option<u64> = std::env::var("TOMADA_STRANGERS_MINUTES").ok().map(|m| m.parse().unwrap());
    let from: u64 = std::env::var("TOMADA_STRANGERS_FROM").ok().map_or(0, |m| m.parse().unwrap());
    let began = Instant::now();
    let (mut slow, mut large) = (Vec::new(), Vec::new());
    let (mut taken, mut said) = (0, std::collections::BTreeMap::<String, usize>::new());
    let mut seed = from;
    while minutes.map_or(seed < from + 25, |m| began.elapsed() < Duration::from_secs(60 * m)) {
        let svg = anything(seed);
        if let Ok(keep) = std::env::var("TOMADA_STRANGERS_KEEP") {
            std::fs::write(format!("{keep}/{seed}.svg"), &svg).unwrap();
        }
        let fate = fate(&format!("random {seed}"), &svg);
        slow.push((fate.longest.0, seed, fate.longest.1, svg.len()));
        large.push((fate.most, seed, svg.len()));
        match fate.said {
            None => taken += 1,
            Some(words) => {
                let words = ["too much work to read", "too much work at this size", "nested", "is not supported", "draws itself", "takes from itself", "clipped by itself", "inside each other", "paths", "path data", "line segments", "dashes", "clip paths cut", "inside a <clipPath>", "selectors", "stops", "well-formed", "not in the file"].iter().find(|w| words.contains(**w)).map_or(words.chars().take(200).collect(), |w| w.to_string());
                *said.entry(words).or_default() += 1;
            }
        }
        seed += 1;
    }
    slow.sort_by(|a, b| b.cmp(a));
    large.sort_by(|a, b| b.cmp(a));
    println!("{} files in {:.0?}, {taken} taken, refused {said:?}\nslowest {:.1?}\nlargest {:?}", seed - from, began.elapsed(), &slow[..slow.len().min(5)], &large[..large.len().min(5)]);
}
