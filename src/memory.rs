//! How much memory is free on this computer, and what happens when none is left.
//!
//! A program in Rust ends when it is refused memory, and whoever called it
//! learns nothing. So the server keeps some aside. When it is refused, that is
//! given back and the call that runs is told, at its next frame, to stop with an
//! error: the engine lives on. Only when that is not enough does it end, with
//! an answer to the call that ran and a last line on standard error.
//!
//! Where the system promises more memory than it has, as Linux does, nobody is
//! refused: the system ends a program of its choice, and none of this is asked.
//! What the graphics driver and SQLite ask for they ask the system themselves.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::contract::{Code, Error};

/// Kept aside: a few frames of 4K and what else a call needs to end well.
/// It is never written to, so it takes room in the system's books alone.
const ASIDE: Layout = match Layout::from_size_align(64 << 20, 16) {
    Ok(layout) => layout,
    Err(_) => panic!("a size and an alignment that go together"),
};
/// The exit code of an engine that ended because it was refused memory.
pub const REFUSED: i32 = 86;
/// With less than this free, memory is the likely reason that a program ended.
const LITTLE: u64 = 512 << 20;

static KEPT: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the program looks after this at all: the server does.
static MINDED: AtomicBool = AtomicBool::new(false);
/// How often what is kept aside was needed.
static SHORT: AtomicU32 = AtomicU32::new(0);
/// The answer to the call that runs, should the program have to end.
static ANSWER: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// Set while a message is written, which nothing may be written into.
static SENDING: AtomicBool = AtomicBool::new(false);
static ENDING: AtomicBool = AtomicBool::new(false);

/// Keep memory aside from now on, in a program whose allocator calls [`again`].
pub fn mind() {
    MINDED.store(true, Ordering::SeqCst);
    keep();
}

fn keep() {
    if MINDED.load(Ordering::SeqCst) && KEPT.load(Ordering::SeqCst).is_null() {
        // SAFETY: the size is not zero. Without room for it there is none aside.
        let new = unsafe { System.alloc(ASIDE) };
        if KEPT.compare_exchange(std::ptr::null_mut(), new, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            // SAFETY: just made, and nobody has it.
            unsafe { System.dealloc(new, ASIDE) }
        }
    }
}

/// A call begins, answered with the line `answer` if the program has to end in it.
pub(crate) fn begin(answer: impl FnOnce() -> Vec<u8>) {
    if MINDED.load(Ordering::SeqCst) {
        keep();
        *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer());
    }
}

/// The call is about to be answered.
pub(crate) fn end() {
    ANSWER.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// Write a message whole: a last answer waits for it.
pub(crate) fn sending<T>(write: impl FnOnce() -> T) -> T {
    SENDING.store(true, Ordering::SeqCst);
    let done = write();
    SENDING.store(false, Ordering::SeqCst);
    done
}

/// How often memory was refused and what was aside had to help.
pub(crate) fn shortages() -> u32 {
    SHORT.load(Ordering::Relaxed)
}

/// The allocator was refused `bytes`. Asks `ask` again once there may be room,
/// and ends the program when there is none. Nothing here takes memory.
#[cold]
pub fn again(bytes: usize, ask: impl Fn() -> *mut u8) -> *mut u8 {
    // More than any part of the engine needs at once: whoever asks for it is to hear no.
    if !MINDED.load(Ordering::SeqCst) || bytes > 2 << 30 {
        return std::ptr::null_mut();
    }
    let kept = KEPT.swap(std::ptr::null_mut(), Ordering::SeqCst);
    if !kept.is_null() {
        SHORT.fetch_add(1, Ordering::SeqCst);
        // SAFETY: made by `keep` with this layout, and taken out by nobody else.
        unsafe { System.dealloc(kept, ASIDE) };
    }
    // Another thread may have given it back just now, and FFmpeg may be about to end.
    for wait in [0, 10, 30, 60, 100, 200] {
        std::thread::sleep(Duration::from_millis(wait));
        let there = ask();
        if !there.is_null() {
            return there;
        }
    }
    last_words()
}

/// End the program, with an answer to the call that runs.
fn last_words() -> ! {
    if ENDING.swap(true, Ordering::SeqCst) {
        // Another thread is at it.
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    for _ in 0..20 {
        if !SENDING.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if !SENDING.load(Ordering::SeqCst) {
        if let Some(answer) = ANSWER.try_lock().ok().as_deref().and_then(Option::as_deref) {
            straight(false, answer);
        }
    }
    straight(true, b"[tomada] the computer ran out of memory, and the engine had to end. Close other programs and start it again\n");
    leave(REFUSED)
}

/// Write to standard output or error past Rust's own, which may be locked and may take memory.
fn straight(error: bool, bytes: &[u8]) {
    #[cfg(unix)]
    let mut to = {
        use std::os::fd::FromRawFd;
        // SAFETY: both are open for as long as the program runs, and are not closed here.
        std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(if error { 2 } else { 1 }) })
    };
    #[cfg(windows)]
    let mut to = {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        let handle = if error { std::io::stderr().as_raw_handle() } else { std::io::stdout().as_raw_handle() };
        if handle.is_null() {
            return;
        }
        // SAFETY: as above.
        std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(handle) })
    };
    let _ = to.write_all(bytes);
}

