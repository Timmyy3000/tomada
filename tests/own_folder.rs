//! The engine started in a folder that holds programs and libraries named like
//! those it uses: it starts and loads none of them, and works all the same.
//! The ones here only leave a file that says they ran. Needs rustc and a
//! graphics adapter.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

/// Leaves `<its name>.ran` beside itself, with the folder it works in and whether it finds the library `trial` by name.
const PROGRAM: &str = r#"
#[cfg(windows)]
fn finds(name: &str) -> bool {
    #[link(name = "kernel32")]
    extern "system" { fn LoadLibraryA(name: *const u8) -> *mut u8; }
    let name = format!("{name}.dll\0");
    !unsafe { LoadLibraryA(name.as_ptr()) }.is_null()
}
#[cfg(not(windows))]
fn finds(name: &str) -> bool {
    extern "C" { fn dlopen(name: *const u8, flags: i32) -> *mut u8; }
    let name = format!("lib{name}.so.1\0");
    !unsafe { dlopen(name.as_ptr(), 2) }.is_null()
}
fn main() {
    let own = std::env::current_exe().unwrap();
    let name = std::env::args().nth(1).filter(|a| a == "vulkan").unwrap_or("trial".into());
    let library = if cfg!(windows) && name == "vulkan" { "vulkan-1".to_string() } else { name };
    std::fs::write(own.with_extension("ran"), format!("{}\n{}", std::env::current_dir().unwrap().display(), finds(&library))).unwrap();
}
"#;

/// Leaves `loaded` beside the file named by `MARK` as soon as it is loaded.
const LIBRARY: &str = r#"
fn mark() { if let Some(m) = std::env::var_os("TOMADA_TRIAL_MARK") { let _ = std::fs::write(m, "x"); } }
#[cfg(windows)]
#[no_mangle]
pub extern "system" fn DllMain(_: *mut u8, why: u32, _: *mut u8) -> i32 { if why == 1 { mark() } 1 }
#[cfg(not(windows))]
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_os = "macos"), link_section = ".init_array")]
static START: extern "C" fn() = { extern "C" fn start() { mark() } start };
"#;

struct Folder {
    base: PathBuf,
    /// Where the engine is started.
    project: PathBuf,
    /// A folder on `PATH` that is meant to be there.
    tools: PathBuf,
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn rustc(source: &str, out: &Path, more: &[&str]) {
    let from = out.with_extension("rs");
    std::fs::write(&from, source).unwrap();
    let done = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into())).args(["--edition", "2021", "-A", "warnings", "--crate-name", "trial"]).args(more).arg("-o").arg(out).arg(&from).output().expect("run rustc");
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    std::fs::remove_file(from).unwrap();
}

