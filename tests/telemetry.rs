//! Feedback and usage counts against a server of the test's own: what is sent
//! is what is documented, a no is a no, and nothing of it is in the way.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::telemetry::{command, Setup, Telemetry};
use tomada::Workspace;

const DAY: i64 = 86_400_000;
/// Monday, 4 January 2027, at noon.
const MONDAY: i64 = 1_799_064_000_000;

/// How a server answers.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Fine,
    Status(u16),
    Nonsense,
    Silent,
}

struct Server {
    url: String,
    opened: Arc<AtomicUsize>,
    got: Arc<Mutex<Vec<(String, Value)>>>,
    how: Arc<Mutex<As>>,
}

impl Server {
    fn new() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let out = Server { url: format!("http://{}/t", listener.local_addr().unwrap()), opened: Arc::default(), got: Arc::default(), how: Arc::new(Mutex::new(As::Fine)) };
        let (opened, got, how) = (out.opened.clone(), out.got.clone(), out.how.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                opened.fetch_add(1, Ordering::SeqCst);
                let (got, how) = (got.clone(), *how.lock().unwrap());
                std::thread::spawn(move || answer(stream, how, &got));
            }
        });
        out
    }

    fn is(&self, how: As) {
        *self.how.lock().unwrap() = how;
    }

    fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    fn got(&self, to: &str) -> Vec<Value> {
        self.got.lock().unwrap().iter().filter(|(path, _)| path == to).map(|(_, v)| v.clone()).collect()
    }
}

