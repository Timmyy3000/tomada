//! Another project as a scene of a film: which file may be read, where its media lie from here, and which of them are
//! copied beside the film first.
//!
//! The project may be from anybody. A path it gives is judged as text, and a file that isn't allowed is not looked at.
//! What can be read only for now, such as a file somebody allowed by itself, is copied: a link to it would end with the
//! permission.

use std::collections::HashMap;

use super::*;
use crate::spelling::{self, Base};
use crate::store::brought::{self, Brought};

/// How a project from elsewhere gets in, for whoever was refused.
const WAYS: &str = "The person can bring it in with \"Scene from a project\" in the Tomada app. Or, if you can run commands and the person wants it, copy the project and its footage into the film's folder, media_import that footage, and give the copy as file";

/// Footage to be copied beside the film.
pub(super) struct Wanted {
    /// Which of the projects that are brought in together plays it.
    of: usize,
    what: FootageToCopy,
    /// Where it is, if it may be read.
    from: Option<PathBuf>,
}

/// What the system says of the file that `names` lead to from `folder`, when it is a plain file there and no link is on
/// the way. None is followed.
fn plainly_in(folder: &Path, names: &[String]) -> Option<std::fs::Metadata> {
    let mut at = folder.to_path_buf();
    let mut last = None;
    for name in names {
        at.push(name);
        last = Some(std::fs::symlink_metadata(&at).ok().filter(|m| !m.is_symlink())?);
    }
    last.filter(|m| m.is_file())
}

/// A folder that goes again while nothing is in it.
struct MadeFolder(PathBuf);

impl Drop for MadeFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

/// How much `wanted` comes to, each file once.
fn sum<'a>(wanted: impl IntoIterator<Item = &'a Wanted>) -> u64 {
    let mut seen = HashSet::new();
    wanted.into_iter().filter(|w| seen.insert(&w.what.hash)).fold(0, |sum, w| sum.saturating_add(w.what.bytes))
}

/// Refuse a project while footage of it is not allowed.
fn all_allowed(wanted: &[Wanted]) -> Result<()> {
    let not: Vec<&FootageToCopy> = wanted.iter().map(|w| &w.what).filter(|w| !w.allowed).collect();
    if not.is_empty() {
        return Ok(());
    }
    let some: Vec<String> = not.iter().take(5).map(|w| format!("{:?} at {:?}", w.name, w.path)).collect();
    let more = if not.len() > 5 { format!(" and {} more", not.len() - 5) } else { String::new() };
    Err(Error::new(Code::UnsafePath, format!("it plays {}{more}, outside the folders this engine may read. {WAYS}", some.join(", "))))
}

impl Workspace {
    /// `ops`, and each `set_sequence` with what its `file` is now. What is wrong with that, the store says. Footage that
    /// can be read only for now is copied beside the film, once it is known that the edit would be taken.
    pub(super) fn with_projects(&mut self, project: &str, branch: &str, expected: i64, mut ops: Vec<Op>) -> Result<(Vec<Op>, Copies)> {
        let mut wanted = Vec::new();
        for (i, op) in ops.iter_mut().enumerate() {
            let Op::SetSequence { file: Some(file), brought, .. } = op else { continue };
            let read = self.project_to_bring(project, file).and_then(|(read, more)| all_allowed(&more).map(|()| (read, more)));
            let (read, more) = read.map_err(|e| Error::new(e.code, format!("ops[{i}]: {file:?} can't be a scene of this film: {}. Nothing was committed", e.message)))?;
            *brought = Some(Arc::new(read));
            wanted.extend(more.into_iter().map(|w| Wanted { of: i, ..w }));
        }
        if wanted.is_empty() {
            return Ok((ops, Copies::default()));
        }
        store::rehearse(&mut self.open(project)?, branch, self.sequence.as_deref(), expected, &ops)?;
        let (copies, mut faults) = self.copy_beside(project, &wanted)?;
        if let Some((i, _, e)) = faults.drain(..).next() {
            return Err(Error::new(e.code, format!("ops[{i}]: {}. Nothing was committed", e.message)));
        }
        for op in &mut ops {
            let Op::SetSequence { brought: Some(brought), .. } = op else { continue };
            let brought = Arc::get_mut(brought).ok_or_else(|| Error::new(Code::Io, "the project that was read is still in use; send the edit again"))?;
            for (info, _) in &mut brought.media {
                if let Some(file) = copies.files().iter().find(|f| f.hash == info.hash) {
                    info.path = file.path.clone();
                }
            }
        }
        Ok((ops, copies))
    }

