//! A save that was cut off leaves `film.toma-journal` beside the film, and
//! SQLite plays any file of that name back into whatever film is there. The
//! film it belongs to needs that; one that was put in its place is damaged by
//! it. Every point a save can be cut off at is made here from the film before
//! it, the film after it and the journal of it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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
    /// When it was.
    at: SystemTime,
}

impl Save {
    /// The save that makes `film` what `change` makes of it, done once more row by row with its journal kept.
    fn of(root: &Root, project: &str, change: impl FnOnce(&mut Workspace, &str)) -> Save {
        let film = root.at(project);
        let (was, next) = (root.at("was.toma"), root.at("next.toma"));
        std::fs::copy(&film, &was).unwrap();
        std::fs::copy(&film, &next).unwrap();
        change(&mut root.ws(), "next.toma");
        let at = SystemTime::now();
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
            if table == "snapshots" {
                conn.execute_batch("DELETE FROM main.snapshots WHERE revision NOT IN (SELECT revision FROM next.snapshots)").unwrap();
            }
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
        Save { before, after, journal, page, at }
    }

    /// The film when the save was cut off after `written` pages.
    fn cut_off(&self, written: usize) -> Vec<u8> {
        let mut out = self.after[..(written * self.page).min(self.after.len())].to_vec();
        if out.len() < self.before.len() {
            out.extend_from_slice(&self.before[out.len()..]);
        }
        out
    }

    /// The film with any of its pages written, as after a power cut.
    fn any_pages(&self, random: &mut u64) -> Vec<u8> {
        let mut film = self.after.clone();
        for (k, page) in film.chunks_mut(self.page).enumerate() {
            *random ^= *random << 13;
            *random ^= *random >> 7;
            *random ^= *random << 17;
            if *random % 2 == 0 {
                match self.before.get(k * self.page..(k + 1) * self.page) {
                    Some(was) => page.copy_from_slice(was),
                    None => page.fill(0),
                }
            }
        }
        film
    }

    /// Whether every page the journal holds is in `film` as it is, and the film as long as it says.
    fn takes_back_nothing(&self, film: &[u8]) -> bool {
        let number = |at: usize| u32::from_be_bytes(self.journal[at..at + 4].try_into().unwrap()) as usize;
        let (count, long, sector) = (number(8), number(16), number(20));
        long * self.page == film.len()
            && (0..count).all(|n| {
                let at = sector + n * (self.page + 8);
                let page = (number(at) - 1) * self.page;
                let (mut now, mut was) = (film.get(page..page + self.page).unwrap_or_default().to_vec(), self.journal[at + 4..at + 4 + self.page].to_vec());
                if page == 0 {
                    (now, was) = (but_for_the_count(now), but_for_the_count(was));
                }
                now == was
            })
    }

    fn pages(&self) -> usize {
        self.after.len() / self.page
    }
}

/// The film as the save left it, and the journal beside it, both of the moment of that save.
fn cut_off(root: &Root, film: &[u8], save: &Save) {
    put(root, film, save, save.at);
    date(root.at(FILM), save.at);
}

/// A film that lies beside the journal of a crash at `crash`.
fn put(root: &Root, film: &[u8], save: &Save, crash: SystemTime) {
    std::fs::write(root.at(FILM), film).unwrap();
    std::fs::write(root.at(JOURNAL), &save.journal).unwrap();
    date(root.at(JOURNAL), crash);
}

fn date(file: PathBuf, at: SystemTime) {
    std::fs::File::options().write(true).open(file).unwrap().set_modified(at).unwrap();
}

fn an_hour_ago() -> SystemTime {
    SystemTime::now() - Duration::from_secs(3600)
}

/// A film without how often it was saved, and by which SQLite.
fn but_for_the_count(mut film: Vec<u8>) -> Vec<u8> {
    film[24..28].fill(0);
    film[92..100].fill(0);
    film
}

