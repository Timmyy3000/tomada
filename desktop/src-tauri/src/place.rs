//! Where a media path leads, judged before anything looks at it.
//!
//! A project can come from somebody else, and looking up `\\server\share\x.mp4` contacts that server, which may be
//! sent the sign-in of whoever is at the computer. So a path is read as text first, by the engine's own rules
//! (`spelling.rs`), and only one on this computer's disks, or inside the workspace, is looked at.
//! ponytail: a link on a local disk is followed wherever it goes. A project can't bring one; the user or a program
//! here made it. Read links as text too, as the engine does, if that stops being so.

#[path = "../../../src/spelling.rs"]
#[allow(dead_code)]
mod spelling;

use spelling::Base;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// It may be looked at.
    Here,
    /// On a drive that isn't connected: nothing to look at.
    Gone,
    /// A share, a network drive, a device, or not plainly a file's path. Never looked at.
    Away,
}

/// Where `path` leads, by its name and the workspace's alone.
pub fn of(path: &str, workspace: &Path) -> Place {
    judge(path, workspace, drive)
}

fn judge(path: &str, workspace: &Path, drive: impl Fn(char) -> Place) -> Place {
    let Ok(at) = spelling::read(path) else { return Place::Away };
    let inside = workspace.to_str().and_then(|w| spelling::read(w).ok()).is_some_and(|w| at.inside(&w).is_some());
    match at.base {
        _ if inside => Place::Here,
        Base::Top => Place::Here,
        Base::Drive(letter) => drive(letter),
        Base::Here | Base::Share(..) => Place::Away,
    }
}

#[cfg(windows)]
fn drive(letter: char) -> Place {
    drive_by(letter, target, kind)
}
#[cfg(not(windows))]
fn drive(_: char) -> Place {
    Place::Away
}

/// What a drive letter stands for is read first: asking Windows for the kind of one that `subst` put on a share can
/// open the share. `kind` is asked only about a letter that is a device itself, which Windows knows without that.
#[cfg_attr(not(windows), allow(dead_code))]
fn drive_by(letter: char, target: impl Fn(char) -> Option<String>, kind: impl Fn(char) -> u32) -> Place {
    const NETWORK_AND_UNKNOWN: [u32; 3] = [0, 1, 4]; // DRIVE_UNKNOWN, DRIVE_NO_ROOT_DIR, DRIVE_REMOTE
    let mut at = letter;
    // A letter can stand for a folder on another letter, and that one again.
    for _ in 0..8 {
        let Some(to) = target(at) else { return Place::Gone };
        if to.get(..8).is_some_and(|s| s.eq_ignore_ascii_case(r"\Device\")) {
            return if NETWORK_AND_UNKNOWN.contains(&kind(at)) { Place::Away } else { Place::Here };
        }
        match to.strip_prefix(r"\??\").and_then(|p| spelling::read(p).ok()).map(|s| s.base) {
            Some(Base::Drive(next)) => at = next,
            _ => return Place::Away,
        }
    }
    Place::Away
}

/// What Windows has a drive letter stand for: `\Device\HarddiskVolume3`, or `\??\C:\Films` for a folder.
#[cfg(windows)]
fn target(letter: char) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryDosDeviceW(name: *const u16, out: *mut u16, max: u32) -> u32;
    }
    let name = [letter as u16, b':' as u16, 0];
    let mut out = [0u16; 2048];
    // SAFETY: `name` is nul-terminated, `out` is as long as said, and both outlive the call.
    let got = unsafe { QueryDosDeviceW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    // The first of a list is the one in force.
    (got > 0).then(|| String::from_utf16_lossy(out[..got.min(out.len())].split(|c| *c == 0).next().unwrap_or(&[])))
}

#[cfg(windows)]
fn kind(letter: char) -> u32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: `root` is nul-terminated and outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const WORKSPACE: &str = r"C:\Users\me\Documents\Tomada";
    fn at(path: &str) -> Place {
        judge(path, Path::new(WORKSPACE), |d| match d {
            'C' | 'D' => Place::Here,
            'E' => Place::Gone,
            _ => Place::Away,
        })
    }

    #[test]
    fn only_local_disks_and_the_workspace_are_looked_at() {
        for path in [r"D:\Films\x.mp4", "d:/Films/x.mp4", r"\\?\C:\Films\x.mp4", r"C:\Users\me\Documents\Tomada\media\x.mp4"] {
            assert_eq!(at(path), Place::Here, "{path}");
        }
        assert_eq!(at(r"E:\x.mp4"), Place::Gone);
        for path in [
            r"\\server\share\x.mp4",
            "//server/share/x.mp4",
            r"\\?\UNC\server\share\x.mp4",
            r"\\?\unc\server\share\x.mp4",
            r"unc\server\share\x.mp4",
            r"\\server@8080\share\x.mp4",
            r"\\?\GLOBALROOT\Device\Mup\server\share\x.mp4",
            r"\\.\pipe\x.mp4",
            r"\??\UNC\server\share\x.mp4",
            r"\Films\x.mp4",
            "C:x.mp4",
            r"C:\Films\x.mp4:other",
            r"Z:\x.mp4",
            r"C:\Users\me\Documents\Tomada\..\..\..\..\..\x.mp4",
            "file://server/share/x.mp4",
            "",
        ] {
            assert_eq!(at(path), Place::Away, "{path}");
        }
    }

    #[test]
    fn a_workspace_on_the_network_is_the_users_own() {
        let own = Path::new(r"\\nas\home\Tomada");
        let at = |p: &str| judge(p, own, |_| Place::Here);
        assert_eq!(at(r"\\nas\home\Tomada\media\x.mp4"), Place::Here);
        for path in [r"\\nas\home\other\x.mp4", r"\\nas\home\Tomada\..\x.mp4", r"\\nas2\home\Tomada\x.mp4"] {
            assert_eq!(at(path), Place::Away, "{path}");
        }
        assert_eq!(judge(r"Z:\Tomada\x.mp4", Path::new(r"Z:\Tomada"), |_| Place::Away), Place::Here);
    }

    #[test]
    fn a_drive_letter_is_what_it_stands_for() {
        let target = |d: char| match d {
            'C' => Some(r"\Device\HarddiskVolume3".to_string()),
            'N' => Some(r"\Device\LanmanRedirector\;N:0000000000012345\server\share".into()),
            'S' => Some(r"\??\C:\Films".into()),
            'T' => Some(r"\??\S:\one".into()),
            'U' => Some(r"\??\UNC\server\share".into()),
            'V' => Some(r"\??\U:\films".into()),
            'L' => Some(r"\??\L:\".into()),
            _ => None,
        };
        let asked = std::cell::RefCell::new(String::new());
        let is = |d: char| {
            drive_by(d, target, |k| {
                asked.borrow_mut().push(k);
                if k == 'N' { 4 } else { 3 }
            })
        };
        assert_eq!("CST".chars().map(is).collect::<Vec<_>>(), [Place::Here; 3]);
        assert_eq!("NUVL".chars().map(is).collect::<Vec<_>>(), [Place::Away; 4]);
        assert_eq!(is('Q'), Place::Gone);
        assert_eq!(*asked.borrow(), "CCCN", "never the kind of a letter that is only a name for a share");
    }

    #[test]
    fn this_computers_own_disk_is_local() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(of(dir.join("x.mp4").to_str().unwrap(), Path::new(WORKSPACE)), Place::Here);
    }
}