    /// What was copied for an edit that is made now belongs to the film.
    pub(super) fn keep_footage(&mut self, project: &str, copies: Copies) {
        // Without its stamp a file is only read whole once more.
        if let Some(conn) = (!copies.files().is_empty()).then(|| self.open(project).ok()).flatten() {
            for file in copies.files() {
                let _ = store::set_media_stamp(&conn, &file.hash, &file.stamp());
            }
        }
        copies.used();
    }

    /// The project `file`, with each media file where it is from here, and which of them have to be copied.
    fn project_to_bring(&mut self, project: &str, file: &str) -> Result<(Brought, Vec<Wanted>)> {
        // First: this reads again what is allowed.
        let film = self.root.existing(project, "toma")?;
        let path = self.root.readable(file, "toma").map_err(|e| {
            let another_place = e.code == Code::UnsafePath && Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("toma"));
            if another_place { Error::new(e.code, format!("{}. {WAYS}", e.message)) } else { e }
        })?;
        let (beside_film, own) = (film.parent().unwrap_or(&film), path.parent().unwrap_or(&path));
        let lasting = |root: &Root, real: &Path| root.lasts(real) || real.starts_with(beside_film);
        let here = lasting(&self.root, &path);
        // Its own folder, by its real path and by the one it was asked for.
        let own_names: Vec<spelling::Spelled> = [Some(own), Path::new(file).parent()].into_iter().flatten().filter_map(|p| spelling::read(&p.to_string_lossy()).ok()).filter(|p| p.base != Base::Here).collect();
        let mut brought = brought::read(&path, file)?;
        let known: HashSet<String> = store::media_infos(&self.open(project)?)?.into_iter().map(|m| m.hash).collect();
        let (mut folders, mut wanted, mut missing) = (HashMap::new(), Vec::new(), Vec::new());
        for (info, _) in &mut brought.media {
            // Of a file that the film knows, its own record stays.
            if known.contains(&info.hash) {
                continue;
            }
            // From the folder of the project: the folder it once counted from is not this engine's.
            if !here && !info.path.starts_with("./") {
                if let Ok(spelled) = spelling::read(&info.path).map_err(|_| ()).and_then(|s| if s.base == Base::Here && s.up == 0 { Ok(s) } else { Err(()) }) {
                    info.path = format!("./{}", spelled.parts.join("/"));
                }
            }
            self.place_from(Some(&path), info);
            let spelled = spelling::read(&info.path).ok().filter(|_| !info.path.starts_with("./"));
            let within = spelled.as_ref().and_then(|s| own_names.iter().find_map(|folder| s.inside(folder)));
            let found = self.media_file_in(info, &mut folders);
            let from = match found {
                Ok((real, meta)) if meta.len() == info.bytes => {
                    if lasting(&self.root, &real) {
                        info.path = from_beside(beside_film, &real).unwrap_or_else(|| self.root.short(&real));
                        continue;
                    }
                    // A link in the project's folder that leads out of it.
                    if within.is_some() && !real.starts_with(own) {
                        missing.push(info.name.clone());
                        continue;
                    }
                    Some(real)
                }
                // Gone, or another one by now.
                Ok(_) => {
                    missing.push(info.name.clone());
                    continue;
                }
                Err(_) if self.root.may_read(&info.path) => {
                    missing.push(info.name.clone());
                    continue;
                }
                Err(_) => None,
            };
            // Whoever allows the project lets the engine see whether what belongs to it is there.
            let there = from.is_some() || within.is_none_or(|names| plainly_in(own, names).is_some_and(|m| m.len() == info.bytes));
            // By the name the project gives, and by that of the file itself: a link can be called anything, and the copy
            // gets the type of the file.
            let footage = |file: &Path| file.extension().and_then(|e| e.to_str()).is_some_and(|e| media::EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
            let media = footage(Path::new(&info.path)) && from.as_deref().is_none_or(footage);
            // One in the first root is written from there.
            let whole = spelled.as_ref().and_then(|s| s.whole()).or_else(|| from.as_ref().map(|f| f.to_string_lossy().into_owned()));
            match (whole, spelled.as_ref()) {
                (Some(whole), Some(spelled)) if there && media => wanted.push(Wanted {
                    of: 0,
                    what: FootageToCopy { hash: info.hash.clone(), name: info.name.clone(), path: whole, bytes: info.bytes, elsewhere: within.is_none(), network: matches!(spelled.base, Base::Share(..)), allowed: from.is_some() },
                    from,
                }),
                _ => missing.push(info.name.clone()),
            }
        }
        brought.missing = missing;
        let not_allowed = brought.effects().filter(|(hash, _)| !self.effect_allowed(hash)).map(|(_, name)| name.to_string()).collect();
        brought.not_allowed = not_allowed;
        Ok((brought, wanted))
    }

