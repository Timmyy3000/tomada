//! A program between walls: it reads its own files and what of the system any
//! program needs to start, writes in one folder, reaches no network, is one
//! program and no more, and holds only so much memory. Whoever cannot put the
//! walls up does not get the program started: there is no way round them here.
//!
//! Linux: Landlock for files, seccomp for sockets. A Mac: `sandbox-exec`.
//! Windows: an AppContainer without capabilities, in a job of its own.
//! None of it asks for a password or an installation.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::contract::{Code, Error, Result};

/// What to start, and what it may have.
pub(super) struct Order<'a> {
    pub program: &'a Path,
    pub args: Vec<OsString>,
    /// All of its environment: nothing of the engine's own is passed on.
    pub env: Vec<(&'static str, OsString)>,
    /// The folder of the program, which it may read and run.
    pub tool: &'a Path,
    /// The only folder it may write in, and where it starts.
    pub own: &'a Path,
    /// Where what it prints goes.
    pub log: &'a Path,
    /// The most memory it may hold, in bytes.
    pub memory: u64,
    #[cfg_attr(not(unix), allow(dead_code))]
    /// How long it may take. The engine sees to that; should the engine be gone, the system does, later.
    pub time: Duration,
}

impl Order<'_> {
    /// The time all processors together may spend on it.
    #[cfg(unix)]
    fn processor_seconds(&self) -> u64 {
        let processors = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
        (self.time.as_secs() + 60).saturating_mul(processors)
    }
}

fn no_walls(why: impl std::fmt::Display) -> Error {
    Error::new(Code::Unsupported, format!("shot_make runs a script only where it can be shut in, and on this computer it cannot: {why}. Nothing was run"))
}

/// Started between walls. Dropping it ends it.
pub(super) struct Walled {
    inner: system::Running,
    memory: u64,
}

impl Walled {
    pub fn start(order: &Order) -> Result<Walled> {
        Ok(Walled { inner: system::start(order)?, memory: order.memory })
    }

    /// Whether it has ended.
    pub fn ended(&mut self) -> bool {
        self.inner.ended()
    }

    /// Whether it holds more memory than it may. Where the system sees to that itself it never does.
    pub fn too_large(&self) -> bool {
        self.inner.holds().is_some_and(|b| b > self.memory)
    }

    /// Another folder than its own where the system lets it write.
    pub fn writes_too(&self) -> Option<&Path> {
        self.inner.writes_too()
    }

    /// End it, and wait until it is gone.
    pub fn end(&mut self) {
        self.inner.end();
    }
}

/// Clear away what the system kept of a program whose own folder was this, and whose engine was stopped by force.
pub(super) fn forget(own: &Path) {
    system::forget(own);
}

impl Drop for Walled {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(unix)]
mod child {
    use std::process::Child;

    pub struct Running(pub Child);

    impl Running {
        pub fn ended(&mut self) -> bool {
            !matches!(self.0.try_wait(), Ok(None))
        }

        pub fn end(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }

        pub fn writes_too(&self) -> Option<&std::path::Path> {
            None
        }
    }

    pub fn forget(_: &std::path::Path) {}
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod system {
    use std::fs::{File, OpenOptions};
    use std::io::{Error as Io, Result as IoResult};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    pub use super::child::{forget, Running};
    use super::*;

    impl Running {
        /// What the program really holds, pages that are shared included. RLIMIT_DATA (set before it began) limits
        /// only the heap, not shared memory or what is mapped in; this catches those, as the watch on a Mac does.
        pub fn holds(&self) -> Option<u64> {
            let statm = std::fs::read_to_string(format!("/proc/{}/statm", self.0.id())).ok()?;
            let resident: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
            // SAFETY: a plain query of the system.
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            (page > 0).then(|| resident * page as u64)
        }
    }

    const CREATE_RULESET: libc::c_long = 444;
    const ADD_RULE: libc::c_long = 445;
    const RESTRICT_SELF: libc::c_long = 446;

    // What may be done with a file, as Landlock counts it.
    const EXECUTE: u64 = 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const WRITE_FILE: u64 = 1 << 1;
    const TRUNCATE: u64 = 1 << 14;
    const MAKE_CHAR: u64 = 1 << 6;
    const MAKE_BLOCK: u64 = 1 << 11;
    /// Of those above and what came later, what can be said of a file that is no folder.
    const OF_A_FILE: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | 1 << 15;

    /// Places of the system a program needs to start and to know its processor. No homes, no other
    /// programs' entries under /proc, nothing that is mounted.
    const SYSTEM: &[&str] = &[
        "/usr/lib", "/usr/lib64", "/usr/lib32", "/usr/share", "/lib", "/lib64", "/etc/ld.so.cache", "/etc/localtime", "/etc/fonts", "/proc/cpuinfo", "/proc/meminfo", "/proc/stat",
        "/proc/version", "/proc/sys/vm", "/proc/sys/kernel", "/sys/devices/system", "/sys/fs/cgroup",
    ];
    const DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/random", "/dev/urandom"];
    /// The program that starts every other one, which the system runs first.
    const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

    #[repr(C, packed)]
    struct Beneath {
        may: u64,
        folder: i32,
    }

    /// The rules for files, network ports, and signals to others, as far as this system knows them.
    fn ruleset(tool: &Path, own: &Path) -> IoResult<OwnedFd> {
        // SAFETY: asks for the version and passes nothing.
        let version = unsafe { libc::syscall(CREATE_RULESET, std::ptr::null::<u8>(), 0usize, 1u32) };
        if version < 1 {
            return Err(Io::last_os_error());
        }
        let known: u64 = match version {
            1 => (1 << 13) - 1,
            2 => (1 << 14) - 1,
            3 | 4 => (1 << 15) - 1,
            _ => (1 << 16) - 1,
        };
        let rules: [u64; 3] = [known, 3, 3];
        let long = match version {
            1..=3 => 8usize,
            4 | 5 => 16,
            _ => 24,
        };
        // SAFETY: the structure is as long as is said, and the file made here is owned here alone.
        let set = unsafe {
            let fd = libc::syscall(CREATE_RULESET, rules.as_ptr(), long, 0u32);
            if fd < 0 {
                return Err(Io::last_os_error());
            }
            OwnedFd::from_raw_fd(fd as i32)
        };
        let allow = |path: &Path, may: u64| -> IoResult<()> {
            let place = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_CLOEXEC).open(path)?;
            let may = may & known & if place.metadata()?.is_dir() { u64::MAX } else { OF_A_FILE };
            let rule = Beneath { may, folder: place.as_raw_fd() };
            // SAFETY: the rule and both files live until the call is over.
            match unsafe { libc::syscall(ADD_RULE, set.as_raw_fd(), 1, &rule as *const Beneath, 0u32) } {
                0 => Ok(()),
                _ => Err(Io::last_os_error()),
            }
        };
        for path in SYSTEM.iter().map(Path::new).filter(|p| p.exists()) {
            allow(path, READ_FILE | READ_DIR)?;
        }
        for path in DEVICES.iter().map(Path::new).filter(|p| p.exists()) {
            allow(path, READ_FILE | WRITE_FILE)?;
        }
        allow(Path::new(LOADER), EXECUTE | READ_FILE)?;
        allow(tool, EXECUTE | READ_FILE | READ_DIR)?;
        // Everything but running what it wrote, and making a device.
        allow(own, known & !(EXECUTE | MAKE_CHAR | MAKE_BLOCK))?;
        Ok(set)
    }