fn answer(mut stream: TcpStream, how: As, got: &Mutex<Vec<(String, Value)>>) {
    let mut from = BufReader::new(stream.try_clone().unwrap());
    let (mut head, mut long) = (Vec::new(), 0);
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        let line = line.trim().to_lowercase();
        long = line.strip_prefix("content-length:").map_or(long, |n| n.trim().parse().unwrap());
        head.push(line);
    }
    let mut body = vec![0; long];
    if from.read_exact(&mut body).is_err() || head.is_empty() {
        return;
    }
    let path = head[0].split(' ').nth(1).unwrap().to_string();
    // Nothing of the computer is in what goes round it.
    let headers: Vec<&str> = head[1..].iter().map(|l| l.split(':').next().unwrap()).collect();
    assert!(headers.iter().all(|h| ["host", "user-agent", "accept", "accept-encoding", "content-type", "content-length", "connection"].contains(h)), "{head:?}");
    assert!(head.iter().any(|l| l == "user-agent: tomada"), "{head:?}");
    match how {
        As::Fine => {
            got.lock().unwrap().push((path, serde_json::from_slice(&body).unwrap()));
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n");
        }
        As::Status(n) => drop(stream.write_all(format!("HTTP/1.1 {n} No\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes())),
        As::Nonsense => drop(stream.write_all(&[0xff; 4096])),
        As::Silent => std::thread::sleep(Duration::from_secs(30)),
    }
}

/// A computer with Tomada on it, on a day the test chooses.
struct Computer {
    dir: PathBuf,
    clock: Arc<AtomicI64>,
    setup: Setup,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Computer {
    fn new(name: &str, server: &Server) -> Computer {
        let dir = std::env::temp_dir().join(format!("tomada-telemetry-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("films")).unwrap();
        let clock = Arc::new(AtomicI64::new(MONDAY));
        let now = clock.clone();
        let setup = Setup { home: Some(dir.join("home")), also: Vec::new(), version: Some("0.9.0".into()), installed: "app".into(), url: server.url.clone(), off: false, app_since: None, now: Arc::new(move || now.load(Ordering::SeqCst)), patience: Duration::from_millis(700) };
        Computer { dir, clock, setup }
    }

    fn at(&self, days: i64) {
        self.clock.store(MONDAY + days * DAY, Ordering::SeqCst);
    }

    /// An engine that a program starts.
    fn session(&self, client: &str) -> Session {
        let mut ws = Workspace::without_cache(self.dir.join("films")).unwrap();
        let mut setup = self.setup.clone();
        if client.starts_with("tomada-desktop") && setup.app_since.is_none() {
            // An app that was started just now.
            setup.app_since = Some((self.clock.load(Ordering::SeqCst) / 1000).to_string());
        }
        ws.telemetry = Some(Telemetry::new(setup));
        let mut out = Session { ws };
        out.ask("initialize", json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": client, "version": "1" } }));
        out
    }

    /// The notice was said on an earlier day.
    fn knows(&self) {
        self.at(-3);
        self.session("claude-code").call("cache_status", json!({}));
        self.at(0);
    }

    fn run(&self, args: &[&str]) -> String {
        command(&self.setup, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>()).unwrap()
    }
}

struct Session {
    ws: Workspace,
}

impl Session {
    fn ask(&mut self, method: &str, params: Value) -> Value {
        tomada::mcp::handle(&mut self.ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })).unwrap()
    }

    /// The reply's texts, once nothing is on its way any more.
    fn call(&mut self, tool: &str, args: Value) -> Vec<String> {
        let out = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        self.ws.telemetry.as_ref().unwrap().settled();
        out["result"]["content"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().to_string()).collect()
    }

    fn says(&mut self, tool: &str, args: Value) -> Value {
        serde_json::from_str(&self.call(tool, args)[0]).unwrap()
    }
}

/// What the test's own computer is, where the example has another.
fn here(mut example: Value) -> Value {
    example["system"] = json!(std::env::consts::OS);
    example["processor"] = json!(if cfg!(target_arch = "x86_64") { "x64" } else { "arm64" });
    example
}

#[test]
fn a_count_is_the_one_that_is_documented_and_there_is_one_a_day() {
    let server = Server::new();
    let mut c = Computer::new("count", &server);
    c.knows();
    let mut s = c.session("claude-code");
    s.call("cache_status", json!({}));
    let first = server.got("/t/usage");
    assert_eq!(first.len(), 1);
    assert_eq!((&first[0]["first_ever"], &first[0]["first_this_week"], &first[0]["first_this_month"], first[0].get("from")), (&json!(true), &json!(true), &json!(true), None));
    // The same day, whoever asks, there is no other.
    s.call("cache_status", json!({}));
    c.session("codex").call("cache_status", json!({}));
    assert_eq!(server.got("/t/usage").len(), 1);
    // The app tells of its models; the next week, after an update, all of it is as in the documentation.
    let mut app = c.session("tomada-desktop");
    app.says("telemetry", json!({ "models": ["claude-opus-5-6", "acme-secret-7b"] }));
    app.says("telemetry", json!({ "models": ["claude-opus-5-6"] }));
    c.setup.version = Some("0.9.1".into());
    c.at(7);
    c.session("claude-code").call("cache_status", json!({}));
    let mut expected = here(serde_json::from_str(include_str!("../src/telemetry/usage.json")).unwrap());
    // Codex was there on the first day, after the count, and the app since; a model nobody knows is `other`.
    (expected["programs"], expected["models"]) = (json!(["app", "claude-code", "codex"]), json!(["claude-opus-5-6", "other"]));
    assert_eq!(server.got("/t/usage")[1], expected);
    // What was sent is not sent again, and later that month it is the first of nothing.
    c.at(8);
    c.session("claude-code").call("cache_status", json!({}));
    let last = server.got("/t/usage")[2].clone();
    assert_eq!((&last["models"], &last["programs"], &last["first_this_week"], last.get("from")), (&json!([]), &json!(["claude-code"]), &json!(false), None));
    // Everything sent is there to read.
    let sent = std::fs::read_to_string(c.dir.join("home/telemetry/sent.jsonl")).unwrap();
    let sent: Vec<Value> = sent.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(sent.iter().map(|l| l["message"].clone()).collect::<Vec<_>>(), server.got("/t/usage"));
}

#[test]
fn feedback_is_what_is_documented_and_the_reply_shows_all_of_it() {
    let server = Server::new();
    let mut c = Computer::new("feedback", &server);
    c.setup.version = Some("0.9.1".into());
    c.knows();
    let mut s = c.session("claude-code");
    s.call("edit_undo", json!({ "project": "none.toma" }));
    s.call("feedback", json!({ "kind": "idea", "text": "" }));
    let example: Value = serde_json::from_str(include_str!("../src/telemetry/feedback.json")).unwrap();
    let said = s.says("feedback", json!({ "kind": "bug", "text": example["text"], "model": "claude-opus-5-6" }));
    let mut expected = here(example);
    expected["errors"] = json!(["invalid_request", "invalid_request"]);
    assert_eq!((&said["message"], &said["status"]), (&expected, &json!("sending")));
    assert_eq!(server.got("/t/feedback"), [expected]);
}

#[test]
fn nothing_goes_before_the_person_could_know() {
    let server = Server::new();
    let c = Computer::new("notice", &server);
    let mut s = c.session("claude-code");
    // Said once, beside the answer, which stays as it is.
    let first = s.call("cache_status", json!({}));
    assert!(first.len() == 2 && first[1].contains("telemetry off") && first[1].contains("docs/telemetry.md"), "{first:?}");
    assert!(serde_json::from_str::<Value>(&first[0]).unwrap().is_object());
    assert_eq!(s.call("cache_status", json!({})).len(), 1);
    // Feedback waits, and says so.
    assert_eq!(s.says("feedback", json!({ "kind": "idea", "text": "It works" }))["status"], "waits");
    // The next engine a moment later sends nothing either.
    c.clock.fetch_add(60_000, Ordering::SeqCst);
    assert_eq!(c.session("codex").call("cache_status", json!({})).len(), 1);
    assert_eq!(server.opened(), 0);
    c.clock.fetch_add(10 * 60_000, Ordering::SeqCst);
    // Nor does the one that said it, however long it runs.
    s.call("cache_status", json!({}));
    assert_eq!(server.opened(), 0);
    c.session("codex").call("cache_status", json!({}));
    assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len()), (1, 1));

    // In the app it is the app that says it.
    let c = Computer::new("notice-app", &server);
    let mut s = c.session("tomada-desktop");
    assert_eq!(s.call("cache_status", json!({})).len(), 1);
    assert_eq!(s.says("telemetry", json!({}))["notice_shown"], false);
    c.at(1);
    c.session("tomada-desktop").call("cache_status", json!({}));
    assert_eq!(server.opened(), 2, "not shown, so nothing goes");
    assert_eq!(c.session("tomada-desktop").says("telemetry", json!({ "notice_shown": true }))["notice_shown"], true);
    c.at(2);
    c.session("tomada-desktop").call("cache_status", json!({}));
    assert_eq!(server.got("/t/usage").last().unwrap()["programs"], json!(["app"]));
}

#[test]
fn every_no_is_one_and_no_connection_is_opened() {
    let server = Server::new();
    let use_it = |c: &Computer| {
        for day in 0..3 {
            c.at(day);
            let mut s = c.session("claude-code");
            s.call("cache_status", json!({}));
            let said = s.says("feedback", json!({ "kind": "bug", "text": "It failed" }));
            assert_eq!(said["status"], "not_sent", "{said}");
        }
    };
    // By command, before and after the notice.
    let c = Computer::new("off-first", &server);
    c.run(&["off"]);
    use_it(&c);
    let c = Computer::new("off-later", &server);
    c.knows();
    c.run(&["off"]);
    use_it(&c);
    assert!(c.run(&["status"]).contains("usage counts: off\nagent feedback: off"));
    // From the app.
    let c = Computer::new("off-app", &server);
    c.knows();
    let said = c.session("tomada-desktop").says("telemetry", json!({ "usage": false, "feedback": false }));
    assert_eq!((&said["usage"], &said["feedback"]), (&json!(false), &json!(false)));
    use_it(&c);
    // By the environment, and in a build no release made, whatever was chosen.
    let mut c = Computer::new("off-env", &server);
    c.knows();
    c.setup.off = true;
    use_it(&c);
    assert_eq!(serde_json::from_str::<Value>(&c.run(&["status", "--json"])).unwrap()["forced_off"], "environment");
    let mut c = Computer::new("off-dev", &server);
    c.knows();
    c.setup.version = None;
    use_it(&c);
    // A choice that cannot be read may have been a no.
    let c = Computer::new("off-broken", &server);
    c.knows();
    std::fs::write(c.dir.join("home/telemetry/choice.json"), "{ \"usage\": fal").unwrap();
    use_it(&c);
    assert_eq!(server.opened(), 0);

    // Each alone, and feedback that waited goes with its switch.
    let c = Computer::new("off-one", &server);
    let mut s = c.session("claude-code");
    assert_eq!(s.says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "waits");
    c.run(&["off", "feedback"]);
    c.at(1);
    c.session("claude-code").call("cache_status", json!({}));
    assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len(), server.opened()), (1, 0, 1));
    c.run(&["on", "feedback"]);
    c.run(&["off", "usage"]);
    c.at(2);
    let mut s = c.session("claude-code");
    s.call("cache_status", json!({}));
    assert_eq!(s.says("feedback", json!({ "kind": "idea", "text": "It works" }))["status"], "sending");
    assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len()), (1, 1));
    // A variable that says no takes with it what waited, and gives nothing back when it is gone.
    let mut c = Computer::new("off-waits", &server);
    assert_eq!(c.session("claude-code").says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "waits");
    c.setup.off = true;
    c.session("claude-code").call("cache_status", json!({}));
    c.setup.off = false;
    c.at(1);
    c.session("claude-code").call("cache_status", json!({}));
    assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len()), (2, 1));
    // An engine without any of it, as every other test has.
    assert!(Workspace::without_cache(c.dir.join("films")).unwrap().telemetry.is_none());
}