fn untouched(root: &Root, film: &[u8], journal: &[u8]) -> bool {
    std::fs::read(root.at(FILM)).unwrap() == film && std::fs::read(root.at(JOURNAL)).is_ok_and(|j| j == journal) && !root.at(LEFT).exists()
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

/// Films whose save was cut off: a small one, whose journal holds nearly all of it, a long one, one that took a file in, and
/// one whose step brought a font along, and one that took back several steps in one save.
fn saves(root: &Root) -> Vec<(&'static str, Save)> {
    let mut ws = root.ws();
    std::fs::write(root.at("a.svg"), format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"><path d=\"M0 0h9v9z\"/><!-- {} --></svg>", "left ".repeat(9000))).unwrap();
    let words = || -> Op { serde_json::from_value(json!({ "op": "add_text", "id": "t", "text": "Hi", "font": "DM Sans 700", "size_px": 9, "x": 9, "y": 9 })).unwrap() };
    let mut out = Vec::new();
    for (what, steps) in [("a small film", 8), ("a long film", 300)] {
        film(&mut ws, FILM, "old", steps);
        out.push((what, Save::of(root, FILM, |ws, p| go_on(ws, p, "old", steps, 1))));
        if steps == 300 {
            out.push(("a long film that takes in a file", Save::of(root, FILM, |ws, p| drop(ws.asset_import(p, "a.svg", AssetKind::Svg).unwrap()))));
            out.push(("a long film whose last steps are undone in one save", Save::of(root, FILM, |ws, p| drop(ws.edit_undo_from(p, "main", steps, Some(steps - 6)).unwrap()))));
            out.push(("a long film with a font in its step", Save::of(root, FILM, |ws, p| drop(ws.edit_apply(p, steps, &[words()], None, None).unwrap()))));
        }
        std::fs::remove_file(root.at(FILM)).unwrap();
    }
    out
}

/// Cut off anywhere, a film is what it was before the save, to the byte. A killed program leaves the first pages written, a
/// power cut any of them.
#[test]
fn a_film_whose_own_save_was_cut_off_is_as_before_it() {
    let root = Root::new("own");
    let mut random = 7u64;
    for (what, save) in saves(&root) {
        // Every page of the small one; of the long ones the first and last, and some between.
        let some = |k: &usize| save.pages() < 20 || *k < 8 || k + 8 > save.pages() || k % 9 == 0;
        let mut cuts: Vec<(String, Vec<u8>)> = (0..=save.pages()).filter(some).map(|k| (format!("after {k} pages"), save.cut_off(k))).collect();
        cuts.extend((0..12).map(|n| (format!("with the pages of draw {n}"), save.any_pages(&mut random))));
        let before = state_of(&root, &save.before);
        for (when, film) in cuts {
            cut_off(&root, &film, &save);
            assert_eq!(said(&root), Ok(before.clone()), "{what}, cut off {when}");
            assert!(std::fs::read(root.at(FILM)).unwrap() == save.before, "{what}, cut off {when}");
            assert!(!root.at(JOURNAL).exists() && !root.at(LEFT).exists(), "{what}, cut off {when}");
        }
        std::fs::remove_file(root.at(FILM)).unwrap();
    }
}

/// A mend can be cut off as well, on another day than the save.
#[test]
fn a_mend_that_was_cut_off_goes_on() {
    let root = Root::new("mend");
    let (_, save) = saves(&root).remove(1);
    let (state, mut random, mut mended) = (state_of(&root, &save.before), 11u64, 0);
    for _ in 0..12 {
        // The mend gave the journal its own date, an hour after the save.
        let film = save.any_pages(&mut random);
        put(&root, &film, &save, save.at + Duration::from_secs(3600));
        date(root.at(FILM), save.at + Duration::from_secs(3601));
        match said(&root) {
            Ok(now) => {
                assert_eq!(now, state);
                assert!(std::fs::read(root.at(FILM)).unwrap() == save.before);
                mended += 1;
            }
            // One that looks whole by chance.
            Err(why) => assert!(why.contains("can't be told") && untouched(&root, &film, &save.journal), "{why}"),
        }
    }
    assert!(mended > 6, "{mended} of 12");

    // By one that didn't, it looks like a film that was copied over another. Who knows better says so by the journal's date.
    let film = save.cut_off(save.pages() / 2);
    put(&root, &film, &save, save.at - Duration::from_secs(3600));
    let why = said(&root).unwrap_err();
    assert!(why.contains("today's date") && untouched(&root, &film, &save.journal), "{why}");
    date(root.at(JOURNAL), SystemTime::now());
    assert_eq!(said(&root), Ok(state));
}