    /// Copy `wanted` into `media` beside the film, each file once and held to its hash. A file that is there already is
    /// taken as it is. What is wrong with footage comes back with its project and name, and the others go on: no file
    /// stays that only projects with such a fault play.
    fn copy_beside(&mut self, project: &str, wanted: &[Wanted]) -> Result<(Copies, Vec<(usize, String, Error)>)> {
        let film = self.root.existing(project, "toma")?;
        let folder = film.parent().unwrap_or(&film).to_path_buf();
        let (mut copies, mut faults, mut taken) = (Copies::default(), Vec::new(), HashSet::new());
        // Each file with all that say where it is.
        let mut files: Vec<(&str, Vec<&Wanted>)> = Vec::new();
        for w in wanted {
            match files.iter_mut().find(|(hash, _)| *hash == w.what.hash) {
                Some((_, all)) => all.push(w),
                None => files.push((&w.what.hash, vec![w])),
            }
        }
        let dir = folder.join("media");
        let writing = |e: std::io::Error| Error::new(Code::Io, format!("writing {}: {e}", dir.display()));
        let mut made = None;
        if std::fs::symlink_metadata(&dir).is_err() {
            room_for(&folder, sum(wanted))?;
            std::fs::create_dir(&dir).map_err(writing)?;
            made = Some(MadeFolder(dir.clone()));
        }
        let real = self.root.folder_in(&folder, "media").ok_or_else(|| Error::new(Code::UnsafePath, format!("{} is no folder this engine may write to, and the footage is copied there", dir.display())))?;
        let beside = |hash: &str, file: PathBuf, new: bool, stamp: store::Stamp, root: &Root| Beside {
            film: film.clone(),
            hash: hash.to_string(),
            path: from_beside(&folder, &file).unwrap_or_else(|| root.short(&file)),
            file,
            made: new,
            size: stamp.size,
            modified_ns: stamp.modified_ns,
            sample: stamp.sample,
            folder: made.as_ref().map(|m| m.0.clone()),
        };
        // First what is there already: that needs no room.
        let mut todo = Vec::new();
        for (hash, all) in files {
            self.job.check()?;
            let extension = |name: &str| Path::new(name).extension().map(|e| e.to_ascii_lowercase());
            let at = all[0].from.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
            // The project can call it anything: its type stays what it is.
            let name = if extension(&all[0].what.name) == extension(&at) { all[0].what.name.as_str() } else { &at };
            let (name, bytes) = (name.to_string(), all[0].what.bytes);
            loop {
                let file = real.join(package_name(&name, &mut taken));
                let Ok(meta) = std::fs::symlink_metadata(&file) else {
                    todo.push((hash, all, file));
                    break;
                };
                if meta.is_file() && meta.len() == bytes && self.hash_of(&file)? == hash {
                    let stamp = Self::stamp_of(&file)?;
                    copies.add(beside(hash, file, false, stamp, &self.root));
                    break;
                }
            }
        }
        let total = todo.iter().map(|(_, all, _)| all[0].what.bytes).fold(0, u64::saturating_add);
        room_for(&real, total)?;
        let (mut done, mut out) = (0, HashSet::new());
        for (hash, all, file) in todo {
            if all.iter().all(|w| out.contains(&w.of)) {
                continue;
            }
            let extension = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let mut fault = None;
            for w in &all {
                let Some(from) = &w.from else { return Err(Error::new(Code::UnsafePath, format!("{:?} may not be read", w.what.path))) };
                let pending = self.root.begin(&file.to_string_lossy(), &extension, false, &[])?;
                let copied = self.copy_file(from, pending.tmp(), done, total.max(1), w.what.bytes)?.and_then(|found| {
                    let same = found == hash;
                    same.then_some(()).ok_or_else(|| Error::new(Code::NotFound, format!("the file at {:?} is not the one the project plays: its sha256 is {found}, and media {:?} (sha256 {hash}) is needed", w.what.path, w.what.name)))
                });
                match copied {
                    Ok(()) => {
                        // Counted in before it has its name, so that it goes whatever comes next.
                        copies.add(beside(hash, file.clone(), true, Self::stamp_of(pending.tmp())?, &self.root));
                        pending.commit(&[])?;
                        fault = None;
                        break;
                    }
                    Err(e) => fault = fault.or(Some(e)),
                }
            }
            if let Some(e) = fault {
                for w in &all {
                    if out.insert(w.of) {
                        faults.push((w.of, w.what.name.clone(), e.clone()));
                    }
                }
            }
            done += all[0].what.bytes;
        }
        self.job.check()?;
        copies.give_up(|f| wanted.iter().filter(|w| w.what.hash == f.hash).all(|w| out.contains(&w.of)));
        Ok((copies, faults))
    }