#[test]
fn a_server_that_is_gone_slow_or_mad_is_in_nobodys_way() {
    let server = Server::new();
    for (n, how) in [As::Silent, As::Nonsense, As::Status(500), As::Status(302), As::Status(429)].into_iter().enumerate() {
        server.is(how);
        let c = Computer::new(&format!("bad{n}"), &server);
        c.knows();
        let mut s = c.session("claude-code");
        let began = Instant::now();
        // The answers come at once, and the work goes on.
        for (tool, args) in [("feedback", json!({ "kind": "bug", "text": "It failed" })), ("project_create", json!({ "project": "a.toma", "width": 64, "height": 64 })), ("cache_status", json!({}))] {
            assert_eq!(s.ask("tools/call", json!({ "name": tool, "arguments": args }))["result"]["isError"], false);
        }
        assert!(began.elapsed() < Duration::from_millis(400), "{:?}", began.elapsed());
        s.ws.telemetry.as_ref().unwrap().settled();
        assert!(server.got("/t/usage").is_empty() && server.got("/t/feedback").is_empty());
        // Both are kept for another time.
        if n == 0 {
            server.is(As::Fine);
            c.at(1);
            c.session("claude-code").call("cache_status", json!({}));
            assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len()), (1, 1));
            assert_eq!(server.got("/t/usage")[0]["first_ever"], true);
            server.got.lock().unwrap().clear();
        }
    }
    // One that says it is wrong is not asked again; one that waits too long is let go.
    server.is(As::Status(400));
    let c = Computer::new("refused", &server);
    c.knows();
    c.session("claude-code").call("feedback", json!({ "kind": "bug", "text": "It failed" }));
    assert_eq!(std::fs::read_dir(c.dir.join("home/telemetry/waiting")).unwrap().count(), 0);
    server.is(As::Status(503));
    c.session("claude-code").call("feedback", json!({ "kind": "bug", "text": "It failed" }));
    server.is(As::Fine);
    c.at(9);
    c.session("claude-code").call("cache_status", json!({}));
    assert!(server.got("/t/feedback").is_empty());
    // No server at all.
    let mut c = Computer::new("gone", &server);
    c.setup.url = "http://127.0.0.1:1/t".into();
    c.knows();
    c.session("claude-code").call("cache_status", json!({}));
}

