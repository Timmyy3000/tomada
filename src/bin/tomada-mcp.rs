//! `tomada-mcp [--root <dir>] [--no-cache | --cache-dir <dir>] [--cache-max-bytes <n>]`:
//! MCP server on stdio. Logs go to stderr.

use tomada::{CacheConfig, Workspace};

const USAGE: &str = "usage: tomada-mcp [--root <workspace directory>] [--no-cache | --cache-dir <directory>] [--cache-max-bytes <bytes>]

  --root              Everything the server reads and writes stays inside it. Default: the current directory.
  --no-cache          Draw every frame of every render from the project alone.
  --cache-dir         Keep composited frames here. Default: .tomada-cache inside the root.
  --cache-max-bytes   Keep the cache directory at or under this size. Default: 2147483648.";

fn main() {
    let mut args = std::env::args().skip(1);
    let mut root = std::path::PathBuf::from(".");
    let (mut cache, mut config) = (true, CacheConfig::default());
    let usage = || -> ! {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-cache" => cache = false,
            "--root" => root = args.next().unwrap_or_else(|| usage()).into(),
            "--cache-dir" => config.dir = Some(args.next().unwrap_or_else(|| usage()).into()),
            "--cache-max-bytes" => config.max_bytes = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
            _ => usage(),
        }
    }
    let opened = if cache { Workspace::with_cache(&root, config) } else { Workspace::without_cache(&root) };
    let mut workspace = match opened {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[tomada] {e}");
            std::process::exit(1);
        }
    };
    eprintln!("[tomada] workspace root: {}", workspace.root().display());
    let status = workspace.cache_status();
    match &status.path {
        Some(path) => eprintln!("[tomada] frame cache: {path} (limit {} bytes, {} bytes in {} frames)", status.max_bytes, status.bytes, status.entries),
        None => eprintln!("[tomada] frame cache: off"),
    }
    if let Err(e) = tomada::mcp::serve(&mut workspace, std::io::stdin().lock(), std::io::stdout().lock()) {
        eprintln!("[tomada] {e}");
        std::process::exit(1);
    }
}
