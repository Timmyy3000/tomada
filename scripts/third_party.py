#!/usr/bin/env python3
"""The licenses of the libraries inside the engine, as one text to go with it.

    python3 scripts/third_party.py x86_64-unknown-linux-gnu > THIRD-PARTY.txt

Every library that is built into the engine for that system, with the license files its own package carries.
"""
import json, pathlib, subprocess, sys


# Run in the engine's folder.
ROOT = pathlib.Path(".")


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked"], check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def main():
    target = sys.argv[1]
    where = {(p["name"], p["version"]): p for p in json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))["packages"]}
    used = {tuple(line.split()[:2]) for line in cargo("tree", "--edges", "normal", "--prefix", "none", "--target", target).splitlines() if line.strip()}
    out, bare = [], []
    for name, version in sorted(used):
        package = where[name, version.lstrip("v")]
        if not package["source"]:
            continue  # Tomada itself
        folder = pathlib.Path(package["manifest_path"]).parent
        texts = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"))]
        title = f"{name} {package['version']}, {package['license']}\n{package['repository'] or ''}".strip()
        if not texts:
            bare.append(title)
        out.append("\n\n".join([title, *(f.read_text(encoding="utf-8", errors="replace").strip() for f in texts)]))
    # Not a library: words the engine has in it.
    out.append((ROOT / "src/telemetry/words-license.txt").read_text(encoding="utf-8").strip() if (ROOT / "src/telemetry/words-license.txt").is_file() else "")
    out = [o for o in out if o]
    if len(out) < 20:
        sys.exit("error: hardly any libraries were found")
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("The engine of Tomada holds these libraries and a list of words, each under its own license.\n")
    print(("\n\n" + "=" * 80 + "\n\n").join(out))
    print(f"{len(out)} libraries, {len(bare)} of them without a license file of their own", *bare, sep="\n  ", file=sys.stderr)


if __name__ == "__main__":
    main()
