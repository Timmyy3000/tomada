//! A finished mix on its way out, kept where it can be read as often as it
//! takes to measure and limit it: a short one in memory, a long one in a
//! scratch file, so that an hour needs no more memory than a minute.

use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::contract::{Code, Error, Result};

/// Samples (stereo frames) worked on at once: about 22 seconds at 48 kHz.
pub const BLOCK: usize = 1 << 20;
/// The longest kept in memory: 32 MB.
const IN_MEMORY: usize = 4 * BLOCK;

/// Interleaved stereo floats.
pub struct Take {
    pub rate: u32,
    pub frames: usize,
    kept: Kept,
}

enum Kept {
    Memory(Vec<f32>),
    /// The file is removed when the take is let go.
    Scratch { file: File, path: PathBuf },
}

fn io(e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::StorageFull => Error::new(Code::NoSpace, "the disk is full: a long mix is kept in a scratch file of 8 bytes a sample while its loudness is worked out"),
        _ => Error::new(Code::Io, format!("keeping the mix while its loudness is worked out: {e}")),
    }
}

impl Take {
    #[cfg(test)]
    pub fn of(pcm: Vec<f32>, rate: u32) -> Take {
        Take { rate, frames: pcm.len() / 2, kept: Kept::Memory(pcm) }
    }

    /// Room for `frames`, to be [pushed](Take::push) in order. `scratch` is
    /// where the file goes when it is a long one, or when it `must` be.
    pub fn new(frames: usize, rate: u32, scratch: &Path, must: bool) -> Result<Take> {
        if frames <= IN_MEMORY && !must {
            return Ok(Take { rate, frames, kept: Kept::Memory(Vec::with_capacity(frames * 2)) });
        }
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(scratch).map_err(io)?;
        // Where a file without a name goes on until it is closed, nothing is left behind even by a crash.
        #[cfg(unix)]
        let _ = std::fs::remove_file(scratch);
        Ok(Take { rate, frames, kept: Kept::Scratch { file, path: scratch.to_path_buf() } })
    }

    pub fn push(&mut self, pcm: &[f32]) -> Result<()> {
        match &mut self.kept {
            Kept::Memory(all) => all.extend_from_slice(pcm),
            Kept::Scratch { file, .. } => file.write_all(&crate::audio::pcm_bytes(pcm)).map_err(io)?,
        }
        Ok(())
    }

    /// Samples `from .. to`.
    pub fn read(&self, from: usize, to: usize) -> Result<Cow<'_, [f32]>> {
        match &self.kept {
            Kept::Memory(all) => Ok(Cow::Borrowed(&all[from * 2..to * 2])),
            Kept::Scratch { file, .. } => {
                let mut bytes = vec![0; (to - from) * 8];
                let mut file = file;
                file.seek(SeekFrom::Start(from as u64 * 8)).map_err(io)?;
                file.read_exact(&mut bytes).map_err(io)?;
                Ok(Cow::Owned(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()))
            }
        }
    }

    /// All of it in order, a block at a time, each with its first sample.
    pub fn each(&self, mut to: impl FnMut(usize, &[f32]) -> Result<()>) -> Result<()> {
        for from in (0..self.frames).step_by(BLOCK) {
            to(from, &self.read(from, (from + BLOCK).min(self.frames))?)?;
        }
        Ok(())
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        let Kept::Scratch { path, .. } = &self.kept else { return };
        // An open file cannot be removed on every system: close it first.
        let path = path.clone();
        self.kept = Kept::Memory(Vec::new());
        let _ = std::fs::remove_file(path);
    }
}
// Starts the Windows check; not for merging.
