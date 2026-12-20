#!/usr/bin/env python3
"""Drive the M2a story against a real tomada-mcp process, using nothing but
MCP over stdio. Standard library only.

    python3 scripts/editable_type.py --server target/debug/tomada-mcp --root out/editable-type

The root must not exist yet. It receives copies of the public fixtures, the
project file and the PNGs. With --check DIR the PNGs are compared, byte for
byte, with the ones in DIR (the same adapter and driver are needed for that).
"""
import argparse, hashlib, json, pathlib, shutil, sys

from demo import HERE, Mcp

FONTS = ["Inter-Bold.otf", "NotoSerif-Bold.ttf", "NotoSansArabic-Bold.ttf"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--root", required=True)
    ap.add_argument("--check", help="directory of reference PNGs to compare with")
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists: the demo never writes into an existing directory
    for name in ["still.png", "mark.svg"]:
        shutil.copy(HERE / "fixtures" / name, root / name)
    for name in FONTS:
        shutil.copy(HERE / "fixtures/fonts" / name, root / name)

    mcp = Mcp(args.server, str(root))
    p = "type.toma"
    mcp.call("project_create", project=p, width=1280, height=720)
    still = mcp.call("asset_import", project=p, path="still.png", kind="image")["hash"]
    latin, serif, arabic = (mcp.call("asset_import", project=p, path=name, kind="font")["hash"] for name in FONTS)
    mark = mcp.call("asset_import", project=p, path="mark.svg", kind="svg")["hash"]

    # 1. A logo, a headline with named ranges, a ligature line and a right-to-left line.
    placed = mcp.call("edit_apply", project=p, expected_revision=0, label="lay out the card", ops=[
        {"op": "set_background", "asset": still},
        {"op": "add_vector", "id": "mark", "svg": mark, "x": 64, "y": 56, "scale": 1.5},
        {"op": "add_text", "id": "headline", "text": "Open the first cut", "font": latin, "size_px": 104, "x": 64, "y": 400,
         "ranges": [{"id": "o", "start": 0, "end": 1}, {"id": "word", "start": 9, "end": 14}, {"id": "tail", "start": 15, "end": 18}]},
        {"op": "add_text", "id": "strap", "text": "An efficient office for x\u0302 and caf\u00e9", "font": serif, "size_px": 44, "x": 66, "y": 478, "color": "#d8d2c4"},
        {"op": "add_text", "id": "greeting", "text": "\u0645\u0631\u062d\u0628\u064b\u0627 \u0628\u0627\u0644\u0639\u0627\u0644\u0645 \u00b7 Tomada", "font": latin, "fallback": [arabic],
         "size_px": 72, "x": 1216, "y": 640, "align": "right", "color": "#ffd166", "ranges": [{"id": "world", "start": 7, "end": 14}]},
    ])
    frames = [mcp.call("render_png", project=p, output="type-1-placed.png")]
    before = {layer: mcp.call("layer_inspect", project=p, layer=layer) for layer in ["mark", "headline", "strap", "greeting"]}

    # 2. Replace one word. Only the characters that change are named.
    swapped = mcp.call("edit_apply", project=p, expected_revision=1, batch_id="swap-first", label="second, not first", ops=[
        {"op": "edit_text", "id": "headline", "start": 9, "end": 14, "text": "second"},
    ])
    frames.append(mcp.call("render_png", project=p, output="type-2-headline.png"))
    headline = mcp.call("layer_inspect", project=p, layer="headline")

    # 3. Edit one path of the logo, found by its id.
    edited = mcp.call("edit_apply", project=p, expected_revision=2, label="bigger, warmer play mark", ops=[
        {"op": "update_path", "layer": "mark", "path": "play", "d": "M46 38L88 60L46 82Z", "fill": "#ffd166"},
    ])
    frames.append(mcp.call("render_png", project=p, output="type-3-path.png"))
    after = {layer: mcp.call("layer_inspect", project=p, layer=layer) for layer in ["mark", "strap", "greeting"]}

    # 4. Undo both. The first frame comes back.
    undo_path = mcp.call("edit_undo", project=p, expected_revision=3)
    undo_word = mcp.call("edit_undo", project=p, expected_revision=4)
    frames.append(mcp.call("render_png", project=p, output="type-4-undone.png"))
    replay = mcp.call("project_replay", project=p)
    mcp.close()

    def part(inspection, kind, name):
        return next(x for x in inspection[kind] if x["id"] == name)

    def same(a, b):
        return {k: v for k, v in a.items() if k != "revision"} == {k: v for k, v in b.items() if k != "revision"}

    assert part(headline, "ranges", "o") == part(before["headline"], "ranges", "o"), "the range before the edit did not move"
    assert part(headline, "ranges", "word")["text"] == "second" and part(headline, "ranges", "tail")["text"] == "cut"
    assert same(after["strap"], before["strap"]) and same(after["greeting"], before["greeting"]), "unrelated layers are untouched"
    for name in ["ring", "dot", "path-4"]:
        assert part(after["mark"], "paths", name) == part(before["mark"], "paths", name), f"path {name} is untouched"
    assert undo_path["state_hash"] == swapped["state_hash"] and undo_word["state_hash"] == placed["state_hash"]
    assert frames[3]["file_sha256"] == frames[0]["file_sha256"], "undo restores the first frame byte for byte"
    assert not any(before[layer]["clipped"] for layer in before)

    checked = None
    if args.check:
        checked = {}
        for f in frames:
            name = pathlib.Path(f["path"]).name
            reference = pathlib.Path(args.check) / name
            checked[name] = reference.exists() and hashlib.sha256(reference.read_bytes()).hexdigest() == f["file_sha256"]
    print(json.dumps({
        "server": mcp.server,
        "tool_calls": mcp.calls,
        "adapter": frames[0]["adapter"],
        "revisions": {"placed": placed["revision"], "headline": swapped["revision"], "path": edited["revision"], "undone": undo_word["revision"]},
        "revisions_verified": replay["revisions_verified"],
        "headline_ranges": {r["id"]: [r["start"], r["end"], r["text"]] for r in headline["ranges"]},
        "greeting": {"direction": before["greeting"]["shaping"]["direction"], "runs": before["greeting"]["shaping"]["runs"]},
        "ligature": next(c for c in before["strap"]["shaping"]["clusters"] if len(c["text"]) > 1 and len(c["glyphs"]) == 1),
        "frames": [{"path": f["path"], "revision": f["revision"], "file_sha256": f["file_sha256"]} for f in frames],
        "matches_reference": checked,
    }, indent=2, ensure_ascii=False))
    if checked is not None and not all(checked.values()):
        sys.exit("the frames differ from the reference PNGs (expected on a different adapter or driver)")


if __name__ == "__main__":
    main()
