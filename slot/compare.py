# compare.py <app folder> <films folder> <out folder>: how near the viewer's pictures of the groups are to the exported ones. Both at 320x180; the difference is of 255.
import os, subprocess, sys

APP, FILMS, OUT = sys.argv[1:4]
W, H = 320, 180


def picture(f):
    r = subprocess.run([APP + "/ffmpeg.exe", "-v", "error", "-i", f, "-vf", f"scale={W}:{H}:flags=area", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True)
    assert len(r.stdout) == W * H * 3, f
    return r.stdout


def apart(a, b):
    """Mean difference, and the largest one of any 20x20 square."""
    d = [abs(x - y) for x, y in zip(a, b)]
    squares = []
    for sy in range(0, H, 20):
        for sx in range(0, W, 20):
            s = [v for y in range(sy, sy + 20) for v in d[(y * W + sx) * 3:(y * W + sx + 20) * 3]]
            squares.append(sum(s) / len(s))
    return sum(d) / len(d), max(squares)


wrong = 0
exports = {f: picture(f"{FILMS}/exports/group-{f}.png") for f in (15, 75, 180, 270)}
print("a measure: frame 15 against 75, which has faded:", "%.1f, worst square %.1f" % apart(exports[15], exports[75]))
for how in ("live", "off"):
    for f, name in ((15, "before the fade"), (75, "faded"), (180, "blurred"), (270, "moving, with motion blur")):
        m, worst = apart(picture(f"{OUT}/group-{how}-{f}.png"), exports[f])
        ok = m < 6 and worst < 24
        wrong += not ok
        print(("good " if ok else "WRONG"), f"live preview {how}, frame {f} ({name}): {m:.1f}, worst square {worst:.1f}")
sys.exit(wrong > 0)
