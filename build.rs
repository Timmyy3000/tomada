//! Gives the build an identity: a hash of every source file and of the locked
//! dependencies. Cached frames are keyed by it, so a frame drawn by one build
//! is never handed out by another whose drawing code may differ.

use std::fs;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let mut files = vec![PathBuf::from("Cargo.lock"), PathBuf::from("build.rs")];
    walk(Path::new("src"), &mut files);
    // Drawn with, and built in (src/captions.rs).
    walk(Path::new("assets/fonts"), &mut files);
    files.sort();
    // FNV-1a, 64 bits. It names a build; it does not defend against anyone.
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash = (hash ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    };
    for file in &files {
        // Line endings differ between checkouts of the same source.
        let bytes: Vec<u8> = fs::read(file).unwrap_or_default().into_iter().filter(|b| *b != b'\r').collect();
        feed(file.to_string_lossy().replace('\\', "/").as_bytes());
        feed(&(bytes.len() as u64).to_le_bytes());
        feed(&bytes);
    }
    println!("cargo:rustc-env=TOMADA_BUILD_ID={hash:016x}");
    // The libraries the program is linked with are loaded before any of its code runs: from Windows' own folder alone,
    // and never from the one it is started in (src/folder.rs has the rest).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=assets/fonts");
    println!("cargo:rerun-if-changed=Cargo.lock");
    println!("cargo:rerun-if-changed=build.rs");
}
