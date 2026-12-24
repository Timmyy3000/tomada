//! `tomada-mcp [--live] [--root <dir>]... [--file <file>]... [--file-list <file>] [--no-app] [--no-cache | --cache-dir <dir>] [--cache-max-bytes <n>]`:
//! MCP server on stdio. Logs go to stderr.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use tomada::effects::apart;
use tomada::{CacheConfig, Workspace};

/// The system's allocator, which ends the process when a helper that checks
/// an effect file holds more than it may. Everywhere else it only passes on.
struct Counted;

/// Bytes the process may hold. Zero: as many as there are.
static MOST: AtomicUsize = AtomicUsize::new(0);
static HELD: AtomicUsize = AtomicUsize::new(0);

impl Counted {
    fn take(&self, bytes: usize) {
        let most = MOST.load(Ordering::Relaxed);
        if most > 0 && HELD.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes) > most {
            leave(apart::TOO_MUCH);
        }
    }

    fn give(&self, bytes: usize) {
        if MOST.load(Ordering::Relaxed) > 0 {
            // What was taken before counting began is given back too.
            let _ = HELD.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |held| Some(held.saturating_sub(bytes)));
        }
    }
}

// SAFETY: every call is the system allocator's, with the same arguments.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.take(layout.size());
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        self.take(layout.size());
        System.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        self.give(layout.size());
        System.dealloc(at, layout)
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        self.take(size);
        self.give(layout.size());
        System.realloc(at, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

const USAGE: &str = "usage: tomada-mcp [--root <workspace directory>]... [--file <file>]... [--file-list <file>] [--no-app] [--no-cache | --cache-dir <directory>] [--cache-max-bytes <bytes>]

  --root              Everything the server reads and writes stays inside it. May be given more than once;
                      relative paths start at the first. Default: the Tomada app's project folders, or the
                      current directory when the app has recorded none.
  --file              Let the server read this one file too, wherever it is. It is never written, and nothing
                      else in its folder can be reached. May be given more than once.
  --file-list         Let the server read the files this JSON file names, as it stands at each call:
                      {\"version\": 1, \"files\": [\"<absolute file>\", ...]}. It need not exist yet.
  --live              Serve a live preview to the Tomada app instead of MCP: see docs/live-preview.md.
  --no-app            Do not look at the Tomada app's records. Without it, the folder of each project open
                      in a running app also counts as a root, and app_session lists those projects.
  --no-cache          Draw every frame of every render from the project alone.
  --cache-dir         Keep composited frames here. Default: .tomada-cache inside the root.
  --cache-max-bytes   Keep the cache directory at or under this size. Default: 2147483648.";

fn main() {
    if std::env::args().nth(1).as_deref() == Some(apart::FLAG) {
        MOST.store(apart::MEMORY, Ordering::Relaxed);
        return apart::serve_checks();
    }
    if let Ok(program) = std::env::current_exe() {
        apart::check_with(program);
    }
    let mut args = std::env::args().skip(1);
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    let (mut files, mut list): (Vec<std::path::PathBuf>, Option<std::path::PathBuf>) = (Vec::new(), None);
    let (mut app, mut live) = (true, false);
    let (mut cache, mut config) = (true, CacheConfig::default());
    let usage = || -> ! {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-cache" => cache = false,
            "--no-app" => app = false,
            "--live" => (live, cache) = (true, false),
            "--root" => roots.push(args.next().unwrap_or_else(|| usage()).into()),
            "--file" => files.push(args.next().unwrap_or_else(|| usage()).into()),
            "--file-list" => list = Some(args.next().unwrap_or_else(|| usage()).into()),
            "--cache-dir" => config.dir = Some(args.next().unwrap_or_else(|| usage()).into()),
            "--cache-max-bytes" => config.max_bytes = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            _ => usage(),
        }
    }
    let home = if app { tomada::session::home() } else { None };
    if roots.is_empty() {
        roots = home.as_deref().map(tomada::session::roots).unwrap_or_default();
    }
    if roots.is_empty() {
        roots.push(".".into());
    }
    let opened = if cache { Workspace::with_cache(&roots[0], config) } else { Workspace::without_cache(&roots[0]) };
    let opened = opened.and_then(|mut w| {
        for root in &roots[1..] {
            w.add_root(root)?;
        }
        for file in &files {
            w.add_file(file)?;
        }
        if let Some(list) = list {
            w.follow_file_list(list);
        }
        Ok(w)
    });
    let mut workspace = match opened {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[tomada] {e}");
            std::process::exit(1);
        }
    };
    // Small copies of footage are the app's own, and stay out of the person's folders.
    if let Some(dir) = tomada::session::local().filter(|_| live) {
        workspace.keep_copies(&dir.join("copies"));
    }
    if let Some(home) = home {
        eprintln!("[tomada] following the app's records in {}", home.display());
        workspace.follow_app(home);
    }
    for root in workspace.app_session().roots {
        eprintln!("[tomada] workspace root: {root}");
    }
    workspace.start_gpu_early();
    let status = workspace.cache_status();
    match &status.path {
        Some(path) => eprintln!("[tomada] frame cache: {path} (limit {} bytes, {} bytes in {} frames)", status.max_bytes, status.bytes, status.entries),
        None => eprintln!("[tomada] frame cache: off"),
    }
    let input = std::io::BufReader::new(std::io::stdin());
    let served = if live { tomada::live::serve(&mut workspace, input, std::io::stdout()) } else { tomada::mcp::serve(&mut workspace, input, std::io::stdout()) };
    if workspace.gpu_abandoned() {
        // The card is still busy with an effect that took too long, and the
        // driver would wait for it on the way out. Every file is closed or
        // was renamed into place, so nothing is lost by not waiting.
        leave(0);
    }
    // Dropped first: it waits for a GPU still starting, which must not be torn down mid-start.
    drop(workspace);
    if let Err(e) = served {
        eprintln!("[tomada] {e}");
        std::process::exit(1);
    }
}

/// End the process at once, without the driver's own clean-up. Windows ends
/// the other threads first by itself.
fn leave(code: i32) -> ! {
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(not(unix))]
    std::process::exit(code)
}