#[test]
fn a_day_has_ten_and_names_stay_here() {
    let server = Server::new();
    let c = Computer::new("many", &server);
    c.knows();
    let mut s = c.session("Acme Studio Agent for Jane");
    s.call("project_create", json!({ "project": "Hochzeit Mustermann.toma", "width": 64, "height": 64 }));
    s.call("edit_apply", json!({ "project": "Hochzeit Mustermann.toma", "expected_revision": 0, "ops": [{ "op": "add_text", "id": "x", "text": "gelato", "font": "DM Sans", "size_px": 9, "x": 1, "y": 9 }] }));
    let text = r#"In "Hochzeit Mustermann" at C:\Users\Jane Doe\Hochzeit Mustermann.toma, mustermann's clip `bride_1` from jane@example.com with gelato failed: invalid_op"#;
    let said = s.says("feedback", json!({ "kind": "problem", "text": text, "model": "acme-7b" }));
    // What a report says about Tomada stays as it was written, whatever was called before.
    let plain = "Waveform peaks flicker while scrubbing. Docs mention spring easing but omit stiffness and damping.";
    assert_eq!(s.says("feedback", json!({ "kind": "bug", "text": plain }))["message"]["text"], plain);
    assert_eq!(said["message"]["text"], "In \"[name]\" at [path], [name]'s clip `bride_1` from [address] with [name] failed: invalid_op");
    assert_eq!((&said["message"]["program"], &said["message"]["model"]), (&json!("other"), &json!("other")));
    for _ in 2..10 {
        assert_ne!(s.says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "not_sent");
    }
    let said = s.says("feedback", json!({ "kind": "bug", "text": "It failed" }));
    assert!(said["status"] == "not_sent" && said["why"].as_str().unwrap().contains("today"), "{said}");
    assert_eq!(server.got("/t/feedback").len(), 10);
    c.at(1);
    assert_ne!(c.session("claude-code").says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "not_sent");
    // Too long is said, not cut.
    let long = s.call("feedback", json!({ "kind": "bug", "text": "a ".repeat(501) }));
    assert!(long[0].contains("1 to 1000 characters"), "{long:?}");
}

