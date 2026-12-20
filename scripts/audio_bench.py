#!/usr/bin/env python3
"""Time the sound path against a real tomada-mcp process, using nothing but
MCP over stdio, and the same stages through the SDK. Standard library only;
needs ffmpeg on PATH.

    cargo build --release --bins --examples
    python3 scripts/audio_bench.py --server target/release/tomada-mcp \\
        --bench target/release/examples/audio_bench --root out/audio-bench

The root must not exist yet. It receives two workspaces, `mcp` and `sdk`, each
with eight generated 91-second sources (stereo and mono; WAV, FLAC, AAC, MP3
and Vorbis), a project, the decoded-sound cache and the mixes.

The question: in a 90-second mix of eight tracks, how long from changing the
level of one word to having that stretch of the mix on disk? A word is 350 ms
of the `voice` clip and a preview is the word with 100 ms on each side. The
clock runs over `edit_apply` and `render_audio` and nothing else. Loudness of
the whole programme is timed on its own and is not part of that number.

Stages, each through MCP and (unless --skip-sdk) through the SDK example:

  1. the whole mix with an empty cache, with a full one, and without a cache;
  2. --edits edits of a word, each followed by a preview of that word;
  3. audio_measure of the whole programme, and render_audio at a loudness
     target, for the whole programme and for a preview range;
  4. --restarts new processes, each doing one edit and one preview first thing,
     with the decoded sound already on disk;
  5. one new process each for the whole mix, a measurement and a levelled mix,
     to read how much memory each needs (VmHWM of that process, Linux only);
  6. ten more edits after the history has grown to each of --history
     revisions. This is late so that nothing above it is slowed by a long
     history;
  7. stage 4 again on the long history: the first call of a new process
     rebuilds and checks every revision.

Each stage is timed twice: by the clock (`_ms`), and as processor time of the
engine's thread (`_cpu_ms`, Linux only), which leaves out waiting for a
processor or a disk and so is not stretched by a busy machine. Stages that
share work between threads also give the processor time of the whole process
(`_process_cpu_ms`, in steps of 10 ms). The 200 ms
target is about the clock; quote the processor time beside it when the
machine was not idle.

It prints everything as JSON. The times are for this machine and this build
only; say which build (--label) when you quote them.
"""
import argparse, json, math, os, pathlib, platform, shutil, subprocess, sys, time

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from demo import Mcp

P = "bench.toma"
SECONDS, WORDS, WORD_MS, MARGIN_MS = 90, 40, 350, 100


def ms_time(ms):
    return f"{ms}/1000"


def stats(values):
    if not values:
        return None
    v = sorted(values)
    n = len(v)
    median = v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2
    p95 = v[min(n, max(1, math.ceil(0.95 * n))) - 1]  # nearest rank
    return {"n": n, "min": round(v[0], 2), "median": round(median, 2), "p95": round(p95, 2), "max": round(v[-1], 2), "mean": round(sum(v) / n, 2)}


def peak_rss_kb(pid):
    try:
        for line in pathlib.Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1])
    except OSError:
        pass
    return None


def cpu_ms(pid):
    """Milliseconds the server's one thread has run on a processor (Linux). Waiting
    for a processor or a disk is not in it, so a busy machine does not stretch it."""
    try:
        return int(pathlib.Path(f"/proc/{pid}/schedstat").read_text().split()[0]) / 1e6
    except (OSError, ValueError, IndexError):
        return 0.0


def process_cpu_ms(pid):
    """The same for every thread of the server, in steps of 10 ms: for the stages
    that share work between threads."""
    try:
        fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK")
    except (OSError, ValueError, IndexError):
        return 0.0


def load_average():
    try:
        return os.getloadavg()[0]
    except OSError:
        return None


def word(i):
    start = 2000 + (i % WORDS) * 2000
    return start, start + WORD_MS


def preview_range(i):
    start, end = word(i)
    return {"start": ms_time(start - MARGIN_MS), "end": ms_time(end + MARGIN_MS)}


