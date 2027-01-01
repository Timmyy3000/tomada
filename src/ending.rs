//! Encoders that are not wanted any more end by themselves. The input is closed, and FFmpeg gets a moment to let go of
//! the graphics card, the file and the disk; only then is it stopped. One that is stopped at its work can upset the
//! card's driver. Nobody waits for this but who needs the same file, and whoever ends the engine.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long an encoder may take to end by itself.
const GENTLY: Duration = Duration::from_secs(2);

type After = Box<dyn FnOnce() + Send>;

/// The files of those that are ending, each with what is to be done afterwards.
static ENDING: Mutex<Vec<(PathBuf, Vec<After>)>> = Mutex::new(Vec::new());
static ENDED: Condvar = Condvar::new();

fn ending() -> MutexGuard<'static, Vec<(PathBuf, Vec<After>)>> {
    ENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ends `child`, which writes `file` and whose input is closed, aside.
pub(crate) fn gently(child: Arc<Mutex<Child>>, file: PathBuf) {
    let held = |child: &Arc<Mutex<Child>>| !matches!(child.lock().unwrap_or_else(|e| e.into_inner()).try_wait(), Ok(Some(_)) | Err(_));
    let stop = |child: &Arc<Mutex<Child>>| {
        let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    };
    if !held(&child) {
        return;
    }
    ending().push((file.clone(), Vec::new()));
    let (its, of) = (child.clone(), file.clone());
    let aside = crate::memory::thread(move || {
        let begun = Instant::now();
        while held(&its) && begun.elapsed() < GENTLY {
            std::thread::sleep(Duration::from_millis(10));
        }
        stop(&its);
        over(&of);
    });
    if aside.is_err() {
        stop(&child);
        over(&file);
    }
}

/// Its file is let go of: what was left for now is done, and who waits goes on.
fn over(file: &Path) {
    // It counts as ending until that is done. More can come meanwhile.
    loop {
        let after = {
            let mut all = ending();
            let Some(at) = all.iter().position(|(f, _)| f == file) else { return };
            if all[at].1.is_empty() {
                all.remove(at);
                ENDED.notify_all();
                return;
            }
            std::mem::take(&mut all[at].1)
        };
        after.into_iter().for_each(|f| f());
    }
}

/// Does `what` once no encoder holds `file` any more: now, or aside when its encoder has ended.
pub(crate) fn then(file: &Path, what: impl FnOnce() + Send + 'static) {
    let mut all = ending();
    if let Some((_, after)) = all.iter_mut().find(|(f, _)| f == file) {
        return after.push(Box::new(what));
    }
    drop(all);
    what();
}

/// Waits until no encoder holds `file`, for another that is to write it.
pub(crate) fn wait(file: &Path) {
    wait_while(|all| all.iter().any(|(f, _)| f == file));
}

/// Waits until all have ended, when the engine does.
pub(crate) fn wait_for_all() {
    wait_while(|all| !all.is_empty());
}

fn wait_while(some: impl Fn(&[(PathBuf, Vec<After>)]) -> bool) {
    drop(ENDED.wait_timeout_while(ending(), 2 * GENTLY, |all| some(all)));
}
