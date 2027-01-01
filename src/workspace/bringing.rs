//! Another project as a scene of a film: which file may be read, and where its media lie from here.

use std::collections::HashMap;

use super::*;
use crate::store::brought::{self, Brought};

impl Workspace {
    /// `ops`, and each `set_sequence` with what its `file` is now. What is wrong with that, the store says.
    pub(super) fn with_projects(&mut self, project: &str, mut ops: Vec<Op>) -> Result<Vec<Op>> {
        for (i, op) in ops.iter_mut().enumerate() {
            let Op::SetSequence { file: Some(file), brought, .. } = op else { continue };
            let read = self.project_to_bring(project, file).map_err(|e| Error::new(e.code, format!("ops[{i}]: {file:?} can't be a scene of this film: {}. Nothing was committed", e.message)))?;
            *brought = Some(Arc::new(read));
        }
        Ok(ops)
    }

    fn project_to_bring(&mut self, project: &str, file: &str) -> Result<Brought> {
        let path = self.root.readable(file, "toma")?;
        let film = self.root.existing(project, "toma")?;
        let mut brought = brought::read(&path, file)?;
        let known: std::collections::HashSet<String> = store::media_infos(&self.open(project)?)?.into_iter().map(|m| m.hash).collect();
        let mut folders = HashMap::new();
        for (info, _) in &mut brought.media {
            // Of a file that the film knows, its own record stays.
            if known.contains(&info.hash) {
                continue;
            }
            self.place_from(Some(&path), info);
            match self.media_file_in(info, &mut folders) {
                Ok((real, meta)) if meta.len() == info.bytes => {
                    let beside = film.parent().and_then(|folder| from_beside(folder, &real));
                    info.path = beside.unwrap_or_else(|| self.root.short(&real));
                }
                _ => brought.missing.push(info.name.clone()),
            }
        }
        let not_allowed = brought.effects().filter(|(hash, _)| !self.effect_allowed(hash)).map(|(_, name)| name.to_string()).collect();
        brought.not_allowed = not_allowed;
        Ok(brought)
    }

    /// Whether the project `file` can be a scene of this film, and what is in it, for an app that asks before it is
    /// brought in. Nothing is written.
    pub fn project_fits(&mut self, project: &str, file: &str) -> Result<ProjectFits> {
        let brought = self.project_to_bring(project, file)?;
        let conn = self.open(project)?;
        let film = store::replay(&conn, None)?.1;
        let why = brought::why_not(&conn, &film, &brought)?;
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
        })
    }
}
