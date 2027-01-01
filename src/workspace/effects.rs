//! The effect tools: files into the project and out of it, which of them
//! this computer draws, and trying one out.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::Connection;

use super::Workspace;
use crate::contract::*;
use crate::effects::builtin;
use crate::effects::file::{Input, Kind, Param};
use crate::effects::look::{self, Look, Place};
use crate::effects::{self, strip, File};
use crate::image::{self, Rgba};
use crate::render::{self, Frame, Group, Paint, Raw, Renderer};
use crate::timeline::{self, Library, Stack};
use crate::sounds::{self, Sound};
use crate::{stall, store, text};

/// Folder of the workspace whose `.wgsl` files are its library.
const LIBRARY: &str = "effects";
/// The per-user list of effect files this computer draws, one hash to a line.
const ALLOWED: &str = "allowed-effects.txt";
/// Effect files checked at once, at the most and never more than the processor has cores: each check is a
/// process of its own that may take a core and 256 MB.
const TOGETHER: usize = 4;
/// Longest side of the pictures `effect_test` draws.
const TEST_SIDE: u32 = 1920;

/// Times in seconds, the picture at each, and where in it the effect's own lies.
type Moments = (Vec<f64>, Vec<Arc<Rgba>>, Vec<Place>);

#[derive(Default)]
pub(super) struct Held {
    /// Files read and checked, by hash.
    files: HashMap<String, Arc<File>>,
    /// Allowed while this workspace is open, also where the list on disk
    /// cannot be written.
    allowed: HashSet<String>,
    /// Where the list is kept, when not in the per-user Tomada folder.
    home: Option<PathBuf>,
    /// Files that took too long, or were being drawn when the card stopped,
    /// and what happened. None of Tomada's own for being slow.
    stopped: HashMap<String, String>,
    /// Files with a loop that ran out of turns in the render at hand, by hash,
    /// with their names.
    pub(super) spent: BTreeMap<String, String>,
    /// A renderer was left behind with work that may still be running.
    abandoned: bool,
}

fn info(file: &File, origin: Origin) -> EffectInfo {
    let m = &file.manifest;
    EffectInfo {
        name: m.name.clone(),
        origin,
        version: Some(m.version.clone()),
        hash: Some(file.hash.clone()),
        kind: Some(m.kind),
        description: Some(m.description.clone()),
        use_when: Some(m.use_when.clone()),
        fails_when: Some(m.fails_when.clone()),
        derived_from: m.derived_from.clone(),
        inputs: m.inputs.clone(),
        params: m.params.clone(),
        path: None,
        allowed: None,
        used_by: Vec::new(),
        problem: None,
    }
}

fn sound_info(sound: &Sound, origin: Origin) -> EffectInfo {
    EffectInfo { version: Some(sound.recipe.version.clone()), hash: Some(sound.hash.clone()), kind: Some(Kind::Sound), description: Some(sound.recipe.description.clone()), params: sound.told(), problem: None, ..broken(sound.recipe.name.clone(), origin, String::new()) }
}

fn shaper_info(s: &sounds::shape::Shaper) -> EffectInfo {
    let m = &s.manifest;
    EffectInfo { version: Some(m.version.clone()), hash: Some(s.hash.clone()), kind: Some(m.kind), description: Some(m.description.clone()), use_when: Some(m.use_when.clone()), fails_when: Some(m.fails_when.clone()), params: m.params.clone(), problem: None, ..broken(m.name.clone(), Origin::BuiltIn, String::new()) }
}

/// The clips whose sound is made, with the sound's name.
fn sounds_in(state: &State) -> Vec<(String, EffectUse)> {
    let clips = state.timeline.iter().flat_map(|tl| &tl.clips);
    clips.filter_map(|c| c.sound.as_ref().map(|s| (s.name.clone(), EffectUse { clip: Some(c.id.clone()), layer: None, group: None, transition: None, sequence: None, id: c.id.clone(), hash: s.hash.clone() }))).collect()
}

fn broken(name: String, origin: Origin, why: String) -> EffectInfo {
    EffectInfo {
        name,
        origin,
        version: None,
        hash: None,
        kind: None,
        description: None,
        use_when: None,
        fails_when: None,
        derived_from: None,
        inputs: Vec::new(),
        params: Vec::new(),
        path: None,
        allowed: None,
        used_by: Vec::new(),
        problem: Some(why),
    }
}

fn blur() -> EffectInfo {
    EffectInfo {
        kind: Some(Kind::Filter),
        description: Some(
            "A Gaussian blur of the whole picture. Its standard deviation is radius / 3, and the picture's edge pixels go on past its edge.".into(),
        ),
        use_when: Some("Putting a picture out of focus behind type or another picture, or easing into and out of a shot with keys on radius.".into()),
        fails_when: Some("Hiding a face or a number for good: a light blur can be read through.".into()),
        inputs: vec![Input::Picture],
        params: vec![Param::Number {
            name: "radius".into(),
            label: "Radius".into(),
            unit: "canvas pixels at the clip's framed size".into(),
            min: BLUR_RADIUS.0,
            max: BLUR_RADIUS.1,
            default: 12.0,
        }],
        problem: None,
        ..broken("blur".into(), Origin::BuiltIn, String::new())
    }
}

/// Who draws with effect files, whether that is a transition, and each file's name and hash.
type EffectUsers = Vec<(String, bool, Vec<(String, String)>)>;

