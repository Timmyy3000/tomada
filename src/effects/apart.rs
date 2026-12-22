//! Reading WGSL nobody has looked at. A few words can make the parser ask for
//! more memory than there is, or nest deeper than the stack goes, and either
//! ends the process. So a text is read first by a helper process that has a
//! limit on both and on its time; only what it got through is read here.
//!
//! The helper is this engine's own program, which [`serve_checks`] makes of it
//! when it is started with [`FLAG`]. A program that uses the engine as a
//! library, and never calls [`check_with`], reads every text itself.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::file::wrong;
use super::{File, MAX_SOURCE_BYTES};
use crate::contract::{Code, Error, Result};

/// The argument that makes the engine's program a helper.
pub const FLAG: &str = "--check-effect";
/// Bytes the helper may hold.
pub const MEMORY: usize = 256 << 20;
const TIME: Duration = Duration::from_secs(10);
/// Half of the smallest stack a thread that reads effect files has.
const STACK: usize = 512 << 10;

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Read effect files with this program first.
pub fn check_with(program: PathBuf) {
    let _ = PROGRAM.set(program);
}

/// The helper's whole work: read one effect file from stdin and check it.
/// What is wrong with it is told by the process that asked, which reads it
/// again once this one ended well.
pub fn serve_checks() {
    let mut source = String::new();
    let most = MAX_SOURCE_BYTES as u64 * 2;
    if std::io::stdin().take(most).read_to_string(&mut source).is_err() {
        return;
    }
    let check = move || drop(File::parse_here(&source));
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(check).expect("a thread to read on");
    if thread.join().is_err() {
        std::process::exit(1);
    }
}

/// Have the helper read a text, unless it has before.
pub(super) fn try_out(source: &str, hash: &str) -> Result<()> {
    static FINE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let Some(program) = PROGRAM.get() else { return Ok(()) };
    let fine = || FINE.lock().unwrap_or_else(|e| e.into_inner());
    if fine().as_ref().is_some_and(|f| f.contains(hash)) {
        return Ok(());
    }
    let failed = |e: std::io::Error| Error::new(Code::Io, format!("starting a process to check an effect file: {e}"));
    let mut command = Command::new(program);
    command.arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut helper = command.spawn().map_err(failed)?;
    // It may end before it has read all; how it ended says more.
    let _ = helper.stdin.take().map(|mut to| to.write_all(source.as_bytes()));
    let start = Instant::now();
    let ended = loop {
        match helper.try_wait().map_err(failed)? {
            Some(status) => break status.success(),
            None if start.elapsed() > TIME => {
                let _ = helper.kill();
                let _ = helper.wait();
                break false;
            }
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    if !ended {
        return Err(wrong(format!(
            "the code takes more than {} MB or {} s to check, or is nested too deep. Look for very large arrays, constants made of many copies of each other, and long chains of brackets",
            MEMORY >> 20,
            TIME.as_secs()
        )));
    }
    fine().get_or_insert_default().insert(hash.to_string());
    Ok(())
}
