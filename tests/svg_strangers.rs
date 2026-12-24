//! SVG files made to hurt: small ones that ask for endless work or memory. Each
//! goes into a server of its own, by import and as a layer, and must be answered
//! soon, with little memory, by a server that goes on.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Long for a loaded machine: each takes a second or two at the most.
const SOON: Duration = Duration::from_secs(20);
/// The most memory the server ever held, in MB. A quiet one holds about 30.
const LITTLE: u64 = 450;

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

    /// Megabytes at the most so far.
    fn most(&self) -> u64 {
        let status = std::fs::read_to_string(format!("/proc/{}/status", self.child.id())).unwrap();
        let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap();
        line.trim().trim_end_matches(" kB").trim().parse::<u64>().unwrap() / 1024
    }
}

/// Import a file and put it on the canvas. What it says when it is refused, or None.
fn take(name: &str, svg: &str) -> Option<String> {
    let mut s = Server::start(name);
    std::fs::write(s.root.join("a.svg"), svg).unwrap();
    let began = Instant::now();
    let said = match s.call("asset_import", json!({ "project": "p.toma", "path": "a.svg", "kind": "svg" })) {
        Err(e) => Some(e),
        Ok(asset) => s.call("edit_apply", json!({ "project": "p.toma", "expected_revision": 0, "ops": [{ "op": "add_vector", "id": "logo", "svg": asset["hash"], "x": 0, "y": 0 }] })).err(),
    };
    let took = began.elapsed();
    s.call("project_status", json!({ "project": "p.toma" })).expect("it goes on");
    println!("{name}: {} bytes, {took:.1?}, {} MB, {:.200}", svg.len(), s.most(), said.as_deref().unwrap_or("taken"));
    assert!(took < SOON, "{name} took {took:?}");
    assert!(s.most() < LITTLE, "{name} took {} MB", s.most());
    said
}

fn wrap(inner: &str) -> String {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">{inner}</svg>"##)
}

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
    refused("fits", &wrap(&format!("<style>{}</style>{}{RECT}", ".c{fill:red;stroke:red;opacity:1}".repeat(2000), (0..20_000).map(classes).collect::<String>())), "too many of its elements");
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
    refused("curves", &wrap(&format!("<path id=\"p\" d=\"M0 0{curve}\"/><clipPath id=\"c\">{}</clipPath><rect width=\"900\" height=\"900\" clip-path=\"url(#c)\"/>", "<use href=\"#p\"/>".repeat(99))), "line segments");
    refused("curves again", &wrap(&format!("<path id=\"p\" d=\"M0 0{curve}\"/>{}", "<use href=\"#p\"/>".repeat(99))), "line segments");
    refused("round corners", &wrap(&format!("<path id=\"p\" stroke=\"red\" stroke-width=\"900000\" stroke-linejoin=\"round\" d=\"M0 0{}\"/>{}", "l9 9l-9 9".repeat(500), "<use href=\"#p\"/>".repeat(99))), "line segments");
}

#[test]
fn a_star_that_clips_is_worked_out_or_given_up_soon() {
    let star = |n: usize| {
        let point = |i: usize| ((i * (n / 2)) as f64 / n as f64 * std::f64::consts::TAU).sin_cos();
        let points: String = (0..n).map(|i| { let (s, c) = point(i); format!("{:.2},{:.2} ", 500.0 + 500.0 * c, 500.0 + 500.0 * s) }).collect();
        wrap(&format!("<clipPath id=\"c\"><polygon points=\"{points}\"/></clipPath><rect width=\"1000\" height=\"1000\" clip-path=\"url(#c)\"/>"))
    };
    taken("a star", &star(101));
    refused("a large star", &star(1201), "too many pieces");
    refused("a huge star", &star(30_001), "too many pieces");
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
    refused("endless attributes", &wrap(&format!("<g {}/>{RECT}", (0..50_000).map(|i| format!("a{i}=\"\" ")).collect::<String>())), "more than 10000 attributes");
    refused("a transform", &wrap(&format!("<g id=\"a\" transform=\"{}\"/>{}{RECT}", "scale(1) ".repeat(60_000), "<use href=\"#a\"/>".repeat(9000))), "bytes of their properties");
    refused("dashes", &wrap(&format!("<g stroke=\"red\" stroke-dasharray=\"{}\">{}</g>", "9 ".repeat(300_000), "<path d=\"M0 0H1\"/>".repeat(1000))), "stroke-dasharray");
    let entities = |n: usize| format!("<!DOCTYPE svg [{}]>{}", (0..n).map(|i| format!("<!ENTITY e{i} \"\">")).collect::<String>(), wrap(RECT));
    refused("entities", &entities(45_000), "more than 100 entities");
    taken("a few entities", &entities(20));
}