class Bench:
    """One server process and the head of the project it edits."""

    def __init__(self, server, root, head=0, counter=0):
        t0 = time.perf_counter()
        self.mcp = Mcp(server, str(root), cache=True)
        self.start_ms = (time.perf_counter() - t0) * 1000
        self.head, self.counter = head, counter

    def timed(self, tool, **arguments):
        pid = self.mcp.proc.pid
        t0, c0, p0 = time.perf_counter(), cpu_ms(pid), process_cpu_ms(pid)
        result = self.mcp.call(tool, **arguments)
        ms = (time.perf_counter() - t0) * 1000
        self.cpu, self.process_cpu = cpu_ms(pid) - c0, process_cpu_ms(pid) - p0  # of the newest call
        return result, ms

    def repeat(self, reps, tool, **arguments):
        times, result, self.cpus, self.process_cpus = [], None, [], []
        for _ in range(max(1, reps)):
            result, ms = self.timed(tool, **arguments)
            times.append(ms)
            self.cpus.append(self.cpu)
            self.process_cpus.append(self.process_cpu)
        return times, result

    def next_db(self):
        # Every level differs from the one before it, so no edit is a no-op.
        self.counter += 1
        return round(-18 + (self.counter % 15000) * 0.001, 3)

    def edit_word(self, i):
        start, end = word(i)
        gain_id, gain_db = f"word-{i % WORDS}", self.next_db()
        op = {"op": "set_gain", "clip": "voice", "id": gain_id, "start": ms_time(start), "end": ms_time(end), "gain_db": gain_db, "ramp": ms_time(5)}
        commit, edit_ms = self.timed("edit_apply", project=P, expected_revision=self.head, ops=[op])
        self.head, edit_cpu = commit["revision"], self.cpu
        render, render_ms = self.timed("render_audio", project=P, output="preview.wav", overwrite=True, **preview_range(i))
        assert render["revision"] == self.head and any(g["id"] == gain_id and g["gain_db"] == gain_db for g in render["gains"]), render["gains"]
        return {"edit_ms": edit_ms, "render_ms": render_ms, "edit_cpu": edit_cpu, "render_cpu": self.cpu, "sources": render["sources"], "samples": render["end_sample"] - render["first_sample"]}

    def pad(self):
        """An edit that leaves the state the same size: one level on `amb`, set again."""
        op = {"op": "set_gain", "clip": "amb", "id": "pad", "start": ms_time(85_000), "end": ms_time(85_200), "gain_db": self.next_db()}
        commit, ms = self.timed("edit_apply", project=P, expected_revision=self.head, ops=[op])
        self.head = commit["revision"]
        return ms

    def edits(self, first, count):
        before = self.head
        runs = [self.edit_word(i) for i in range(first, first + count)]
        return {
            "edit_apply_ms": stats([r["edit_ms"] for r in runs]),
            "render_audio_ms": stats([r["render_ms"] for r in runs]),
            "total_ms": stats([r["edit_ms"] + r["render_ms"] for r in runs]),
            "edit_apply_cpu_ms": stats([r["edit_cpu"] for r in runs]),
            "render_audio_cpu_ms": stats([r["render_cpu"] for r in runs]),
            "total_cpu_ms": stats([r["edit_cpu"] + r["render_cpu"] for r in runs]),
            "every_preview_from_cache": all(r["sources"]["decoded"] == 0 and r["sources"]["reused"] > 0 for r in runs),
            "clips_reused_per_preview": max(r["sources"]["reused"] for r in runs),
            "clips_decoded_in_all": sum(r["sources"]["decoded"] for r in runs),
            "preview_samples": runs[0]["samples"],
            "revisions": [before, self.head],
        }

    def close(self):
        rss = peak_rss_kb(self.mcp.proc.pid)
        self.mcp.close()
        return rss