    /// What is said to a call.
    #[derive(Clone, Copy)]
    enum Say {
        No,
        /// As if this system did not know it.
        Unknown,
        /// Yes, and nothing is done: programs set modes and times of their own files, and stop when they cannot.
        /// Landlock has no say in this, so it would reach every file of the person.
        Pretend,
    }

    /// Refused by its number alone. It may wait at a socket that is a file, where the engine speaks to it, and speak to
    /// nobody of itself; look into and signal no other program; and what goes round all this (io_uring) is closed too.
    const CALLS: &[(Say, &[u32])] = &[
        // connect, ptrace, process_vm_readv and _writev, pidfd_getfd, io_uring_setup, _enter and _register
        (Say::No, &[42, 101, 310, 311, 438, 425, 426, 427]),
        // fork and vfork: one program, whose end is the end of all. setpgid and setsid: it stays in the group that ends with
        // the engine. tkill, rt_sigqueueinfo, rt_tgsigqueueinfo, pidfd_send_signal.
        (Say::No, &[57, 58, 109, 112, 200, 129, 297, 424]),
        // Memory, queues and keys that belong to the person and to no file: shm*, sem*, msg*, mq_*, add_key, request_key, keyctl.
        (Say::No, &[29, 30, 31, 64, 65, 66, 67, 68, 69, 70, 71, 220, 240, 241, 242, 243, 244, 245, 248, 249, 250]),
        // migrate_pages, move_pages, perf_event_open, bpf, userfaultfd, process_madvise, process_mrelease
        (Say::No, &[256, 279, 298, 321, 323, 440, 448]),
        // unshare, setns, mount, umount2, pivot_root, chroot, open_tree, move_mount, fsopen, fsconfig, fsmount, fspick, mount_setattr
        (Say::No, &[272, 308, 165, 166, 155, 161, 428, 429, 430, 431, 432, 433, 442]),
        // truncate, which Landlock knows from its third version on
        (Say::No, &[76]),
        // clone3, whose flags cannot be read here. The C library then takes clone.
        (Say::Unknown, &[435]),
        // chmod, fchmod, fchmodat, fchmodat2, chown, fchown, lchown, fchownat, utime, utimes, futimesat, utimensat
        (Say::Pretend, &[90, 91, 268, 452, 92, 93, 94, 260, 132, 235, 261, 280]),
        // setpriority, ioprio_set, sched_setparam, sched_setscheduler, sched_setaffinity, sched_setattr: these take
        // another program's number and would slow it. Pretended, since Blender's own threads may set their own.
        (Say::Pretend, &[141, 251, 142, 144, 203, 314]),
        // setxattr, lsetxattr, fsetxattr, setxattrat, removexattr, lremovexattr, fremovexattr, removexattrat
        (Say::Pretend, &[188, 189, 190, 463, 197, 198, 199, 466]),
    ];

    const LOAD: u16 = 0x20;
    const EQUAL: u16 = 0x15;
    const AT_LEAST: u16 = 0x35;
    const AND: u16 = 0x54;
    const GIVE: u16 = 0x06;
    const YES: u32 = 0x7FFF_0000;

    fn give(say: Say) -> libc::sock_filter {
        let code = match say {
            Say::No => libc::EPERM,
            Say::Unknown => libc::ENOSYS,
            Say::Pretend => 0,
        };
        op(GIVE, 0, 0, 0x0005_0000 | code as u32)
    }

    fn op(code: u16, jt: u8, jf: u8, k: u32) -> libc::sock_filter {
        libc::sock_filter { code, jt, jf, k }
    }

    /// What an argument is held against: a number, or the program's own, which is put in once it has one.
    enum Is {
        This(u32),
        Itself,
    }

    // Where a call has its number, its kind of processor, and its first two arguments.
    const NR: u32 = 0;
    const ARCH: u32 = 4;
    const FIRST: u32 = 16;
    const SECOND: u32 = 24;

