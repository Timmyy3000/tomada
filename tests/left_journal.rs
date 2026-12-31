//! A save that was cut off leaves `film.toma-journal` beside the film, and
//! SQLite plays any file of that name back into whatever film is there. The
//! film it belongs to needs that; one that was put in its place is damaged by
//! it. Every point a save can be cut off at is made here from the film before
//! it, the film after it and the journal of it.

use std::path::{Path, PathBuf};

use serde_json::json;
use tomada::{AssetKind, Op, Time, Workspace};

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-left-journal-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn ws(&self) -> Workspace {
        Workspace::without_cache(&self.0).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FILM: &str = "film.toma";
const JOURNAL: &str = "film.toma-journal";
const LEFT: &str = "film.toma-journal-left";

fn name(n: impl std::fmt::Display) -> Op {
    serde_json::from_value(json!({ "op": "set_project_name", "name": n.to_string() })).unwrap()
}

/// A film of its own: `steps` edits, each named after it, and long enough names to fill several pages.
fn film(ws: &mut Workspace, project: &str, called: &str, steps: i64) {
    ws.project_create_timeline(project, 64, 36, Time::int(30), None).unwrap();
    go_on(ws, project, called, 0, steps);
}

fn go_on(ws: &mut Workspace, project: &str, called: &str, from: i64, steps: i64) {
    for n in from..from + steps {
        ws.edit_apply(project, n, &[name(format!("{called} {n} {}", called.repeat(60 / called.len())))], None, None).unwrap();
    }
}

/// A save as the disk saw it: the film before, after, and the journal that takes it back.
struct Save {
    before: Vec<u8>,
    after: Vec<u8>,
    journal: Vec<u8>,
    page: usize,
}

impl Save {
    /// The save that makes `film` what `change` makes of it, done once more row by row with its journal kept.
    fn of(root: &Root, project: &str, change: impl FnOnce(&mut Workspace, &str)) -> Save {
        let film = root.at(project);
        let (was, next) = (root.at("was.toma"), root.at("next.toma"));
        std::fs::copy(&film, &was).unwrap();
        std::fs::copy(&film, &next).unwrap();
        change(&mut root.ws(), "next.toma");
        let conn = rusqlite::Connection::open(&was).unwrap();
        conn.execute("ATTACH ?1 AS next", [next.to_str().unwrap()]).unwrap();
        let tables: Vec<(String, String)> = {
            let mut q = conn.prepare("SELECT name, sql FROM next.sqlite_master WHERE type = 'table'").unwrap();
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            rows.collect::<Result<_, _>>().unwrap()
        };
        let before = std::fs::read(&was).unwrap();
        // Page 1 is part of every save: the count of saves is on it.
        conn.execute_batch("PRAGMA foreign_keys = OFF; BEGIN IMMEDIATE; PRAGMA main.user_version = 3; PRAGMA main.user_version = 2;").unwrap();
        for (table, sql) in tables {
            conn.execute_batch(&sql.replacen("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS main.", 1)).unwrap();
            conn.execute_batch(&format!("INSERT OR REPLACE INTO main.{table} SELECT * FROM (SELECT * FROM next.{table} EXCEPT SELECT * FROM main.{table})")).unwrap();
        }
        // SAFETY: the connection is open, and this is its own handle.
        assert_eq!(unsafe { rusqlite::ffi::sqlite3_db_cacheflush(conn.handle()) }, 0);
        let journal = std::fs::read(root.at("was.toma-journal")).unwrap();
        conn.execute_batch("COMMIT").unwrap();
        drop(conn);
        let after = std::fs::read(&was).unwrap();
        for f in [was, next] {
            std::fs::remove_file(f).unwrap();
        }
        let page = u16::from_be_bytes([before[16], before[17]]) as usize;
        assert!(before != after && !journal.is_empty());
        Save { before, after, journal, page }
    }

    /// The film when the save was cut off after `written` pages.
    fn cut_off(&self, written: usize) -> Vec<u8> {
        let mut out = self.after[..(written * self.page).min(self.after.len())].to_vec();
        if out.len() < self.before.len() {
            out.extend_from_slice(&self.before[out.len()..]);
        }
        out
    }

    /// Whether every page the journal holds is in `film` as it is, and the film as long as it says.
    fn takes_back_nothing(&self, film: &[u8]) -> bool {
        let number = |at: usize| u32::from_be_bytes(self.journal[at..at + 4].try_into().unwrap()) as usize;
        let (count, long, sector) = (number(8), number(16), number(20));
        long * self.page == film.len()
            && (0..count).all(|n| {
                let at = sector + n * (self.page + 8);
                let page = (number(at) - 1) * self.page;
                film.get(page..page + self.page) == Some(&self.journal[at + 4..at + 4 + self.page])
            })
    }

    fn pages(&self) -> usize {
        self.after.len() / self.page
    }
}

fn put(root: &Root, film: &[u8], journal: &[u8]) {
    std::fs::write(root.at(FILM), film).unwrap();
    std::fs::write(root.at(JOURNAL), journal).unwrap();
}

/// What the film says it is, or why it can't be opened.
fn said(root: &Root) -> Result<(i64, String), String> {
    root.ws().project_status(FILM, None).map(|s| (s.head_revision, s.state_hash)).map_err(|e| format!("{:?}: {}", e.code, e.message))
}

/// The state of a film that lies there alone, and that it is whole.
fn state_of(root: &Root, bytes: &[u8]) -> (i64, String) {
    let alone = root.at("alone.toma");
    std::fs::write(&alone, bytes).unwrap();
    let s = root.ws().project_status("alone.toma", None).unwrap();
    assert_eq!(integrity(&alone), "ok");
    std::fs::remove_file(alone).unwrap();
    (s.head_revision, s.state_hash)
}

fn integrity(path: &Path) -> String {
    rusqlite::Connection::open(path).and_then(|c| c.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))).unwrap_or_else(|e| e.to_string())
}

