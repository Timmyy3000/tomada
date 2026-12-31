//! Checked snapshots: a long, branched history opens quickly, and gives the
//! same answer as replaying it from the start, whatever happens to the
//! snapshots themselves.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use tomada::store::{self, SNAPSHOTS_KEPT, SNAPSHOT_EVERY};
use tomada::{Align, Code, Op, Workspace};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const P: &str = "s.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(format!("{FIXTURES}/fonts/Inter-Bold.otf"), dir.join("Inter-Bold.otf")).unwrap();
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn file(&self) -> PathBuf {
        self.0.join(P)
    }
    fn db(&self) -> Connection {
        Connection::open(self.file()).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn title(font: &str, text: &str) -> Op {
    Op::AddTitle {
        id: None,
        index: None,
        text: text.into(),
        font: font.into(),
        size_px: 32.0,
        x: 10.0,
        y: 80.0,
        align: Align::Left,
        color: "#ffffff".into(),
        opacity: 1.0,
        tracking_px: 0.0,
    }
}

/// A history of `edits` revisions after the first on three branches that
/// take turns, with an undo every seventh turn. Returns the font.
fn history(root: &Root, edits: i64) -> String {
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create(P, 320, 200).unwrap();
    let font = ws.asset_import(P, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash;
    let mut tips = vec![("main".to_string(), 0i64)];
    for n in 1..=edits {
        if n == 40 {
            tips.push((ws.branch_create(P, "alt", 25).unwrap().name, 25));
        }
        if n == 90 {
            let from = tips[1].1 - 3;
            tips.push((ws.branch_create(P, "third", from).unwrap().name, from));
        }
        let turn = (n as usize * 7 / 3) % tips.len();
        let (branch, tip) = tips[turn].clone();
        let made = if n % 7 == 0 {
            ws.edit_undo_on(P, &branch, tip).map(|u| u.revision)
        } else {
            ws.edit_apply_on(P, &branch, tip, &[title(&font, &format!("t{n}"))], None, None).map(|c| c.revision)
        };
        // An undo with nothing left to undo is fine: make an edit instead.
        let made = made.unwrap_or_else(|_| ws.edit_apply_on(P, &branch, tip, &[title(&font, &format!("u{n}"))], None, None).unwrap().revision);
        assert_eq!(made, n);
        tips[turn].1 = made;
    }
    font
}

fn snapshot_revisions(db: &Connection) -> Vec<i64> {
    let mut q = db.prepare("SELECT revision FROM snapshots ORDER BY revision").unwrap();
    let rows = q.query_map([], |r| r.get(0)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

/// Rebuild `revision` as a new process would and say how many revisions it
/// had to apply.
fn cold(conn: &Connection, revision: Option<i64>) -> (tomada::Result<(i64, tomada::State, String)>, u64) {
    store::forget();
    let before = store::steps();
    let out = store::replay(conn, revision);
    (out, store::steps() - before)
}

/// Every revision, new process or not, is what a replay from the start gives.
fn agree(root: &Root) {
    let conn = store::open(&root.file()).unwrap();
    let count = store::revisions(&conn).unwrap().len() as i64;
    for r in 0..count {
        let full = store::replay_full(&conn, Some(r)).unwrap();
        assert_eq!(cold(&conn, Some(r)).0.unwrap(), full, "revision {r}, new process");
        assert_eq!(store::replay(&conn, Some(r)).unwrap(), full, "revision {r}, same process");
        assert_eq!(tomada::state::state_hash(&full.1), full.2, "revision {r}: the hash that is given is that of the state");
    }
    assert_eq!(store::verify(&conn).unwrap(), count);
}

#[test]
fn every_revision_of_a_branched_history_matches_a_full_replay() {
    let root = Root::new("snap-all");
    history(&root, 330);
    let db = root.db();
    let snaps = snapshot_revisions(&db);
    assert!(!snaps.is_empty() && snaps.len() <= SNAPSHOTS_KEPT, "{snaps:?}");
    drop(db);
    let before = std::fs::read(root.file()).unwrap();
    agree(&root);
    assert_eq!(std::fs::read(root.file()).unwrap(), before, "reading never writes");

    // The tip of every branch is near a snapshot, so a new process applies few revisions.
    let conn = store::open(&root.file()).unwrap();
    for b in store::branches(&conn).unwrap() {
        let (out, applied) = cold(&conn, Some(b.tip));
        assert_eq!(out.unwrap().2, b.state_hash);
        assert!(applied < SNAPSHOT_EVERY as u64, "branch {} applied {applied} revisions", b.name);
        let before = store::steps();
        store::replay_full(&conn, Some(b.tip)).unwrap();
        assert!(store::steps() - before > 80, "the full replay really is long");
    }
}

#[test]
fn a_missing_or_damaged_snapshot_is_passed_over() {
    let root = Root::new("snap-bad");
    let font = history(&root, 200);
    let conn = store::open(&root.file()).unwrap();
    let db = root.db();
    let snaps = snapshot_revisions(&db);
    let good = store::replay_full(&conn, None).unwrap();
    let length = {
        let before = store::steps();
        store::replay_full(&conn, None).unwrap();
        store::steps() - before
    };
    let near = cold(&conn, None).1;
    assert!(near < SNAPSHOT_EVERY as u64 && length > 60, "{near} of {length}");
    let state_of = |r: i64| db.query_row("SELECT state FROM snapshots WHERE revision = ?1", [r], |row| row.get::<_, String>(0)).unwrap();
    let newest = *snaps.iter().rev().find(|r| cold_uses(&conn, **r)).expect("main uses a snapshot");
    let kept = state_of(newest);

    // Its state cut short, replaced by another revision's, or by valid JSON of the wrong shape.
    let other = snaps.iter().find(|r| **r != newest).map(|r| state_of(*r)).unwrap();
    for bad in [kept[..kept.len() / 2].to_string(), other, "{}".to_string(), String::new()] {
        db.execute("UPDATE snapshots SET state = ?1 WHERE revision = ?2", rusqlite::params![bad, newest]).unwrap();
        let (out, applied) = cold(&conn, None);
        assert_eq!(out.unwrap(), good);
        assert!(applied > near, "the damaged snapshot was not used");
    }
    db.execute("UPDATE snapshots SET state = ?1 WHERE revision = ?2", rusqlite::params![kept, newest]).unwrap();
    assert_eq!(cold(&conn, None).1, near, "restored, it is used again");

    // Its history hash changed.
    db.execute("UPDATE snapshots SET sum = zeroblob(32) WHERE revision = ?1", [newest]).unwrap();
    let (out, applied) = cold(&conn, None);
    assert_eq!(out.unwrap(), good);
    assert!(applied > near);

    // Every snapshot damaged: the whole history is replayed.
    db.execute("UPDATE snapshots SET state = 'x'", []).unwrap();
    let (out, applied) = cold(&conn, None);
    assert_eq!((out.unwrap(), applied), (good.clone(), length));
    agree(&root);

    // The next commits put a good one back.
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let mut tip = good.0;
    store::forget();
    for n in 0..2 {
        tip = ws.edit_apply(P, tip, &[title(&font, &format!("again{n}"))], None, None).unwrap().revision;
        store::forget();
    }
    assert!(cold(&conn, None).1 <= 2);

    // The table gone, as in a file from an older build: it opens and edits as before.
    db.execute("DROP TABLE snapshots", []).unwrap();
    let (out, applied) = cold(&conn, None);
    assert_eq!((out.unwrap().0, applied), (tip, length + 2));
    agree(&root);
    store::forget();
    tip = ws.edit_apply(P, tip, &[title(&font, "after")], None, None).unwrap().revision;
    assert_eq!(snapshot_revisions(&db), [tip], "a far tip gets a snapshot on its next commit");
    assert_eq!(ws.edit_undo(P, tip).unwrap().undone_revision, tip);
    assert_eq!(cold(&conn, None).1, 1);

    // A table of another shape: nothing is read from it and commits still land.
    db.execute_batch("DROP TABLE snapshots; CREATE TABLE snapshots (note TEXT); INSERT INTO snapshots VALUES ('hello');").unwrap();
    store::forget();
    let c = ws.edit_apply(P, tip + 1, &[title(&font, "odd")], None, None).unwrap();
    assert_eq!(c.revision, tip + 2);
    assert_eq!(db.query_row("SELECT count(*), max(note) FROM snapshots", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).unwrap(), (1, "hello".into()));
    agree(&root);
}

/// Whether a new process rebuilding the tip of `main` starts from the snapshot at `revision`.
fn cold_uses(conn: &Connection, revision: i64) -> bool {
    let (out, applied) = cold(conn, None);
    out.unwrap().0 - revision >= applied as i64 && {
        // On main's own line: hiding it makes the replay longer.
        let db = Connection::open(conn.path().unwrap()).unwrap();
        let sum: Vec<u8> = db.query_row("SELECT sum FROM snapshots WHERE revision = ?1", [revision], |r| r.get(0)).unwrap();
        db.execute("UPDATE snapshots SET sum = zeroblob(32) WHERE revision = ?1", [revision]).unwrap();
        let longer = cold(conn, None).1 > applied;
        db.execute("UPDATE snapshots SET sum = ?1 WHERE revision = ?2", rusqlite::params![sum, revision]).unwrap();
        longer
    }
}

#[test]
fn a_snapshot_never_hides_a_changed_history() {
    let root = Root::new("snap-tamper");
    let font = history(&root, 150);
    let conn = store::open(&root.file()).unwrap();
    let db = root.db();
    let good = store::replay_full(&conn, None).unwrap();
    let main_line: Vec<i64> = {
        let all = store::revisions(&conn).unwrap();
        let mut line = vec![good.0];
        while let Some(p) = all[*line.last().unwrap() as usize].parent {
            line.push(p);
        }
        line.reverse();
        line
    };
    let mut ws = Workspace::without_cache(root.path()).unwrap();

    // The newest snapshot on main's line: a new process starts from it.
    let snap = *snapshot_revisions(&db).iter().rev().find(|r| main_line.contains(r)).expect("main has a snapshot");
    let (out, applied) = cold(&conn, None);
    assert!(out.unwrap() == good && applied < SNAPSHOT_EVERY as u64 && applied as i64 <= good.0 - snap, "{applied} applied, snapshot at {snap}");

    // Change the text one stored operation sets, leaving the row as readable
    // as it was, anywhere on main's line: long before the snapshot, just
    // before it and after it. The snapshot itself is untouched and still
    // hashes to what its revision committed; only the history hash can tell
    // that what lies behind it changed. A new process and this one both
    // refuse, and so do an edit and an undo. Put back, the file is good again.
    let edits: Vec<i64> = main_line.iter().copied().filter(|r| db.query_row("SELECT ops LIKE '%\"text\":\"t%' FROM revisions WHERE id = ?1", [r], |row| row.get(0)).unwrap()).collect();
    let before_snap = *edits.iter().rev().find(|r| **r < snap).unwrap();
    let after_snap = *edits.iter().find(|r| **r > snap).expect("an edit after the snapshot");
    assert!(edits[0] < before_snap);
    for r in [edits[0], before_snap, after_snap] {
        let ops: String = db.query_row("SELECT ops FROM revisions WHERE id = ?1", [r], |row| row.get(0)).unwrap();
        store::replay(&conn, None).unwrap(); // this process has checked the good history
        assert_eq!(db.execute("UPDATE revisions SET ops = replace(ops, '\"text\":\"t', '\"text\":\"z') WHERE id = ?1", [r]).unwrap(), 1);
        let changed: String = db.query_row("SELECT ops FROM revisions WHERE id = ?1", [r], |row| row.get(0)).unwrap();
        assert!(changed != ops && serde_json::from_str::<Vec<Op>>(&changed).is_ok(), "the changed row still reads as operations");
        let refused = |e: tomada::Error, who: &str| {
            assert_eq!(e.code, Code::Corrupt, "revision {r}, {who}");
            assert!(e.message.contains(&format!("revision {r} replays to a different state")), "revision {r}, {who}: {}", e.message);
        };
        refused(store::replay(&conn, None).unwrap_err(), "same process");
        refused(cold(&conn, None).0.unwrap_err(), "new process");
        refused(ws.edit_apply(P, good.0, &[title(&font, "no")], None, None).unwrap_err(), "an edit");
        refused(ws.edit_undo(P, good.0).unwrap_err(), "an undo");
        db.execute("UPDATE revisions SET ops = ?1 WHERE id = ?2", rusqlite::params![ops, r]).unwrap();
        assert_eq!(cold(&conn, None).0.unwrap(), good);
    }

    // The state hash of the snapshot's own revision changed: neither the snapshot nor a replay is believed.
    let hash: String = db.query_row("SELECT state_hash FROM revisions WHERE id = ?1", [snap], |row| row.get(0)).unwrap();
    db.execute("UPDATE revisions SET state_hash = ?1 WHERE id = ?2", rusqlite::params!["0".repeat(64), snap]).unwrap();
    assert_eq!(cold(&conn, None).0.unwrap_err().code, Code::Corrupt);
    db.execute("UPDATE revisions SET state_hash = ?1 WHERE id = ?2", rusqlite::params![hash, snap]).unwrap();

    // A snapshot holding another state, as readable as the true one, is not
    // believed: the true state comes back, by the longer way.
    let kept: String = db.query_row("SELECT state FROM snapshots WHERE revision = ?1", [snap], |row| row.get(0)).unwrap();
    let other = kept.replacen("\"text\":\"t", "\"text\":\"z", 1);
    assert!(other != kept && serde_json::from_str::<tomada::State>(&other).is_ok());
    db.execute("UPDATE snapshots SET state = ?1 WHERE revision = ?2", rusqlite::params![other, snap]).unwrap();
    let (out, longer) = cold(&conn, None);
    assert!(out.unwrap() == good && longer > applied, "{longer} applied against {applied}");
    assert_eq!(store::verify(&conn).unwrap(), 151);
}