/// What was damaged before is no reason to refuse a film that crashed.
#[test]
fn a_film_with_an_old_flaw_is_mended_too() {
    let root = Root::new("flaw");
    let mut ws = root.ws();
    film(&mut ws, FILM, "old", 60);
    std::fs::write(root.at("c.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"><path d=\"M0 0h9v9z\"/></svg>").unwrap();
    ws.asset_import(FILM, "c.svg", AssetKind::Svg).unwrap();
    rusqlite::Connection::open(root.at(FILM)).unwrap().execute("UPDATE assets SET bytes = x'00'", []).unwrap();
    let save = Save::of(&root, FILM, |ws, p| go_on(ws, p, "old", 60, 1));
    for written in [0, 2, 5, save.pages() / 2, save.pages()] {
        cut_off(&root, &save.cut_off(written), &save);
        assert_eq!(said(&root).unwrap().0, 60);
        assert!(std::fs::read(root.at(FILM)).unwrap() == save.before);
    }
}

/// So is one of the first project format, whose first save makes it over.
#[test]
fn a_film_of_the_first_format_is_as_before_too() {
    let root = Root::new("first");
    film(&mut root.ws(), FILM, "old", 8);
    let path = root.at(FILM);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE branches; DROP TABLE media; PRAGMA user_version = 1; VACUUM").unwrap();
    let before = std::fs::read(&path).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE; CREATE TABLE branches (name TEXT PRIMARY KEY, tip INTEGER NOT NULL REFERENCES revisions(id), origin INTEGER NOT NULL REFERENCES revisions(id)) WITHOUT ROWID; PRAGMA user_version = 2").unwrap();
    // SAFETY: the connection is open, and this is its own handle.
    assert_eq!(unsafe { rusqlite::ffi::sqlite3_db_cacheflush(conn.handle()) }, 0);
    let (half, journal) = (std::fs::read(&path).unwrap(), std::fs::read(root.at(JOURNAL)).unwrap());
    conn.execute_batch("ROLLBACK").unwrap();
    drop(conn);
    assert!(half != before);
    std::fs::write(&path, &half).unwrap();
    std::fs::write(root.at(JOURNAL), &journal).unwrap();
    assert_eq!(said(&root).unwrap().0, 8);
    assert!(!root.at(LEFT).exists());
}

/// Several engines that open such a film at once all find it as it was before the save.
#[test]
fn engines_that_come_at_once_agree() {
    let root = Root::new("at-once");
    let (_, save) = saves(&root).remove(1);
    let before = state_of(&root, &save.before);
    for round in 0..4 {
        cut_off(&root, &save.cut_off(3 + 7 * round), &save);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| assert_eq!(said(&root), Ok(before.clone())));
            }
        });
        assert!(std::fs::read(root.at(FILM)).unwrap() == save.before && !root.at(JOURNAL).exists() && !root.at(LEFT).exists());
    }
}