def run_mcp(args, root):
    subprocess.run([args.bench, "fixture", str(root)], check=True, stdout=subprocess.DEVNULL)
    files = sorted(p.name for p in root.iterdir() if p.is_file())
    order = ["voice", "guest", "music", "room", "bed", "fx", "pad", "amb"]
    files.sort(key=lambda name: order.index(name.split(".")[0]))
    b = Bench(args.server, root)
    b.mcp.call("project_create", project=P, width=320, height=180, frame_rate=30, audio_rate=48000)
    media, ops = [], []
    for track, name in enumerate(files):
        info, import_ms = b.timed("media_import", project=P, path=name)
        audio = info["audio"]
        media.append({"clip": name.split(".")[0], "track": track, "file": name, "codec": audio["codec"], "channels": audio["channels"], "samples": audio["samples"], "bytes": info["bytes"], "import_ms": round(import_ms, 2)})
        ops.append({"op": "add_clip", "id": name.split(".")[0], "media": info["hash"], "stream": "audio", "track": track, "start": 0, "duration": SECONDS})
    b.head = b.mcp.call("edit_apply", project=P, expected_revision=0, label="eight tracks", ops=ops)["revision"]

    # 1. Empty cache, full cache, no cache.
    b.mcp.call("cache_clear")
    cold, cold_ms = b.timed("render_audio", project=P, output="full.wav", overwrite=True)
    after_cold = b.mcp.call("cache_status")
    warm_ms, warm = b.repeat(args.full_reps, "render_audio", project=P, output="full.wav", overwrite=True)
    warm_cpu, warm_process = stats(b.cpus), stats(b.process_cpus)
    clean_ms, clean = b.repeat(2, "render_audio", project=P, output="clean.wav", overwrite=True, clean=True)
    assert cold["audio_sha256"] == warm["audio_sha256"] == clean["audio_sha256"], "the cached mix is the mix a clean render makes"
    assert warm["sources"]["decoded"] == 0, warm["sources"]

    # 2. The number that matters.
    preview = b.edits(0, args.edits)

    # 3. Loudness, on its own.
    measure_ms, measured = b.repeat(args.full_reps, "audio_measure", project=P)
    measure_cpu, measure_process = stats(b.cpus), stats(b.process_cpus)
    measure_preview_ms, _ = b.repeat(args.full_reps, "audio_measure", project=P, **preview_range(0))
    normalize_ms, normalized = b.repeat(min(3, args.full_reps), "render_audio", project=P, output="normalized.wav", overwrite=True, loudness_target=-16)
    normalize_cpu, normalize_process = stats(b.cpus), stats(b.process_cpus)
    # A short range at a loudness target still measures the whole programme.
    normalize_preview_ms, _ = b.repeat(min(3, args.full_reps), "render_audio", project=P, output="normalized-preview.wav", overwrite=True, loudness_target=-16, **preview_range(0))

    head, counter, server = b.head, b.counter, b.mcp.server
    before_history_rss = b.close()

    # 4. A new process: one edit and one preview, first thing. The history is still short.
    def restarted(count, first):
        nonlocal head, counter
        runs = []
        for k in range(count):
            r = Bench(args.server, root, head, counter)
            run = r.edit_word(first + k)
            head, counter = r.head, r.counter
            run.update({"start_ms": r.start_ms, "peak_rss_kb": r.close()})
            runs.append(run)
        return {
            "server_start_and_initialize_ms": stats([r["start_ms"] for r in runs]),
            "edit_apply_ms": stats([r["edit_ms"] for r in runs]),
            "render_audio_ms": stats([r["render_ms"] for r in runs]),
            "total_ms": stats([r["edit_ms"] + r["render_ms"] for r in runs]),
            "total_cpu_ms": stats([r["edit_cpu"] + r["render_cpu"] for r in runs]),
            "every_preview_from_cache": all(r["sources"]["decoded"] == 0 for r in runs),
            "peak_rss_kb_edit_and_preview_only": max((r["peak_rss_kb"] or 0) for r in runs) or None,
            "revisions": head,
        }

    after_restart = restarted(args.restarts, 2000)

    # 5. A new process for each of the large stages, for its time first thing and its memory.
    def alone(tool, **arguments):
        r = Bench(args.server, root, head, counter)
        result, ms = r.timed(tool, project=P, **arguments)
        return {"first_call_ms": round(ms, 2), "first_call_cpu_ms": round(r.cpu, 2), "first_call_process_cpu_ms": round(r.process_cpu, 2), "sources": result["sources"], "peak_rss_kb": r.close()}

    fresh = {
        "render_audio_whole": alone("render_audio", output="once.wav", overwrite=True),
        "audio_measure_whole": alone("audio_measure"),
        "render_audio_whole_with_loudness_target": alone("render_audio", output="once.wav", overwrite=True, loudness_target=-16),
        "render_audio_preview_range_with_loudness_target": alone("render_audio", output="once.wav", overwrite=True, loudness_target=-16, **preview_range(3)),
    }

    # 6. History: edit_apply and every render rebuild the state from the first revision.
    b = Bench(args.server, root, head, counter)
    scaling = []
    for k, length in enumerate([b.head] + [n for n in args.history if n > b.head]):
        last_pad = None
        while b.head < length:
            last_pad = b.pad()
        revisions = b.head
        status_ms, _ = b.repeat(3, "project_status", project=P)
        row = b.edits(1000 + k * 10, 10)
        row.update({"revisions_before": revisions, "project_status_ms": stats(status_ms), "last_padding_edit_ms": None if last_pad is None else round(last_pad, 2)})
        scaling.append(row)
    _, final_ms = b.timed("render_audio", project=P, output="full.wav", overwrite=True)
    cache = b.mcp.call("cache_status")
    head, counter = b.head, b.counter
    b.close()

    # 7. A new process again, now that the history is long: its first call
    # rebuilds and checks every revision.
    after_restart_long = restarted(args.restarts, 3000)
    return {
        "form": "mcp",
        "server": server,
        "programme": {"seconds": SECONDS, "tracks": len(files), "audio_rate": 48000, "samples": cold["end_sample"] - cold["first_sample"]},
        "media": media,
        "full_mix": {
            "empty_cache_ms": round(cold_ms, 2), "empty_cache_sources": cold["sources"],
            "cache_after": {k: after_cold.get(k) for k in ("audio_entries", "audio_bytes")},
            "warm_ms": stats(warm_ms), "warm_cpu_ms": warm_cpu, "warm_process_cpu_ms": warm_process, "warm_sources": warm["sources"],
            "no_cache_ms": stats(clean_ms), "no_cache_sources": clean["sources"],
        },
        "edit_to_preview": preview,
        "loudness": {
            "audio_measure_whole_ms": stats(measure_ms), "audio_measure_whole_cpu_ms": measure_cpu, "audio_measure_whole_process_cpu_ms": measure_process, "audio_measure_whole": measured["levels"],
            "audio_measure_preview_range_ms": stats(measure_preview_ms),
            "render_audio_whole_with_loudness_target_ms": stats(normalize_ms), "render_audio_whole_with_loudness_target_cpu_ms": normalize_cpu, "render_audio_whole_with_loudness_target_process_cpu_ms": normalize_process, "normalization": normalized.get("normalization"),
            "render_audio_preview_range_with_loudness_target_ms": stats(normalize_preview_ms),
        },
        "history": scaling,
        "full_mix_at_end": {"ms": round(final_ms, 2), "revisions": head},
        "cache_at_end": {k: cache.get(k) for k in ("entries", "bytes", "audio_entries", "audio_bytes", "hits", "misses", "stored", "rejected")},
        "peak_rss_kb_stages_1_to_3": before_history_rss,
        "after_restart": after_restart,
        "after_restart_long_history": after_restart_long,
        "new_process": fresh,
    }


