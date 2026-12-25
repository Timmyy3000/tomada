//! Reading WGSL nobody has looked at. A few words can make the parser ask for
//! more memory than there is, or nest deeper than the stack goes, and either
//! ends the process. So a text is read first by a helper process that has a
//! limit on both and on its time; only what it got through is read here.
//!
//! The helper is this engine's own program, which [`serve_checks`] makes of it
//! when it is started with [`FLAG`]. A program that uses the engine as a
//! library, and never calls [`check_with`], reads every text itself.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use super::file::wrong;
use super::{File, MAX_SOURCE_BYTES};
use crate::contract::{Code, Error, Result};

/// The argument that makes the engine's program a helper.
pub const FLAG: &str = "--check-effect";
/// Bytes the helper may hold.
pub const MEMORY: usize = 256 << 20;
/// The most time it takes; it ends by itself then, also when nobody is left to end it.
const TIME: Duration = Duration::from_secs(10);
/// What the engine waits for a helper that does not: a process is slow to
/// start on a busy computer.
const PATIENCE: Duration = Duration::from_secs(12);
/// How the helper ends when it needed more memory than [`MEMORY`], and more
/// time than it has.
pub const TOO_MUCH: i32 = 3;
const TOO_LONG: i32 = 4;
/// Half of the smallest stack a thread that reads effect files has.
const STACK: usize = 512 << 10;

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Helpers share this; one that is to be alone has it for itself.
static ALONE: RwLock<()> = RwLock::new(());
/// Helpers that run now, and all there ever were.
static RUNNING: AtomicU32 = AtomicU32::new(0);
static STARTED: AtomicU32 = AtomicU32::new(0);

/// Read effect files with this program first.
pub fn check_with(program: PathBuf) {
    let _ = PROGRAM.set(program);
}

/// The helper's whole work: read one effect file from stdin and check it.
/// What is wrong with it is told by the process that asked, which reads it
/// again once this one ended well.
pub fn serve_checks() {
    let timer = || {
        std::thread::sleep(TIME);
        std::process::exit(TOO_LONG);
    };
    std::thread::Builder::new().spawn(timer).expect("a thread to keep time on");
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

/// Have the helper read a text, unless it has before, whatever came of it. A
/// helper that could not be started says nothing of the text, and neither does
/// one that ran out of time beside others: it gets another try alone.
pub(super) fn try_out(source: &str, hash: &str) -> Result<()> {
    static READ: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);
    let Some(program) = PROGRAM.get() else { return Ok(()) };
    let read = || READ.lock().unwrap_or_else(|e| e.into_inner());
    let before = read().as_ref().and_then(|r| r.get(hash).cloned());
    let refused = match before {
        Some(refused) => refused,
        None => {
            let refused = fair(|| ask(program, source)).map_err(|e| Error::new(Code::Io, format!("starting a process to check an effect file: {e}")))?;
            read().get_or_insert_default().insert(hash.to_string(), refused.clone());
            refused
        }
    };
    refused.map_or(Ok(()), |why| Err(wrong(why)))
}

/// What a check says, with the processor to itself if it ran out of time without it.
fn fair(check: impl Fn() -> std::io::Result<Option<String>>) -> std::io::Result<Option<String>> {
    let (said, crowded) = {
        let _shared = ALONE.read().unwrap_or_else(|e| e.into_inner());
        let beside = RUNNING.fetch_add(1, Ordering::SeqCst) > 0;
        let mine = STARTED.fetch_add(1, Ordering::SeqCst) + 1;
        let said = check();
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        (said?, beside || STARTED.load(Ordering::SeqCst) != mine)
    };
    if !crowded || said != Some(why(Some(TOO_LONG))) {
        return Ok(said);
    }
    let _alone = ALONE.write().unwrap_or_else(|e| e.into_inner());
    check()
}

/// Start a helper on a text. `Some`: why it did not get through it.
fn ask(program: &Path, source: &str) -> std::io::Result<Option<String>> {
    let start = Instant::now();
    let mut command = Command::new(program);
    command.arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    crate::together::with_engine(&mut command);
    let mut helper = command.spawn()?;
    // On a thread of its own: a helper that does not read would hold it up. It
    // may also end before it has read all; how it ended says more.
    if let Some(mut to) = helper.stdin.take() {
        let source = source.to_string();
        let write = move || drop(to.write_all(source.as_bytes()));
        if let Err(e) = std::thread::Builder::new().spawn(write) {
            let _ = helper.kill();
            let _ = helper.wait();
            return Err(e);
        }
    }
    loop {
        match helper.try_wait()? {
            Some(status) if status.success() => return Ok(None),
            Some(status) => return Ok(Some(why(status.code()))),
            None if start.elapsed() > PATIENCE => {
                let _ = helper.kill();
                let _ = helper.wait();
                return Ok(Some(why(Some(TOO_LONG))));
            }
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

/// What the way a helper ended says of the text it read.
fn why(code: Option<i32>) -> String {
    match code {
        Some(TOO_MUCH) => format!(
            "the code takes more than {} MB to check. Look for very large arrays, and constants made of many copies of each other",
            MEMORY >> 20
        ),
        Some(TOO_LONG) => format!(
            "the code takes more than {} s to check. Make it shorter, and look for constants worked out from very many others",
            TIME.as_secs()
        ),
        _ => "the code ended the process that checks it, most likely because it is nested too deep. Look for long chains of brackets, or of operators in one expression".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_end_of_a_helper_has_its_own_words() {
        let [much, long, deep, killed] = [Some(TOO_MUCH), Some(TOO_LONG), Some(1), None].map(why);
        assert!(much.contains("256 MB") && long.contains("10 s") && deep.contains("nested too deep"));
        assert!(killed == deep && !much.contains("nested") && !long.contains("MB"));
    }

    /// The counters are this process's own, so both cases are in one test.
    #[test]
    fn a_check_that_ran_out_of_time_beside_another_is_tried_again_alone() {
        use std::sync::Barrier;
        let late = || Ok(Some(why(Some(TOO_LONG))));
        // By itself it had all the time there is.
        let tries = AtomicU32::new(0);
        let said = fair(|| {
            tries.fetch_add(1, Ordering::SeqCst);
            late()
        });
        assert_eq!((said.unwrap(), tries.load(Ordering::SeqCst)), (Some(why(Some(TOO_LONG))), 1));
        // Beside another: the second try finds nobody there, and what it says counts.
        let (both, tries) = (Barrier::new(2), AtomicU32::new(0));
        let slow = || {
            fair(|| {
                if tries.fetch_add(1, Ordering::SeqCst) < 2 {
                    both.wait();
                    return late();
                }
                assert_eq!(RUNNING.load(Ordering::SeqCst), 0);
                Ok(None)
            })
            .unwrap()
        };
        std::thread::scope(|scope| {
            let [one, two] = [scope.spawn(slow), scope.spawn(slow)];
            assert_eq!((one.join().unwrap(), two.join().unwrap()), (None, None));
        });
        assert_eq!(tries.load(Ordering::SeqCst), 4);
        // What is wrong with the text itself is no matter of time.
        let tries = AtomicU32::new(0);
        let deep = fair(|| {
            STARTED.fetch_add(1, Ordering::SeqCst);
            tries.fetch_add(1, Ordering::SeqCst);
            Ok(Some(why(None)))
        });
        assert_eq!((deep.unwrap(), tries.load(Ordering::SeqCst)), (Some(why(None)), 1));
    }
}