    fn stamp_of(file: &Path) -> Result<store::Stamp> {
        let (size, modified) = Self::size_and_time(file)?;
        let sample = media::sampled_fingerprint(file, size).map_err(|e| Error::new(Code::Io, format!("reading {}: {e}", file.display())))?;
        Ok(store::Stamp { size, modified_ns: nanos(modified), sample })
    }

    /// What the scene of `file` needs of footage, when the project can be one and all of it may be read.
    fn footage_of(&mut self, project: &str, file: &str) -> Result<(Brought, Vec<Wanted>)> {
        let (brought, wanted) = self.project_to_bring(project, file)?;
        all_allowed(&wanted)?;
        let conn = self.open(project)?;
        match brought::why_not(&conn, &store::replay(&conn, None)?.1, &brought)? {
            Some(why) => Err(Error::new(Code::InvalidOp, why)),
            None => Ok((brought, wanted)),
        }
    }

    /// Copy the footage that the projects `files` play beside the film and link it there, as an import does: no revision
    /// is made. Then [`Op::SetSequence`] with each of them finds it. A project that something is wrong with is left out.
    /// What no revision uses goes again with [`Workspace::footage_take_back`], the next call of this, or this workspace.
    pub fn footage_copy(&mut self, project: &str, files: &[String]) -> Result<FootageCopied> {
        if files.is_empty() {
            return Err(Error::new(Code::InvalidRequest, "give files: the projects whose footage is to be copied"));
        }
        // A fault of the film is none of theirs.
        drop(self.open_same(project)?);
        if let Some(before) = self.copied_last.take() {
            before.settle()?;
        }
        let (mut wanted, mut media, mut out) = (Vec::new(), HashMap::new(), FootageCopied::default());
        for (i, file) in files.iter().enumerate() {
            self.job.check()?;
            match self.footage_of(project, file) {
                Ok((brought, more)) => {
                    media.extend(brought.media.into_iter().map(|(info, index)| (info.hash.clone(), (info, index))));
                    wanted.extend(more.into_iter().map(|w| Wanted { of: i, ..w }));
                }
                Err(e) => out.left.push(ProjectLeft { file: file.clone(), name: None, why: e.message }),
            }
        }
        if wanted.is_empty() {
            return Ok(out);
        }
        let (copies, faults) = self.copy_beside(project, &wanted)?;
        out.left.extend(faults.into_iter().map(|(i, name, e)| ProjectLeft { file: files[i].clone(), name: Some(name), why: e.message }));
        let mut linked: Vec<(MediaInfo, String)> = Vec::new();
        for file in copies.files() {
            let (mut info, index) = media.remove(&file.hash).expect("it was read with its project");
            info.path = file.path.clone();
            linked.push((info, index));
        }
        linked.sort_by(|a, b| (&a.0.name, &a.0.hash).cmp(&(&b.0.name, &b.0.hash)));
        let mut conn = self.open_same(project)?;
        store::link_media(&mut conn, &linked)?;
        for file in copies.files() {
            let _ = store::set_media_stamp(&conn, &file.hash, &file.stamp());
        }
        self.copied_last = Some(copies);
        self.job.progress_done();
        for (mut info, _) in linked {
            self.place(&conn, &mut info);
            out.bytes += info.bytes;
            out.copied.push(CopiedFile { hash: info.hash, name: info.name, path: info.path, bytes: info.bytes });
        }
        Ok(out)
    }

