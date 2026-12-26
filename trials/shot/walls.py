"""Run a program between walls: it reads what it is given, writes in one folder, and has no network. Per system.

    python walls.py [--read <folder>]... --write <folder> -- <command>...

WALLS_SOCKETS=1 lets a program talk to its own parts through socket files, as Baku has to.

Linux: Landlock for files, seccomp for every kind of socket. Mac: sandbox-exec. Windows: an AppContainer in a job.
A trial of what each system lets a program do for another without a password or an install.
"""
import ctypes
import os
import pathlib
import struct
import subprocess
import sys


def linux(read, write, command):
    libc = ctypes.CDLL(None, use_errno=True)

    def call(number, *a):
        got = libc.syscall(ctypes.c_long(number), *a)
        if got < 0:
            raise OSError(ctypes.get_errno(), f"system call {number}")
        return got

    version = call(444, None, ctypes.c_size_t(0), ctypes.c_uint(1))
    files = (1 << {1: 13, 2: 14, 3: 15, 4: 15}.get(version, 16)) - 1
    # ruleset: files, TCP (from 4), signals and abstract sockets (from 6)
    rules = struct.pack("QQQ", files, 3 if version >= 4 else 0, 3 if version >= 6 else 0)[:8 if version < 4 else 16 if version < 6 else 24]
    fd = call(444, rules, ctypes.c_size_t(len(rules)), ctypes.c_uint(0))
    only_read = 1 | 4 | 8  # execute, read a file, list a folder
    only_file = 1 | 2 | 4 | (1 << 14) | (1 << 15)
    given = [(p, only_read) for p in ["/usr", "/lib", "/lib64", "/bin", "/etc", "/proc", "/sys", *read]] + [("/dev", only_read | 2 | (1 << 15)), (write, files)]
    for path, may in given:
        if not os.path.exists(path):
            continue
        at = os.open(path, os.O_PATH | os.O_CLOEXEC)
        may &= files if os.path.isdir(path) else files & only_file
        call(445, ctypes.c_int(fd), ctypes.c_int(1), struct.pack("=Qi", may, at), ctypes.c_uint(0))
        os.close(at)
    if libc.prctl(38, 1, 0, 0, 0):
        raise OSError(ctypes.get_errno(), "no new privileges")
    call(446, ctypes.c_int(fd), ctypes.c_uint(0))

    # No socket of any kind (a path to the desktop's bus is a way out), no io_uring (it opens sockets by itself).
    arch, socket = {"x86_64": (0xC000003E, 41), "aarch64": (0xC00000B7, 198)}[os.uname().machine]
    load, equal, above, give = 0x20, 0x15, 0x35, 0x06
    allow, refuse = 0x7FFF0000, 0x00050000 | 1
    own = os.environ.get("WALLS_SOCKETS")
    steps = [(load, 0, 0, 4), (equal, 1, 0, arch), (give, 0, 0, refuse), (load, 0, 0, 0), (above, 3, 0, 0x40000000), (equal, 2, 0, socket), (equal, 1, 0, 425), (give, 0, 0, allow), (give, 0, 0, refuse)]
    if own:
        steps = [*steps[:4], (above, 4, 0, 0x40000000), (equal, 3, 0, 425), (equal, 0, 3, socket), (load, 0, 0, 16), (equal, 1, 0, 1), (give, 0, 0, refuse), (give, 0, 0, allow)]
    code = ctypes.create_string_buffer(b"".join(struct.pack("HBBI", *s) for s in steps))

    class Program(ctypes.Structure):
        _fields_ = [("n", ctypes.c_ushort), ("code", ctypes.c_void_p)]

    if libc.prctl(22, 2, ctypes.byref(Program(len(steps), ctypes.addressof(code))), 0, 0):
        raise OSError(ctypes.get_errno(), "seccomp")
    print(f"walls: Landlock {version}, seccomp", flush=True)
    os.execvp(command[0], command)


def mac(read, write, command):
    def under(paths):
        return " ".join(f'(subpath "{os.path.realpath(p)}")' for p in paths)

    graphics = '(allow iokit-open)(allow mach-lookup (global-name "com.apple.MTLCompilerService") (global-name-prefix "com.apple.gpu"))(allow file-read* (subpath "/private/var/db/CVMS"))' if os.environ.get("WALLS_GRAPHICS") else ""
    sockets = f"(allow network-bind network-outbound network-inbound (subpath \"{os.path.realpath(write)}\"))(allow system-socket)" if os.environ.get("WALLS_SOCKETS") else ""
    profile = f"""(version 1)(deny default)(import "/System/Library/Sandbox/Profiles/bsd.sb")
(allow process-fork)(allow signal (target same-sandbox))(allow sysctl-read)(allow file-read-metadata)
(allow process-exec file-read* file-map-executable {under([*read, "/usr/lib", "/usr/bin", "/bin", "/System", "/Library/Frameworks", "/Library/Fonts"])})
(allow file-read* file-write* {under([write])}){graphics}
(deny network*){sockets}"""
    os.execv("/usr/bin/sandbox-exec", ["sandbox-exec", "-p", profile, *command])


