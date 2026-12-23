#!/usr/bin/env python3
"""Lays the pictures of two folders side by side, name by name: what one system draws against another.

    python3 scripts/compare_pictures.py linux mac [--most 2]

Prints for each picture how far its colours are apart (0 to 255) and how many of them. With --most it fails when any is
further apart than that, or when a picture is missing. Needs ffmpeg on PATH, to read them.
"""
import argparse, collections, pathlib, subprocess, sys


def colours(path):
    return subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-f", "rawvideo", "-pix_fmt", "rgba", "-"], stdout=subprocess.PIPE, check=True).stdout


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("first", type=pathlib.Path)
    ap.add_argument("second", type=pathlib.Path)
    ap.add_argument("--most", type=int, help="the difference that is still right")
    args = ap.parse_args()
    names = sorted({p.name for d in (args.first, args.second) for p in d.glob("*.png")} - {"timed.png"})
    bad = [] if names else ["no pictures"]
    for name in names:
        one, two = args.first / name, args.second / name
        if not (one.exists() and two.exists()):
            print(f"{name:24} only in one of them")
            bad.append(name)
            continue
        a, b = colours(one), colours(two)
        if a == b:
            print(f"{name:24} the same")
            continue
        apart = collections.Counter(abs(x - y) for x, y in zip(a, b))
        del apart[0]
        most = max(apart)
        print(f"{name:24} at most {most}, in {100 * sum(apart.values()) / len(a):.2f}% of its colours; more than 1 in {sum(n for d, n in apart.items() if d > 1)} of {len(a)}")
        if len(a) != len(b) or (args.most is not None and most > args.most):
            bad.append(name)
    if bad and args.most is not None:
        sys.exit(f"error: not the same picture: {', '.join(bad)}")


if __name__ == "__main__":
    main()