fn exe(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn library(dir: &Path, windows: &str, other: &str) -> PathBuf {
    dir.join(if cfg!(windows) { format!("{windows}.dll") } else { format!("lib{other}.so.1") })
}

impl Folder {
    fn new(name: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("tomada-own-folder-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (project, tools) = (base.join("project"), base.join("tools"));
        for dir in [&project, &tools, &project.join("node_modules/.bin")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Folder { base, project, tools }
    }

    /// `PATH` with the project's folder in every way it can be there, before the real one.
    fn path(&self) -> OsString {
        let mut all = vec![PathBuf::from("."), PathBuf::new(), self.project.clone(), self.project.join("node_modules").join(".bin"), PathBuf::from("node_modules/.bin")];
        #[cfg(unix)]
        {
            let link = self.base.join("link");
            if !link.exists() {
                std::os::unix::fs::symlink(&self.project, &link).unwrap();
            }
            all.push(link);
        }
        all.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        std::env::join_paths(all).unwrap()
    }

    fn mark(&self) -> PathBuf {
        self.base.join("loaded")
    }

    /// A program as whoever starts one in the project's folder has it.
    fn here(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        c.current_dir(&self.project).env("PATH", self.path()).env("TOMADA_TRIAL_MARK", self.mark()).env_remove("TOMADA_FFMPEG").env_remove("TOMADA_FFPROBE").stderr(Stdio::inherit());
        // Where an empty entry is the current folder, for libraries.
        #[cfg(target_os = "linux")]
        c.env("LD_LIBRARY_PATH", format!(":{}", std::env::var("LD_LIBRARY_PATH").unwrap_or_default()));
        c
    }

    /// Start the engine there, and have it make these calls.
    fn engine(&self, set: &[(&str, &str)], calls: &[(&str, Value)]) -> Vec<Value> {
        let mut child = self.here(Path::new(env!("CARGO_BIN_EXE_tomada-mcp"))).args(["--no-app", "--no-cache"]).envs(set.iter().copied()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (mut to, mut from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut ask = |id: usize, method: &str, params: Value| {
            writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
            let mut line = String::new();
            from.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))["result"].clone()
        };
        ask(0, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }));
        let said = calls.iter().enumerate().map(|(i, (tool, args))| ask(i + 1, "tools/call", json!({ "name": tool, "arguments": args }))).collect();
        drop(to);
        assert!(child.wait().unwrap().success());
        said
    }
}

fn film() -> (&'static str, Value) {
    ("project_create", json!({ "project": "film.toma", "width": 64, "height": 36 }))
}

fn import() -> (&'static str, Value) {
    ("media_import", json!({ "project": "film.toma", "path": "a.mp4" }))
}

#[test]
fn no_program_in_the_folder_is_started() {
    let f = Folder::new("program");
    let made = exe(&f.tools, "made");
    rustc(PROGRAM, &made, &[]);
    let places = [f.project.clone(), f.project.join("node_modules/.bin")];
    for (dir, name) in places.iter().flat_map(|d| ["ffmpeg", "ffprobe", "tomada-mcp"].map(|n| (d, n))) {
        std::fs::copy(&made, exe(dir, name)).unwrap();
    }
    std::fs::write(f.project.join("a.mp4"), "no film").unwrap();
    let ran = || places.iter().flat_map(|d| std::fs::read_dir(d).unwrap()).map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "ran")).collect::<Vec<_>>();
    // Anything that looks along this PATH finds them, or the rest would show nothing.
    assert!(Command::new("ffprobe").current_dir(&f.project).env("PATH", f.path()).status().unwrap().success());
    assert_eq!(ran().len(), 1);
    std::fs::remove_file(&ran()[0]).unwrap();

    // An effect file is read by the engine's own program first, started once more.
    let effect = "/* tomada effect\n{ \"name\": \"plain\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\"] }\n*/\nfn effect(uv: vec2f) -> vec4f { return sample(uv); }\n";
    let said = f.engine(&[], &[film(), import(), ("effect_create", json!({ "project": "film.toma", "source": effect }))]);
    assert_eq!(said[0]["isError"], false, "{}", said[0]);
    assert!(f.project.join("film.toma").is_file(), "the root is the folder it was started in");
    assert_eq!(said[1]["isError"], true, "{}", said[1]);
    assert_eq!(said[2]["isError"], false, "{}", said[2]);
    assert_eq!(ran(), Vec::<PathBuf>::new());

    // One that is named is used, also when it is named from there. It works elsewhere, and finds no library there.
    rustc(LIBRARY, &library(&f.project, "trial", "trial"), &["--crate-type", "cdylib"]);
    assert!(f.here(&made).status().unwrap().success());
    assert!(std::fs::read_to_string(made.with_extension("ran")).unwrap().ends_with("true"), "a program that works there finds it");
    let named = exe(Path::new("../tools"), "made");
    f.engine(&[("TOMADA_FFPROBE", named.to_str().unwrap()), ("TOMADA_FFMPEG", named.to_str().unwrap())], &[film(), import()]);
    let told = std::fs::read_to_string(made.with_extension("ran")).unwrap();
    let (at, found) = told.split_once('\n').unwrap();
    assert!(std::fs::canonicalize(at).unwrap() != std::fs::canonicalize(&f.project).unwrap(), "{told}");
    assert_eq!(found, "false", "{told}");
}

/// The loader of Vulkan is the library an engine looks for by name that a computer may not have.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn no_library_in_the_folder_is_loaded() {
    let f = Folder::new("library");
    let made = exe(&f.tools, "made");
    rustc(PROGRAM, &made, &[]);
    rustc(LIBRARY, &library(&f.project, "vulkan-1", "vulkan"), &["--crate-type", "cdylib"]);
    std::fs::copy(library(&f.project, "vulkan-1", "vulkan"), library(&f.project.join("node_modules/.bin"), "vulkan-1", "vulkan")).unwrap();
    // Direct3D asks for its software renderer in the current folder, also where Windows has it.
    #[cfg(windows)]
    std::fs::copy(library(&f.project, "vulkan-1", "vulkan"), f.project.join("d3d10warp.dll")).unwrap();
    // As above: a program that asks for it by name there gets this one, unless the system has its own and looks there first.
    assert!(f.here(&made).arg("vulkan").status().unwrap().success());
    if !f.mark().exists() {
        assert!(cfg!(windows) && Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/vulkan-1.dll").exists(), "this shows nothing");
        eprintln!("this computer has Vulkan's loader, so it is not looked for in the folder");
    }
    let _ = std::fs::remove_file(f.mark());

    let said = f.engine(&[], &[film(), ("render_png", json!({ "project": "film.toma", "output": "frame.png" }))]);
    assert!(!f.mark().exists(), "a library from the folder was loaded");
    assert_eq!(said[1]["isError"], false, "it draws all the same: {}", said[1]);
    assert!(f.project.join("frame.png").is_file());
}
