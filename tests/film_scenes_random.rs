//! Two agents in one film with two scenes, at random: in their own scene, in the other's, on the film and on its
//! settings, back and forward again, each going by the last revision it has seen. Whatever is accepted does what it
//! would have done at the revision it was planned on, and touches nothing else; whatever is refused was met by an edit
//! since. No picture is drawn.
//!
//! `SCENE_SEEDS=500 cargo test --release --test film_scenes_random` does more of it, `SCENE_FROM` begins at another seed.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Op, Time, Workspace};

const P: &str = "film.toma";

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 11
    }
    /// `0 .. n`
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Where an edit is made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Scene(&'static str),
    Film,
    Settings,
}

impl At {
    fn sequence(self) -> Option<&'static str> {
        if let At::Scene(id) = self { Some(id) } else { None }
    }
    fn meets(self, other: At) -> bool {
        self == other || self == At::Settings || other == At::Settings
    }
}

#[derive(Clone, Copy, Debug)]
enum Does {
    Edit,
    Undo,
    Redo,
}

struct Film {
    ws: Workspace,
    head: i64,
    /// Of each revision, what it reached: more than one place at the most by an undo. Nothing: it is on a branch aside.
    log: Vec<Vec<At>>,
    named: u64,
}

impl Film {
    fn state(&mut self, revision: i64) -> Value {
        serde_json::to_value(self.ws.project_status(P, Some(revision)).unwrap().state).unwrap()
    }

    fn ops(&mut self, dice: &mut Dice, at: At, seen: &Value) -> Value {
        self.named += 1;
        let n = self.named;
        if at == At::Settings {
            return match dice.below(3) {
                0 => json!([{ "op": "set_canvas", "width": 1000 + 2 * n, "height": 90 }]),
                1 => json!([{ "op": "set_master_gain", "gain_db": -(n as f64) / 100.0 }]),
                _ => json!([{ "op": "add_cue", "id": format!("c{n}"), "text": "Said", "start": n, "end": n + 1 }]),
            };
        }
        let layers = match at {
            At::Scene(id) => seen["sequences"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["layers"].clone(),
            _ => seen["layers"].clone(),
        };
        let layers: Vec<&str> = layers.as_array().map(|l| l.iter().map(|l| l["id"].as_str().unwrap()).collect()).unwrap_or_default();
        let add = json!({ "op": "add_text", "id": format!("t{n}"), "text": format!("Text {n}"), "font": "DM Sans 700", "size_px": 18, "x": 8, "y": 20, "color": "#ffffff", "start": n % 7, "duration": 2 });
        if layers.is_empty() {
            return json!([add]);
        }
        let one = layers[dice.below(layers.len() as u64) as usize];
        match dice.below(6) {
            0 | 1 => json!([add]),
            2 => json!([{ "op": "update_text", "id": one, "text": format!("Now {n}") }]),
            3 => json!([{ "op": "remove_layer", "id": one }]),
            4 => json!([{ "op": "set_layer", "layer": one, "start": n % 9 }, { "op": "group_range", "group": format!("g{n}"), "layers": [one], "clips": [] }]),
            _ => json!([{ "op": "set_keyframes", "layer": one, "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": n as f64 / 1e6 }] }]),
        }
    }

    /// Do it on a branch, by the revision it goes by there. The new revision, or what it was refused with.
    fn does(&mut self, branch: &str, does: Does, at: At, ops: &Value, expected: i64) -> Result<i64, tomada::Error> {
        self.ws.set_sequence(at.sequence());
        let made = match does {
            Does::Edit => {
                let ops: Vec<Op> = serde_json::from_value(ops.clone()).unwrap();
                self.ws.edit_apply_on(P, branch, expected, &ops, None, None).map(|c| c.revision)
            }
            Does::Undo => self.ws.edit_undo_on(P, branch, expected).map(|u| u.revision),
            Does::Redo => self.ws.edit_redo_on(P, branch, expected).map(|r| r.revision),
        };
        self.ws.set_sequence(None);
        made
    }
}

fn scene<'a>(state: &'a Value, id: &str) -> &'a Value {
    state["sequences"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()
}

/// All of the film but the scenes.
fn own(state: &Value) -> Value {
    let mut own = state.clone();
    own.as_object_mut().unwrap().remove("sequences");
    own
}

/// Where two states differ.
fn changed(a: &Value, b: &Value) -> Vec<At> {
    let settings = |state: &Value| {
        let mut own = own(state);
        ["layers", "layer_groups"].iter().for_each(|k| drop(own.as_object_mut().unwrap().remove(*k)));
        own
    };
    let film = if settings(a) != settings(b) { Some(At::Settings) } else { (own(a) != own(b)).then_some(At::Film) };
    film.into_iter().chain(["a", "b"].into_iter().filter(|id| scene(a, id) != scene(b, id)).map(At::Scene)).collect()
}

