#!/usr/bin/env python3
"""Drive the M1 story against a real tomada-mcp process, using nothing but
MCP over stdio. Standard library only; needs ffmpeg and ffprobe on PATH.

    cargo build --examples
    python3 scripts/first_cut.py --server target/debug/tomada-mcp \
        --make-media target/debug/examples/make_media --root out/first-cut

The root must not exist yet. It receives freshly generated synthetic media,
the project file, both versions as lossless .mkv and viewable .mp4, a preview
of the cut with handles, and the exported timeline with its report.
"""
import argparse, json, pathlib, subprocess, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from demo import Mcp


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--make-media", required=True, help="the built make_media example")
    ap.add_argument("--root", required=True)
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists: the demo never writes into an existing directory
    subprocess.run([args.make_media, str(root)], check=True, stdout=subprocess.DEVNULL)

    mcp = Mcp(args.server, str(root))
    p = "cut.toma"
    mcp.call("project_create", project=p, width=320, height=180, frame_rate=30)
    founder = mcp.call("media_import", project=p, path="founder.mp4")
    screen = mcp.call("media_import", project=p, path="screen.mp4")

    # Version 1: the founder talks for four seconds; the screen recording covers 1.5 s to 2.5 s, muted.
    rough = mcp.call("edit_apply", project=p, expected_revision=0, batch_id="rough-cut", label="dialogue under a muted screen insert", ops=[
        {"op": "add_clip", "id": "talk", "media": founder["hash"], "stream": "video", "start": 0, "duration": 4},
        {"op": "add_clip", "id": "voice", "media": founder["hash"], "stream": "audio", "start": 0, "duration": 4},
        {"op": "add_clip", "id": "insert", "media": screen["hash"], "stream": "video", "track": 1, "start": "3/2", "source_in": "1/2", "duration": 1},
    ])
    # Version 2: a branch with the insert six frames earlier. Sent twice; applied once.
    mcp.call("branch_create", project=p, name="earlier", revision=rough["revision"])
    nudge = dict(project=p, branch="earlier", expected_revision=rough["revision"], batch_id="insert-6-earlier", label="show the product sooner",
                 ops=[{"op": "move_clip", "id": "insert", "delta_frames": -6}])
    moved = mcp.call("edit_apply", **nudge)
    retried = mcp.call("edit_apply", **nudge)
    assert (retried["revision"], retried["retried"]) == (moved["revision"], True), "a retry returns the saved revision"

    a, b = rough["revision"], moved["revision"]
    timing = {r: next(c for c in mcp.call("timeline_inspect", project=p, revision=r)["clips"] if c["id"] == "insert") for r in (a, b)}
    assert (timing[a]["first"], timing[a]["end_index"], timing[b]["first"], timing[b]["end_index"]) == (45, 75, 39, 69)
    assert all(timing[a][k] == timing[b][k] for k in ("source_in", "duration", "media"))
    compared = mcp.call("render_compare", project=p, a=a, b=b)
    assert compared["differing_frames"] == [[39, 75]] and compared["unexpected_frames"] == [] and compared["audio_identical"]

    renders = {}
    for name, revision in (("v1", a), ("v2", b)):
        renders[name] = mcp.call("render_range", project=p, revision=revision, output=f"{name}.mkv")
        mcp.call("render_range", project=p, revision=revision, output=f"{name}.mp4")
        # A preview of the cut with a quarter-second handle on each side of everything that changed.
        mcp.call("render_range", project=p, revision=revision, output=f"{name}-cut.mp4", start="21/20", end="11/4")
    assert renders["v1"]["audio_sha256"] == renders["v2"]["audio_sha256"]
    export = mcp.call("timeline_export", project=p, revision=b, output="v2.otio")
    (root / "v2.report.json").write_text(json.dumps(export["report"], indent=2) + "\n")
    replay = mcp.call("project_replay", project=p)
    mcp.close()

    # A new server process still has both versions.
    mcp = Mcp(args.server, str(root))
    after = mcp.call("project_status", project=p, detail="full")
    assert [(x["name"], x["tip"]) for x in after["branches"]] == [("main", a), ("earlier", b)]
    again = mcp.call("render_range", project=p, revision=b, output="v2-after-restart.mkv")
    assert again["file_sha256"] == renders["v2"]["file_sha256"], "same revision, same bytes after a restart"
    mcp.close()

    print(json.dumps({
        "server": mcp.server,
        "versions": {"main": a, "earlier": b},
        "insert": {name: {k: timing[r][k] for k in ("start", "end", "first", "end_index", "source_in", "duration")} for name, r in (("v1", a), ("v2", b))},
        "comparison": compared,
        "renders": {name: {k: r[k] for k in ("path", "revision", "frames_sha256", "audio_sha256", "file_sha256")} for name, r in renders.items()},
        "export": {"path": export["path"], "report": export["report"]},
        "revisions_verified": replay["revisions_verified"],
        "root": str(root.resolve()),
    }, indent=2))


if __name__ == "__main__":
    main()