def run_sdk(args, root):
    def bench(*arguments):
        return json.loads(subprocess.run([args.bench, *map(str, arguments)], check=True, stdout=subprocess.PIPE, text=True).stdout)

    media = ["--media", root.parent / "mcp"] if (root.parent / "mcp" / "voice.wav").is_file() else []
    result = bench("run", root, *media, "--edits", args.edits, "--history", 0, "--full-reps", args.full_reps)
    del result["history"], result["full_mix_at_end"], result["cache_at_end"]
    head = result["head"]

    def restarted(count, first):
        nonlocal head
        runs = []
        for k in range(count):
            run = bench("once", root, "--what", "preview", "--expected", head, "--index", first + k)
            head = run["head"]
            runs.append(run)
        return {
            "workspace_open_ms": stats([r["workspace_open_ms"] for r in runs]),
            "edit_apply_ms": stats([r["edit_apply_ms"] for r in runs]),
            "render_audio_ms": stats([r["render_audio_ms"] for r in runs]),
            "total_ms": stats([r["edit_apply_ms"] + r["render_audio_ms"] for r in runs]),
            "total_cpu_ms": stats([r["edit_apply_cpu_ms"] + r["render_audio_cpu_ms"] for r in runs]),
            "every_preview_from_cache": all(r["sources"]["decoded"] == 0 for r in runs),
            "peak_rss_kb_edit_and_preview_only": max((r["peak_rss_kb"] or 0) for r in runs) or None,
            "revisions": head,
        }

    result["after_restart"] = restarted(args.restarts, 2000)
    names = {"full": "render_audio_whole", "measure": "audio_measure_whole", "normalize": "render_audio_whole_with_loudness_target", "normalize_preview": "render_audio_preview_range_with_loudness_target"}
    result["new_process"] = {}
    for what, name in names.items():
        run = bench("once", root, "--what", what, "--expected", head, "--index", 3)
        result["new_process"][name] = {"first_call_ms": run["total_ms"], "first_call_cpu_ms": run["total_cpu_ms"], "first_call_process_cpu_ms": run["total_process_cpu_ms"], "sources": run["sources"], "peak_rss_kb": run["peak_rss_kb"]}
    grown = bench("history", root, "--expected", head, "--history", ",".join(map(str, args.history)))
    result["history"], head = grown["history"], grown["head"]
    result["after_restart_long_history"] = restarted(args.restarts, 3000)
    result["head"] = head
    result["parts"] = bench("micro", root)
    return result