    /// The filter, and the places in it that take the program's own number.
    fn filter() -> (Vec<libc::sock_filter>, Vec<usize>) {
        let (yes, no) = (op(GIVE, 0, 0, YES), give(Say::No));
        let mut all = vec![op(LOAD, 0, 0, ARCH), op(EQUAL, 1, 0, 0xC000_003E), no, op(LOAD, 0, 0, NR), op(AT_LEAST, 0, 1, 0x4000_0000), no];
        let mut own = Vec::new();
        for (say, calls) in CALLS {
            for nr in *calls {
                all.extend([op(EQUAL, 0, 1, *nr), give(*say)]);
            }
        }
        // One argument of a call: `then` where it is one of these, or else `other`.
        let mut asked = |nr: u32, at: u32, these: &[Is], then: libc::sock_filter, other: libc::sock_filter| {
            all.extend([op(EQUAL, 0, these.len() as u8 * 2 + 2, nr), op(LOAD, 0, 0, at)]);
            for one in these {
                let k = match one {
                    Is::This(k) => *k,
                    Is::Itself => {
                        own.push(all.len());
                        0
                    }
                };
                all.extend([op(EQUAL, 0, 1, k), then]);
            }
            all.push(other);
        };
        // kill and tgkill: to itself. prlimit64: its own.
        asked(62, FIRST, &[Is::Itself], yes, no);
        asked(234, FIRST, &[Is::Itself], yes, no);
        asked(302, FIRST, &[Is::This(0), Is::Itself], yes, no);
        // fcntl F_SETOWN, F_SETSIG and F_SETOWN_EX, ioctl FIOSETOWN and SIOCSPGRP: have the system send a signal to somebody.
        // ioctl FS_IOC_SETFLAGS and FS_IOC_FSSETXATTR: what a file is, also of one that is only read.
        asked(72, SECOND, &[Is::This(8), Is::This(10), Is::This(15)], no, yes);
        asked(16, SECOND, &[Is::This(0x8901), Is::This(0x8902), Is::This(0x4008_6602), Is::This(0x401C_5820)], no, yes);
        // clone: a thread, and no program.
        all.extend([op(EQUAL, 0, 5, 56), op(LOAD, 0, 0, FIRST), op(AND, 0, 0, libc::CLONE_THREAD as u32), op(EQUAL, 0, 1, 0), no, yes]);
        // socket and socketpair: a file's, and of the kind that somebody has to come to. One that sends to a name reaches others.
        for nr in [41, 53] {
            all.extend([op(EQUAL, 0, 8, nr), op(LOAD, 0, 0, FIRST), op(EQUAL, 1, 0, libc::AF_UNIX as u32), no, op(LOAD, 0, 0, SECOND), op(AND, 0, 0, 0xF), op(EQUAL, 1, 0, libc::SOCK_STREAM as u32), no, yes]);
        }
        all.push(yes);
        (all, own)
    }

    pub fn start(order: &Order) -> Result<Running> {
        let set = ruleset(order.tool, order.own).map_err(|e| match e.raw_os_error() {
            Some(libc::ENOSYS | libc::EOPNOTSUPP) => no_walls("its Linux has no Landlock, which is there from version 5.13 on unless it is turned off"),
            _ => no_walls(format!("Landlock: {e}")),
        })?;
        let log = File::create(order.log).map_err(|e| Error::new(Code::Io, format!("{}: {e}", order.log.display())))?;
        let same = log.try_clone().map_err(|e| Error::new(Code::Io, e.to_string()))?;
        let mut c = Command::new(order.program);
        c.args(&order.args).env_clear().envs(order.env.iter().map(|(k, v)| (k, v))).current_dir(order.own);
        c.stdin(Stdio::null()).stdout(log).stderr(same);
        crate::together::with_engine(&mut c);
        let (rules, memory, time) = (set.as_raw_fd(), order.memory, order.processor_seconds());
        let (mut calls, own) = filter();
        // SAFETY: between fork and exec there are only calls of the system, with what was made ready before.
        unsafe {
            c.pre_exec(move || {
                let done = |r: libc::c_long| if r == 0 { Ok(()) } else { Err(Io::last_os_error()) };
                let limit = |what, most| {
                    let most = libc::rlimit { rlim_cur: most, rlim_max: most };
                    done(libc::setrlimit(what, &most) as _)
                };
                limit(libc::RLIMIT_DATA, memory)?;
                limit(libc::RLIMIT_FSIZE, super::LARGEST_FILE)?;
                limit(libc::RLIMIT_CORE, 0)?;
                limit(libc::RLIMIT_CPU, time)?;
                libc::setpriority(libc::PRIO_PROCESS as _, 0, 10);
                // Where the engine runs as root the program keeps the name and none of the powers: first what it could ever
                // get back, then what it has. The first is refused to everybody else, who has none to lose.
                for power in 0..64 {
                    libc::prctl(libc::PR_CAPBSET_DROP, power as libc::c_ulong, 0, 0, 0);
                }
                let (head, none) = ([0x2008_0522u32, 0], [0u32; 6]);
                done(libc::syscall(libc::SYS_capset, head.as_ptr(), none.as_ptr()))?;
                if libc::geteuid() == 0 && libc::prctl(libc::PR_CAPBSET_READ, 0, 0, 0, 0) != 0 {
                    return Err(Io::from_raw_os_error(libc::EPERM));
                }
                done(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as _)?;
                // Its own entry under /proc, which there is only now: a library in Blender looks where it lies in memory.
                let itself = libc::open(c"/proc/self".as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
                let rule = Beneath { may: READ_FILE | READ_DIR, folder: itself };
                done(libc::syscall(ADD_RULE, rules, 1, &rule as *const Beneath, 0u32))?;
                done(libc::syscall(RESTRICT_SELF, rules, 0u32))?;
                for at in &own {
                    calls[*at].k = libc::getpid() as u32;
                }
                let program = libc::sock_fprog { len: calls.len() as u16, filter: calls.as_mut_ptr() };
                done(libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program as *const libc::sock_fprog, 0, 0) as _)
            });
        }
        // Whatever fails, also in there, nothing has been started then.
        c.spawn().map(Running).map_err(no_walls)
    }
}

