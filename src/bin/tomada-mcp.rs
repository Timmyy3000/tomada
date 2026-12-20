//! `tomada-mcp [--root <dir>]`: MCP server on stdio. Logs go to stderr.

fn main() {
    let mut args = std::env::args().skip(1);
    let mut root = std::path::PathBuf::from(".");
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--root", Some(dir)) => root = dir.into(),
            _ => {
                eprintln!("usage: tomada-mcp [--root <workspace directory>]");
                std::process::exit(2);
            }
        }
    }
    let mut workspace = match tomada::Workspace::new(&root) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("[tomada] {e}");
            std::process::exit(1);
        }
    };
    eprintln!("[tomada] workspace root: {}", workspace.root().display());
    if let Err(e) = tomada::mcp::serve(&mut workspace, std::io::stdin().lock(), std::io::stdout().lock()) {
        eprintln!("[tomada] {e}");
        std::process::exit(1);
    }
}