def machine():
    cpu = None
    try:
        cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), None)
        memory_kb = next((int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith("MemTotal")), None)
    except OSError:
        memory_kb = None
    ffmpeg = subprocess.run([os.environ.get("TOMADA_FFMPEG", "ffmpeg"), "-version"], stdout=subprocess.PIPE, text=True).stdout.splitlines()[:1]
    return {"cpu": cpu or platform.processor(), "cores": os.cpu_count(), "memory_kb": memory_kb, "os": f"{platform.system()} {platform.release()}", "ffmpeg": ffmpeg[0] if ffmpeg else None}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--bench", required=True, help="the built audio_bench example")
    ap.add_argument("--root", required=True)
    ap.add_argument("--label", default="", help="which build this is, such as dev or release; copied into the result")
    ap.add_argument("--edits", type=int, default=40)
    ap.add_argument("--history", default="10,100,500", help="history lengths, in revisions, to time the edit at")
    ap.add_argument("--full-reps", type=int, default=5)
    ap.add_argument("--restarts", type=int, default=10)
    ap.add_argument("--skip-sdk", action="store_true")
    ap.add_argument("--skip-mcp", action="store_true")
    args = ap.parse_args()
    args.history = [int(n) for n in args.history.split(",") if n]
    args.server, args.bench = shutil.which(args.server) or args.server, shutil.which(args.bench) or args.bench
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists
    clock = time.monotonic()
    out = {"label": args.label, "machine": machine(), "load_average_1m_at_start": load_average(), "word_ms": WORD_MS, "preview_ms": WORD_MS + 2 * MARGIN_MS}
    if not args.skip_mcp:
        (root / "mcp").mkdir()
        out["mcp"] = run_mcp(args, root / "mcp")
    if not args.skip_sdk:
        out["sdk"] = run_sdk(args, root / "sdk")
    out["seconds"] = round(time.monotonic() - clock, 1)
    out["load_average_1m_at_end"] = load_average()
    out["root"] = str(root.resolve())
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
