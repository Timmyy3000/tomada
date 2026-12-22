"""The open decoder (dec.c) against the ffmpeg program the app ships.

check.py make DIR            films that are awkward to seek in, made up
check.py same FILE...        the same pixels, frame by frame, inside and in the helper
check.py safe DIR            what must be refused, and what happens when the helper dies
check.py speed FILE...       jumps and reading on, against a new program for each jump

SHIPPED: the shipped ffmpeg.exe, ffprobe.exe beside it. FF: the LGPL shared build that dec.c was built with.
"""
import ctypes as C, hashlib, http.server, json, mmap, os, random, secrets, statistics as st, subprocess, sys, threading, time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
SHIPPED, FF = os.environ["SHIPPED"], os.environ["FF"]
PROBE = os.path.join(os.path.dirname(SHIPPED), "ffprobe.exe")
BIN = os.path.join(FF, "bin")
LOW = 0x4000  # below normal priority
NONE = -(2**63)
ROOM = 1 << 25
FORMATS = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,wav,mp3,flac,aac,ogg,mpegts,avi,aiff,w64"
LIMITS = ["-format_whitelist", FORMATS, "-protocol_whitelist", "file"]


class Inside:
    def __init__(s):
        os.add_dll_directory(BIN)
        s.l = C.CDLL(os.path.join(HERE, "dec.dll"))
        s.l.dec_open.restype = C.c_void_p
        s.l.dec_open.argtypes = [C.c_char_p] * 3 + [C.c_int, C.POINTER(C.c_int)]
        s.l.dec_frame.argtypes = [C.c_void_p, C.c_int64, C.c_int64, C.c_void_p, C.c_int64] + [C.POINTER(C.c_int)] * 3
        s.l.dec_next.argtypes = [C.c_void_p, C.c_int, C.c_void_p, C.c_int64] + [C.POINTER(C.c_int)] * 3
        s.l.dec_close.argtypes = [C.c_void_p]
        s.b, s.d = (C.c_uint8 * ROOM)(), None

    def open(s, f, flt, threads=8):
        why = C.c_int()
        s.d = s.l.dec_open(f.encode(), flt.encode(), FORMATS.encode(), threads, why)
        return 0 if s.d else why.value

    def frame(s, pts, nth):
        w, h, n = C.c_int(), C.c_int(), C.c_int()
        r = s.l.dec_frame(s.d, NONE if pts is None else pts, nth, s.b, ROOM, w, h, n)
        s.n = n.value
        return r if r else bytes(memoryview(s.b)[: w.value * h.value * 3])

    def next(s, k):
        w, h, n = C.c_int(), C.c_int(), C.c_int()
        r = s.l.dec_next(s.d, k, s.b, ROOM, w, h, n)
        return r if r else bytes(memoryview(s.b)[: w.value * h.value * 3])

    def close(s):
        s.l.dec_close(s.d)


