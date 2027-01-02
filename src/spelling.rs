//! A path judged as text, before anything asks the disk about it.
//!
//! Asking is not harmless. On Windows, looking up `\\server\share\x.mp4`
//! contacts the server, and may hand it the sign-in of whoever is at the
//! computer. A project from somebody else can name such a path, so a path is
//! first read here, by rules that touch nothing, and one that is not plainly
//! a file in a known place goes no further.
//!
//! What may pass is stated; everything else is refused. There is no list of
//! bad spellings, because Windows has more ways to write a path than any list.

/// Where a path starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// The folder it is read from.
    Here,
    /// The top of the file system, on systems with one.
    Top,
    /// A drive, by its letter in upper case.
    Drive(char),
    /// A shared folder on the network: the server and the share, in lower case.
    Share(String, String),
}

/// A path taken apart: a start, and plain names from there. No `.`, no `..`
/// and no empty name is left in `parts`, unless `up` counts steps out of the
/// folder a relative path starts in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelled {
    pub base: Base,
    /// How many folders a relative path goes up before its first name.
    pub up: usize,
    pub parts: Vec<String>,
}

/// Why a path was not taken: what to call the server it is on, when it is on one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub server: Option<String>,
}

const PLAINLY_NOT: Refused = Refused { server: None };

/// Whether names are compared without regard to case on this system.
pub const FOLDS: bool = cfg!(any(windows, target_os = "macos"));

/// Read a path as this system writes them.
pub fn read(path: &str) -> Result<Spelled, Refused> {
    read_as(path, cfg!(windows))
}

/// [`read`] for either kind of system, so both can be tested on one.
pub fn read_as(path: &str, windows: bool) -> Result<Spelled, Refused> {
    if path.is_empty() || path.contains('\0') {
        return Err(PLAINLY_NOT);
    }
    if windows {
        return read_windows(path);
    }
    let (base, rest) = path.strip_prefix('/').map_or((Base::Here, path), |rest| (Base::Top, rest));
    walk(base, rest.split('/'), |_| true)
}