fn leave(code: i32) -> ! {
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: it is this process. No code of a driver runs on the way out, which might need memory.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::abort()
    }
}

/// The error a person reads. `more`: what is known besides, as a sentence.
pub fn error(more: &str) -> Error {
    let space = if more.is_empty() { "" } else { " " };
    Error::new(Code::OutOfMemory, format!("The computer ran out of memory, so this was stopped before it was done.{space}{more} Close other programs, or render a shorter part at a time, then try again."))
}

/// What models take while they work on the processor, in bytes, and how much
/// of that has to be free at once: the rest a computer makes room for by
/// putting out what it does not use, without coming to a stand.
pub(crate) struct Need {
    pub takes: u64,
    pub at_once: u64,
    /// What for, as in "too little memory free to …".
    pub to: &'static str,
    /// The tool to call again.
    pub tool: &'static str,
}

/// Refuse before models are loaded into a memory they do not fit in. Past
/// what there is a program may get no error it could tell of: it is ended.
pub(crate) fn room(need: &Need, free: Option<Free>) -> Result<(), Error> {
    let Some(free) = free.filter(|f| f.quick < need.at_once || f.at_all < need.takes) else { return Ok(()) };
    let gb = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
    let have = if free.quick < need.at_once { free.quick } else { free.at_all };
    Err(Error::new(
        Code::OutOfMemory,
        format!(
            "there is too little memory free to {}: it takes about {}, and of the {} in this computer {} are free. Nothing was loaded and nothing is lost. Close other programs, a browser first, and call {} again",
            need.to,
            gb(need.takes),
            gb(free.total),
            gb(have),
            need.tool
        ),
    ))
}

/// [`room`], asked again for about two seconds before it refuses on a Mac:
/// what is free there jumps while the system makes room, and says too little
/// for a moment. Elsewhere the first answer holds.
pub(crate) fn wait_for_room(need: &Need) -> Result<(), Error> {
    let waits: &[u64] = if cfg!(target_os = "macos") { &[200, 300, 500, 500, 500] } else { &[] };
    asked_again(need, waits, free, |ms| std::thread::sleep(Duration::from_millis(ms)))
}

fn asked_again(need: &Need, waits: &[u64], mut free: impl FnMut() -> Option<Free>, mut wait: impl FnMut(u64)) -> Result<(), Error> {
    let mut said = room(need, free());
    for ms in waits {
        if said.is_ok() {
            break;
        }
        wait(*ms);
        said = room(need, free());
    }
    said
}

/// Whether ONNX Runtime or the C++ library says that there was no memory left.
pub(crate) fn told(said: &str) -> bool {
    ["Failed to allocate memory", "bad allocation", "bad_alloc"].iter().any(|s| said.contains(s))
}

/// Whether the system refused something for want of memory.
pub(crate) fn refused(e: &std::io::Error) -> bool {
    // Windows: not enough memory, not enough storage, no system resources, the paging file is too small.
    let codes: &[i32] = if cfg!(windows) { &[8, 14, 1450, 1455] } else { &[12] };
    e.kind() == std::io::ErrorKind::OutOfMemory || e.raw_os_error().is_some_and(|code| codes.contains(&code))
}

/// A thread, or the error that says why there is none: `std::thread::spawn` panics.
pub(crate) fn thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> crate::Result<std::thread::JoinHandle<T>> {
    std::thread::Builder::new().spawn(work).map_err(|e| if refused(&e) { error("") } else { Error::new(Code::Io, format!("starting a thread: {e}")) })
}

/// What to say of a program that ended by itself when little memory is free.
pub(crate) fn hint() -> String {
    match free() {
        Some(Free { at_all, .. }) if at_all < LITTLE => format!(". Only {} MB of the computer's memory is free, which is the likely reason: close other programs and try again", at_all >> 20),
        _ => String::new(),
    }
}

