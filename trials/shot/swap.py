"""Put another file in place of one, in every clip that shows it, with the operations of today.

There is no operation for it. So each clip is taken out and put back, and all that was on it is said again.
"""
from fractions import Fraction


def swap_ops(state, old, new):
    line = state["timeline"]
    clips = [c for c in line["clips"] if c["media"] == old]
    ids = {c["id"] for c in clips}
    ops = [{"op": "remove_clip", "id": c["id"], "alone": True} for c in clips]
    for c in clips:
        add = {k: c[k] for k in ("id", "stream", "track", "start", "source_in", "duration") if k in c}
        if "speed" in c:
            # Its length in the file: the longer one would be refused before the speed is said.
            add["duration"] = str(Fraction(c["duration"]) * abs(Fraction(c["speed"])))
        ops.append({"op": "add_clip", "media": new, **add})
        if "speed" in c:
            ops.append({"op": "set_speed", "clip": c["id"], "speed": c["speed"]})
        if "transform" in c:
            ops.append({"op": "set_transform", "clip": c["id"], **c["transform"]})
        for e in c.get("effects", []):
            ops.append({"op": "add_effect", "clip": c["id"], **e})
        if "mask" in c:
            ops.append({"op": "set_mask", "clip": c["id"], "mask": c["mask"]})
        if "shutter" in c:
            ops.append({"op": "set_shutter", "clip": c["id"], "shutter": c["shutter"]})
        for k in c.get("keyframes", []):
            ops.append({"op": "set_keyframes", "clip": c["id"], **k})
        for g in c.get("gains", []):
            ops.append({"op": "set_gain", "clip": c["id"], **g})
    ops += [{"op": "add_transition", **x} for x in line.get("transitions", []) if ids & {x["from"], x["to"]}]
    return ops


def differences(before, after, old, new):
    """What is not as it was, apart from the file itself."""
    found = []

    def walk(a, b, at):
        if isinstance(a, dict) and isinstance(b, dict):
            for k in sorted({*a, *b}):
                walk(a.get(k), b.get(k), f"{at}.{k}")
        elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
            for i, (x, y) in enumerate(zip(a, b)):
                walk(x, y, f"{at}[{x.get('id', i) if isinstance(x, dict) else i}]")
        elif a != b and not (a == old and b == new):
            found.append(f"{at}: {a!r} -> {b!r}")

    walk(before, after, "")
    return found