/// An engine that only reads says so, and changes nothing.
#[test]
fn an_engine_that_only_reads_leaves_it() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let root = Root::new("reads");
    let (_, save) = saves(&root).remove(0);
    let film = save.cut_off(3);
    cut_off(&root, &film, &save);
    let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).args(["--no-app", "--no-cache", "--read-only"]).env("TOMADA_HOME", root.at("home")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    writeln!(child.stdin.take().unwrap(), "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "project_status", "arguments": { "project": FILM } } })).unwrap();
    let mut answer = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut answer).unwrap();
    child.wait().unwrap();
    assert!(answer.contains("this engine only reads"), "{answer}");
    assert!(untouched(&root, &film, &save.journal));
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
            // The crash is a while ago. A copy that is one save on has the date of that save, and now as its own.
            put(&root, &bytes, &save, an_hour_ago());
            let now = said(&root);
            let (same, kept) = (but_for_the_count(std::fs::read(root.at(FILM)).unwrap()) == but_for_the_count(bytes.clone()), std::fs::read(root.at(LEFT)).is_ok_and(|j| j == save.journal));
            // One that holds nothing but what the film has too changes nothing but the count of its saves, and SQLite takes it away as ever.
            if now != Ok(right) || !same || !(kept && std::fs::read(root.at(FILM)).unwrap() == bytes || save.takes_back_nothing(&bytes)) {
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

/// Where all there is to go by speaks for both, nobody guesses.
#[test]
fn a_film_whose_journal_can_not_be_told_is_not_touched() {
    let root = Root::new("told");
    let mut ws = root.ws();
    let mut all = saves(&root);
    let (took_in, stepped) = (all.remove(2).1, all.remove(1).1);
    let other = root.at("other.toma");
    let svg = std::fs::read_to_string(root.at("a.svg")).unwrap().replace("left", "more");
    std::fs::write(root.at("b.svg"), svg).unwrap();
    let copy = |of: &Save, change: &dyn Fn(&mut Workspace)| {
        std::fs::write(&other, &of.before).unwrap();
        change(&mut root.ws());
        let film = std::fs::read(&other).unwrap();
        std::fs::remove_file(&other).unwrap();
        film
    };
    // Of a file that a film takes in it notes no date.
    let one = copy(&took_in, &|ws| drop(ws.asset_import("other.toma", "b.svg", AssetKind::Svg).unwrap()));
    // The step has another date than the crash. But the film has that of the crash too, as when both files were copied since.
    let two = copy(&stepped, &|ws| go_on(ws, "other.toma", "gone on", 300, 1));
    for (film, save, film_at) in [(one, &took_in, SystemTime::now()), (two, &stepped, an_hour_ago())] {
        put(&root, &film, save, an_hour_ago());
        date(root.at(FILM), film_at);
        let why = said(&root).unwrap_err();
        assert!(why.contains("can't be told") && why.contains("Nothing was opened or changed") && why.contains("Keep a copy of both files"), "{why}");
        assert!(ws.edit_apply(FILM, 300, &[name("x")], None, None).is_err());
        assert!(untouched(&root, &film, &save.journal));
        // What it says to do.
        std::fs::rename(root.at(JOURNAL), root.at("elsewhere")).unwrap();
        assert!(said(&root).is_ok() && std::fs::read(root.at(FILM)).unwrap() == film);
    }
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
    put(&root, half, &save, an_hour_ago());
    for _ in 0..2 {
        let why = said(&root).unwrap_err();
        assert!(why.contains("film.toma-journal") && why.contains("Nothing was opened or changed") && why.contains("Keep a copy of both files"), "{why}");
        assert!(ws.edit_apply(FILM, 0, &[name("x")], None, None).is_err());
        assert!(std::fs::read(root.at(FILM)).unwrap() == half && std::fs::read(root.at(JOURNAL)).unwrap() == save.journal);
    }
    // The journal of a small film makes something whole of nearly anything: that film. It isn't taken for this one's.
    for f in [FILM, JOURNAL] {
        std::fs::remove_file(root.at(f)).unwrap();
    }
    let (_, small) = saves(&root).remove(0);
    for part in [1, 2, half.len() / save.page] {
        let part = &half[..part * save.page];
        put(&root, part, &small, an_hour_ago());
        let why = said(&root).unwrap_err();
        assert!(why.contains("Nothing was opened or changed"), "{why}");
        assert!(std::fs::read(root.at(FILM)).unwrap() == part && std::fs::read(root.at(JOURNAL)).unwrap() == small.journal);
    }
    put(&root, half, &save, an_hour_ago());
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