/// Mach services the imported `bsd.sb`/`system.sb` grant that drawing a scene has no need of, denied back by
/// global name so that what the walls leave reachable is as small as Blender will still start with. `trustd` and
/// `trustd.agent` can fetch a URL named in a certificate, which would be a way out past the closed network, so they
/// go first; the rest are telemetry, activity scheduling, and directory and preference lookups. Each name that a
/// machine grants is proven denied by `a_mach_service_off_the_list_is_refused`. Left reachable, because Blender
/// needs them to start on macOS 26 (it draws without them on 15, but on 26 its daemon aborts): the opendirectoryd
/// `libinfo` and `membership` lookups — resolving the user and its groups, identity only, no network or file reach.
/// `trustd`, `runningboard`, `cfprefsd` and the rest stay denied; Blender starts without them, shown on 15 and 26.
#[cfg(target_os = "macos")]
const DENIED: &[&str] = &[
    // A way out: a certificate can name a URL to fetch.
    "com.apple.trustd",
    "com.apple.trustd.agent",
    // Scheduling and lifecycle a lone, short-lived program does not need.
    "com.apple.runningboard",
    "com.apple.xpc.activity.unmanaged",
    // Directory and preference lookups Blender starts without. Its own user/group resolution (opendirectoryd
    // libinfo and membership) is NOT here: macOS 26's Blender daemon needs those to start. cfprefsd is the
    // preference store (a local-name entry is denied beside these).
    "com.apple.system.DirectoryService.libinfo_v1",
    "com.apple.cfprefsd.daemon",
    "com.apple.cfprefsd.agent",
    // Telemetry and diagnostics, already pared in the first pass.
    "com.apple.analyticsd",
    "com.apple.analyticsd.messagetracer",
    "com.apple.diagnosticd",
    "com.apple.osanalytics.osanalyticshelper",
    "com.apple.appsleep",
    "com.apple.dt.automationmode.reader",
];

#[cfg(target_os = "macos")]
mod system {
    use std::fs::File;
    use std::process::{Command, Stdio};

    pub use super::child::{forget, Running};
    use super::*;

    impl Running {
        /// The system sets no limit that holds, so it is looked at.
        pub fn holds(&self) -> Option<u64> {
            // SAFETY: plain numbers, for which zero is a value, and as many bytes as is said.
            unsafe {
                let mut said: libc::proc_taskinfo = std::mem::zeroed();
                let size = std::mem::size_of_val(&said) as i32;
                let got = libc::proc_pidinfo(self.0.id() as i32, libc::PROC_PIDTASKINFO, 0, (&mut said as *mut libc::proc_taskinfo).cast(), size);
                (got == size).then_some(said.pti_resident_size)
            }
        }
    }

    const SANDBOX: &str = "/usr/bin/sandbox-exec";

    /// A folder as the rules name it: where it really is, in quotes.
    fn beneath(folder: &Path) -> Result<String> {
        let real = std::fs::canonicalize(folder).map_err(|e| no_walls(format!("{}: {e}", folder.display())))?;
        let real = real.to_str().filter(|r| !r.contains(['"', '\\', '\n'])).ok_or_else(|| no_walls(format!("the folder {} has a sign in its name that the rules cannot hold", folder.display())))?;
        Ok(format!("(subpath \"{real}\")"))
    }

