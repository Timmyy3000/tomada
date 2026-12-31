//! Another project, brought into a film as a scene of it.
//!
//! The file may come from anybody. It is opened to read and nothing is written to it. What it says is
//! copied into the film, and then held to what an edit is held to ([`crate::state::anew`]): not to its
//! own history, which only says that it is as somebody wrote it. One fault refuses all of it.
//!
//! Names in the film go on meaning what they meant: an effect, a sound or a font of the project is
//! kept beside the film's own of that name, never before it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

use super::{asset_bytes, beside, corrupt, db, effects, embed, embedded, infos, media_row, only_tables, replay, tip, Check, APPLICATION_ID, FORMAT, MAIN, MAX_ASSET_BYTES, MAX_EMBEDDED_BYTES, UPDATE};
use crate::contract::{AssetInfo, AssetKind, Code, Error, MediaInfo, Op, Result, State, Time};
use crate::effects::{File, MAX_FILES};
use crate::placed::MOST_BYTES;
use crate::sequence::{Sequence, Shared};
use crate::sounds::Sound;
use crate::state::AssetCheck;

/// What a scene can take of another project, as it was read from its file.
#[derive(Debug, PartialEq)]
pub struct Brought {
    /// The file as it was asked for, and where it is.
    asked: String,
    at: PathBuf,
    /// The newest state of its `main`.
    pub(crate) state: State,
    /// How many bytes that is as it would be stored.
    size: usize,
    /// The media files it plays, with their frame indexes as stored.
    pub(crate) media: Vec<(MediaInfo, String)>,
    /// Of those, the ones that can't be read here.
    pub(crate) missing: Vec<String>,
    /// Names of its effects that this computer doesn't draw until the person allows them.
    pub(crate) not_allowed: Vec<String>,
    effects: Vec<Text>,
    assets: Vec<AssetInfo>,
}

/// An effect or a sound: its hash, name and source.
#[derive(Debug, PartialEq)]
struct Text {
    hash: String,
    name: String,
    source: String,
    sound: bool,
}

fn refused(msg: impl Into<String>) -> Error {
    Error::new(Code::InvalidOp, msg)
}

/// Every hash that stands in `text`, whatever it is of.
pub(super) fn hashes_in(text: &[u8], out: &mut HashSet<Vec<u8>>) {
    for run in text.split(|b| !b.is_ascii_hexdigit()).filter(|run| run.len() >= 64) {
        out.extend(run.windows(64).map(<[u8]>::to_vec));
    }
}

