"""Checks that the engine of a release knows its version and how it is installed.

    python3 scripts/engine_release.py <the engine> <version> <app|npm>

An engine that doesn't know sends no usage counts and no feedback (docs/telemetry.md), and nobody would notice. It is
read and not started: a Mac's engine is made on another kind of Mac. The build gets both in one variable:

    TOMADA_RELEASE=tomada-release:<version>:<app|npm>

With `none` for the version it checks the opposite: the engine of a build that is no release (scripts/engine_pin.py) knows
no version, so nobody who tries it is counted as a user.
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIRST = (0, 69, 0)  # the contract of the first engine that asks for it


def wrong(engine, version, installed, contract):
    """What is wrong, if anything."""
    found = {m.decode() for m in re.findall(rb"tomada-release:[0-9a-z.\-]+:(?:app|npm)", engine)}
    if version == "none":
        return f"this build is no release, and its engine says {sorted(found)}" if found else None
    if not re.fullmatch(r"\d{1,8}\.\d{1,8}\.\d{1,8}(-(nightly|beta|alpha|rc)(\.\d{1,8}){0,2})?", version):
        return f"{version!r} is no version the engine takes: see version() in src/telemetry.rs"
    if installed not in ("app", "npm"):
        return f"{installed!r} is neither app nor npm"
    numbers = tuple(int(n) for n in re.match(r"(\d+)\.(\d+)\.(\d+)", version).groups())
    if tuple(int(n) for n in contract.split(".")) < FIRST:
        # An engine from before there was any of this. Not in a version that promises it.
        return None if numbers < (0, 9, 0) else f"version {version} has an engine of contract {contract}, from before {'.'.join(map(str, FIRST))}: move the pin"
    if found != {f"tomada-release:{version}:{installed}"}:
        return f"the engine should say it is {version} from {installed}, and says {sorted(found) or 'nothing'}"
    return None


if __name__ == "__main__":
    pin = json.loads((ROOT / "desktop/engine-pin.json").read_text(encoding="utf-8"))
    said = wrong(pathlib.Path(sys.argv[1]).read_bytes(), sys.argv[2], sys.argv[3], pin["contractVersion"])
    if said:
        sys.exit(said)
    print("the engine of a build that is no release: it knows no version" if sys.argv[2] == "none" else f"the engine at the pin, contract {pin['contractVersion']}, fits version {sys.argv[2]} from {sys.argv[3]}")