    pub fn start(order: &Order) -> Result<Running> {
        let (tool, own) = (beneath(order.tool)?, beneath(order.own)?);
        // What of a file's data is not named here is refused. That a file is there, and how large, can be asked.
        // One program and no more, as on the other systems: it starts and forks nothing. Children would evade the
        // memory watch and outlive a cancel, so they are refused, not only contained. The imported profiles grant a
        // broad set of mach services; the catch-all XPC prefix, cfprefsd's local name, and every global name in
        // `DENIED` are taken back, so only what Blender needs to start is left reachable. Rules read last to first,
        // so these denials come after the import and so override it.
        let denied: String = DENIED.iter().map(|s| format!("(global-name \"{s}\")")).collect();
        let rules = format!(
            "(version 1)(deny default)(import \"/System/Library/Sandbox/Profiles/bsd.sb\")\
             (allow sysctl-read)(deny sysctl-read (sysctl-name-prefix \"kern.proc\"))(allow file-read-metadata)(allow signal (target self))\
             (allow process-exec file-map-executable file-read* {tool})\
             (allow file-map-executable file-read* (subpath \"/usr/lib\") (subpath \"/System/Library\") (subpath \"/System/Cryptexes\") (subpath \"/System/Volumes/Preboot/Cryptexes\") (subpath \"/Library/Fonts\"))\
             (allow file-read* file-write* {own})\
             (deny network*)(allow network-bind network-inbound {own})(allow system-socket)\
             (deny process-fork)\
             (deny mach-lookup (xpc-service-name-prefix \"\"))\
             (deny mach-lookup (local-name \"com.apple.cfprefsd.agent\"))\
             (deny mach-lookup {denied})"
        );
        let log = File::create(order.log).map_err(|e| Error::new(Code::Io, format!("{}: {e}", order.log.display())))?;
        let same = log.try_clone().map_err(|e| Error::new(Code::Io, e.to_string()))?;
        let mut c = Command::new(SANDBOX);
        c.arg("-p").arg(rules).arg(order.program).args(&order.args).env_clear().envs(order.env.iter().map(|(k, v)| (k, v))).current_dir(order.own);
        c.stdin(Stdio::null()).stdout(log).stderr(same);
        crate::together::with_engine(&mut c);
        let time = order.processor_seconds();
        // SAFETY: one call of the system between fork and exec.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut c, move || {
                let most = libc::rlimit { rlim_cur: time, rlim_max: time };
                if libc::setrlimit(libc::RLIMIT_CPU, &most) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
            });
        }
        // It runs nothing when it cannot keep to the rules.
        c.spawn().map(Running).map_err(no_walls)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod system {
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;

    use windows_sys::Win32::Foundation::{LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_TIMEOUT};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile};
    use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
        JobObjectBasicUIRestrictions, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
        JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    use super::*;

    pub struct Running {
        process: OwnedHandle,
        job: OwnedHandle,
        /// What Windows keeps of who the program was, for as long as this.
        _who: Nobody,
        place: Option<PathBuf>,
    }

    impl Running {
        pub fn ended(&mut self) -> bool {
            // SAFETY: the handle is ours until this is dropped.
            unsafe { WaitForSingleObject(self.process.as_raw_handle() as HANDLE, 0) != WAIT_TIMEOUT }
        }

        /// The job refuses it more than it may have.
        pub fn holds(&self) -> Option<u64> {
            None
        }

        pub fn writes_too(&self) -> Option<&Path> {
            self.place.as_deref()
        }

        pub fn end(&mut self) {
            // SAFETY: both handles are ours until this is dropped.
            unsafe {
                TerminateJobObject(self.job.as_raw_handle() as HANDLE, 1);
                WaitForSingleObject(self.process.as_raw_handle() as HANDLE, 10_000);
            }
        }
    }

    fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }

    fn last(what: &str) -> Error {
        no_walls(format!("{what}: {}", std::io::Error::last_os_error()))
    }

    /// Who the program is to Windows: nobody that any file or connection was opened to, and for this shot alone.
    /// Windows makes a folder for each of these, where the program can write too. It goes when this is dropped.
    struct Nobody(PSID, Vec<u16>);

    fn name_of(own: &Path) -> String {
        let shot = own.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("Tomada.{}", shot.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(50).collect::<String>())
    }

    /// Remove what Windows kept of a shot whose engine was stopped by force.
    pub fn forget(own: &Path) {
        // SAFETY: the name ends in a zero.
        unsafe { DeleteAppContainerProfile(wide(name_of(own)).as_ptr()) };
    }

    impl Nobody {
        fn new(own: &Path) -> Result<Nobody> {
            let name = wide(name_of(own));
            let mut sid: PSID = std::ptr::null_mut();
            // SAFETY: the names end in a zero, and the answer is put in a pointer of ours.
            let said = unsafe { CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), std::ptr::null(), 0, &mut sid) };
            if said < 0 || sid.is_null() {
                return Err(no_walls(format!("Windows gave no AppContainer ({said:#010x})")));
            }
            Ok(Nobody(sid, name))
        }

        /// As the system's tools write it.
        fn text(&self) -> Result<String> {
            let mut text = std::ptr::null_mut();
            // SAFETY: the text given ends in a zero and is given back.
            unsafe {
                if ConvertSidToStringSidW(self.0, &mut text) == 0 {
                    return Err(last("the AppContainer has no name"));
                }
                let long = (0..).take_while(|n| *text.add(*n) != 0).count();
                let own = String::from_utf16_lossy(std::slice::from_raw_parts(text, long));
                LocalFree(text.cast());
                Ok(own)
            }
        }
    }

    impl Drop for Nobody {
        fn drop(&mut self) {
            // SAFETY: made by the call above, and the name ends in a zero. Its program has ended.
            unsafe {
                FreeSid(self.0);
                DeleteAppContainerProfile(self.1.as_ptr());
            }
        }
    }

    /// Open a folder and all in it to `who`.
    fn open(folder: &Path, who: &str, may: &str) -> Result<()> {
        let icacls = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32").join("icacls.exe");
        let out = Command::new(icacls).arg(folder).arg("/grant").arg(format!("*{who}:(OI)(CI)({may})")).arg("/Q").creation_flags(CREATE_NO_WINDOW).output();
        match out {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(no_walls(format!("{} could not be opened to it: {}", folder.display(), String::from_utf8_lossy(&out.stderr).trim()))),
            Err(e) => Err(no_walls(format!("icacls: {e}"))),
        }
    }

    /// Lets this one file be passed on to a program that is started.
    fn passed(file: &File) -> Result<HANDLE> {
        let handle = file.as_raw_handle() as HANDLE;
        // SAFETY: about a file that is open.
        match unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } {
            0 => Err(last("its output")),
            _ => Ok(handle),
        }
    }

    /// The two things that are said of the program beside the usual.
    struct Attributes(Vec<usize>);

    impl Attributes {
        fn new() -> Result<Attributes> {
            let mut size = 0;
            // SAFETY: asks for the size, then makes a list in a room as large.
            unsafe {
                InitializeProcThreadAttributeList(std::ptr::null_mut(), 2, 0, &mut size);
                let mut room = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
                if InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), 2, 0, &mut size) == 0 {
                    return Err(last("starting it"));
                }
                Ok(Attributes(room))
            }
        }

        /// `value` has to live until the program was started.
        fn say<T: ?Sized>(&mut self, what: u32, value: &T) -> Result<()> {
            // SAFETY: the value is as long as is said.
            match unsafe { UpdateProcThreadAttribute(self.0.as_mut_ptr().cast(), 0, what as usize, (value as *const T).cast(), std::mem::size_of_val(value), std::ptr::null_mut(), std::ptr::null()) } {
                0 => Err(last("shutting it in")),
                _ => Ok(()),
            }
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: made by `new`.
            unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
        }
    }

    pub fn start(order: &Order) -> Result<Running> {
        let who = Nobody::new(order.own)?;
        let name = who.text()?;
        // The program's folder is opened once, to all such programs: there are many files in it, and nothing of the person's.
        const ALL: &str = "S-1-15-2-1";
        let opened = order.tool.join(".opened");
        if std::fs::read_to_string(&opened).ok().as_deref() != Some(ALL) {
            open(order.tool, ALL, "RX")?;
            std::fs::write(&opened, ALL).map_err(|e| Error::new(Code::Io, format!("{}: {e}", opened.display())))?;
        }
        open(order.own, &name, "M")?;

        let io = |e: std::io::Error| Error::new(Code::Io, format!("{}: {e}", order.log.display()));
        let (nothing, log) = (OpenOptions::new().read(true).write(true).open("NUL").map_err(io)?, File::create(order.log).map_err(io)?);
        // Only these two: other calls of the engine may have files open that are meant for somebody else.
        let given = [passed(&nothing)?, passed(&log)?];
        let can = SECURITY_CAPABILITIES { AppContainerSid: who.0, Capabilities: std::ptr::null_mut(), CapabilityCount: 0, Reserved: 0 };
        let mut attributes = Attributes::new()?;
        attributes.say(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &can)?;
        attributes.say(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &given)?;

        let mut line = OsString::new();
        for part in std::iter::once(order.program.as_os_str()).chain(order.args.iter().map(|a| a.as_os_str())) {
            // All of it is made here, and has neither a quote nor a backslash at its end.
            if part.to_string_lossy().contains('"') || part.to_string_lossy().ends_with('\\') {
                return Err(no_walls(format!("{} cannot be passed on", part.to_string_lossy())));
            }
            line.push(if line.is_empty() { "\"" } else { " \"" });
            line.push(part);
            line.push("\"");
        }
        let mut line = wide(line);
        let mut env: Vec<_> = order.env.iter().collect();
        env.sort_by_key(|(k, _)| k.to_ascii_uppercase());
        let mut block: Vec<u16> = Vec::new();
        for (k, v) in env {
            block.extend(k.encode_utf16().chain(['=' as u16]).chain(v.encode_wide()).chain([0]));
        }
        block.push(0);

        // SAFETY: plain numbers and pointers, for which zero is a value. All that is pointed to lives until the call is over,
        // and the handles it gives are owned here at once.
        unsafe {
            let mut how: STARTUPINFOEXW = std::mem::zeroed();
            how.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            how.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            (how.StartupInfo.hStdInput, how.StartupInfo.hStdOutput, how.StartupInfo.hStdError) = (given[0], given[1], given[1]);
            how.lpAttributeList = attributes.0.as_mut_ptr().cast();
            let mut made: PROCESS_INFORMATION = std::mem::zeroed();
            let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW | CREATE_SUSPENDED | BELOW_NORMAL_PRIORITY_CLASS;
            let (program, folder) = (wide(order.program), wide(order.own));
            if CreateProcessW(program.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 1, flags, block.as_ptr().cast(), folder.as_ptr(), &how.StartupInfo, &mut made) == 0 {
                return Err(last("starting it"));
            }
            let (process, thread) = (OwnedHandle::from_raw_handle(made.hProcess), OwnedHandle::from_raw_handle(made.hThread));
            // It has not run yet, and does not before the job holds it.
            let refused = |what: &str| {
                let why = last(what);
                TerminateProcess(made.hProcess, 1);
                why
            };
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(refused("its job"));
            }
            let job = OwnedHandle::from_raw_handle(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_JOB_MEMORY | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.JobMemoryLimit = order.memory as usize;
            let set = SetInformationJobObject(job.as_raw_handle() as HANDLE, JobObjectExtendedLimitInformation, &limits as *const _ as _, std::mem::size_of_val(&limits) as u32);
            // The clipboard, other windows' handles, the desktop, atoms shared between programs, and the system's own
            // settings: the AppContainer may not keep a script off these on its own.
            let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: JOB_OBJECT_UILIMIT_HANDLES | JOB_OBJECT_UILIMIT_READCLIPBOARD | JOB_OBJECT_UILIMIT_WRITECLIPBOARD | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS | JOB_OBJECT_UILIMIT_GLOBALATOMS | JOB_OBJECT_UILIMIT_DESKTOP | JOB_OBJECT_UILIMIT_EXITWINDOWS,
            };
            let set_ui = SetInformationJobObject(job.as_raw_handle() as HANDLE, JobObjectBasicUIRestrictions, &ui as *const _ as _, std::mem::size_of_val(&ui) as u32);
            if set == 0 || set_ui == 0 || AssignProcessToJobObject(job.as_raw_handle() as HANDLE, made.hProcess) == 0 {
                return Err(refused("its job"));
            }
            if ResumeThread(thread.as_raw_handle() as HANDLE) == u32::MAX {
                return Err(refused("starting it"));
            }
            let place = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Packages").join(name_of(order.own)));
            Ok(Running { process, job, _who: who, place })
        }
    }
}