/// The clips of `stacks`, the transitions they are in and the layers on screen
/// in `range`, at one of `these` frames when they are given, and the effect
/// files of each that are not bypassed.
fn effect_users(state: &State, stacks: &[Stack], range: Option<(i64, i64)>, these: Option<&HashSet<i64>>) -> Result<EffectUsers> {
    let mut users: EffectUsers = Vec::new();
    let of = |effects: &[Effect]| -> Vec<(String, String)> {
        let drawn = effects.iter().filter(|e| !e.bypass);
        drawn.filter_map(|e| Some((e.effect.as_str().to_string(), e.hash.clone()?))).collect()
    };
    if let Some(tl) = &state.timeline {
        let clips: HashSet<usize> = stacks.iter().flatten().map(|(clip, _)| *clip).collect();
        users.extend(
            clips
                .into_iter()
                .map(|i| (format!("clip {:?}", tl.clips[i].id), false, of(&tl.clips[i].effects))),
        );
        // Those of the transitions that are drawn: a cut on a hidden track, or behind a clip, is not.
        let mut cuts = BTreeSet::new();
        if let Some((first, _)) = range {
            for (k, stack) in (first..).zip(stacks) {
                for (clip, _) in stack {
                    cuts.extend(timeline::joined(tl, *clip, k)?.map(|j| j.transition));
                }
            }
        }
        users.extend(cuts.into_iter().map(|i| {
            let t = &tl.transitions[i];
            let file = t.hash.clone().map(|hash| (t.transition.as_str().to_string(), hash));
            (format!("transition {:?}", t.id), true, file.into_iter().collect())
        }));
    }
    for g in state.layer_groups.iter().filter(|g| !g.hidden && !g.effects.is_empty()) {
        let there = match (&state.timeline, range, crate::groups::span(state, &g.group)?) {
            (_, _, None) => false,
            (Some(tl), Some((first, end)), Some((start, until))) => {
                let (a, b) = (timeline::frame_at_or_after(tl, start)?, until.map(|t| timeline::frame_at_or_after(tl, t)).transpose()?);
                a < end && b.is_none_or(|b| b > first) && these.is_none_or(|t| t.iter().any(|k| *k >= a && b.is_none_or(|b| *k < b)))
            }
            _ => true,
        };
        if there {
            users.push((format!("group {:?}", g.group), false, of(&g.effects)));
        }
    }
    for layer in &state.layers {
        let Some(staging) = layer.staging() else { continue };
        let span = match (&state.timeline, range) {
            (Some(tl), Some(_)) => crate::pose::span(layer, tl.frame_rate)?,
            _ => None,
        };
        if range
            .zip(span)
            .is_none_or(|((first, end), span)| span.first < end && span.end.is_none_or(|e| e > first) && these.is_none_or(|t| t.iter().any(|k| span.covers(*k))))
        {
            users.push((format!("layer {:?}", layer.id()), false, of(&staging.effects)));
        }
    }
    Ok(users)
}

impl Workspace {
    /// Keep the list of effect files this computer draws in `dir` and not
    /// in the per-user Tomada folder.
    pub fn keep_allowed_effects_in(&mut self, dir: impl Into<PathBuf>) {
        self.effects.home = Some(dir.into());
    }

    /// Whether a renderer was given up on while its card was still busy. A
    /// process that ends then should not wait for the graphics driver.
    pub fn gpu_abandoned(&self) -> bool {
        self.effects.abandoned
    }

    fn allowed_list(&self) -> Option<PathBuf> {
        self.effects
            .home
            .clone()
            .or_else(|| self.root.app().map(Path::to_path_buf))
            .or_else(crate::session::home)
            .map(|d| d.join(ALLOWED))
    }

    /// Whether this computer draws a file: it was made or allowed here.
    pub(super) fn effect_allowed(&mut self, hash: &str) -> bool {
        if builtin::own(hash) {
            return true;
        }
        if !self.effects.allowed.contains(hash) {
            if let Some(list) = self.allowed_list().and_then(|list| std::fs::read_to_string(list).ok()) {
                self.effects.allowed.extend(
                    list.lines()
                        .filter_map(|l| l.split_whitespace().next())
                        .filter(|h| h.len() == 64)
                        .map(String::from),
                );
            }
        }
        self.effects.allowed.contains(hash)
    }

    /// Let this computer draw a file from now on. `Some`: only until this
    /// workspace closes, and why.
    fn allow_effect(&mut self, file: &File) -> Option<String> {
        if self.effect_allowed(&file.hash) {
            return None;
        }
        self.effects.allowed.insert(file.hash.clone());
        let written = self
            .allowed_list()
            .ok_or_else(|| std::io::Error::other("there is no per-user Tomada folder"))
            .and_then(|list| {
                if let Some(dir) = list.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                // One short line added at the end, so two engines never spoil each other's.
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(list)?
                    .write_all(format!("{} {}\n", file.hash, file.manifest.name).as_bytes())
            });
        written.err().map(|e| {
            format!(
                "this computer draws {:?} until this engine stops: it could not be noted for later ({e})",
                file.manifest.name
            )
        })
    }

    /// A project's effect file by hash or name, checked.
    fn effect_file(&mut self, conn: &Connection, asked: &str) -> Result<Arc<File>> {
        if let Some(file) = self.effects.files.get(asked) {
            return Ok(file.clone());
        }
        match store::effects::find(conn, asked)? {
            // Tomada's own is today's, whatever version the project took before.
            Some(row) if row.hash == asked || !builtin::own(&row.hash) => self.checked_file(conn, &row),
            _ => builtin::find(asked).ok_or_else(|| Error::new(Code::NotFound, format!("the project has no effect {asked:?}; effect_list shows those it has"))),
        }
    }

    fn checked_file(&mut self, conn: &Connection, row: &store::effects::Row) -> Result<Arc<File>> {
        if let Some(file) = self.effects.files.get(&row.hash) {
            return Ok(file.clone());
        }
        // Checked again, whoever stored it: a project can come from anywhere.
        let file = Arc::new(File::parse_stored(&row.source).map_err(|e| store::effects::unread(conn, e))?);
        self.effects.files.insert(row.hash.clone(), file.clone());
        Ok(file)
    }

