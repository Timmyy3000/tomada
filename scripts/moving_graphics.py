#!/usr/bin/env python3
"""Moving graphics at 1920 x 1080 over MCP: builds each shot of
docs/moving-graphics.md over a moving picture and times single frames of it.
Standard library only; needs ffmpeg on PATH.

    python3 scripts/moving_graphics.py --server target/release/tomada-mcp --root out/moving

The root must not exist yet. It receives a generated picture, a project and an
.mp4 for each shot, and three PNGs of each. A frame is timed with a warm
decoder and without the frame cache, from the request to the PNG on disk, so
the figure includes reading the frame back and writing the file. range_ms is a
frame of a one-second lossless render, its encoding included.
"""
import argparse, json, pathlib, shutil, statistics, subprocess, sys, time

sys.dont_write_bytecode = True
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from engine_smoke import Engine

FONT = HERE.parent / "fixtures" / "fonts" / "Inter-Bold.otf"
CARD = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360">
<path d="M32 0H608A32 32 0 0 1 640 32V328A32 32 0 0 1 608 360H32A32 32 0 0 1 0 328V32A32 32 0 0 1 32 0Z" fill="#f4f1ea"/>
<path d="M48 64H360V96H48Z" fill="#1d1d1f"/><path d="M48 128H560V144H48Z" fill="#9b968c"/><path d="M48 164H500V180H48Z" fill="#9b968c"/>
<path d="M48 272H240V312H48Z" fill="#e4572e"/></svg>"""
ICON = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
<path d="M50 4L61 38H96L68 59L79 93L50 72L21 93L32 59L4 38H39Z" fill="#ffd166" stroke="#1d1d1f" stroke-width="4"/></svg>"""


# Light and a shadow round words, from 66 samples of them.
GLOW = """/* tomada effect
{ "name": "word_glow", "version": "1", "description": "Soft light and a drop shadow round words.", "use_when": "Words over a busy picture.", "fails_when": "Very thin type.",
  "kind": "filter", "inputs": ["picture"], "reach": ["spread", 24],
  "params": [ { "name": "tint", "type": "color", "label": "Tint", "default": "#ffd27a" },
    { "name": "spread", "type": "number", "label": "Spread", "unit": "px", "min": 0, "max": 60, "default": 30 } ] }
*/
fn effect(uv: vec2f) -> vec4f {
    let c = sample(uv);
    let glow = blur(uv, params.spread).a * 0.8;
    let shade = blur(uv - vec2f(10.0, 14.0) / size, 10.0).a * 0.6;
    let a = max(glow, shade) * (1.0 - c.a) + c.a;
    let light = mix(params.tint * glow / max(glow + shade * 0.3, 0.001), c.rgb, c.a / max(a, 0.0001));
    return vec4f(light, a);
}
"""


def keys(layer, prop, *at):
    """(seconds, value, ease) for each key."""
    return {"op": "set_keyframes", "layer": layer, "property": prop, "keys": [{"at": t, "value": v, "ease": e} for t, v, e in at]}


