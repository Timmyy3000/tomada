#!/usr/bin/env python3
"""Compare Tomada's shaping with the HarfBuzz reference library.

    uv run --with uharfbuzz python scripts/check_shaping.py --server target/debug/tomada-mcp --root out/check-shaping

Each line below is one direction, one script and one font, so HarfBuzz can
shape it in a single call. The same glyphs must come out in the same order
with the same advances. The root must not exist yet.
"""
import argparse, json, pathlib, shutil, sys

import uharfbuzz as hb

from demo import HERE, Mcp

SIZE = 100.0
CASES = [
    ("Inter-Bold.otf", "ltr", "Latn", "AVATAR Wave, Typography."),
    ("Inter-Bold.otf", "ltr", "Latn", "x\u0302\u0301 cafe\u0301 \u00e9"),
    ("NotoSerif-Bold.ttf", "ltr", "Latn", "An efficient office, fjord flag"),
    ("NotoSerif-Bold.ttf", "ltr", "Grek", "\u0395\u03bb\u03bb\u03b7\u03bd\u03b9\u03ba\u03ac"),
    ("NotoSerif-Bold.ttf", "ltr", "Cyrl", "\u041f\u0440\u0438\u0432\u0435\u0442"),
    ("NotoSansArabic-Bold.ttf", "rtl", "Arab", "\u0633\u0644\u0627\u0645"),
    ("NotoSansArabic-Bold.ttf", "rtl", "Arab", "\u0645\u0631\u062d\u0628\u064b\u0627 \u0628\u0627\u0644\u0639\u0627\u0644\u0645"),
    ("NotoSansArabic-Bold.ttf", "rtl", "Arab", "\u0633\u200c\u0644\u0627\u0645 \u0644\u0644\u0651\u0647"),
]


def reference(font_file, direction, script, text):
    face = hb.Face((HERE / "fixtures/fonts" / font_file).read_bytes())
    font = hb.Font(face)
    buf = hb.Buffer()
    buf.add_str(text)
    buf.direction, buf.script = direction, script
    hb.shape(font, buf)
    scale = SIZE / face.upem
    return [(font.glyph_to_string(i.codepoint), i.cluster, p.x_advance * scale) for i, p in zip(buf.glyph_infos, buf.glyph_positions)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--root", required=True)
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)
    fonts = sorted({c[0] for c in CASES})
    for name in fonts:
        shutil.copy(HERE / "fixtures/fonts" / name, root / name)
    mcp = Mcp(args.server, str(root))
    p = "shaping.toma"
    mcp.call("project_create", project=p, width=4096, height=256)
    hashes = {name: mcp.call("asset_import", project=p, path=name, kind="font")["hash"] for name in fonts}
    report, failed = [], 0
    for n, (font, direction, script, text) in enumerate(CASES):
        layer = f"case-{n}"
        mcp.call("edit_apply", project=p, expected_revision=n, ops=[
            {"op": "add_text", "id": layer, "text": text, "font": hashes[font], "size_px": SIZE, "x": 100, "y": 150, "direction": direction}])
        shaping = mcp.call("layer_inspect", project=p, layer=layer)["shaping"]
        ours = [(g, c["start"], c["x1"] - c["x0"]) for c in shaping["clusters"] for g in c["glyphs"]]
        theirs = reference(font, direction, script, text)
        # Both count clusters in characters (code points).
        names = [g for g, _, _ in ours] == [g for g, _, _ in theirs]
        clusters = [c for _, c, _ in ours] == [c for _, c, _ in theirs]
        width = abs(shaping["width"] - sum(a for _, _, a in theirs)) < 1e-6
        per_cluster = {}
        for _, c, a in theirs:
            per_cluster[c] = per_cluster.get(c, 0.0) + a
        advances = all(abs((c["x1"] - c["x0"]) - per_cluster[c["start"]]) < 1e-6 for c in shaping["clusters"])
        runs = len(shaping["runs"]) == 1 and shaping["runs"][0]["script"] == script and shaping["runs"][0]["rtl"] == (direction == "rtl")
        ok = names and clusters and width and advances and runs
        failed += not ok
        report.append({"font": font, "text": text, "glyphs": len(theirs), "same_glyphs": names, "same_clusters": clusters, "same_width": width, "same_advances": advances, "one_run": runs})
    mcp.close()
    print(json.dumps({"harfbuzz": hb.version_string(), "cases": report, "failed": failed}, indent=2, ensure_ascii=False))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
