//! `tomada-mcp [--root <dir>]... [--file <file>]... [--file-list <file>] [--no-app] [--no-cache | --cache-dir <dir>] [--cache-max-bytes <n>]`:
//! MCP server on stdio. Logs go to stderr.

use tomada::{CacheConfig, Workspace};

const USAGE: &str = "usage: tomada-mcp [--root <workspace directory>]... [--file <file>]... [--file-list <file>] [--no-app] [--no-cache | --cache-dir <directory>] [--cache-max-bytes <bytes>]

  --root              Everything the server reads and writes stays inside it. May be given more than once;
                      relative paths start at the first. Default: the Tomada app's project folders, or the
                      current directory when the app has recorded none.
  --file              Let the server read this one file too, wherever it is. It is never written, and nothing
                      else in its folder can be reached. May be given more than once.
  --file-list         Let the server read the files this JSON file names, as it stands at each call:
                      {\"version\": 1, \"files\": [\"<absolute file>\", ...]}. It need not exist yet.
  --no-app            Do not look at the Tomada app's records. Without it, the folder of each project open
                      in a running app also counts as a root, and app_session lists those projects.
  --no-cache          Draw every frame of every render from the project alone.
  --cache-dir         Keep composited frames here. Default: .tomada-cache inside the root.
  --cache-max-bytes   Keep the cache directory at or under this size. Default: 2147483648.";

fn main() {
    let mut args = std::env::args().skip(1);
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    let (mut files, mut list): (Vec<std::path::PathBuf>, Option<std::path::PathBuf>) = (Vec::new(), None);
    let mut app = true;
    let (mut cache, mut config) = (true, CacheConfig::default());
    let usage = || -> ! {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-cache" => cache = false,
            "--no-app" => app = false,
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
    let served = tomada::mcp::serve(&mut workspace, std::io::BufReader::new(std::io::stdin()), std::io::stdout());
    if workspace.gpu_abandoned() {
        // The card is still busy with an effect that took too long, and the
        // driver would wait for it on the way out. Every file is closed or
        // was renamed into place, so nothing is lost by not waiting.
        abandon();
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
fn abandon() -> ! {
    #[cfg(unix)]
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}