    /// Read and check those of these files that are not read yet, side by side: each takes a process
    /// of its own, and a film with eight would wait for them one after the other. What is wrong
    /// with one is told by whoever asks for it.
    fn read_together<'a>(&mut self, conn: &Connection, hashes: impl Iterator<Item = &'a str>) {
        let new: BTreeSet<&str> = hashes.filter(|h| !self.effects.files.contains_key(*h) && !self.effects.stopped.contains_key(*h)).collect();
        if new.len() < 2 {
            return;
        }
        let mut rows = Vec::new();
        for hash in new {
            if self.effect_allowed(hash) && !builtin::own(hash) {
                rows.extend(store::effects::find(conn, hash).ok().flatten().filter(|row| row.hash == hash));
            }
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        for some in rows.chunks(TOGETHER.min(cores)) {
            let read: Vec<_> = std::thread::scope(|scope| {
                let started: Vec<_> = some.iter().map(|row| scope.spawn(|| File::parse_stored(&row.source).ok())).collect();
                started.into_iter().map(|t| t.join().ok().flatten()).collect()
            });
            for (row, file) in some.iter().zip(read) {
                if let Some(file) = file {
                    self.effects.files.insert(row.hash.clone(), Arc::new(file));
                }
            }
        }
    }

    /// The effect files the clips of `stacks` and the layers draw with, by
    /// hash; the layers on screen in the output frames `range`, or all of them
    /// at rest. Refused before anything is drawn or read from the cache when
    /// one is not allowed here, or was stopped before.
    pub(super) fn effect_files(&mut self, conn: &Connection, state: &State, stacks: &[Stack], range: Option<(i64, i64)>, these: Option<&HashSet<i64>>) -> Result<look::Files> {
        let mut out = look::Files::default();
        out.quick = matches!(self.coarse, Some(crate::solid::draw::Coarse::Draft(_) | crate::solid::draw::Coarse::Sample(_)));
        let users = effect_users(state, stacks, range, these)?;
        self.read_together(conn, users.iter().flat_map(|(.., effects)| effects).map(|(_, hash)| hash.as_str()));
        for (what, transition, effects) in users {
            for (name, hash) in &effects {
                if out.contains_key(hash) {
                    continue;
                }
                if !self.effect_allowed(hash) {
                    return Err(not_allowed(
                        &format!("{what} uses the effect {name:?}, which"),
                        if transition {
                            " To see the picture without it, take the transition off with remove_transition."
                        } else {
                            " To see the picture without it, bypass the effect."
                        },
                    ));
                }
                if let Some(why) = self.effects.stopped.get(hash) {
                    let instead = if transition {
                        "Try it again with effect_test, or take the transition off with remove_transition; to use a lighter version, add it again after that"
                    } else {
                        "Make it lighter and take the new version with update_effect, try it again with effect_test, or bypass it"
                    };
                    return Err(Error::new(
                        Code::EffectFailed,
                        format!("the effect {name:?} of {what} is not drawn: {why}. {instead}"),
                    ));
                }
                let file = self.effect_file(conn, hash)?;
                out.insert(hash.clone(), file);
            }
        }
        Ok(out)
    }

    /// Compile the effect files of these, those that may be drawn here, one after the
    /// other: one that cannot be compiled, or stops the card, is then the only one that
    /// is not drawn. False when `stop` said so before the end.
    pub(super) fn compile_each(
        &mut self,
        conn: &Connection,
        state: &State,
        stacks: &[Stack],
        range: Option<(i64, i64)>,
        stop: impl Fn() -> bool,
    ) -> Result<bool> {
        let users = effect_users(state, stacks, range, None)?;
        let hashes: BTreeSet<String> = users.into_iter().flat_map(|(.., files)| files).map(|(_, hash)| hash).collect();
        let mut files = Vec::new();
        for hash in hashes {
            if self.effect_allowed(&hash) && !self.effects.stopped.contains_key(&hash) {
                // What is wrong with one is told by the frame that needs it.
                files.extend(self.effect_file(conn, &hash));
            }
        }
        // A failure takes the renderer with it, and what was compiled before: once more, without that file.
        loop {
            let mut failed = None;
            for (i, file) in files.iter().enumerate() {
                if stop() {
                    return Ok(false);
                }
                if self.compiled(std::slice::from_ref(file)).is_err() {
                    failed = Some(i);
                    break;
                }
            }
            match failed {
                Some(i) => drop(files.remove(i)),
                None => return Ok(true),
            }
        }
    }

    /// After a failure on the graphics card: let the renderer go, and stop
    /// drawing the effect files that were on it if they may be the cause.
    pub(super) fn let_go(&mut self, e: Error, files: &[Arc<File>]) -> Error {
        self.let_go_of(e, files, None)
    }

    /// [`Workspace::let_go`], where the one of `files` that was at work is known by its hash.
    fn let_go_of(&mut self, mut e: Error, files: &[Arc<File>], blamed: Option<&str>) -> Error {
        // A picture of a 3D scene that cannot be read, or its project, is neither the card's doing nor an effect's.
        if matches!(e.code, Code::Corrupt | Code::NotFound | Code::Io | Code::UnsafePath | Code::NewerFormat) {
            return e;
        }
        let failed = self.renderer.take();
        // Too much with the scenes that were made ready, or lost over them: without them from now on.
        self.scenes_unready |= failed.as_ref().is_some_and(|r| r.readied()) && matches!(e.code, Code::GpuMemory | Code::GpuLost);
        crate::solid::draw::nothing_is_ready();
        // wgpu may panic while it waits for a device that is gone.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(failed)));
        let files: Vec<&Arc<File>> = files.iter().filter(|f| blamed.is_none_or(|b| f.hash == b)).collect();
        if !files.is_empty() && matches!(e.code, Code::EffectFailed | Code::GpuLost) {
            let names: Vec<&str> = files.iter().map(|f| f.manifest.name.as_str()).collect();
            let why = if e.code == Code::GpuLost {
                "the graphics card stopped while drawing it".to_string()
            } else {
                e.message.clone()
            };
            for file in files {
                self.effects.stopped.insert(file.hash.clone(), why.clone());
            }
            e.message = format!("{} (effects being drawn: {})", e.message, names.join(", "));
        }
        e
    }

    /// Work on the renderer with effect files, on a thread of its own and
    /// within a time limit. See [`render::apart`].
    fn with_effects<T: Send + 'static>(
        &mut self,
        files: &[Arc<File>],
        work: impl FnOnce(&mut Renderer) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.renderer()?;
        let renderer = self.renderer.take().expect("started above");
        let ended = render::apart(renderer, work);
        self.effects.abandoned |= ended.renderer.is_none();
        self.renderer = ended.renderer;
        ended.done.map_err(|e| self.let_go_of(e, files, ended.blamed.as_deref()))
    }

    pub(super) fn compiled(&mut self, files: &[Arc<File>]) -> Result<()> {
        if self.renderer()?.compiled(files) {
            return Ok(());
        }
        stall::stage("compiling effect files");
        let all = files.to_vec();
        self.with_effects(files, move |r| r.compile_effects(all))
    }

    /// Draw a frame that has effect files in it.
    pub(super) fn drawn_apart(&mut self, frame: Frame, files: Vec<Arc<File>>) -> Result<Vec<u8>> {
        self.compiled(&files)?;
        stall::stage("waiting for the graphics card to draw effect files");
        let (rgb, spent) = self.with_effects(&files, move |r| Ok((frame.draw(r)?, r.spent().to_vec())))?;
        for file in files.iter().filter(|f| spent.contains(&f.hash)) {
            self.effects.spent.insert(file.hash.clone(), file.manifest.name.clone());
        }
        Ok(rgb)
    }

    /// What a render says of the effects that ran out of turns in it.
    pub(super) fn turns_spent(&self) -> Vec<String> {
        let said = |name: &String| {
            format!("a loop of the effect {name:?} did not end and was stopped; where it did, the picture is magenta. effect_test shows it, and update_effect takes a version without it")
        };
        self.effects.spent.values().map(said).collect()
    }

    /// An effect file's own values over a picture.
    fn look_raw(&mut self, picture: &Arc<Rgba>, second: Option<&Arc<Rgba>>, look: Look, place: Place) -> Result<Raw> {
        let (files, picture, second) = ([look.file.clone()], picture.clone(), second.cloned());
        self.with_effects(&files, move |r| r.look_raw(&picture, second.as_deref(), &look, &place))
    }

    /// Check an effect file, compile it and store it in the project under
    /// the hash of its text, given as `source` or as the `path` of a `.wgsl`
    /// file. What is made here is allowed here.
    pub fn effect_create(&mut self, project: &str, source: Option<&str>, path: Option<&str>) -> Result<EffectCreated> {
        let mut conn = self.open_same(project)?;
        let source = match (source, path) {
            (Some(source), None) => source.to_string(),
            (None, Some(path)) => read_effect(&self.root.readable(path, "wgsl")?)?,
            _ => return Err(Error::new(Code::InvalidRequest, "give the effect as source or as path, and not both")),
        };
        if sounds::file::is_sound(&source) {
            return self.sound_create(&mut conn, &source);
        }
        // Making is allowing, so the same text again must not stand in for the
        // person's word on a file that came with the project.
        let hash = crate::state::sha256_hex(effects::file::normal(&source).as_bytes());
        if let Some(row) = store::effects::find(&conn, &hash)?.filter(|r| r.hash == hash) {
            if !self.effect_allowed(&hash) {
                return Err(not_allowed(
                    &format!("this is the text of the effect {:?}, which", row.name),
                    " Creating it again does not allow it.",
                ));
            }
        }
        let file = Arc::new(File::parse(&source)?);
        // The card's own compiler has the last word.
        self.compiled(std::slice::from_ref(&file)).map_err(|e| {
            if e.code == Code::Render {
                Error::new(Code::InvalidEffect, e.message)
            } else {
                e
            }
        })?;
        let already = store::effects::keep(&mut conn, &file)?;
        let notes = self.allow_effect(&file).into_iter().collect();
        self.effects.files.insert(file.hash.clone(), file.clone());
        let name = file.manifest.name.clone();
        let older_in_use = everywhere(&store::replay(&conn, None)?.1, uses_in)?
            .into_iter()
            .filter(|(n, u)| *n == name && u.hash != file.hash)
            .map(|(_, u)| u)
            .collect();
        Ok(EffectCreated {
            version: file.manifest.version.clone(),
            hash: file.hash.clone(),
            already,
            work: file.work,
            params: file.manifest.params.clone(),
            older_in_use,
            notes,
            name,
        })
    }

    /// [`Workspace::effect_create`] for a sound file. It holds no code, so nobody has to allow it.
    fn sound_create(&mut self, conn: &mut Connection, source: &str) -> Result<EffectCreated> {
        let sound = Sound::parse(source)?;
        let already = store::effects::keep_sound(conn, &sound)?;
        let older_in_use = everywhere(&store::replay(conn, None)?.1, sounds_in)?.into_iter().filter(|(n, u)| *n == sound.recipe.name && u.hash != sound.hash).map(|(_, u)| u).collect();
        Ok(EffectCreated { name: sound.recipe.name.clone(), version: sound.recipe.version.clone(), hash: sound.hash.clone(), already, work: 0, params: sound.told(), older_in_use, notes: Vec::new() })
    }

    /// Every effect there is to use: the engine's own, those in the
    /// workspace's `effects` folder, and those in a project.
    pub fn effect_list(&mut self, project: Option<&str>) -> Result<EffectList> {
        let mut effects = vec![blur()];
        effects.extend(builtin::all().iter().map(|f| info(f, Origin::BuiltIn)));
        effects.extend(sounds::file::builtin().iter().map(|s| sound_info(s, Origin::BuiltIn)));
        effects.extend(sounds::shape::all().iter().map(shaper_info));
        for path in self.library_files() {
            self.job.check()?;
            let shown = self.root.short(&path);
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let found = match read_effect(&path).and_then(|s| File::parse(&s)) {
                Ok(file) => info(&file, Origin::Library),
                Err(e) => broken(stem, Origin::Library, e.message),
            };
            effects.push(EffectInfo { path: Some(shown), ..found });
        }
        if let Some(project) = project {
            let conn = self.open(project)?;
            let uses = everywhere(&store::replay(&conn, None)?.1, uses_in)?;
            for shown in effects.iter_mut().filter(|e| e.origin == Origin::BuiltIn && e.hash.is_some()) {
                shown.used_by = uses
                    .iter()
                    .filter(|(_, u)| Some(&u.hash) == shown.hash.as_ref())
                    .map(|(_, u)| u.clone())
                    .collect();
            }
            let played = everywhere(&store::replay(&conn, None)?.1, sounds_in)?;
            for shown in effects.iter_mut().filter(|e| e.kind == Some(Kind::Sound)) {
                shown.used_by = played.iter().filter(|(_, u)| Some(&u.hash) == shown.hash.as_ref()).map(|(_, u)| u.clone()).collect();
            }
            for row in store::effects::sounds(&conn)?.into_iter().filter(|r| sounds::file::own(&r.hash).is_none()) {
                let found = match Sound::parse(&row.source) {
                    Ok(sound) => sound_info(&sound, Origin::Project),
                    Err(e) => EffectInfo { hash: Some(row.hash.clone()), ..broken(row.name.clone(), Origin::Project, store::effects::unread(&conn, e).message) },
                };
                effects.push(EffectInfo { used_by: played.iter().filter(|(_, u)| u.hash == row.hash).map(|(_, u)| u.clone()).collect(), ..found });
            }
            // The project's copy of a built-in one is not another effect.
            for row in store::effects::all(&conn)?.into_iter().filter(|r| builtin::find(&r.hash).is_none()) {
                let found = match self.checked_file(&conn, &row) {
                    Ok(file) => info(&file, Origin::Project),
                    Err(e) => EffectInfo {
                        hash: Some(row.hash.clone()),
                        ..broken(row.name.clone(), Origin::Project, e.message)
                    },
                };
                let used_by = uses.iter().filter(|(_, u)| u.hash == row.hash).map(|(_, u)| u.clone()).collect();
                effects.push(EffectInfo {
                    allowed: Some(self.effect_allowed(&row.hash)),
                    used_by,
                    ..found
                });
            }
        }
        Ok(EffectList { effects })
    }

    fn library_files(&self) -> Vec<PathBuf> {
        let Some(Ok(dir)) = self.root.folder(LIBRARY).map(std::fs::read_dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = dir
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".wgsl"))
            .collect();
        names.sort();
        names
            .iter()
            .filter_map(|n| self.root.existing(&format!("{LIBRARY}/{n}"), "wgsl").ok())
            .collect()
    }

    /// One effect with the text of its file: from the project first, then
    /// the library. `template` is a commented example.
    pub fn effect_read(&mut self, effect: &str, project: Option<&str>) -> Result<EffectSource> {
        let with_source = |file: &File, info: EffectInfo| EffectSource {
            info,
            source: Some(file.source.clone()),
        };
        if effect == "blur" {
            return Ok(EffectSource { info: blur(), source: None });
        }
        if effect == "template" {
            let file = File::parse_own(effects::TEMPLATE)?;
            return Ok(with_source(&file, info(&file, Origin::BuiltIn)));
        }
        if let Some(project) = project {
            let conn = self.open(project)?;
            if let Some(row) = store::effects::find(&conn, effect)?.filter(|r| r.hash == effect || !builtin::own(&r.hash)) {
                let file = self.checked_file(&conn, &row)?;
                let allowed = Some(self.effect_allowed(&row.hash));
                return Ok(with_source(
                    &file,
                    EffectInfo {
                        allowed,
                        ..info(&file, Origin::Project)
                    },
                ));
            }
        }
        if let Some(file) = builtin::find(effect) {
            return Ok(with_source(&file, info(&file, Origin::BuiltIn)));
        }
        // Sounds after pictures: one of a picture that has the same name is the one that was meant before there were any.
        let sound = |s: &Sound, origin| EffectSource { info: sound_info(s, origin), source: Some(s.source.clone()) };
        if let Some(project) = project {
            if let Some(row) = store::effects::find_sound(&self.open(project)?, effect)?.filter(|r| r.hash == effect || sounds::file::own(&r.hash).is_none()) {
                return Ok(sound(&Sound::parse(&row.source)?, Origin::Project));
            }
        }
        if let Some(own) = sounds::file::own(effect) {
            return Ok(sound(&own, Origin::BuiltIn));
        }
        if let Some(shaper) = sounds::shape::find(effect) {
            return Ok(EffectSource { info: shaper_info(shaper), source: None });
        }
        for path in self.library_files() {
            self.job.check()?;
            let shown = Some(self.root.short(&path));
            let named = path.file_stem().is_some_and(|s| s == effect);
            let source = match read_effect(&path) {
                Ok(source) => source,
                Err(e) if named => return Err(e),
                // Another file's trouble; effect_list tells of it.
                Err(_) => continue,
            };
            match File::parse(&source) {
                Ok(file) if file.manifest.name == effect || file.hash == effect => {
                    return Ok(with_source(
                        &file,
                        EffectInfo {
                            path: shown,
                            ..info(&file, Origin::Library)
                        },
                    ))
                }
                // A file that does not work yet is still there to be read, by its file name.
                Err(e) if named => {
                    return Ok(EffectSource {
                        info: EffectInfo {
                            path: shown,
                            ..broken(effect.into(), Origin::Library, e.message)
                        },
                        source: Some(source),
                    })
                }
                _ => {}
            }
        }
        Err(Error::new(
            Code::NotFound,
            format!(
                "there is no effect {effect:?}{}",
                if project.is_none() {
                    " outside a project; give project to look in one"
                } else {
                    "; effect_list shows those there are"
                }
            ),
        ))
    }

    /// Let this computer draw effect files that came with a project: one by
    /// name or hash, or all it has.
    pub fn effect_allow(&mut self, project: &str, effect: Option<&str>) -> Result<EffectsAllowed> {
        let conn = self.open(project)?;
        let files = match effect {
            Some(effect) => vec![self.effect_file(&conn, effect)?],
            None => store::effects::all(&conn)?
                .iter()
                .map(|row| self.checked_file(&conn, row))
                .collect::<Result<_>>()?,
        };
        let (mut allowed, mut notes) = (Vec::new(), Vec::new());
        for file in files {
            if !self.effect_allowed(&file.hash) {
                notes.extend(self.allow_effect(&file));
                allowed.push(AllowedEffect {
                    name: file.manifest.name.clone(),
                    hash: file.hash.clone(),
                });
            }
        }
        Ok(EffectsAllowed { allowed, notes })
    }

    /// Draw an effect of the project on a clip's picture or a test picture:
    /// before and after, across time, and each parameter low, at its default
    /// and high, on one sheet. Measures what it draws. It also gives an
    /// effect that was stopped another try.
    pub fn effect_test(&mut self, project: &str, effect: &str, output: &str, clip: Option<&str>, overwrite: bool) -> Result<EffectTest> {
        self.effect_test_on(project, effect, output, clip, None, overwrite)
    }

    /// [`Workspace::effect_test`], on a text or vector layer drawn alone when
    /// `layer` names one.
    pub fn effect_test_on(
        &mut self,
        project: &str,
        effect: &str,
        output: &str,
        clip: Option<&str>,
        layer: Option<&str>,
        overwrite: bool,
    ) -> Result<EffectTest> {
        self.effect_test_in(project, None, effect, output, clip, layer, overwrite)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn effect_test_in(
        &mut self,
        project: &str,
        branch: Option<&str>,
        effect: &str,
        output: &str,
        clip: Option<&str>,
        layer: Option<&str>,
        overwrite: bool,
    ) -> Result<EffectTest> {
        let conn = self.open(project)?;
        let at = branch.map(|b| store::tip(&conn, b)).transpose()?;
        let (_, state, _) = store::replay(&conn, at)?;
        let library = self.library(&conn)?;
        if store::effects::find(&conn, effect)?.is_none() && builtin::find(effect).is_none() && (sounds::shape::find(effect).is_some() || sounds::file::own(effect).is_some() || store::effects::find_sound(&conn, effect)?.is_some()) {
            return Err(Error::new(Code::Unsupported, format!("effect_test draws pictures, and {effect:?} is sound: put it in the film and measure it with audio_measure, tracks naming its track alone")));
        }
        let file = self.effect_file(&conn, effect)?;
        if !self.effect_allowed(&file.hash) {
            return Err(not_allowed(&format!("the effect {effect:?}"), ""));
        }
        self.job.progress(0.0, "drawing the effect");
        let whole = |(moments, pictures): (Vec<f64>, Vec<Arc<Rgba>>)| {
            let places = pictures.iter().map(|p| Place::whole(p.width, p.height)).collect::<Vec<_>>();
            (moments, pictures, places)
        };
        let (moments, pictures, places) = match (clip, layer) {
            (Some(_), Some(_)) => return Err(Error::new(Code::InvalidRequest, "give clip or layer, not both")),
            (Some(clip), None) => whole(self.moments(&conn, &state, &library, clip)?),
            (None, Some(layer)) => self.layer_moments(&conn, &state, layer)?,
            (None, None) => whole({
                let by = (TEST_SIDE as f64 / state.canvas.width.max(state.canvas.height) as f64).min(1.0);
                let side = |v: u32| ((v as f64 * by).round() as u32).max(1);
                let moments = if file.manifest.takes(Input::Time) {
                    vec![0.0, 0.5, 1.0, 2.0, 4.0]
                } else {
                    vec![0.0]
                };
                (
                    moments,
                    vec![Arc::new(strip::test_picture(side(state.canvas.width), side(state.canvas.height)))],
                )
            }),
        };
        // What draws past an edge shows only round something smaller than the frame.
        let (pictures, places) = if file.manifest.past_edge && clip.is_none() && layer.is_none() {
            let (w, h) = (pictures[0].width, pictures[0].height);
            let open = Place {
                open: true,
                ..Place::whole(w, h)
            };
            (vec![Arc::new(strip::mark(w, h))], vec![open])
        } else {
            (pictures, places)
        };
        let transition = file.manifest.kind == Kind::Transition;
        if transition && layer.is_some() {
            return Err(Error::new(
                Code::InvalidRequest,
                "a transition goes from one clip to another; give clip, or neither",
            ));
        }
        let second = transition.then(|| Arc::new(strip::second_picture(pictures[0].width, pictures[0].height)));
        let moments = if transition { vec![0.0, 0.25, 0.5, 0.75, 1.0] } else { moments };
        // How far it reaches shows only where something is empty.
        let bare = layer.is_none() && file.manifest.reach.is_some();
        let (w, h) = (pictures[0].width as f64, pictures[0].height as f64);
        let (w, h) = ((w * 960.0 / w.max(h)).ceil() as u32, (h * 960.0 / w.max(h)).ceil() as u32);
        let mark = bare.then(|| Arc::new(strip::mark(w, h)));
        let place_of_mark = Place {
            open: true,
            ..Place::whole(w, h)
        };
        let on = |shot: &strip::Shot| match &mark {
            Some(mark) if shot.row == strip::ON_A_MARK => (mark, place_of_mark),
            _ => (&pictures[shot.picture.min(pictures.len() - 1)], places[shot.picture.min(places.len() - 1)]),
        };
        let mut shots = strip::shots(&file, &moments);
        if bare {
            shots.extend(strip::reaching(&file, moments[moments.len() / 2]));
        }
        let look = |shot: &strip::Shot| Look::new(file.clone(), &shot.params, shot.time, "effect-test");
        let job = self.job.clone();
        self.compiled(std::slice::from_ref(&file))?;
        let (mut seen, mut widest) = (Vec::new(), 0.0f64);
        for (i, shot) in shots.iter().enumerate() {
            job.check()?;
            job.progress(0.9 * i as f64 / shots.len() as f64, "drawing the effect");
            let ((picture, place), look) = (on(shot), look(shot));
            let within = strip::within(picture, &look, &place);
            let cropped = strip::cropped(picture, &look, &place);
            let raw = self.look_raw(picture, second.as_ref(), look.clone(), place)?;
            // At its defaults: the highest a param goes is not what a film is made with.
            if shot.params == shots[0].params {
                widest = widest.max(look.soft().unwrap_or(0.0) * place.scale());
            }
            let mut drawn = strip::look_at(shot, picture, &raw, within);
            if let Some((cut, middle)) = cropped {
                let other = self.look_raw(&Arc::new(cut), None, look, place)?;
                drawn.cell.misread_pixels = strip::misread(&raw, &other, middle, picture.width);
            }
            seen.push(drawn);
        }
        // A transition starts on the one picture and ends on the other, whatever its params are.
        let mut jumps = [Vec::new(), Vec::new()];
        if let Some(second) = &second {
            for (label, params) in strip::ends(&file) {
                for (at, should) in [&pictures[0], second].into_iter().enumerate() {
                    job.check()?;
                    let look = Look::new(file.clone(), &params, at as f64, "effect-test");
                    if strip::misses(&self.look_raw(&pictures[0], Some(second), look, places[0])?, should) {
                        jumps[at].push(label.clone());
                    }
                }
            }
        }
        // A few again, last first: what was drawn before must not show.
        let mut order_independent = true;
        for i in (0..shots.len()).rev().step_by((shots.len() / 4).max(1)) {
            job.check()?;
            let raw = self.look_raw(on(&shots[i]).0, second.as_ref(), look(&shots[i]), on(&shots[i]).1)?;
            order_independent &= strip::bits(&raw) == seen[i].bits;
        }
        job.progress(0.95, "measuring the effect");
        let timed = look(&shots[0]);
        let ms = self.with_effects(std::slice::from_ref(&file), move |r| {
            let second = (timed.file.manifest.kind == Kind::Transition).then(|| strip::second_picture(1920, 1080));
            r.time_look(&strip::test_picture(1920, 1080), second.as_ref(), &timed)
        })?;
        self.effects.stopped.remove(&file.hash);
        let adapter = self.renderer()?.adapter().clone();
        let sheet = strip::sheet(&file, on(&shots[0]).0, second.as_deref(), &seen);
        let rgb = self.printed(&sheet)?;
        let png = image::encode_png(sheet.paper.width, sheet.paper.height, &rgb, true)?;
        let path = self.root.write_png(output, &png, overwrite, &self.kept(&conn, project)?)?;
        let mut warnings = strip::warnings(&file, &seen, order_independent, ms, adapter.software);
        for (at, which, says) in [(0, "first", "starts"), (1, "second", "ends")] {
            if !jumps[at].is_empty() {
                warnings.push(format!(
                    "at progress {at} it is not the {which} picture alone, so the film jumps where the transition {says}, at {}",
                    jumps[at].join(", ")
                ));
            }
        }
        // A little room: a scale is worked out from a matrix.
        if widest > effects::file::MAX_SOFT + 0.5 {
            warnings.push(format!(
                "with the defaults, soft would be {widest:.0} canvas pixels wide at this layer's scale; {} is the most that is drawn, so it stops growing with the layer",
                effects::file::MAX_SOFT
            ));
        }
        Ok(EffectTest {
            path: path.to_string_lossy().into_owned(),
            name: file.manifest.name.clone(),
            hash: file.hash.clone(),
            width: pictures[0].width,
            height: pictures[0].height,
            cells: seen.into_iter().map(|s| s.cell).collect(),
            ms_per_1080p_frame: (ms * 1000.0).round() / 1000.0,
            adapter,
            order_independent,
            warnings,
        })
    }

    /// Five moments across a clip: the source's time and the clip's own
    /// picture on the canvas, without its transform, mask, effects or keys.
    fn moments(&mut self, conn: &Connection, state: &State, library: &Library, clip: &str) -> Result<(Vec<f64>, Vec<Arc<Rgba>>)> {
        let tl = timeline::of(state)?;
        let found = tl
            .clips
            .iter()
            .find(|c| c.id == clip && c.stream == Stream::Video)
            .ok_or_else(|| Error::new(Code::NotFound, format!("no video clip with id {clip:?}")))?;
        let bare = Clip {
            transform: None,
            effects: Vec::new(),
            keyframes: Vec::new(),
            mask: None,
            ..found.clone()
        };
        let span = timeline::clip_timing(tl, &bare)?;
        let alone = State {
            background: None,
            layers: Vec::new(),
            timeline: Some(Timeline {
                clips: vec![bare.clone()],
                transitions: Vec::new(),
                captions: None,
                audio_tracks: Vec::new(),
                ..tl.clone()
            }),
            ..state.clone()
        };
        let count = span.end_index - span.first;
        if count < 1 {
            return Err(Error::new(Code::InvalidRequest, format!("clip {clip:?} shows no whole frame")));
        }
        let (mut moments, mut pictures) = (Vec::new(), Vec::new());
        let Canvas { width, height } = state.canvas;
        for i in 0..count.min(5) {
            self.job.check()?;
            let frame = span.first + if count <= 5 { i } else { i * (count - 1) / 4 };
            let rgb = self.frame_rgb(conn, &alone, library, frame, true)?.rgb;
            moments.push(bare.source_at(Time::int(frame).over(tl.frame_rate)?.minus(bare.start)?)?.as_f64());
            let whole = Rgba {
                width,
                height,
                data: Arc::new(image::rgba_of(&rgb)),
            };
            pictures.push(Arc::new(if width.max(height) > TEST_SIDE {
                strip::reduced(&whole, TEST_SIDE)
            } else {
                whole
            }));
        }
        Ok((moments, pictures))
    }

    /// Five moments of a layer's life, in seconds since it appeared: the layer
    /// alone, opaque and without its effects, and where its box lies then.
    fn layer_moments(&mut self, conn: &Connection, state: &State, id: &str) -> Result<Moments> {
        let mut layer = state
            .layers
            .iter()
            .find(|l| l.id() == id)
            .cloned()
            .ok_or_else(|| Error::new(Code::NotFound, format!("no layer with id {id:?}")))?;
        match &mut layer {
            Layer::Title(_) => {
                return Err(Error::new(
                    Code::InvalidRequest,
                    format!("layer {id:?} is a title, which takes no effects; use add_text"),
                ))
            }
            Layer::Text(t) => t.opacity = 1.0,
            Layer::Vector(v) => v.opacity = 1.0,
            Layer::Scene(_) => {}
        }
        let s = layer.staging_mut().expect("not a title");
        s.effects.clear();
        if matches!(&s.follow, Some(crate::staging::Follow::Scene(p)) if p.turn.is_some()) {
            // Its effects are drawn on it before it is laid in the scene.
            s.follow = None;
        }
        s.keyframes.retain(|l| !matches!(l.property, Animated::Effect | Animated::Opacity));
        let rate = timeline::of(state)?.frame_rate;
        let span = crate::pose::span(&layer, rate)?;
        let first = span.map_or(0, |s| s.first);
        let count = span.and_then(|s| s.end).unwrap_or(timeline::frames(state)?).max(first + 1) - first;
        let leads = self.leads(conn, state)?;
        let scene = self.scene(
            conn,
            &State {
                background: None,
                layers: vec![layer.clone()],
                ..state.clone()
            },
            &leads,
            None,
        )?;
        let Canvas { width, height } = state.canvas;
        let white = Rgba {
            width,
            height,
            data: Arc::new(vec![255; width as usize * height as usize * 4]),
        };
        let (mut moments, mut pictures, mut places) = (Vec::new(), Vec::new(), Vec::new());
        let library = self.library(conn)?;
        for i in 0..count.min(5) {
            self.job.check()?;
            let frame = first + if count <= 5 { i } else { i * (count - 1) / 4 };
            let mut screens = self.screens(&scene, &library, &[frame], |_, _| true, false, &mut HashMap::new())?;
            self.show_films(&scene, &library, &mut screens, 0, &[false], true)?;
            // What shows of white behind it is what it lets through.
            let seats = super::Seats { layers: vec![Some(0)], scenes: Vec::new() };
            let on_black = self.composite(&scene, None, &[], &seats, Some(frame), &Default::default())?;
            let on_white = self.composite(&scene, Some((&white).into()), &[], &seats, Some(frame), &Default::default())?;
            let data = on_black.chunks_exact(3).zip(on_white.chunks_exact(3)).flat_map(|(b, w)| {
                let through = (0..3).map(|c| w[c].saturating_sub(b[c]) as u32).sum::<u32>() / 3;
                let a = 255 - through.min(255);
                let straight = |c: usize| if a == 0 { 0 } else { (b[c] as u32 * 255 / a).min(255) as u8 };
                [straight(0), straight(1), straight(2), a as u8]
            });
            pictures.push(Arc::new(Rgba {
                width,
                height,
                data: Arc::new(data.collect()),
            }));
            let drawn = &scene.layers[0].drawn;
            let pose = drawn.pose(frame)?.map_or(crate::svg::IDENTITY, |p| p.map());
            places.push(Place::layer(drawn.line_box(&layer), pose));
            moments.push(drawn.poser.as_ref().map(|p| p.seconds(frame)).transpose()?.map_or(0.0, |t| t.as_f64()));
        }
        Ok((moments, pictures, places))
    }

    /// The sheet with its words on it, as packed RGB8.
    pub(super) fn printed(&mut self, sheet: &strip::Sheet) -> Result<Vec<u8>> {
        let font = crate::captions::bundled(500)[0];
        let mut lines = Vec::new();
        for word in &sheet.words {
            let mut word = word.clone();
            // The words come from the file: a character the font lacks is shown as one it has.
            let lacks = text::missing_glyphs(font, &word.text)?;
            word.text = word.text.chars().map(|c| if lacks.contains(&c) || c.is_control() { '?' } else { c }).collect();
            let color = crate::state::parse_color(&word.color).unwrap_or([255; 3]);
            lines.push((text::layout(font, &word)?, color));
        }
        let paints = lines
            .iter()
            .map(|(line, c)| Paint {
                shapes: line.shapes.iter().collect(),
                color: [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0],
                even_odd: false,
                ..Default::default()
            })
            .collect();
        self.drawn(
            sheet.paper.width,
            sheet.paper.height,
            Some(&sheet.paper),
            &[],
            &[Group {
                paints,
                blur: 0.0,
                over: 0,
                looks: None,
                smear: Vec::new(),
                sheet: None,
                solid: None,
            }],
        )
    }
}