def windows(read, write, command):
    from ctypes import wintypes as w
    k, env, adv = ctypes.WinDLL("kernel32", use_last_error=True), ctypes.WinDLL("userenv"), ctypes.WinDLL("advapi32")
    sid, name = ctypes.c_void_p(), "tomada.shot.trial"
    got = env.CreateAppContainerProfile(name, name, name, None, 0, ctypes.byref(sid)) & 0xFFFFFFFF
    if got == 0x800700B7:
        got = env.DeriveAppContainerSidFromAppContainerName(name, ctypes.byref(sid)) & 0xFFFFFFFF
    if got:
        raise OSError(f"AppContainer: {got:#x}")
    text = w.LPWSTR()
    adv.ConvertSidToStringSidW(sid, ctypes.byref(text))
    for folders, may in ((read, "RX"), ([write], "M")):
        for f in folders:
            subprocess.run(["icacls", str(f), "/grant", f"*{text.value}:(OI)(CI)({may})", "/Q"], check=True, stdout=subprocess.DEVNULL)

    class Startup(ctypes.Structure):
        _fields_ = [("cb", w.DWORD), ("a", w.LPWSTR * 3), ("n", w.DWORD * 8), ("show", w.WORD), ("r", w.WORD), ("r2", ctypes.c_void_p), ("std", w.HANDLE * 3), ("attributes", ctypes.c_void_p)]

    class Process(ctypes.Structure):
        _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]

    class Can(ctypes.Structure):
        _fields_ = [("sid", ctypes.c_void_p), ("list", ctypes.c_void_p), ("n", w.DWORD), ("r", w.DWORD)]

    k.CreateJobObjectW.restype = k.GetStdHandle.restype = w.HANDLE
    can, size = Can(sid, None, 0, 0), ctypes.c_size_t()
    k.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(size))
    room = ctypes.create_string_buffer(size.value)
    k.InitializeProcThreadAttributeList(room, 1, 0, ctypes.byref(size))
    if not k.UpdateProcThreadAttribute(room, 0, ctypes.c_size_t(0x20009), ctypes.byref(can), ctypes.c_size_t(ctypes.sizeof(can)), None, None):
        raise ctypes.WinError(ctypes.get_last_error())
    start, made = Startup(), Process()
    start.cb, start.attributes = ctypes.sizeof(start), ctypes.addressof(room)
    start.n[7] = 0x100  # its three streams are ours
    for i, which in enumerate((-10, -11, -12)):
        start.std[i] = k.GetStdHandle(which)
        k.SetHandleInformation(w.HANDLE(start.std[i]), 1, 1)
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
    # extended start, no window, held until it is in the job
    if not k.CreateProcessW(None, line, None, None, True, 0x80000 | 0x08000000 | 4, None, None, ctypes.byref(start), ctypes.byref(made)):
        raise ctypes.WinError(ctypes.get_last_error())
    job, limits = k.CreateJobObjectW(None, None), ctypes.create_string_buffer(144)
    struct.pack_into("I", limits, 16, 0x2000)  # everything in it ends with us
    if not k.SetInformationJobObject(w.HANDLE(job), 9, limits, 144) or not k.AssignProcessToJobObject(w.HANDLE(job), w.HANDLE(made.process)):
        raise ctypes.WinError(ctypes.get_last_error())
    k.ResumeThread(w.HANDLE(made.thread))
    k.WaitForSingleObject(w.HANDLE(made.process), 0xFFFFFFFF)
    code = w.DWORD()
    k.GetExitCodeProcess(w.HANDLE(made.process), ctypes.byref(code))
    sys.exit(code.value)


if __name__ == "__main__":
    split = sys.argv.index("--")
    asked, command = sys.argv[1:split], sys.argv[split + 1:]
    read = [b for a, b in zip(asked, asked[1:]) if a == "--read"]
    write = asked[asked.index("--write") + 1]
    pathlib.Path(write).mkdir(parents=True, exist_ok=True)
    {"linux": linux, "darwin": mac, "win32": windows}[sys.platform](read, write, command)
