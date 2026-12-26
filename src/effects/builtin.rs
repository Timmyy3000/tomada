//! Tomada's own effects: files like any other, compiled into the engine. The
//! first time a project uses one, that exact version is copied into it, so a
//! later engine's better one never changes a film that is done.

use std::sync::{Arc, OnceLock};

use super::File;

const SOURCES: &[&str] = &[
    include_str!("builtin/colour_adjust.wgsl"),
    include_str!("builtin/glow.wgsl"),
    include_str!("builtin/soft_shadow.wgsl"),
    include_str!("builtin/block_wipe.wgsl"),
    include_str!("builtin/green_screen.wgsl"),
    include_str!("builtin/sparks.wgsl"),
    include_str!("builtin/grade.wgsl"),
];

/// Hashes of versions earlier engines shipped, which projects may still hold.
/// When a built-in file changes, its hash before goes here.
const EARLIER: &[&str] = &[
    "4f33a3e99f9bcd976dba3e5e9f81991c4d0d11485157abe2fff8a467e8d246d5",
    "6e44a9b8695bedcdc7337c598f82c059f98f8710455c5e8889559c8732119619",
    "9daa29ce38f6a4ffa14c55e5fc76ab06e9b3bb5b483dc1762c8a86b402933842",
    "f888a88a72546305467767821752e488b9ab8191b6e0cd9819dc5939016fb0ed",
    "3c850883e80314e3db9aa2a046eea62e9c28850100b48c146a1c8a26c8bfaa68",
];

pub fn all() -> &'static [Arc<File>] {
    static FILES: OnceLock<Vec<Arc<File>>> = OnceLock::new();
    FILES.get_or_init(|| {
        SOURCES
            .iter()
            .map(|s| Arc::new(File::parse_own(s).expect("a built-in effect passes its own checks")))
            .collect()
    })
}

/// The version this engine has, by name or by hash. Both spellings of colour do.
pub fn find(asked: &str) -> Option<Arc<File>> {
    let name = asked.replace("color_", "colour_");
    all().iter().find(|f| f.manifest.name == name || f.hash == asked).cloned()
}

/// The version of today of a file an earlier engine shipped, if `hash` is one.
pub fn renewed(hash: &str, name: &str) -> Option<Arc<File>> {
    find(name).filter(|f| EARLIER.contains(&hash) && f.hash != hash)
}

/// Whether a file is Tomada's own, in this version or an earlier one: it is
/// always drawn, whoever's project it is in.
pub fn own(hash: &str) -> bool {
    EARLIER.contains(&hash) || all().iter().any(|f| f.hash == hash)
}
