use std::path::Path;

fn main() {
    // `bundle.externalBin` expects the engine at binaries/tomada-mcp-<target triple>[.exe].
    // Check it first so a missing engine gets a clear message, not a bundler error.
    let target = std::env::var("TARGET").expect("cargo sets TARGET for build scripts");
    let ext = if target.contains("windows") { ".exe" } else { "" };
    let engine = format!("binaries/tomada-mcp-{target}{ext}");
    println!("cargo:rerun-if-changed={engine}");
    if !Path::new(&engine).is_file() {
        panic!(
            "\n\nTomada engine not found: src-tauri/{engine}\n\
             Build it at the repo root with `cargo build --release --bin tomada-mcp`,\n\
             then run scripts/link-engine.ps1 (Windows) or scripts/link-engine.sh from desktop/.\n\n"
        );
    }
    tauri_build::build()
}