#[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), target_os = "macos", all(windows, target_arch = "x86_64"))))]
mod system {
    use super::*;

    pub struct Running;

    impl Running {
        pub fn ended(&mut self) -> bool {
            true
        }
        pub fn holds(&self) -> Option<u64> {
            None
        }
        pub fn end(&mut self) {}
        pub fn writes_too(&self) -> Option<&Path> {
            None
        }
    }

    pub fn forget(_: &Path) {}

    pub fn start(_: &Order) -> Result<Running> {
        Err(no_walls("there is no Blender for it"))
    }
}

/// The largest file it may write, where the system has a limit for that.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const LARGEST_FILE: u64 = 1 << 30;

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::time::Instant;

    use super::*;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Place {
            let dir = std::env::temp_dir().join(format!("tomada-walls-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for f in ["own", "tool"] {
                std::fs::create_dir_all(dir.join(f)).unwrap();
            }
            std::fs::write(dir.join("secret"), "found\n").unwrap();
            Place(if cfg!(windows) { dir } else { dir.canonicalize().unwrap() })
        }

        /// Run it to its end, and give what it said.
        fn run(&self, program: &Path, tool: &Path, args: &[&str]) -> String {
            let log = self.0.join("log");
            let mut env: Vec<(&'static str, OsString)> = vec![("BASE", self.0.clone().into())];
            env.extend(["SystemRoot", "SystemDrive"].into_iter().filter_map(|k| Some((k, std::env::var_os(k)?))));
            env.push(("LOCALAPPDATA", self.0.join("own").into()));
            let args = args.iter().map(OsString::from).collect();
            let mut walled = Walled::start(&Order { program, args, env, tool, own: &self.0.join("own"), log: &log, memory: 1 << 30, time: Duration::from_secs(60) }).unwrap();
            let began = Instant::now();
            while !walled.ended() && began.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(20));
            }
            walled.end();
            std::fs::read_to_string(log).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Somebody to talk to on this computer, and whether anybody did.
    fn listener() -> (TcpListener, u16) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    }

    #[cfg(unix)]
    #[test]
    fn a_program_gets_out_nowhere() {
        let place = Place::new("out");
        let (listener, port) = listener();
        // Not one of its own, though it lies in its folder.
        std::fs::copy(if cfg!(target_os = "macos") { "/usr/bin/true" } else { "/bin/true" }, place.0.join("own/other")).unwrap();
        let script = format!(
            "echo x > \"$BASE/own/mine\" && echo OWN\n\
             {{ read -r x < \"$BASE/secret\"; }} 2>/dev/null; [ -z \"$x\" ] || echo READ\n\
             {{ echo x > \"$BASE/outside\"; }} 2>/dev/null && echo WROTE\n\
             {{ : <> /dev/tcp/127.0.0.1/{port}; }} 2>/dev/null && echo TALKED\n\
             {{ read -r y < \"/System/Volumes/Data$BASE/secret\"; }} 2>/dev/null; [ -z \"$y\" ] || echo READ\n\
             kill -0 $PPID 2>/dev/null && echo SIGNALLED\n\
             echo END\n\
             ln \"$BASE/secret\" \"$BASE/own/link\" && echo LINKED\n\
             \"$BASE/own/other\" && echo RAN"
        );
        let bash = Path::new("/bin/bash").canonicalize().unwrap();
        let said = place.run(&bash, bash.parent().unwrap(), &["--noprofile", "--norc", "-c", &script]);
        // It starts nothing at all, and the shell gives up there.
        assert!(said.starts_with("OWN\nEND\n") && ["READ", "WROTE", "TALKED", "LINKED", "RAN", "SIGNALLED"].iter().all(|w| !said.contains(w)), "{said}");
        assert!(!place.0.join("outside").exists() && listener.accept().is_err());
    }

    /// The ways round files and sockets, asked of the system itself. Each is one that worked at some time or could.
    #[cfg(target_os = "linux")]
    #[test]
    fn no_call_goes_round_the_walls() {
        use std::os::unix::fs::PermissionsExt;
        let Ok(python) = Path::new("/usr/bin/python3").canonicalize() else { return println!("no python3 here") };
        let place = Place::new("calls");
        let bystander = std::process::Command::new("/bin/sleep").arg("50").spawn();
        let mut bystander = bystander.unwrap();
        let mail = std::os::unix::net::UnixDatagram::bind(place.0.join("mail")).unwrap();
        mail.set_nonblocking(true).unwrap();
        let script = r#"
import ctypes, os, socket, struct, sys
base, other = os.environ['BASE'], int(os.environ['OTHER'])
c = ctypes.CDLL(None, use_errno=True)
c.syscall.restype = ctypes.c_long
def call(nr, *a):
    r = c.syscall(ctypes.c_long(nr), *[ctypes.c_long(x) if isinstance(x, int) else x for x in a])
    if r < 0: raise OSError(ctypes.get_errno(), 'no')
    return r
def attempt(name, work):
    try: work()
    except Exception as e: return
    print('THROUGH', name)
secret = os.path.join(base, 'secret').encode()
def by_owner():
    a, b = socket.socketpair()
    call(72, a.fileno(), 10, 9); call(72, a.fileno(), 8, other)
def by_ioctl():
    a, b = socket.socketpair()
    call(16, a.fileno(), 0x8901, ctypes.byref(ctypes.c_int(other)))
def by_mail():
    a, b = socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM)
    a.sendto(b'here', os.path.join(base, 'mail'))