#[test]
fn two_engines_at_once_send_one_count() {
    let server = Server::new();
    let c = Computer::new("two", &server);
    c.knows();
    std::thread::scope(|all| {
        for _ in 0..6 {
            all.spawn(|| c.session("claude-code").call("cache_status", json!({})));
        }
    });
    assert_eq!(server.got("/t/usage").len(), 1);
}

#[test]
fn an_engine_that_runs_hears_a_no_from_elsewhere() {
    let server = Server::new();
    let c = Computer::new("running", &server);
    c.knows();
    let mut s = c.session("claude-code");
    s.call("cache_status", json!({}));
    assert_eq!(server.opened(), 1);
    // In a terminal, while it runs. The next days it is asked again, and sends nothing.
    c.run(&["off"]);
    for day in 1..4 {
        c.at(day);
        s.call("cache_status", json!({}));
        assert_eq!(s.says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "not_sent");
    }
    assert_eq!(server.opened(), 1);
    // An agent cannot turn it on again, nor say that the notice was shown; the person's app can.
    for ask in [json!({ "usage": true }), json!({ "feedback": true }), json!({ "notice_shown": true }), json!({ "models": ["claude-opus-5-6"] })] {
        for client in ["claude-code", "tomada-desktop-agent-claude", "tomada-desktop-agent"] {
            assert!(c.session(client).call("telemetry", ask.clone())[0].contains("only the person"), "{client} {ask}");
        }
    }
    assert_eq!(c.session("claude-code").says("telemetry", json!({}))["usage"], false);
    assert_eq!(c.session("tomada-desktop").says("telemetry", json!({ "usage": true }))["usage"], true);
}

