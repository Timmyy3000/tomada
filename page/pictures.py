#!/usr/bin/env python3
"""pictures.py: cuts the page's pictures out of what GitHub's machines gave back, and writes sizes.json with their rings for edit.py."""
import json, sys
from collections import Counter
from pathlib import Path
from PIL import Image
here = Path(__file__).parent; raw = Path("D:/tomada-design/build/gs/part1"); img = here / "get-started-0.8.0/img"; img.mkdir(parents=True, exist_ok=True)
B = {}
for f in raw.glob("win-*/*boxes.json"): B |= json.loads(f.read_text())
sizes = {}
def cut(name, src, box=None, rings=(), pad=8, q=82, scale=1):
    """box: left, top, right, bottom in the source. rings: rectangles there (x, y, w, h)."""
    p = Path(src) if Path(src).is_absolute() else raw / src
    if not p.exists(): return print("not there yet:", src)
    p = Image.open(p).convert("RGB"); box = box or (0, 0, *p.size); c = p.crop(box)
    if scale != 1: c = c.resize((round(c.width * scale), round(c.height * scale)), Image.LANCZOS)
    c.save(img / f"{name}.webp", quality=q, method=6); w, h = box[2] - box[0], box[3] - box[1]
    pct = lambda v, a: round(100 * v / a, 2)
    sizes[name] = {"w": c.width, "h": c.height, "rings": [[pct(x - pad - box[0], w), pct(y - pad - box[1], h), pct(rw + 2 * pad, w), pct(rh + 2 * pad, h)] for x, y, rw, rh in rings if x is not None]}
def of(shot, mark): return B[shot][mark]
def dialog(name, shot, mark=None, where=None, **k):
    x, y, w, h = of(shot, "dialog"); cut(name, f"win-{where or shot.split('-')[0]}/{shot}.png", (x, y, x + w, k.pop("bottom", y + h)), [of(shot, mark)] if mark else (), **k)
def macdialog(name, src, copy=False):
    """The dialog is the largest even area of its own grey; Copy and Continue are found from its right edge."""
    p = raw / src
    if not p.exists(): return print("not there yet:", src)
    a = Image.open(p).convert("RGB").crop((560, 180, 1360, 860)); px = a.load()
    bg = Counter(px[x, y] for x in range(130, 670, 7) for y in range(150, 500, 7)).most_common(1)[0][0]
    even = lambda p: max(abs(u - v) for u, v in zip(p, bg)) <= 1
    rows = [y for y in range(a.height) if sum(even(px[x, y]) for x in range(130, 670, 3)) > 60]; t, b = rows[0], rows[-1]
    cols = [x for x in range(a.width) if sum(even(px[x, y]) for y in range(t, b, 3)) > (b - t) / 6]; l, r = cols[0], cols[-1]
    print(name, l + 560, t + 180, r - l + 1, b - t + 1)
    box = (l + 560, t + 180, r + 561, b + 181); cut(name, src, box, [copy(box)] if copy else (), pad=4)

# 2. the installer
D = here / "draft/img"
for n in ("win-setup", "mac-dmg", "mac-not-opened", "mac-privacy", "mac-open-anyway"): (img / f"{n}.webp").write_bytes((D / f"{n}.webp").read_bytes())
if (raw / "win-warning/warning-1.png").exists():
    a, b = (Image.open(raw / f"win-warning/warning-{i}.png").convert("RGB").crop((694, 254, 1226, 752)) for i in (1, 2))
    s = Image.new("RGB", (1090, 498), "#0b0b0b"); s.paste(a, (0, 0)); s.paste(b, (558, 0)); s.save(img / "win-warning.webp", quality=84, method=6)
# 3. by hand
cut("first-start", "win-hand/hand-first.png", rings=[of("hand-first", "files")])
cut("first-drop", "win-hand/drag-over.png", (40, 110, 1840, 940))
cut("first-window", "win-hand/hand-editor.png", q=80)
cut("first-playhead", "win-hand/hand-playhead.png", (0, 900, 1040, 1230), [(290, 962, 742, 50)], pad=0)
cut("first-split", "win-hand/hand-menu.png", (760, 900, 1860, 1600), [of("hand-menu", "split")])
cut("first-delete", "win-hand/hand-delete-menu.png", (760, 900, 1860, 1600), [of("hand-delete-menu", "gap")])
cut("first-play", "win-hand/hand-playing.png", (0, 0, 1920, 1180), [of("hand-playing", "float")], pad=6)
cut("first-float", "win-float/moved.png", (200, 60, 1760, 970))
dialog("first-export", "hand-export", "go")
cut("first-exported", "win-hand/hand-exported.png", (1460, 0, 2560, 360), [of("hand-exported", "show")])
# 4. the chat
cut("setup-start", "win-hand/hand-first.png", (380, 270, 2180, 1390), [of("hand-first", "setup")])
for w in ("claude", "codex"):
    dialog(f"choose-{w}", f"{w}-choose", "go"); dialog(f"install-win-{w}", f"{w}-install", "copy"); dialog(f"sign-win-{w}", f"{w}-sign", "copy")
    dialog(f"ready-{w}", f"{w}-ready", "done"); dialog(f"slow-install-{w}", f"{w}-install-slow"); dialog(f"slow-sign-{w}", f"{w}-sign-slow")
    dialog(f"connect-{w}", f"{w}-connect", "connect", bottom=780)
    n = {"claude": ("03", "07"), "codex": ("03", "07")}[w]; copy = lambda y: lambda b: (b[2] - 111, b[1] + y, 80, 32)
    macdialog(f"install-mac-{w}", f"mac-{w}/mac-{w}-{n[0]}-install.png", copy(195)); macdialog(f"sign-mac-{w}", f"mac-{w}/mac-{w}-{n[1]}-sign.png", copy(195))
cut("term-install-win-claude", "win-claude/claude-install-2-after3.png", (46, 71, 996, 400)); cut("term-install-win-codex", "win-codex/codex-install-2-after3.png", (46, 71, 996, 262))
for w, f in (("claude", "mac-claude-install"), ("codex", "mac-codex-install")):
    cut(f"term-install-mac-{w}", D / f"{f}.webp", q=90)
cut("chat-typed", "win-chat/chat-typed.png", (1892, 900, 2540, 1592), [of("chat-typed", "send")])
# 5. the requests
phone = (600, 60, 2560, 870)
for n, src in (("chat-1", "win-chat/chat-turn1.png"), ("chat-4", "win-again/again-turn4-10.png"), ("chat-6", "win-chat/chat-turn6.png"), ("talk-ums", "win-talk/talk-turn2.png"), ("talk-captions", "win-talk/talk-captions-5.png")):
    cut(n, src, q=80); cut(f"{n}-phone", src, phone, q=80)
# 6. what goes wrong
cut("fix-signed-out", "win-missing/missing-refused.png", (1892, 180, 2540, 520), [of("missing-refused", "sign")])
cut("fix-newer", "win-newer/newer-1-question.png", (1892, 180, 2540, 830))
dialog("fix-not-installed", "claude-not-installed", bottom=780)
cut("fix-general", "win-hand/hand-general.png", (800, 1180, 2180, 1430), [of("hand-general", "live")])
cut("fix-missing", "win-missing/missing-open.png", (80, 100, 540, 880), [of("missing-open", "locate")])
(here / "sizes.json").write_text(json.dumps(sizes, indent=1)); print(len(sizes), "pictures,", sum(f.stat().st_size for f in img.glob("*")) // 1024, "KB")