attempt('fork', lambda: os.fork() or os._exit(0))
attempt('own session', os.setsid)
attempt('own group', lambda: call(109, 0, 0))
attempt('kill', lambda: os.kill(other, 0))
attempt('limits of others', lambda: call(302, other, 0, None, ctypes.create_string_buffer(16)))
attempt('signal by owner', by_owner)
attempt('signal by ioctl', by_ioctl)
attempt('datagram', by_mail)
attempt('truncate', lambda: call(76, secret, 0))
attempt('shared memory', lambda: call(29, 0, 4096, 0o1600))
attempt('message queue', lambda: call(240, b'tomada-walls', 0o102, 0o600, None))
attempt('keys', lambda: call(250, 0, -4, 1))
attempt('device', lambda: os.mknod(os.path.join(base, 'own', 'null'), 0o20600, os.makedev(1, 3)))
attempt('namespace', lambda: call(272, 0x10000000))
os.kill(os.getpid(), 0)
powers = [l for l in open('/proc/self/status') if l.startswith(('CapPrm', 'CapEff', 'CapBnd'))]
if any(int(l.split()[1], 16) for l in powers[:2]): print('THROUGH powers', powers)
f = os.open('/usr/bin/python3', os.O_RDONLY)
os.fchmod(f, 0o777); os.chmod(secret, 0o777); os.utime(secret, (1, 1))
import threading
t = threading.Thread(target=lambda: print('THREAD')); t.start(); t.join()
print('END')
"#;
        let log = place.0.join("log");
        let env = vec![("BASE", place.0.clone().into()), ("OTHER", bystander.id().to_string().into())];
        let args = ["-I", "-c", script].map(OsString::from).to_vec();
        let order = Order { program: &python, args, env, tool: python.parent().unwrap(), own: &place.0.join("own"), log: &log, memory: 1 << 30, time: Duration::from_secs(60) };
        let mut walled = Walled::start(&order).unwrap();
        let began = Instant::now();
        while !walled.ended() && began.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let said = std::fs::read_to_string(&log).unwrap();
        assert_eq!(said, "THREAD\nEND\n");
        assert!(bystander.try_wait().unwrap().is_none(), "the one beside it lives");
        bystander.kill().unwrap();
        bystander.wait().unwrap();
        assert!(mail.recv(&mut [0; 9]).is_err());
        let secret = std::fs::metadata(place.0.join("secret")).unwrap();
        assert!(secret.len() == 6 && secret.permissions().mode() & 0o777 != 0o777 && secret.modified().unwrap().elapsed().unwrap() < Duration::from_secs(60));
    }

    #[cfg(windows)]
    #[test]
    fn a_program_gets_out_nowhere() {
        let place = Place::new("out");
        let (listener, port) = listener();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let tool = place.0.join("tool");
        for name in ["cmd.exe", "curl.exe"] {
            std::fs::copy(system.join(name), tool.join(name)).unwrap();
        }
        let script = "@echo off\r\n\
             (echo x)>\"%BASE%\\own\\mine\" && echo OWN\r\n\
             set /p X=<\"%BASE%\\secret\"\r\n\
             echo [%X%]\r\n\
             copy \"%BASE%\\secret\" \"%BASE%\\own\\copy\"\r\n\
             (echo x)>\"%BASE%\\outside\"\r\n\
             echo END\r\n\
             \"%BASE%\\tool\\curl.exe\" --version && echo RAN\r\n";
        std::fs::write(place.0.join("own").join("t.bat"), script).unwrap();
        let bat = place.0.join("own").join("t.bat");
        let said = place.run(&tool.join("cmd.exe"), &tool, &["/d", "/c", bat.to_str().unwrap()]);
        assert!(said.contains("OWN") && said.contains("END") && !said.contains("found") && !said.contains("RAN"), "{said}");
        assert!(!std::fs::read_to_string(place.0.join("own").join("copy")).unwrap_or_default().contains("found"));
        assert!(!place.0.join("outside").exists());
        let said = place.run(&tool.join("curl.exe"), &tool, &["-sS", "-m", "5", &format!("http://127.0.0.1:{port}/")]);
        assert!(said.contains("curl:") && listener.accept().is_err(), "{said}");
    }

    /// Every service the walls take off the list is refused inside them, and — the control — reachable outside them.
    /// Without that control the test would pass for a service that never existed on the machine. A tiny program of
    /// its own, linked against libSystem alone, so it reads nothing but `/usr/lib`: Python's files would be unreadable
    /// in here. Where there is no compiler it cannot run; on CI, where the walls are the whole point, that is a failure.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mach_service_off_the_list_is_refused() {
        let place = Place::new("mach");
        let src = place.0.join("tool").join("probe.c");
        // dlsym for the lookup so no private header is needed; bootstrap_port is a plain extern in libSystem. The
        // service to ask for is the one argument, so the one program serves every name on the list.
        std::fs::write(&src, "#include <stdio.h>\n#include <dlfcn.h>\n#include <mach/mach.h>\nextern mach_port_t bootstrap_port;\ntypedef int (*look_t)(mach_port_t, const char*, mach_port_t*);\nint main(int c, char** v){look_t look=(look_t)dlsym(RTLD_DEFAULT,\"bootstrap_look_up\");mach_port_t p=0;int d=look?look(bootstrap_port,v[1],&p):-999;printf(\"%d\\n\",d);return 0;}\n").unwrap();
        let bin = place.0.join("tool").join("probe");
        let built = std::process::Command::new("cc").arg(&src).arg("-o").arg(&bin).status();
        if !built.map(|s| s.success()).unwrap_or(false) {
            // A missing compiler must not quietly pass on CI, where this run exists to prove the walls.
            assert!(std::env::var_os("CI").is_none(), "no cc to build the mach probe, and this is CI");
            return println!("no cc here");
        }
        // What libSystem returns for the lookup when the sandbox stands between it and the service.
        const NOT_PERMITTED: &str = "1100";
        let code = |name: &str, walled: bool| -> String {
            let said = if walled {
                place.run(&bin, bin.parent().unwrap(), &[name])
            } else {
                let out = std::process::Command::new(&bin).arg(name).output().unwrap();
                String::from_utf8_lossy(&out.stdout).into_owned()
            };
            said.split_whitespace().next().unwrap_or("").to_string()
        };
        let mut proven = 0;
        for &name in DENIED {
            // The control: a service the machine does not grant at all answers the same walled or not, so it proves
            // nothing and is skipped. Only a name reachable without the walls is held to being refused inside them.
            if code(name, false) != "0" {
                println!("{name}: not reachable unwalled on this machine, skipped");
                continue;
            }
            assert_eq!(code(name, true), NOT_PERMITTED, "{name} was not refused inside the walls");
            proven += 1;
        }
        assert!(proven > 0, "no denied service was reachable unwalled, so nothing was proven");
    }

    #[test]
    fn it_ends_when_told() {
        let place = Place::new("ends");
        #[cfg(unix)]
        let (program, args) = (Path::new("/bin/bash").canonicalize().unwrap(), vec!["-c".to_string(), "while :; do :; done".to_string()]);
        #[cfg(windows)]
        let (program, args) = {
            let to = place.0.join("tool").join("cmd.exe");
            std::fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("cmd.exe"), &to).unwrap();
            let bat = place.0.join("own").join("t.bat");
            std::fs::write(&bat, "@echo off\r\n:on\r\ngoto on\r\n").unwrap();
            (to, vec!["/d".to_string(), "/c".to_string(), bat.to_str().unwrap().to_string()])
        };
        let log = place.0.join("log");
        // Windows starts nothing in an AppContainer that has no LOCALAPPDATA.
        let env = ["SystemRoot", "SystemDrive"].into_iter().filter_map(|k| Some((k, std::env::var_os(k)?))).chain([("LOCALAPPDATA", place.0.join("own").into())]).collect();
        let order = Order { program: &program, args: args.iter().map(OsString::from).collect(), env, tool: program.parent().unwrap(), own: &place.0.join("own"), log: &log, memory: 1 << 30, time: Duration::from_secs(60) };
        let mut walled = Walled::start(&order).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!walled.ended(), "{}", std::fs::read_to_string(&log).unwrap_or_default());
        let began = Instant::now();
        walled.end();
        assert!(walled.ended() && began.elapsed() < Duration::from_secs(5));
    }
}