/// The refusal of a file that came with a project. Not every agent has
/// `effect_allow`: in the app it is the person who allows.
fn not_allowed(what: &str, more: &str) -> Error {
    Error::new(Code::EffectNotAllowed, format!("{what} was not made on this computer and has not been allowed on it yet. It may be someone else's, or the person's own from another computer. Ask them whether they trust where the project came from. If they do, they can allow it in the Tomada app, or you can call effect_allow if you have that tool.{more}"))
}

fn read_effect(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    // Twice the limit: line endings may shrink. The check itself counts exactly.
    if size > effects::MAX_SOURCE_BYTES as u64 * 2 {
        return Err(Error::new(
            Code::InvalidEffect,
            format!("{} is {size} bytes; an effect file is at most {}", path.display(), effects::MAX_SOURCE_BYTES),
        ));
    }
    std::fs::read_to_string(path).map_err(|e| Error::new(Code::Io, format!("reading {}: {e}", path.display())))
}

/// What `of` finds in the film and in each of its scenes.
fn everywhere(film: &State, of: fn(&State) -> Vec<(String, EffectUse)>) -> Result<Vec<(String, EffectUse)>> {
    let mut out = Vec::new();
    for (sequence, state) in crate::sequence::each(film)? {
        out.extend(of(&state).into_iter().map(|(name, u)| (name, EffectUse { sequence: sequence.clone(), ..u })));
    }
    Ok(out)
}