/// A project that nothing is written to, also nothing that is only kept to be quicker next time.
fn open_to_read(path: &Path) -> Result<Connection> {
    if beside(path)?.is_some() {
        return Err(Error::new(Code::Unsupported, "that project is being saved, or a save of it was cut off. Try again, or open it in Tomada once, which puts it in order"));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(db)?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(db)?;
    // Said only of a project: anything else is none in the first place.
    let plain = only_tables(&conn);
    let pragma = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
    match (pragma("application_id"), pragma("user_version")) {
        (Ok(APPLICATION_ID), Ok(FORMAT)) => plain.map(|()| conn),
        (Ok(APPLICATION_ID), Ok(v)) if v > FORMAT => Err(Error::new(Code::NewerFormat, format!("that project was saved by a newer Tomada (project format {v}; this engine reads up to {FORMAT}). {UPDATE}"))),
        (Ok(APPLICATION_ID), Ok(1)) => Err(Error::new(Code::Unsupported, "that project has the first project format. Open it in Tomada once, which makes it over")),
        _ => Err(corrupt("not a .toma project file")),
    }
}

/// The project at `path`, which was asked for as `asked`.
pub(crate) fn read(path: &Path, asked: &str) -> Result<Brought> {
    let conn = open_to_read(path)?;
    let (_, state, _) = replay(&conn, Some(tip(&conn, MAIN)?))?;
    let mut named = HashSet::new();
    let written = serde_json::to_vec(&state).expect("a state serialises");
    hashes_in(&written, &mut named);
    let is_named = |hash: &str| named.contains(hash.as_bytes());

    let mut texts = Vec::new();
    for (rows, sound) in [(effects::all(&conn)?, false), (effects::sounds(&conn)?, true)] {
        for row in rows.into_iter().filter(|r| is_named(&r.hash)) {
            // Read as one that is put into a project: its code is looked at, and never run here.
            let name = if sound { Sound::parse(&row.source).map(|s| s.recipe.name) } else { File::parse_stored(&row.source).map(|f| f.manifest.name.clone()) };
            let name = name.map_err(|e| effects::unread(&conn, e))?;
            if name != row.name {
                return Err(corrupt(format!("the effect {:?} is stored as {:?}", name, row.name)));
            }
            texts.push(Text { hash: row.hash, name, source: row.source, sound });
        }
    }
    let assets = infos(&conn, None, false)?.into_iter().filter(|a| is_named(&a.hash)).collect();
    let mut media = Vec::new();
    for hash in crate::sequence::files(&state) {
        let row: Option<(String, String)> = conn.query_row("SELECT info, video_index FROM media WHERE hash = ?1", [&hash], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(db)?;
        let (info, index) = row.ok_or_else(|| corrupt(format!("a clip plays the media {hash:?}, and the project doesn't know it")))?;
        media.push((media_row(&hash, &info, &index)?.info, index));
    }
    Ok(Brought { asked: asked.into(), at: path.into(), state, size: written.len(), media, missing: Vec::new(), not_allowed: Vec::new(), effects: texts, assets })
}

impl Brought {
    /// Its effects by hash and name, without its sounds: those are not code.
    pub(crate) fn effects(&self) -> impl Iterator<Item = (&str, &str)> {
        self.effects.iter().filter(|t| !t.sound).map(|t| (t.hash.as_str(), t.name.as_str()))
    }

    /// What there is to say of it as the scene `name`: that it is longer than it was to be, and what is not drawn yet.
    fn to_know(&self, name: &str) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        if let Some((tl, target)) = self.state.timeline.as_ref().and_then(|tl| Some((tl, tl.target_duration?))) {
            if crate::timeline::frames(&self.state)? > crate::timeline::frame_at_or_after(tl, target)? {
                let seconds = |t: Time| (t.as_f64() * 1000.0).round() / 1000.0;
                let by = crate::timeline::duration(&self.state)?.minus(target)?;
                notes.push(format!("{name:?} runs {} s past its target length of {} s. Nothing is cut: the scene is as long as the project plays", seconds(by), seconds(target)));
            }
        }
        if !self.not_allowed.is_empty() {
            let names: Vec<String> = self.not_allowed.iter().take(5).map(|n| format!("{n:?}")).collect();
            let more = if self.not_allowed.len() > 5 { format!(" and {} more", self.not_allowed.len() - 5) } else { String::new() };
            notes.push(format!("{name:?} uses effects that are not allowed on this computer: {}{more}. Until the person allows them, the pictures they are in can't be drawn", names.join(", ")));
        }
        Ok(notes)
    }

    /// How much of it would be kept in the film: pictures, models, fonts and drawings, in bytes.
    pub(crate) fn bytes(&self) -> u64 {
        self.assets.iter().map(|a| a.bytes).sum()
    }

    /// What people call it: the name it has, or that of its file.
    fn called(&self) -> String {
        let fine = |n: &str| !n.is_empty() && n.chars().count() <= 200 && !n.chars().any(char::is_control) && n.trim() == n;
        let stem = self.at.file_stem().map(|s| s.to_string_lossy().trim().to_string());
        self.state.name.clone().into_iter().chain(stem).find(|n| fine(n)).unwrap_or_else(|| "Scene".into())
    }

    /// Refuse what no scene of `film` can be, by what is said of it. `conn`: the film's project.
    fn against(&self, conn: &Connection, film: &State) -> Result<()> {
        let to = crate::timeline::of(film)?;
        let Some(tl) = &self.state.timeline else {
            return Err(refused("it has no timeline: it is a still picture, and a scene needs a frame rate"));
        };
        if !self.state.sequences.is_empty() {
            return Err(refused(format!("it has {} scenes of its own, and a scene can't hold another scene", self.state.sequences.len())));
        }
        // More could be kept and never shown.
        if self.size > MOST_BYTES {
            return Err(refused(format!("what it is made of comes to {:.1} MB without its files, and a scene can be {} MB at most: make it into several projects, or render it to a file and add that as a clip", self.size as f64 / (1 << 20) as f64, MOST_BYTES >> 20)));
        }
        let size = |s: &State| format!("{} × {}", s.canvas.width, s.canvas.height);
        if self.state.canvas != film.canvas {
            return Err(refused(format!("it is {}, and the film is {}: a scene has the size of its film. Change the size of one of them with set_canvas", size(&self.state), size(film))));
        }
        if (tl.frame_rate, tl.audio_rate) != (to.frame_rate, to.audio_rate) {
            return Err(refused(format!("it has {} frames a second and sound at {} Hz, and the film {} and {} Hz: a scene has the rates of its film", tl.frame_rate, tl.audio_rate, to.frame_rate, to.audio_rate)));
        }
        if self.state.background.is_some() {
            return Err(refused("it has a background picture, which a scene has not yet. In that project, add the picture as a clip on the lowest track and take the background off"));
        }
        if !self.missing.is_empty() {
            let some: Vec<String> = self.missing.iter().take(5).map(|n| format!("{n:?}")).collect();
            let more = if self.missing.len() > 5 { format!(" and {} more", self.missing.len() - 5) } else { String::new() };
            return Err(refused(format!("it plays {}{more}, which can't be read here: gone, changed, or outside the folders this engine may read", some.join(", "))));
        }
        if let Some(a) = self.assets.iter().find(|a| a.bytes > MAX_ASSET_BYTES) {
            return Err(refused(format!("{:?} in it is {} bytes, and an embedded file is at most {MAX_ASSET_BYTES}", a.name, a.bytes)));
        }
        let mut more = 0;
        for a in &self.assets {
            more += if Check(conn).kind(&a.hash)?.is_none() { a.bytes } else { 0 };
        }
        let used = embedded(conn)?;
        if used + more > MAX_EMBEDDED_BYTES {
            let mb = |n: u64| format!("{:.1} MB", n as f64 / 1e6);
            return Err(refused(format!("it brings {} of pictures, models, fonts and drawings, and the film holds {} of at most {}", mb(more), mb(used), mb(MAX_EMBEDDED_BYTES))));
        }
        if effects::held(conn)? + self.effects.len() as i64 > MAX_FILES {
            return Err(refused(format!("with its {} effects and sounds the film would have more than {MAX_FILES}", self.effects.len())));
        }
        Ok(())
    }

    /// Copy what it is made of into `conn`, and give the state of it as it may be stored, with what
    /// to say of that. What is there already stays as it is.
    fn put_in(&self, conn: &Connection) -> Result<(State, Vec<String>)> {
        let mut notes = Vec::new();
        for (info, index) in &self.media {
            conn.execute("INSERT OR IGNORE INTO media VALUES (?1, ?2, ?3)", params![info.hash, serde_json::to_string(info).expect("a record serialises"), index]).map_err(db)?;
        }
        // Opened only for what the film has not: a film brought into itself is being saved just now.
        let mut theirs = None;
        for a in &self.assets {
            match Check(conn).kind(&a.hash)? {
                Some(kind) if kind == a.kind => {}
                None => {
                    let from = match &mut theirs {
                        Some(open) => open,
                        shut => shut.insert(open_to_read(&self.at)?),
                    };
                    let bytes = asset_bytes(from, &a.hash)?;
                    let name = if a.kind == AssetKind::Font { self.font_beside(conn, a, &mut notes)? } else { a.name.clone() };
                    let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
                    embed(conn, &name, a.kind, &bytes).map_err(|e| Error::new(e.code, format!("{name:?}: {}", e.message)))?;
                }
                Some(_) => return Err(refused(format!("{:?} in it is embedded in the film as something else", a.name))),
            }
        }
        for t in &self.effects {
            if !effects::put_behind(conn, &t.hash, &t.name, &t.source, t.sound)? {
                continue;
            }
            let what = if t.sound { "sound" } else { "effect" };
            notes.push(format!("its {what} {:?} is another than the film's {what} of that name: both are kept, and an edit that gives the name gets the film's", t.name));
        }
        let state = crate::state::anew(&self.state, &Check(conn))?;
        let level = self.state.timeline.as_ref().map_or(0.0, |tl| tl.master_gain_db);
        if level != 0.0 {
            notes.push(format!("the level of its whole mix was {level} dB, which is the film's to set and not a scene's: give the clip that plays its sound gain_db {level} for the same"));
        }
        Ok((state, notes))
    }

    /// The name a font of it gets, so that no name an edit gives comes to mean another font than before.
    fn font_beside(&self, conn: &Connection, font: &AssetInfo, notes: &mut Vec<String>) -> Result<String> {
        let name = &font.name;
        let (family, whole) = (crate::captions::font_name(name).0, crate::captions::plain_name(name));
        // One that comes with the engine is what the name means anyway.
        if crate::captions::bundled_named(&whole).is_some_and(|(_, bytes)| crate::state::sha256_hex(bytes) == font.hash) {
            return Ok(name.clone());
        }
        let here = infos(conn, None, false)?;
        let taken = |n: &str| crate::captions::font_name(n).0 == family || crate::captions::plain_name(n) == whole;
        let bundled = crate::captions::bundled_named(&family).is_some();
        if !bundled && !here.iter().any(|a| a.kind == AssetKind::Font && taken(&a.name)) {
            return Ok(name.clone());
        }
        let short: String = self.called().chars().take(60).collect();
        let kept = format!("{short} {name}");
        notes.push(format!("its font {name:?} is not the film's font of that name: it is kept as {kept:?}"));
        Ok(kept)
    }
}

/// `set_sequence` with a project's file, as it is stored: with all that is in the scene. And what to
/// say of it. `None`: the op is something else.
pub(super) fn made(tx: &Connection, film: &State, op: &Op) -> Result<Option<(Op, Vec<String>)>> {
    let Op::SetSequence { id, name, file, clips, layers, cues, group, clip, made, holds, patch, brought } = op else { return Ok(None) };
    if *made || holds.is_some() || patch.is_some() {
        return Err(refused("made, holds and patch are set by the engine; leave them out"));
    }
    let Some(file) = file else { return Ok(None) };
    if !(clips.is_empty() && layers.is_empty() && cues.is_empty() && group.is_none() && clip.is_none()) {
        return Err(refused("set_sequence takes a file, or clips, layers, cues and group of the film: make two scenes"));
    }
    let brought = brought.as_ref().ok_or_else(|| refused("set_sequence with file is an edit of edit_apply, which reads the file"))?;
    if film.sequences.iter().any(|s| s.id == *id) {
        return Err(refused(format!("there is a sequence {id:?} already, and a file makes a new one: give another id")));
    }
    let fault = |e: Error| Error::new(e.code, format!("{file:?} can't be a scene of this film: {}", e.message));
    brought.against(tx, film).map_err(fault)?;
    let (state, mut notes) = brought.put_in(tx).map_err(fault)?;
    let name = name.clone().unwrap_or_else(|| brought.called());
    notes.extend(brought.to_know(&name).map_err(fault)?);
    let tl = state.timeline.expect("it was looked at");
    let holds = Sequence { id: id.clone(), name: name.clone(), layers: state.layers, clips: tl.clips, audio_tracks: tl.audio_tracks, video_tracks: tl.video_tracks, transitions: tl.transitions, captions: tl.captions, layer_groups: state.layer_groups, moments: state.moments };
    Ok(Some((Op::SetSequence { id: id.clone(), name: Some(name), file: None, clips: Vec::new(), layers: Vec::new(), cues: Vec::new(), group: None, clip: None, made: true, holds: Some(Shared::new(holds)), patch: None, brought: None }, notes)))
}

/// Why `brought` can't be a scene of the film in `conn`, whose state is `film`: what bringing it in
/// would say. Nothing is written to the film; it is all tried in a project that is gone afterwards.
pub(crate) fn why_not(conn: &Connection, film: &State, brought: &Brought) -> Result<Option<String>> {
    let tried = || -> Result<()> {
        brought.against(conn, film)?;
        // Without a name SQLite keeps it to itself, on the disk where it is large.
        let place = Connection::open("").map_err(db)?;
        place.execute_batch(
            "CREATE TABLE assets (hash TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, bytes BLOB NOT NULL, width INTEGER, height INTEGER) WITHOUT ROWID;
             CREATE TABLE media (hash TEXT PRIMARY KEY, info TEXT NOT NULL, video_index TEXT NOT NULL) WITHOUT ROWID;",
        ).map_err(db)?;
        // Of a file that the film knows, its own record counts.
        for (info, _) in &brought.media {
            let own: Option<(String, String)> = conn.query_row("SELECT info, video_index FROM media WHERE hash = ?1", [&info.hash], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(db)?;
            if let Some((own, index)) = own {
                place.execute("INSERT INTO media VALUES (?1, ?2, ?3)", params![info.hash, own, index]).map_err(db)?;
            }
        }
        brought.put_in(&place).map(|_| ())
    };
    match tried() {
        Ok(()) => Ok(None),
        // The disk or the film is at fault, and not what was asked about.
        Err(e) if e.code == Code::Io => Err(e),
        Err(e) => Ok(Some(e.message)),
    }
}