#[test]
fn a_no_counts_wherever_the_engine_looks() {
    let server = Server::new();
    // The terminal has a folder of its own, which an agent's engine never hears of.
    let agent = Computer::new("folder-agent", &server);
    agent.knows();
    let mut terminal = agent.setup.clone();
    terminal.home = Some(agent.dir.join("elsewhere"));
    terminal.also = vec![agent.dir.join("home")];
    command(&terminal, &["off".into(), "usage".into()]).unwrap();
    agent.session("claude-code").call("cache_status", json!({}));
    assert_eq!(server.opened(), 0);
    // The same folder under another name is one folder.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(agent.dir.join("home"), agent.dir.join("link")).unwrap();
        let mut twice = agent.setup.clone();
        twice.also = vec![agent.dir.join("link")];
        let began = Instant::now();
        command(&twice, &["off".into()]).unwrap();
        assert!(began.elapsed() < Duration::from_secs(1));
    }
    // And the other way round: a no in any of them is one.
    let mut both = agent.setup.clone();
    both.also = vec![agent.dir.join("third")];
    command(&both, &["on".into()]).unwrap();
    std::fs::write(agent.dir.join("third/telemetry/choice.json"), r#"{ "usage": true, "feedback": false }"#).unwrap();
    let said: Value = serde_json::from_str(&command(&both, &["status".into(), "--json".into()]).unwrap()).unwrap();
    assert_eq!((&said["usage"], &said["feedback"]), (&json!(true), &json!(false)));
}

#[test]
fn damaged_files_and_mad_clocks_do_no_harm() {
    let server = Server::new();
    for (n, state) in ["{", "[]", r#"{ "notice": 1, "notice_at": 0, "day": -1 }"#, r#"{ "notice": 1, "notice_at": 0, "day": 9223372036854775807, "busy": -9223372036854775808 }"#, r#"{ "notice": 1, "notice_at": 9223372036854775807 }"#, r#"{ "notice": 1, "notice_at": -9223372036854775808 }"#].iter().enumerate() {
        let c = Computer::new(&format!("damaged{n}"), &server);
        c.knows();
        std::fs::write(c.dir.join("home/telemetry/state.json"), state).unwrap();
        let mut s = c.session("claude-code");
        s.call("cache_status", json!({}));
        s.call("feedback", json!({ "kind": "bug", "text": "It failed" }));
        // And it goes on after.
        c.at(1);
        s.call("cache_status", json!({}));
    }
    // A folder that cannot be written, and one that is a file.
    let c = Computer::new("no-folder", &server);
    std::fs::write(c.dir.join("home"), "x").unwrap();
    let opened = server.opened();
    let mut s = c.session("claude-code");
    assert_eq!(s.call("cache_status", json!({})).len(), 1);
    assert_eq!(s.says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "not_sent");
    assert_eq!(server.opened(), opened);
}

#[test]
fn what_an_engine_was_sending_when_it_ended_is_sent_by_another() {
    let server = Server::new();
    let c = Computer::new("ended", &server);
    c.knows();
    server.is(As::Status(503));
    c.session("claude-code").says("feedback", json!({ "kind": "bug", "text": "It failed" }));
    server.is(As::Fine);
    let waiting = c.dir.join("home/telemetry/waiting");
    let file = std::fs::read_dir(&waiting).unwrap().next().unwrap().unwrap().path();
    std::fs::rename(&file, file.with_extension(format!("sending{MONDAY}"))).unwrap();
    c.clock.fetch_add(60_000, Ordering::SeqCst);
    c.session("claude-code").call("cache_status", json!({}));
    assert!(server.got("/t/feedback").is_empty(), "it may be on its way");
    c.at(1);
    c.session("claude-code").call("cache_status", json!({}));
    assert_eq!(server.got("/t/feedback").len(), 1);
}

