//! What the engine starts ends with it, however that ends: also when it is
//! stopped by force and can do nothing more itself. An FFmpeg that went on
//! would still begin a file that nobody waits for.
//!
//! On Windows the engine is in a job that ends with it, and all it starts is
//! in it too. Elsewhere a guard, which is the engine's own program started
//! with [`FLAG`], leads a group of processes that everything the engine starts
//! is put in. It holds one end of a pipe whose other end only the engine has.
//! That one closes when the engine ends, and the guard then ends the group.
//!
//! A program that uses the engine as a library, and never calls
//! [`end_with_me`], sees to this itself.

use std::path::PathBuf;
use std::process::Command;

/// The argument that makes the engine's program a guard.
pub const FLAG: &str = "--end-with-engine";

/// Have all that is started from now on end with this process, which is `program`.
pub fn end_with_me(program: Option<PathBuf>) {
    #[cfg(unix)]
    match program {
        Some(program) => drop(guard::PROGRAM.set(program)),
        None => tell(&"the engine's own program cannot be found"),
    }
    #[cfg(windows)]
    {
        let _ = program;
        if let Err(e) = job() {
            tell(&e);
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = program;
}

#[cfg(any(unix, windows))]
fn tell(why: &dyn std::fmt::Display) {
    eprintln!("[tomada] FFmpeg may go on for a moment when this engine is stopped by force: {why}");
}

/// To be called with every command before it is started.
pub(crate) fn with_engine(command: &mut Command) {
    #[cfg(unix)]
    if let Some(group) = guard::group() {
        std::os::unix::process::CommandExt::process_group(command, group);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// To be called last, when the engine ends by itself. The guard goes first
/// then, so that in a container nobody has to clear up after it.
pub fn end() {
    crate::ending::wait_for_all();
    #[cfg(unix)]
    guard::end();
}

/// The guard's whole work.
pub fn serve() {
    #[cfg(unix)]
    guard::serve();
}

#[cfg(unix)]
mod guard {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    pub static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

    static GUARD: Mutex<Option<Child>> = Mutex::new(None);

    /// The group of the guard, which is started when first needed, and again
    /// should it have ended. Without one, what is started is in the engine's group.
    pub fn group() -> Option<i32> {
        static TOLD: AtomicBool = AtomicBool::new(false);
        let program = PROGRAM.get()?;
        let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.as_mut().is_some_and(|g| matches!(g.try_wait(), Ok(None))) {
            // It has the engine's stderr: whoever waits for that to close, after the engine ended, waits for the group too.
            // Its stdin, which is never written to, stays open in here.
            let started = Command::new(program).arg(super::FLAG).stdin(Stdio::piped()).stdout(Stdio::null()).process_group(0).spawn();
            *guard = started
                .inspect_err(|e| {
                    if !TOLD.swap(true, Ordering::Relaxed) {
                        super::tell(e);
                    }
                })
                .ok();
        }
        guard.as_ref().map(|g| g.id() as i32)
    }

    pub fn end() {
        let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut g) = guard.take() {
            // Closes its stdin first.
            let _ = g.wait();
        }
        // Nothing is started any more: a thread that still wants to waits here until the process is gone.
        std::mem::forget(guard);
    }

    pub fn serve() {
        // What is meant to end the engine reaches the guard too, as when all of a service is stopped. It ends after the engine.
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
            // SAFETY: no handler is set, the signal is passed over.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        // SAFETY: about this process's own group, and only where it leads that: started in another way it ends nobody.
        unsafe {
            if libc::getpgrp() == libc::getpid() {
                libc::killpg(libc::getpid(), libc::SIGKILL);
            }
        }
    }
}

/// Put this process in a job that ends when its last handle closes. This is the only one, and closes with the process.
#[cfg(windows)]
fn job() -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the handle is one just made, and the limits a structure of the size given.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, std::mem::size_of_val(&limits) as u32);
        if set == 0 || AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
            let why = std::io::Error::last_os_error();
            CloseHandle(job);
            return Err(why);
        }
    }
    Ok(())
}
