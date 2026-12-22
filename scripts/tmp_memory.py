import subprocess, sys, time, os
FF = sys.argv[1]
def run(*a): subprocess.run([FF, "-hide_banner", "-nostdin", "-v", "error", "-y", *a], check=True)
def held(pid):
    if os.name == "nt":
        out = subprocess.run(["powershell", "-NoProfile", "-Command", f"$p=Get-Process -Id {pid}; \"$($p.PrivateMemorySize64) $($p.WorkingSet64) $($p.Threads.Count)\""], capture_output=True, text=True).stdout.split()
        return "private %d MB, working set %d MB, %s threads" % (int(out[0]) >> 20, int(out[1]) >> 20, out[2])
    s = {l.split(":")[0]: l.split()[1] for l in open(f"/proc/{pid}/smaps_rollup") if ":" in l and "kB" in l}
    return "pss %d MB, anon %d MB" % (int(s["Pss"]) >> 10, int(s["Pss_Anon"]) >> 10)
print(subprocess.run([FF, "-version"], capture_output=True, text=True).stdout.splitlines()[0], os.cpu_count(), "cores", flush=True)
sizes = {"1920x1080": 1920*1080, "3840x2160": 3840*2160}
for s in sizes: run("-f", "lavfi", "-i", f"testsrc2=size={s}:rate=30:duration=3", "-c:v", "libx264", "-preset", "veryfast", "-refs", "4", "-bf", "3", "-g", "60", "-pix_fmt", "yuv420p", f"{s}.mp4")
SEL = "select='st(0\\,max(ld(0)\\,eq(pts\\,5120)))*lte(pts\\,45568)'"
SC = "scale=flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24"
SEEK = ["-copyts", "-seek_timestamp", "1", "-noaccurate_seek", "-ss", "0.333333"]
def one(name, size, bpp, before, vf, after, env=None, frames=30):
    cmd = [FF, "-hide_banner", "-nostdin", "-v", "error", *before, *SEEK, "-i", f"{size}.mp4", "-map", "0:v:0", *(["-vf", vf] if vf else []), "-fps_mode", "passthrough", "-frames:v", "80", *after, "-f", "rawvideo", "-"]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env={**os.environ, **(env or {})}, bufsize=0)
    want = int(sizes[size] * bpp) * frames
    t = time.time()
    while want > 0:
        got = p.stdout.read(min(want, 1 << 20))
        if not got: break
        want -= len(got)
    took = time.time() - t
    time.sleep(1.2)
    print(f"memory test {size} {name}: {held(p.pid) if p.poll() is None else 'ended ' + p.stderr.read().decode()[-300:]}; {frames} frames in {took*1000:.0f} ms", flush=True)
    p.kill(); p.wait()
V = f"{SEL},{SC}"
O = ["-threads", "1", "-thread_queue_size", "1"]
for size in sizes:
    for t in ("1", "2", "4", "8"): one(f"now, {t} threads", size, 3, ["-filter_threads", "2", "-threads", t], V, O)
    one("before all this, 8 threads", size, 3, ["-threads", "8"], V, [])
    one("ffmpeg's own threads", size, 3, [], V, [])
    B = ["-filter_threads", "1", "-threads", "1"]
    one("filter 1", size, 3, B, V, O)
    one("no filter, yuv", size, 1.5, B, None, O)
    one("yuv through select", size, 1.5, B, SEL, O)
    one("max muxing 1", size, 3, B, V, O + ["-max_muxing_queue_size", "1"])
    one("one arena", size, 3, B, V, O, {"MALLOC_ARENA_MAX": "1"})
    one("mmap", size, 3, B, V, O, {"MALLOC_MMAP_THRESHOLD_": "1000000", "MALLOC_TRIM_THRESHOLD_": "1000000"})
    one("mmap, 4 threads", size, 3, ["-filter_threads", "2", "-threads", "4"], V, O, {"MALLOC_MMAP_THRESHOLD_": "1000000"})
    one("complex graph 1", size, 3, ["-filter_complex_threads", "1", *B], V, O)
    one("frame 1", size, 3, B, V, O, frames=1)