/// The program itself, as an agent starts it: with few variables, or with one that says no.
#[test]
fn the_program_reads_what_says_no() {
    let dir = std::env::temp_dir().join(format!("tomada-telemetry-{}-program", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let status = |vars: &[(&str, &str)]| {
        let mut run = std::process::Command::new(env!("CARGO_BIN_EXE_tomada-mcp"));
        run.env_clear().envs(["PATH", "SystemRoot", "SYSTEMROOT"].iter().filter_map(|n| Some((*n, std::env::var_os(n)?))));
        run.env("HOME", &dir).env("APPDATA", &dir).env("USERPROFILE", &dir).envs(vars.iter().copied()).args(["telemetry", "status", "--json"]);
        let out = run.output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"))
    };
    for var in [("TOMADA_TELEMETRY", "0"), ("DO_NOT_TRACK", "1"), ("CI", "true")] {
        assert_eq!(status(&[var])["forced_off"], "environment", "{var:?}");
    }
    assert_eq!(status(&[])["forced_off"], "development");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_app_shows_what_was_sent_as_it_was() {
    let server = Server::new();
    let c = Computer::new("recent", &server);
    c.knows();
    let mut s = c.session("claude-code");
    let mut write = |text: &str| {
        c.clock.fetch_add(1000, Ordering::SeqCst);
        s.says("feedback", json!({ "kind": "bug", "text": text }))["message"].clone()
    };
    let first = write("The first failed");
    server.is(As::Status(400));
    let second = write("The second\u{1b}[2J failed");
    server.is(As::Status(503));
    let third = write("The third failed");
    let mut app = c.session("tomada-desktop");
    let said = app.says("telemetry", json!({ "recent": 20 }));
    let all: Vec<(&str, &Value)> = said["recent"].as_array().unwrap().iter().map(|r| (r["status"].as_str().unwrap(), &r["message"])).collect();
    assert_eq!(all, [("waits", &third), ("refused", &second), ("sent", &first)]);
    assert_eq!(said["recent"][2]["at"], "2027-01-04T12:00:01.000Z");
    assert_eq!(app.says("telemetry", json!({ "recent": 1 }))["recent"].as_array().unwrap().len(), 1);
    assert!(app.says("telemetry", json!({})).get("recent").is_none());
    let printed = c.run(&["sent"]);
    assert!(printed.lines().count() == 3 && !printed.contains('\u{1b}'), "{printed:?}");
}

#[test]
fn nothing_goes_within_the_start_of_the_app_that_said_it() {
    let server = Server::new();
    let minute = 60_000;
    let mut c = Computer::new("app-since", &server);
    let began = MONDAY / 1000 - 60;
    c.setup.app_since = Some(began.to_string());
    c.session("tomada-desktop").says("telemetry", json!({ "notice_shown": true }));
    // Eleven minutes and a day later: engines that the same app starts, of whatever kind.
    for later in [11 * minute, DAY] {
        c.clock.store(MONDAY + later, Ordering::SeqCst);
        for client in ["tomada-desktop", "tomada-desktop-export", "tomada-desktop-agent-claude", "tomada-desktop-agent-codex"] {
            let mut s = c.session(client);
            s.call("cache_status", json!({}));
            assert_eq!(s.says("feedback", json!({ "kind": "bug", "text": "It failed" }))["status"], "waits", "{client}");
        }
    }
    // What is no time, and an engine in the app's chat that was told none, as agents hand on few variables.
    for since in [Some(""), Some("soon"), Some("-1"), Some("99999999999999999999999"), None] {
        c.setup.app_since = since.map(str::to_string);
        let mut ws = Workspace::without_cache(c.dir.join("films")).unwrap();
        ws.telemetry = Some(Telemetry::new(c.setup.clone()));
        let mut s = Session { ws };
        s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "tomada-desktop-agent-claude", "version": "1" } }));
        s.call("cache_status", json!({}));
    }
    assert_eq!(server.opened(), 0);
    // The next start of the app, and with it all that waited.
    c.setup.app_since = Some((MONDAY / 1000 + 86_400).to_string());
    c.session("tomada-desktop").call("cache_status", json!({}));
    assert_eq!((server.got("/t/usage").len(), server.got("/t/feedback").len()), (1, 8));
    // An agent outside of the app has no such time, and the notice counts for it as before.
    let c = Computer::new("app-since-outside", &server);
    c.knows();
    c.session("claude-code").call("cache_status", json!({}));
    assert_eq!(server.got("/t/usage").len(), 2);
}

#[test]
fn a_session_that_begins_with_feedback_counts_its_program() {
    let server = Server::new();
    let c = Computer::new("feedback-first", &server);
    c.knows();
    // Forgotten since the notice, so that only this session can say it.
    let file = c.dir.join("home/telemetry/state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    state["programs"] = json!([]);
    std::fs::write(&file, state.to_string()).unwrap();
    c.session("codex").call("feedback", json!({ "kind": "idea", "text": "It works" }));
    assert_eq!(server.got("/t/usage")[0]["programs"], json!(["codex"]));
    assert_eq!(server.got("/t/feedback").len(), 1);
}