def shots(asset, media):
    text = lambda id, words, start, duration=None: {"op": "add_text", "id": id, "text": words, "font": asset("font.otf"), "size_px": 300, "x": 960, "y": 640, "align": "center", "start": start,
                                                    **({"duration": duration} if duration else {})}
    yield "card", [
        {"op": "add_vector", "id": "card", "svg": asset("card.svg"), "x": 640, "y": 360, "start": "1/2"},
        keys("card", "position", (0, {"x": -700, "y": 360}, "linear"), ("4/5", {"x": 640, "y": 360}, "spring")),
        keys("card", "rotation", (0, -8, "linear"), ("4/5", 0, "back"))]
    yield "counter", [text("one", "001", 0, "4/5"), text("two", "002", "4/5", "4/5"), text("three", "003", "8/5"),
                      keys("three", "scale", (0, 1.25, "linear"), ("2/5", 1, "back"))]
    yield "icon", [
        {"op": "add_vector", "id": "icon", "svg": asset("icon.svg"), "x": 760, "y": 340, "scale": 4},
        keys("icon", "rotation", (0, 0, "linear"), (2, 180, "smooth")), keys("icon", "opacity", ("1/2", 1, "linear"), (2, 0, "linear"))]
    # A camera over a page of live text: 60 lines and 12 rules in one group, pushed in on and moved across.
    lines = [{**text(f"line{i}", f"Line {i}: every word of this page stays sharp", 0), "size_px": 22, "x": 200 + 860 * (i % 2), "y": 110 + 31 * (i // 2), "align": "left", "color": "#1d1d1f", "group": "page/text"} for i in range(60)]
    yield "page", [
        {"op": "add_vector", "id": "sheet", "svg": asset("card.svg"), "x": 120, "y": 40, "scale": 2.6, "group": "page"}, *lines,
        *({"op": "add_vector", "id": f"rule{i}", "svg": asset("icon.svg"), "x": 160, "y": 90 + 75 * i, "scale": 0.3, "group": "page"} for i in range(12)),
        {"op": "set_group", "group": "page", "anchor": {"x": -400, "y": -200}, "keyframes": [
            {"property": "scale", "keys": [{"at": 0, "value": 1}, {"at": 3, "value": 3, "ease": "smooth"}]},
            {"property": "position", "keys": [{"at": 0, "value": {"x": 0, "y": 0}}, {"at": 3, "value": {"x": 200, "y": 160}, "ease": "smooth"}]}]}]
    # A clip kept sharp inside a moving, soft-edged shape over itself blurred, with words between.
    yield "masked", [
        {"op": "add_effect", "clip": "under", "effect": "blur", "radius": 40},
        {"op": "add_clip", "id": "sharp", "media": media, "stream": "video", "track": 1, "start": 0, "duration": 3},
        {"op": "set_mask", "clip": "sharp", "mask": {"path": "M660 540A300 380 0 1 1 1260 540A300 380 0 1 1 660 540Z", "feather": 12, "grow": 8}},
        {"op": "set_keyframes", "clip": "sharp", "property": "mask", "param": "position", "keys": [{"at": 0, "value": {"x": -200, "y": 0}}, {"at": 3, "value": {"x": 200, "y": 0}, "ease": "smooth"}]},
        {**text("words", "BEHIND", 0), "size_px": 460, "y": 700, "below_track": 1}]
    # Words with light and a shadow over the moving picture: still, then sliding.
    words = {**text("words", "Golden hour", 0), "size_px": 200, "y": 600}
    glow = {"op": "add_effect", "layer": "words", "effect": "word_glow"}
    yield "glow", [words, glow]
    yield "glow_moving", [words, glow, keys("words", "position", (0, {"x": 860, "y": 560}, "linear"), (3, {"x": 1060, "y": 640}, "linear"))]
    # Large words over the picture and behind a clip on a higher track.
    yield "behind", [
        {"op": "add_clip", "id": "front", "media": media, "stream": "video", "track": 1, "start": 0, "duration": 3},
        {"op": "set_transform", "clip": "front", "scale": 0.45, "x": 120, "y": 60},
        {**text("words", "BEHIND", 0), "size_px": 460, "y": 700, "below_track": 1},
        keys("words", "position", (0, {"x": 1100, "y": 700}, "linear"), (3, {"x": 860, "y": 700}, "linear"))]


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--server", required=True, type=pathlib.Path)
    ap.add_argument("--root", required=True, type=pathlib.Path)
    ap.add_argument("--shot", help="only this one, such as page")
    ap.add_argument("--media", type=pathlib.Path, help="this clip under the shots, not one made here: to compare two systems")
    args = ap.parse_args()
    args.root.mkdir(parents=True)
    root = args.root.resolve()
    if args.media:
        shutil.copy(args.media, root / "under.mp4")
    else:
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30:duration=3", "-c:v", "libx264", "-pix_fmt", "yuv420p", str(root / "under.mp4")], check=True)
    (root / "card.svg").write_text(CARD)
    (root / "icon.svg").write_text(ICON)
    shutil.copy(FONT, root / "font.otf")
    engine = Engine(args.server.resolve(), root)
    out = {}
    for name in [args.shot] if args.shot else ["card", "counter", "icon", "behind", "masked", "page", "glow", "glow_moving"]:
        p = f"{name}.toma"
        engine.call("project_create", project=p, width=1920, height=1080, frame_rate=30)
        media = engine.call("media_import", project=p, path="under.mp4")["hash"]
        asset = lambda file: engine.call("asset_import", project=p, path=file, kind="svg" if file.endswith("svg") else "font")["hash"]
        if name.startswith("glow"):
            engine.call("effect_create", project=p, source=GLOW)
        ops = dict(shots(asset, media))[name]
        clip = {"op": "add_clip", "id": "under", "media": media, "stream": "video", "start": 0, "duration": 3}
        engine.call("edit_apply", project=p, expected_revision=0, ops=[clip] + ops)
        engine.call("render_range", project=p, output=f"{name}.mp4")
        for frame in [10, 22, 60]:
            adapter = engine.call("render_png", project=p, output=f"{name}-{frame}.png", frame=frame, clean=True).get("adapter")
        times = []
        for frame in range(16, 46):
            began = time.perf_counter()
            engine.call("render_png", project=p, output="timed.png", frame=frame, clean=True, overwrite=True)
            times.append((time.perf_counter() - began) * 1000)
        # In a range each frame costs less: what stands still is drawn once.
        began = time.perf_counter()
        engine.call("render_range", project=p, output="timed.mkv", start=0, end=1, clean=True, overwrite=True)
        ranged = (time.perf_counter() - began) * 1000 / 30
        out[name] = {"range_ms": round(ranged, 1), "median_ms": round(statistics.median(times), 1), "worst_ms": round(max(times), 1)}
    engine.close()
    print(json.dumps({"adapter": adapter["name"] if adapter else None, "frame_1080p": out}, indent=2))


if __name__ == "__main__":
    main()