/// Films whose save was cut off: a small one, whose journal holds nearly all of it, a long one, and one that took a file in.
fn saves(root: &Root) -> Vec<(&'static str, Save)> {
    let mut ws = root.ws();
    std::fs::write(root.at("a.svg"), format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"><path d=\"M0 0h9v9z\"/><!-- {} --></svg>", "left ".repeat(9000))).unwrap();
    let mut out = Vec::new();
    for (what, steps) in [("a small film", 8), ("a long film", 300)] {
        film(&mut ws, FILM, "old", steps);
        out.push((what, Save::of(root, FILM, |ws, p| go_on(ws, p, "old", steps, 1))));
        if steps == 300 {
            out.push(("a long film that takes in a file", Save::of(root, FILM, |ws, p| drop(ws.asset_import(p, "a.svg", AssetKind::Svg).unwrap()))));
        }
        std::fs::remove_file(root.at(FILM)).unwrap();
    }
    out
}

/// Cut off anywhere, a film is as it was before the save, or as the save made it.
#[test]
fn a_film_whose_own_save_was_cut_off_is_whole_again() {
    let root = Root::new("own");
    for (what, save) in saves(&root) {
        let (before, after) = (state_of(&root, &save.before), state_of(&root, &save.after));
        for written in 0..=save.pages() {
            put(&root, &save.cut_off(written), &save.journal);
            let now = said(&root);
            assert!(now == Ok(before.clone()) || now == Ok(after.clone()), "{what}, cut off after {written} of {} pages: {now:?}", save.pages());
            assert_eq!(integrity(&root.at(FILM)), "ok", "{what}, cut off after {written} pages");
            assert!(!root.at(JOURNAL).exists());
            let _ = std::fs::remove_file(root.at(LEFT));
        }
        // Before the first page nothing needs to be kept, and after the last the save is.
        for (film, state) in [(&save.before, &before), (&save.after, &after)] {
            put(&root, film, &save.journal);
            assert_eq!(said(&root).as_ref(), Ok(state), "{what}");
            assert_eq!(root.at(LEFT).exists(), film == &save.after, "{what}");
            let _ = std::fs::remove_file(root.at(LEFT));
        }
        std::fs::remove_file(root.at(FILM)).unwrap();
    }
}