    /// Take back what [`Workspace::footage_copy`] copied last, in this process, but for what a revision uses by now.
    pub fn footage_take_back(&mut self, project: &str) -> Result<FootageCopied> {
        let film = self.root.existing(project, "toma")?;
        let last = self.copied_last.take_if(|copies| copies.files().iter().all(|f| f.film == film));
        Ok(FootageCopied { taken_back: last.map_or(Ok(Vec::new()), Copies::settle)?, ..Default::default() })
    }

    /// Whether the project `file` can be a scene of this film, and what is in it, for an app that asks before it is
    /// brought in. Nothing is written.
    pub fn project_fits(&mut self, project: &str, file: &str) -> Result<ProjectFits> {
        let (brought, wanted) = self.project_to_bring(project, file)?;
        let conn = self.open(project)?;
        let film = store::replay(&conn, None)?.1;
        let room = self.root.existing(project, "toma")?.parent().and_then(room_in);
        let need = sum(&wanted);
        let full = || room.filter(|room| *room < need).map(|room| format!("its footage takes {} beside the film, and {} are free there", megabytes(need), megabytes(room)));
        let why = brought::why_not(&conn, &film, &brought)?.or_else(full);
        let (state, tl) = (&brought.state, brought.state.timeline.as_ref());
        let clips = |stream| tl.map_or(0, |tl| tl.clips.iter().filter(|c| c.stream == stream).count());
        Ok(ProjectFits {
            name: state.name.clone(),
            width: state.canvas.width,
            height: state.canvas.height,
            frame_rate: tl.map(|tl| tl.frame_rate),
            audio_rate: tl.map(|tl| tl.audio_rate),
            duration: tl.map(|_| timeline::duration(state)).transpose()?,
            target_duration: tl.and_then(|tl| tl.target_duration),
            layers: state.layers.len(),
            clips: clips(Stream::Video),
            sounds: clips(Stream::Audio),
            master_gain_db: tl.map(|tl| tl.master_gain_db).filter(|g| *g != 0.0),
            files: brought.media.len(),
            bytes: brought.bytes(),
            missing: brought.missing.clone(),
            effects_not_allowed: brought.not_allowed.clone(),
            why,
            copies: wanted.into_iter().map(|w| w.what).collect(),
            room,
        })
    }
}
