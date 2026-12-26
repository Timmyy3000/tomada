"""Fails when docs/telemetry.md doesn't show the messages the engine's tests compare with what is sent.

    python3 scripts/telemetry_docs.py
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
shown = [json.loads(b) for b in re.findall(r"```json\n(.*?)```", (ROOT / "docs/telemetry.md").read_text(encoding="utf-8"), re.S)]
meant = [json.loads((ROOT / "src/telemetry" / f"{name}.json").read_text(encoding="utf-8")) for name in ("usage", "feedback")]
if shown != meant:
    sys.exit("docs/telemetry.md must show src/telemetry/usage.json and feedback.json as they are")