fn read_windows(path: &str) -> Result<Spelled, Refused> {
    // The form the engine itself writes: Windows gives a file's real path with
    // this in front. After it nothing is translated, so the rest must be plain:
    // backslashes alone, and no dots to resolve. The top of a drive or a share
    // is written with a backslash after it.
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        let rest = rest.strip_suffix('\\').filter(|r| !r.ends_with(':')).unwrap_or(rest);
        let plain = |s: &str| s.is_empty() || !s.contains('/') && s.split('\\').all(|p| !matches!(p, "" | "." | ".."));
        if let Some((drive, rest)) = drive(rest) {
            return if plain(rest) { walk(Base::Drive(drive), rest.split('\\'), fits_windows) } else { Err(PLAINLY_NOT) };
        }
        let unc = rest.get(..4).filter(|r| r.eq_ignore_ascii_case(r"UNC\")).map(|_| &rest[4..]);
        return match unc.filter(|rest| plain(rest)) {
            Some(rest) => share(rest),
            None => Err(Refused { server: named_server(path) }),
        };
    }
    // Everywhere else Windows takes either slash.
    let path = path.replace('/', r"\");
    if let Some(rest) = path.strip_prefix(r"\\") {
        return share(rest).map_err(|_| Refused { server: named_server(&path) });
    }
    if let Some((drive, rest)) = drive(&path) {
        return walk(Base::Drive(drive), rest.split('\\'), fits_windows);
    }
    // Left are relative paths. `\x` starts at the top of whichever drive is
    // current and `D:x` in whichever folder is current there: neither says where.
    if path.starts_with('\\') {
        return Err(PLAINLY_NOT);
    }
    walk(Base::Here, path.split('\\'), fits_windows)
}

/// `X:\rest`
fn drive(path: &str) -> Option<(char, &str)> {
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    chars.as_str().strip_prefix(r":\").map(|rest| (letter.to_ascii_uppercase(), rest))
}

/// `server\share\rest`, by a server's plain name.
fn share(rest: &str) -> Result<Spelled, Refused> {
    let mut names = rest.splitn(3, '\\');
    let (server, share) = (names.next().unwrap_or(""), names.next().unwrap_or(""));
    // Not the `?` and `.` that open device paths. `$` and `@` are in names Windows
    // gives its own: `wsl$`, and a WebDAV server with its protocol and port.
    let plain = server.chars().all(|c| c.is_alphanumeric() || "-_.$@".contains(c)) && server.chars().any(char::is_alphanumeric);
    if !plain || share.is_empty() || matches!(share, "." | "..") || !fits_windows(share) {
        return Err(Refused { server: named_server(rest) });
    }
    walk(Base::Share(server.to_lowercase(), share.to_lowercase()), names.next().unwrap_or("").split('\\'), fits_windows)
}

/// A name a file on Windows can have. A colon would name a drive or a stream.
fn fits_windows(name: &str) -> bool {
    !name.chars().any(|c| c.is_control() || "<>:\"|?*/\\".contains(c))
}

/// Names in order, with `.` and `..` worked out. Going up past the top of
/// anything but a relative path is refused.
fn walk<'a>(base: Base, names: impl Iterator<Item = &'a str>, fits: impl Fn(&str) -> bool) -> Result<Spelled, Refused> {
    let mut out = Spelled { base, up: 0, parts: Vec::new() };
    for name in names {
        match name {
            "" | "." => {}
            ".." => {
                if out.parts.pop().is_none() {
                    if out.base != Base::Here {
                        return Err(PLAINLY_NOT);
                    }
                    out.up += 1;
                }
            }
            name if fits(name) => out.parts.push(name.to_string()),
            _ => return Err(PLAINLY_NOT),
        }
    }
    Ok(out)
}

/// A name for the message, from a path that is refused already: the first
/// thing in it that looks like a computer's name. Nothing is decided by it.
fn named_server(path: &str) -> Option<String> {
    let device = ["", "?", ".", "unc", "globalroot", "global??", "device", "mup"];
    let name = path.split(['\\', '/']).find(|p| !device.contains(&p.to_ascii_lowercase().as_str()))?;
    (!name.contains(':')).then(|| name.to_string())
}

impl Spelled {
    /// This relative path from the folder `from`, which is a whole one.
    pub fn onto(self, from: &Spelled) -> Option<Spelled> {
        let keep = from.parts.len().checked_sub(self.up)?;
        Some(Spelled { base: from.base.clone(), up: 0, parts: from.parts[..keep].iter().cloned().chain(self.parts).collect() })
    }

    /// This path written out, with nothing in it to work out. `None` for a relative one.
    pub fn whole(&self) -> Option<String> {
        Some(match &self.base {
            Base::Here => return None,
            Base::Top => format!("/{}", self.parts.join("/")),
            Base::Drive(letter) => format!("{letter}:\\{}", self.parts.join("\\")),
            Base::Share(server, share) => format!("\\\\{server}\\{share}\\{}", self.parts.join("\\")),
        })
    }

    /// The same text for every spelling of one path.
    pub fn key(&self) -> String {
        let whole = format!("{:?}\0{}", self.base, self.parts.join("\0"));
        if FOLDS { whole.to_lowercase() } else { whole }
    }

    /// The names that lead from `folder` to this path, when it is inside it
    /// or is it.
    pub fn inside(&self, folder: &Spelled) -> Option<&[String]> {
        let same = |a: &String, b: &String| if FOLDS { a.to_lowercase() == b.to_lowercase() } else { a == b };
        let within = self.base != Base::Here && self.base == folder.base && self.parts.len() >= folder.parts.len();
        (within && self.parts.iter().zip(&folder.parts).all(|(a, b)| same(a, b))).then(|| &self.parts[folder.parts.len()..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(path: &str) -> Result<(Base, usize, String), Refused> {
        read_as(path, true).map(|s| (s.base, s.up, s.parts.join("|")))
    }

    #[test]
    fn plain_windows_paths_are_read() {
        let share = || Base::Share("nas".into(), "films".into());
        for (path, base, parts) in [
            ("x.mp4", Base::Here, "x.mp4"),
            ("clips/x.mp4", Base::Here, "clips|x.mp4"),
            (r"clips\sub/../x.mp4", Base::Here, "clips|x.mp4"),
            (r"C:\Films\x.mp4", Base::Drive('C'), "Films|x.mp4"),
            ("c:/Films/./a/../x.mp4", Base::Drive('C'), "Films|x.mp4"),
            (r"\\?\C:\Films\Zoë and 2.mp4", Base::Drive('C'), "Films|Zoë and 2.mp4"),
            (r"\\NAS\Films\a\x.mp4", share(), "a|x.mp4"),
            ("//nas/films/a/x.mp4", share(), "a|x.mp4"),
            (r"\\?\UNC\nas\films\a\x.mp4", share(), "a|x.mp4"),
            (r"\\?\unc\Nas\Films\x.mp4", share(), "x.mp4"),
            // The tops, as Windows writes them.
            (r"\\?\UNC\nas\films\", share(), ""),
            (r"\\?\UNC\nas\films", share(), ""),
            (r"\\?\C:\", Base::Drive('C'), ""),
            (r"\\nas\films\", share(), ""),
            (r"\\wsl$\Ubuntu\home\x.mp4", Base::Share("wsl$".into(), "ubuntu".into()), "home|x.mp4"),
            (r"\\?\UNC\wsl$\Ubuntu\", Base::Share("wsl$".into(), "ubuntu".into()), ""),
            (r"\\server@SSL@8443\share\x.mp4", Base::Share("server@ssl@8443".into(), "share".into()), "x.mp4"),
        ] {
            assert_eq!(win(path), Ok((base, 0, parts.into())), "{path}");
        }
        assert_eq!(win(r"..\other\x.mp4"), Ok((Base::Here, 1, "other|x.mp4".into())), "read, and judged by where it goes");
    }

    /// A share is read as one, to be judged by whether it is allowed. These are not even that.
    #[test]
    fn every_other_windows_spelling_is_refused_and_the_server_named() {
        for (path, server) in [
            (r"\\?\GLOBALROOT\Device\Mup\server\share\x.mp4", Some("server")),
            (r"\\?\globalroot\device\mup\server\share\x.mp4", Some("server")),
            (r"\\.\GLOBALROOT\Device\Mup\server\share\x.mp4", Some("server")),
            (r"\\.\UNC\server\share\x.mp4", Some("server")),
            ("//./UNC/server/share/x.mp4", Some("server")),
            ("//?/UNC/server/share/x.mp4", Some("server")),
            (r"\\?/UNC/server/share/x.mp4", Some("server")),
            (r"\\?\UNC/server/share/x.mp4", Some("server")),
            (r"\\?\UNC\server\share\..\other\x.mp4", Some("server")),
            (r"\??\UNC\server\share\x.mp4", None),
            (r"\\?\UNC\", None),
            (r"\\?\UNC\server\", Some("server")),
            (r"\\?\UNC\server\share\\", Some("server")),
            (r"\\?\C:\Films\\", None),
            (r"\\?\C:", None),
            (r"\\@\share\x.mp4", Some("@")),
            (r"\\server", Some("server")),
            (r"\\server\", Some("server")),
            (r"\\server\..\x.mp4", Some("server")),
            (r"\\?\Volume{0f0f}\x.mp4", Some("Volume{0f0f}")),
            (r"\\.\PhysicalDrive0", Some("PhysicalDrive0")),
            (r"\\.\pipe\x.mp4", Some("pipe")),
            (r"\\?\C:/Films/x.mp4", None),
            (r"\\?\C:\Films\..\x.mp4", None),
            (r"\\?\C:\Films\\x.mp4", None),
            (r"//?/C:/Films/x.mp4", None),
            (r"\Films\x.mp4", None),
            ("/Films/x.mp4", None),
            ("D:x.mp4", None),
            ("D:", None),
            (r"C:\..\x.mp4", None),
            (r"C:\Films\x.mp4:stream", None),
            (r"clips\x.mp4::$DATA", None),
            ("file://server/share/x.mp4", None),
            ("http://server/x.mp4", None),
            (r"C:\Films\*.mp4", None),
            ("x\0.mp4", None),
            ("", None),
        ] {
            let e = win(path).expect_err(path);
            if server.is_some() {
                assert_eq!(e.server.as_deref(), server, "{path}");
            }
        }
    }

    #[test]
    fn a_path_is_inside_a_folder_by_whole_names() {
        let at = |p: &str| read_as(p, true).unwrap();
        let folder = at(r"\\?\C:\Films\One");
        let names = |p: &str| at(p).inside(&folder).map(|n| n.join("|"));
        assert_eq!(names("C:/Films/One/a/x.mp4").as_deref(), Some("a|x.mp4"));
        assert_eq!(names(r"C:\Films\One").as_deref(), Some(""));
        for other in [r"C:\Films\OneMore\x.mp4", r"D:\Films\One\x.mp4", r"C:\Films\One\..\x.mp4", r"C:\Films", r"\\c\Films\One\x.mp4", "x.mp4"] {
            assert_eq!(names(other), None, "{other}");
        }
        // A share only when it is the same share.
        let nas = at(r"\\?\UNC\nas\films");
        assert!(at("//NAS/Films/x.mp4").inside(&nas).is_some());
        assert!(at(r"\\nas\films\a\x.mp4").inside(&at(r"\\?\UNC\nas\films\")).is_some(), "a share is a root by the name Windows gives its top");
        assert!(at(r"\\nas@ssl\films\x.mp4").inside(&nas).is_none(), "another server by its whole name");
        assert!(at(r"\\nas\other\x.mp4").inside(&nas).is_none() && at(r"\\nas2\films\x.mp4").inside(&nas).is_none());
        // A relative path from a folder, also up and out of it.
        assert_eq!(at(r"..\Two\x.mp4").onto(&folder), Some(at(r"C:\Films\Two\x.mp4")));
        assert_eq!(at(r"..\..\..\x.mp4").onto(&folder), None);
    }

    #[test]
    fn other_systems_have_one_top_and_one_slash() {
        let read = |p: &str| read_as(p, false).map(|s| (s.base, s.up, s.parts.join("|")));
        assert_eq!(read("/films/./a/../x.mp4"), Ok((Base::Top, 0, "films|x.mp4".into())));
        assert_eq!(read("//films//x.mp4"), Ok((Base::Top, 0, "films|x.mp4".into())));
        assert_eq!(read(r"a:b\c.mp4"), Ok((Base::Here, 0, r"a:b\c.mp4".into())), "a file may be called this");
        assert_eq!(read("../x.mp4"), Ok((Base::Here, 1, "x.mp4".into())));
        assert_eq!(read("/../x.mp4"), Err(PLAINLY_NOT));
    }
}