/// Every use of an effect file in a state, with the file's name.
fn uses_in(state: &State) -> Vec<(String, EffectUse)> {
    let clips = state.timeline.iter().flat_map(|tl| &tl.clips).filter(|c| c.stream == Stream::Video).map(|c| (Some(&c.id), None, &c.effects));
    let transitions = state.timeline.iter().flat_map(|tl| &tl.transitions).filter_map(|t| {
        let used = EffectUse {
            clip: None,
            layer: None,
            group: None,
            transition: Some(t.id.clone()),
            sequence: None,
            id: t.id.clone(),
            hash: t.hash.clone()?,
        };
        Some((t.transition.as_str().to_string(), used))
    });
    let layers = state.layers.iter().filter_map(|l| Some((None, Some(l.id()), &l.staging()?.effects)));
    let groups = state.layer_groups.iter().flat_map(|g| g.effects.iter().filter_map(|e| Some((e.effect.as_str().to_string(), EffectUse { clip: None, layer: None, transition: None, sequence: None, group: Some(g.group.clone()), id: e.id.clone(), hash: e.hash.clone()? }))));
    clips
        .chain(layers)
        .flat_map(|(clip, layer, effects)| {
            effects.iter().filter_map(move |e| {
                let used = EffectUse {
                    clip: clip.cloned(),
                    layer: layer.map(String::from),
                    group: None,
                    transition: None,
                    sequence: None,
                    id: e.id.clone(),
                    hash: e.hash.clone()?,
                };
                Some((e.effect.as_str().to_string(), used))
            })
        })
        .chain(transitions)
        .chain(groups)
        .collect()
}