/// How much memory there is, in bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Free {
    /// To be had without putting anything out to disk.
    pub(crate) quick: u64,
    /// To be had at all: more than this fails, or ends the program.
    pub(crate) at_all: u64,
    pub(crate) total: u64,
}

#[cfg(target_os = "linux")]
pub(crate) fn free() -> Option<Free> {
    let said = std::fs::read_to_string("/proc/meminfo").ok()?;
    let of = |name: &str| -> Option<u64> {
        let line = said.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        Some(line.trim().trim_end_matches("kB").trim().parse::<u64>().ok()? << 10)
    };
    let quick = of("MemAvailable")?;
    Some(Free { quick, at_all: quick + of("SwapFree").unwrap_or(0), total: of("MemTotal")? })
}

#[cfg(windows)]
pub(crate) fn free() -> Option<Free> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain numbers, for which zero is a value.
    let mut said: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    said.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: it is as long as it says.
    let done = unsafe { GlobalMemoryStatusEx(&mut said) } != 0;
    // Windows gives a program no more than it has room for in memory and its page file together.
    done.then_some(Free { quick: said.ullAvailPhys, at_all: said.ullAvailPageFile, total: said.ullTotalPhys })
}

#[cfg(target_os = "macos")]
pub(crate) fn free() -> Option<Free> {
    let mut total = 0u64;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: the name ends in a zero, and `total` is as long as `size` says.
    let known = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut total as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
    // SAFETY: plain numbers, for which zero is a value.
    let mut said: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    #[allow(deprecated)]
    // SAFETY: `said` has room for `count` numbers.
    let done = unsafe { libc::host_statistics64(libc::mach_host_self(), libc::HOST_VM_INFO64, (&mut said as *mut libc::vm_statistics64).cast(), &mut count) } == libc::KERN_SUCCESS;
    // SAFETY: asks for a number.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
    // What nobody has, and what is only kept because nobody wanted the room: the speculative pages are among the free.
    let quick = (said.free_count as u64 + said.inactive_count as u64 + said.purgeable_count as u64) * page;
    // It packs and swaps what does not fit, as long as the disk has room.
    (known && done).then_some(Free { quick: quick.min(total), at_all: total, total })
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub(crate) fn free() -> Option<Free> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_free_is_less_than_there_is() {
        let free = free();
        if cfg!(any(target_os = "linux", windows, target_os = "macos")) {
            let free = free.unwrap();
            assert!(free.quick > 1 << 20 && free.quick <= free.total && free.total > 1 << 29, "{free:?}");
        }
    }

    #[test]
    fn too_little_memory_is_said_before_anything_is_loaded() {
        let gb = |n: f64| (n * 1e9) as u64;
        let need = Need { takes: gb(1.7), at_once: gb(1.1), to: "listen to speech", tool: "transcribe" };
        let of = |quick: f64, at_all: f64| room(&need, Some(Free { quick: gb(quick), at_all: gb(at_all), total: gb(8.0) }));
        assert!(of(4.0, 9.0).is_ok() && of(1.2, 3.0).is_ok() && room(&need, None).is_ok());
        for (quick, at_all, says) in [(0.6, 6.0, "0.6 GB are free"), (1.2, 1.4, "1.4 GB are free")] {
            let e = of(quick, at_all).unwrap_err();
            assert!(e.code == Code::OutOfMemory && e.message.contains(says) && e.message.contains("8.0 GB in this computer") && e.message.contains("call transcribe again"), "{e}");
        }
    }

    #[test]
    fn a_number_that_jumps_is_asked_for_again() {
        let need = Need { takes: 1_700, at_once: 1_100, to: "listen to speech", tool: "transcribe" };
        let ask = |said: &[u64], waits: &[u64]| {
            let (mut n, mut waited) = (0, 0);
            let free = || {
                let quick = said[n.min(said.len() - 1)];
                n += 1;
                Some(Free { quick, at_all: 8_000, total: 8_000 })
            };
            let out = asked_again(&need, waits, free, |ms| waited += ms);
            (out.is_ok(), n, waited)
        };
        assert_eq!(ask(&[4_000, 100], &[200, 300]), (true, 1, 0));
        assert_eq!(ask(&[900, 1_000, 1_200], &[200, 300, 500]), (true, 3, 500));
        assert_eq!(ask(&[900], &[200, 300, 500]), (false, 4, 1_000));
        // Where the number does not jump, the first answer holds.
        assert_eq!(ask(&[900, 4_000], &[]), (false, 1, 0));
    }
}