fn run(seed: u64) {
    let dir = std::env::temp_dir().join(format!("tomada-film-scenes-random-{}-{seed}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 160, 90, Time::int(5), None).unwrap();
    let make: Vec<Op> = serde_json::from_value(json!([
        { "op": "set_sequence", "id": "a" }, { "op": "set_sequence", "id": "b", "name": "The end" },
        { "op": "add_clip", "id": "first", "media": "sequence:a", "stream": "video", "track": 0, "start": 0, "duration": 5 },
        { "op": "add_clip", "id": "second", "media": "sequence:b", "stream": "video", "track": 0, "start": 5, "duration": 5 },
    ]))
    .unwrap();
    let head = ws.edit_apply(P, 0, &make, None, None).unwrap().revision;
    let mut film = Film { ws, head, log: vec![vec![At::Settings]; head as usize + 1], named: 0 };
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut seen = [head; 2];
    let (mut late, mut refused) = (0, 0);
    for step in 0..60 {
        let who = dice.below(2) as usize;
        let mine = [At::Scene("a"), At::Scene("b")];
        let at = match dice.below(20) {
            0..=12 => mine[who],
            13..=14 => mine[1 - who],
            15..=17 => At::Film,
            _ => At::Settings,
        };
        let does = match dice.below(10) {
            0..=6 => Does::Edit,
            7..=8 => Does::Undo,
            _ => Does::Redo,
        };
        // One that goes back on the film takes back whatever was last.
        let at = if at == At::Settings && !matches!(does, Does::Edit) { At::Film } else { at };
        let what = format!("seed {seed}, step {step}: agent {who} {does:?} {at:?}, by {} on {}", seen[who], film.head);
        let planned = film.state(seen[who]);
        let ops = if matches!(does, Does::Edit) { film.ops(&mut dice, at, &planned) } else { Value::Null };
        let before = film.state(film.head);
        let met = film.log[seen[who] as usize + 1..].iter().flatten().any(|then| then.meets(at));
        let made = film.does("main", does, at, &ops, seen[who]);
        let made = match made {
            Ok(revision) => revision,
            Err(e) => {
                let e = format!("{e:?}");
                if e.contains("StaleRevision") {
                    // An undo on the film is taken to reach all of it.
                    assert!(met || seen[who] < film.head && at == At::Film, "{what}: refused with nothing in the way: {e}");
                    refused += 1;
                } else {
                    assert!(!matches!(does, Does::Edit), "{what}: {ops} {e}");
                }
                assert_eq!(film.state(film.head), before, "{what}: refused, and yet something is another");
                seen[who] = film.head;
                continue;
            }
        };
        let after = film.state(made);
        if after.get("sequences").is_none_or(|all| all.as_array().unwrap().len() < 2) {
            // Back to before there were scenes: forward again.
            assert!(matches!((at, does), (At::Film, Does::Undo)), "{what}: the scenes are gone");
            let again = film.does("main", Does::Redo, At::Film, &Value::Null, made).unwrap();
            assert_eq!(film.state(again), before, "{what}: there and back");
            film.log.resize(made as usize, Vec::new());
            film.log.extend([vec![At::Settings], vec![At::Settings]]);
            film.head = again;
            seen[who] = again;
            continue;
        }
        if seen[who] < film.head {
            late += 1;
            assert!(!met, "{what}: accepted over an edit that it meets");
            // The same where nobody came between.
            let aside = format!("aside-{step}");
            film.ws.branch_create(P, &aside, seen[who]).unwrap();
            let alone = film.does(&aside, does, at, &ops, seen[who]).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let alone = film.state(alone);
            match at.sequence() {
                Some(id) => assert_eq!(scene(&after, id), scene(&alone, id), "{what}"),
                None => assert_eq!(own(&after), own(&alone), "{what}"),
            }
        }
        for id in ["a", "b"] {
            if at.sequence() != Some(id) && !matches!((at, does), (At::Film, Does::Undo | Does::Redo)) {
                assert_eq!(scene(&before, id), scene(&after, id), "{what}: changed scene {id}");
            }
        }
        if at.sequence().is_some() {
            assert_eq!(own(&before), own(&after), "{what}: changed the film");
        }
        film.log.resize(made as usize, Vec::new());
        film.log.push(if matches!((at, does), (At::Film, Does::Undo | Does::Redo)) { changed(&before, &after) } else { vec![at] });
        film.head = made;
        seen[who] = made;
        if dice.below(4) == 0 {
            seen[1 - who] = made;
        }
    }
    assert!(late > 3, "seed {seed}: {late} went on top of another's, {refused} were refused");
    // Read from the first edit on, by an engine that has none of it in mind.
    let last = film.state(film.head);
    drop(film);
    tomada::store::forget();
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    tomada::store::replay_full(&rusqlite::Connection::open(root.0.join(P)).unwrap(), None).unwrap();
    let head = ws.project_status(P, None).unwrap();
    assert_eq!(serde_json::to_value(&head.state).unwrap(), last, "seed {seed}");
    // One scene back to where it began, while all else stays.
    ws.set_sequence(Some("a"));
    let mut at = head.revision;
    while let Ok(u) = ws.edit_undo(P, at) {
        at = u.revision;
    }
    ws.set_sequence(None);
    let back = serde_json::to_value(ws.project_status(P, None).unwrap().state).unwrap();
    assert_eq!(scene(&back, "b"), scene(&last, "b"), "seed {seed}");
    assert_eq!(own(&back), own(&last), "seed {seed}");
}

#[test]
fn two_agents_in_a_film_of_two_scenes() {
    let env = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let from = env("SCENE_FROM", 1);
    for seed in from..from + env("SCENE_SEEDS", 6) {
        run(seed);
    }
}