class Helper:
    def __init__(s):
        name = "tomada-" + secrets.token_hex(16)
        s.m = mmap.mmap(-1, ROOM, tagname=name)
        env = {**os.environ, "PATH": BIN + ";" + os.environ["PATH"]}
        s.p = subprocess.Popen([os.path.join(HERE, "dec.exe"), name, str(ROOM)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=LOW, env=env)

    def ask(s, line):
        s.p.stdin.write(line.encode() + b"\n")
        s.p.stdin.flush()
        a = s.p.stdout.readline()
        if not a:
            raise RuntimeError("the helper ended")
        return [int(x) for x in a.split()]

    def open(s, f, flt, threads=8):
        return s.ask(f"o 1 {threads}\n{f}\n{flt}\n{FORMATS}")[0]

    def frame(s, pts, nth):
        r, w, h, s.n = s.ask(f"f 1 {'-' if pts is None else pts} {nth}")
        return r if r else s.m[: w * h * 3]

    def next(s, k):
        r, w, h, s.n = s.ask(f"n 1 {k}")
        return r if r else s.m[: w * h * 3]

    def close(s):
        s.p.stdin.close()
        return s.p.wait(10)


def index(f):
    """Size, timestamps in display order, time base and the engine's colour filter (media.rs, read_as and to_rgb)."""
    show = "stream=width,height,color_space,time_base:frame=best_effort_timestamp"
    j = json.loads(subprocess.run([PROBE, "-v", "error", *LIMITS, "-select_streams", "v:0", "-show_entries", show, "-of", "json", f], capture_output=True, text=True).stdout)
    s = j["streams"][0]
    h, said = s["height"], s.get("color_space", "unknown")
    m = {"unknown": "bt709" if h >= 720 else "bt601", "smpte170m": "bt601", "bt470bg": "bt601", "bt709": "bt709", "bt2020nc": "bt2020"}.get(said)
    n, d = map(int, s["time_base"].split("/"))
    return s["width"], h, [x.get("best_effort_timestamp") for x in j["frames"]], n / d, f"scale={f'in_color_matrix={m}:' if m else ''}flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24"


def today(f, flt, k, p, tb, threads=()):
    """Frame k as the engine asks a new program for it (media.rs, pick)."""
    seek, pick = [], f"select='between(n\\,{k}\\,{k})'"
    if k and p[k] is not None:
        us = int(p[k] * tb * 1e6 // 1)
        seek = ["-copyts", "-seek_timestamp", "1", "-noaccurate_seek", "-ss", f"{us / 1e6:.6f}"]
        pick = f"select='st(0\\,max(ld(0)\\,eq(pts\\,{p[k]})))*lte(pts\\,{p[k]})'"
    c = [SHIPPED, "-nostdin", "-v", "error", "-noautorotate", *threads, *seek, *LIMITS, "-i", f, "-map", "0:v:0", "-vf", f"{pick},{flt}", "-fps_mode", "passthrough", "-frames:v", "1", "-f", "rawvideo", "-"]
    out = subprocess.run(c, capture_output=True, creationflags=LOW).stdout
    return out or (today(f, flt, k, [None] * len(p), tb, threads) if seek else out)


def same(f):
    w, h, p, tb, flt = index(f)
    n = len(p)
    rnd = random.Random(7)
    on = [n // 4 + i for i in (0, 1, 2, 5, 9)]  # read on from the first, some left out
    ks = [0, 1, n - 1, n - 2, *rnd.sample(range(n), min(n, 14)), *range(n // 2, n // 2 + 5), 0, n // 3]
    with ThreadPoolExecutor(2) as pool:
        want = dict(zip(set(ks + on), pool.map(lambda k: hashlib.sha256(today(f, flt, k, p, tb)).digest(), set(ks + on))))
    bad = []
    for kind in (Inside, Helper):
        d = kind()
        r = d.open(f, flt)
        for k, step in [(k, 0) for k in ks] + [(on[0], 0)] + [(b, b - a) for a, b in zip(on, on[1:])]:
            got = r or (d.next(step) if step else d.frame(p[k], k))
            if isinstance(got, int) or len(got) != w * h * 3 or hashlib.sha256(got).digest() != want[k]:
                bad.append((kind.__name__, k, got if isinstance(got, int) else "pixels"))
        d.close()
    steps = len({b - a for a, b in zip(p, p[1:])}) if None not in p else "no times"
    print(f"{'ok ' if not bad else 'BAD'} {os.path.basename(f):16} {w}x{h}, {n} frames, {steps} different steps, {len(ks)} asked, twice", bad[:6], flush=True)
    if bad:
        k = bad[0][1]
        print("    today's program with 1, 2, 4 and 8 threads, frame", k, [hashlib.sha256(today(f, flt, k, p, tb, ("-threads", str(t)))).hexdigest()[:6] for t in (1, 2, 4, 8, 8)], flush=True)
    return not bad or f.endswith("hurt.mp4")  # a damaged film: told, not counted


def make(to):
    os.makedirs(to, exist_ok=True)
    src = lambda size, s=6, rate="30000/1001": ["-f", "lavfi", "-i", f"testsrc2=size={size}:rate={rate}:duration={s},noise=alls=12:allf=t:all_seed=3"]
    x = ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"]
    ts = [*x, "-bf", "3", "-g", "60", "-f", "mpegts"]
    a = lambda n: os.path.join(to, n)
    jobs = {
        "plain.mp4": [*src("1920x1080", 3), *x, "-bf", "2", "-g", "15", "-colorspace", "bt709"],
        "long.mp4": [*src("640x360", 14), *x, "-bf", "3", "-g", "400"],
        "uneven.mp4": [*src("640x360"), "-vf", "select='not(mod(n,7))+gt(mod(n,5),1)',setpts='PTS+mod(N,3)*200'", "-fps_mode", "vfr", *x, "-bf", "3", "-g", "60"],
        "open.ts": [*src("640x360"), *ts, "-x264-params", "open-gop=1"],
        "wrap.ts": [*src("640x360"), *ts, "-output_ts_offset", "95440"],
        "vp9.webm": [*src("640x360", 4), "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-g", "60"],
        "odd444.mp4": [*src("641x361", 3), "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv444p"],
        "ten.mp4": [*src("640x360", 4), "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le", "-x265-params", "log-level=error"],
        "grey.mkv": [*src("720x404", 3), "-c:v", "ffv1", "-pix_fmt", "gray"],
        "full.avi": [*src("640x360", 3), "-c:v", "mjpeg", "-q:v", "4", "-pix_fmt", "yuvj420p"],
    }
    run = lambda args, n: subprocess.run([SHIPPED, "-nostdin", "-v", "error", "-y", *args, a(n)], check=True, creationflags=LOW)
    for n, args in jobs.items():
        run(args, n)
    run(["-ss", "2.3", "-i", a("long.mp4"), "-c", "copy"], "cut.mp4")  # an edit list: pictures before the start
    run(["-display_rotation", "90", "-i", a("plain.mp4"), "-c", "copy"], "turned.mp4")
    b = open(a("open.ts"), "rb").read()
    at = len(b) // 3 // 188 * 188
    open(a("middle.ts"), "wb").write(b[at:])  # begins between two key pictures
    hurt = bytearray(open(a("long.mp4"), "rb").read())
    for i in range(len(hurt) // 2, len(hurt) // 2 + 60000, 997):
        hurt[i] ^= 0xFF
    open(a("hurt.mp4"), "wb").write(hurt)


def safe(d):
    asked, ok = [], True

    class Hear(http.server.BaseHTTPRequestHandler):
        def do_GET(s):
            asked.append(s.path)
            s.send_error(404)

        def log_message(s, *_):
            pass

    web = http.server.HTTPServer(("127.0.0.1", 0), Hear)
    threading.Thread(target=web.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{web.server_port}/x.ts"
    a = lambda n: os.path.join(d, n)
    open(a("list.mp4"), "w").write("ffconcat version 1.0\nfile open.ts\n")
    open(a("hls.mp4"), "w").write(f"#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:5,\n{url}\n#EXT-X-ENDLIST\n")
    open(a("empty.mp4"), "w").close()
    open(a("noise.mp4"), "wb").write(random.Random(1).randbytes(90000))

    def say(what, good):
        nonlocal ok
        ok = ok and good
        print("ok " if good else "BAD", what, flush=True)

    for f in (a("list.mp4"), a("hls.mp4"), a("empty.mp4"), a("noise.mp4"), url, "concat:" + a("open.ts"), a("nothing.mp4")):
        h = Helper()
        r = h.open(f, "format=rgb24")
        say(f"refused: {os.path.basename(f)} ({r})", r < 0)
        h.close()
    say("no address was asked for", not asked)
    f = a("long.mp4")
    _, _, p, _, flt = index(f)
    h = Helper()
    h.open(f, flt)
    first = h.frame(p[200], 200)
    say("a picture past the end is an error, and the next is right", h.frame(p[-1] + 10**7, len(p) + 5) < 0 and h.frame(p[200], 200) == first)
    h.p.kill()
    try:
        h.frame(p[9], 9)
        say("a helper that died is noticed", False)
    except (RuntimeError, OSError):
        say("a helper that died is noticed", True)
    h = Helper()
    h.open(f, flt)
    say("a new one gives the same picture", h.frame(p[200], 200) == first)
    say("it ends when the engine is gone", h.close() == 0)
    return ok


def speed(f):
    w, h, p, tb, flt = index(f)
    name, rnd = os.path.basename(f), random.Random(7)
    ks = [rnd.randrange(1, len(p)) for _ in range(40)]
    ms = lambda t: 1e3 * (time.perf_counter() - t)
    for kind in (Inside, Helper):
        for threads in (4, 8, 0):
            d, js, ns, on = kind(), [], [], []
            t = time.perf_counter()
            assert d.open(f, flt, threads) == 0
            d.frame(p[5], 5)
            opened = ms(t)
            for k in ks:
                t = time.perf_counter()
                assert isinstance(d.frame(p[k], k), bytes)
                js.append(ms(t))
                ns.append(d.n)
            a = len(p) // 3
            d.frame(p[a], a)
            t = time.perf_counter()
            for k in range(a + 1, a + 61):
                d.frame(p[k], k)
            js.sort()
            if kind is Helper:
                m = (C.c_size_t * 10)()  # PROCESS_MEMORY_COUNTERS_EX: PrivateUsage is the last
                C.windll.psapi.GetProcessMemoryInfo(C.c_void_p(int(d.p._handle)), m, C.sizeof(m))
                held = f", {m[9] / 1e6:.0f} MB"
            else:
                held = ""
            print(f"{name}: {kind.__name__:6} {threads or 'all':>3} threads: open and first {opened:4.0f} | jump median {st.median(js):5.1f}, 90% {js[35]:5.1f}, worst {js[-1]:5.1f} ms, {st.median(ns):.0f} decoded | reading on {ms(t) / 60:.2f} ms a frame{held}", flush=True)
            d.close()
    js = []
    for k in ks[:15]:
        t = time.perf_counter()
        assert len(today(f, flt, k, p, tb)) == w * h * 3
        js.append(ms(t))
    print(f"{name}: today, a new program: jump median {st.median(js):5.1f}, worst {max(js):5.1f} ms", flush=True)
    return True


if __name__ == "__main__":
    what, args = sys.argv[1], sys.argv[2:]
    if what == "make":
        make(args[0])
    else:
        sys.exit(0 if all([{"same": same, "safe": safe, "speed": speed}[what](x) for x in args]) else 1)