/// Any other film that is put there stays what it is, byte for byte, and the journal is kept under another name.
#[test]
fn a_film_put_in_the_place_of_a_crashed_one_is_left_as_it_is() {
    let root = Root::new("other");
    let mut ws = root.ws();
    let mut wrong = Vec::new();
    for (what, save) in saves(&root) {
        let other = root.at("other.toma");
        let mut others = Vec::new();
        for steps in [0, 1, 8, 20, 60, 300] {
            film(&mut ws, "other.toma", "new", steps);
            others.push((format!("another film of {steps} steps"), std::fs::read(&other).unwrap()));
            std::fs::remove_file(&other).unwrap();
        }
        // An agent that builds a film anew often begins with a copy.
        let steps = state_of(&root, &save.before).0;
        for more in [1, 2, 40] {
            std::fs::write(&other, &save.before).unwrap();
            go_on(&mut ws, "other.toma", "gone on", steps, more);
            others.push((format!("a copy of it, {more} steps on"), std::fs::read(&other).unwrap()));
            std::fs::remove_file(&other).unwrap();
        }
        for (which, bytes) in others {
            let right = state_of(&root, &bytes);
            put(&root, &bytes, &save.journal);
            let now = said(&root);
            let (same, kept) = (std::fs::read(root.at(FILM)).unwrap() == bytes, std::fs::read(root.at(LEFT)).is_ok_and(|j| j == save.journal));
            // One that holds nothing but what the film has too changes nothing, and SQLite takes it away as ever.
            if now != Ok(right) || !same || !(kept || save.takes_back_nothing(&bytes)) {
                let old = now == Ok(state_of(&root, &save.before));
                wrong.push(format!("{what} crashed, then {which}: {}; its pages: {}", if old { "it is the crashed film now".into() } else { format!("{now:?}") }, integrity(&root.at(FILM)).replace('\n', " ")));
            }
            for f in [FILM, LEFT, JOURNAL] {
                let _ = std::fs::remove_file(root.at(f));
            }
        }
    }
    assert!(wrong.is_empty(), "{} films were damaged:\n{}", wrong.len(), wrong.join("\n"));
}

/// Neither whole as it is nor with the journal: both files stay as they are, and the answer says what to do.
#[test]
fn a_film_that_is_whole_in_neither_way_is_not_touched() {
    let root = Root::new("neither");
    let mut ws = root.ws();
    let (_, save) = saves(&root).remove(1);
    film(&mut ws, "other.toma", "new", 60);
    let half = std::fs::read(root.at("other.toma")).unwrap();
    let half = &half[..half.len() / 2 / save.page * save.page];
    put(&root, half, &save.journal);
    for _ in 0..2 {
        let why = said(&root).unwrap_err();
        assert!(why.contains("film.toma-journal") && why.contains("Nothing was opened or changed") && why.contains("Keep a copy of both files"), "{why}");
        assert!(ws.edit_apply(FILM, 0, &[name("x")], None, None).is_err());
        assert!(std::fs::read(root.at(FILM)).unwrap() == half && std::fs::read(root.at(JOURNAL)).unwrap() == save.journal);
    }
    // The journal of a small film makes something whole of nearly anything: that film. It isn't taken for this one's.
    let (_, small) = saves(&root).remove(0);
    for part in [1, 2, half.len() / save.page] {
        let part = &half[..part * save.page];
        put(&root, part, &small.journal);
        let why = said(&root).unwrap_err();
        assert!(why.contains("Nothing was opened or changed"), "{why}");
        assert!(std::fs::read(root.at(FILM)).unwrap() == part && std::fs::read(root.at(JOURNAL)).unwrap() == small.journal);
    }
    put(&root, half, &save.journal);
    // Put there again, whole, it opens.
    std::fs::copy(root.at("other.toma"), root.at(FILM)).unwrap();
    assert_eq!(said(&root).unwrap().0, 60);
}

/// The journal of a save that is under way is somebody's: nothing is done with it.
#[test]
fn a_save_that_is_under_way_is_let_be() {
    let root = Root::new("under-way");
    let mut ws = root.ws();
    film(&mut ws, FILM, "old", 8);
    let before = said(&root).unwrap();
    let conn = rusqlite::Connection::open(root.at(FILM)).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE; UPDATE revisions SET label = 'under way' WHERE id = 3").unwrap();
    let journal = std::fs::read(root.at(JOURNAL)).unwrap();
    assert!(!journal.is_empty());
    assert_eq!(said(&root).unwrap(), before);
    assert!(std::fs::read(root.at(JOURNAL)).unwrap() == journal && !root.at(LEFT).exists());
    conn.execute_batch("COMMIT").unwrap();
    let label: String = conn.query_row("SELECT label FROM revisions WHERE id = 3", [], |r| r.get(0)).unwrap();
    assert_eq!(label, "under way");
    assert_eq!(said(&root).unwrap(), before);
    assert!(!root.at(LEFT).exists());
}

/// A film that is made where one is gone doesn't use up what that one left: it may only have been moved away.
#[test]
fn a_new_film_sets_a_left_journal_aside() {
    let root = Root::new("made");
    let (_, save) = saves(&root).remove(0);
    for (n, kept) in [(3, LEFT.to_string()), (4, format!("{LEFT}-2"))] {
        std::fs::write(root.at(JOURNAL), &save.journal).unwrap();
        film(&mut root.ws(), FILM, "new", n);
        assert_eq!(said(&root).unwrap().0, n);
        assert!(std::fs::read(root.at(&kept)).unwrap() == save.journal && !root.at(JOURNAL).exists());
        std::fs::remove_file(root.at(FILM)).unwrap();
    }
}
