#!/usr/bin/env python3
"""Write latest.json, which an installed Tomada reads to update itself (desktop/src-tauri/src/update.rs).

    python3 scripts/update_manifest.py --version 0.6.0 --dir out [--url <address of the installer>]

`--dir` holds Tomada_<version>_x64-setup.exe, SHA256SUMS.txt and the installer's signature, <installer>.sig, made with
`tauri signer sign --app-version <version>`. The installer is not changed. The signature file goes into latest.json and is
removed: draft_release.py takes exactly what a release has.

This checks that everything belongs together, not the signature itself: only the app has the public key's last word.
"""
import argparse, base64, binascii, hashlib, json, pathlib, re, sys

HOME = "https://github.com/Timmyy3000/tomada/releases/download"


def fail(why):
    sys.exit(f"error: {why}")


def signed_for(signature):
    """The version a signature was made for, out of its trusted comment."""
    try:
        lines = base64.b64decode(signature, validate=True).decode("utf-8").splitlines()
    except (binascii.Error, UnicodeDecodeError):
        fail("the signature isn't one of tauri signer")
    comment = next((l for l in lines if l.startswith("trusted comment:")), "")
    found = re.search(r"(?:^|\s)version:\s*v?([0-9][^\s]*)", comment)
    return found and found[1]


def manifest(version, folder, url=None):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        fail(f"{version!r} is not a version")
    installer = folder / f"Tomada_{version}_x64-setup.exe"
    signature = pathlib.Path(f"{installer}.sig")
    for f in (installer, signature):
        if not f.is_file():
            fail(f"no {f.name} in {folder}")
    signature = signature.read_text(encoding="ascii").strip()
    if signed_for(signature) != version:
        fail(f"the installer is signed for version {signed_for(signature)}, not {version}")
    # `sha256` is for people and scripts: the app goes by the signature, which covers every byte.
    return {
        "version": version,
        "sha256": hashlib.sha256(installer.read_bytes()).hexdigest(),
        "platforms": {"windows-x86_64": {"url": url or f"{HOME}/v{version}/{installer.name}", "signature": signature}},
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--dir", required=True, type=pathlib.Path)
    parser.add_argument("--url")
    args = parser.parse_args()
    made = manifest(args.version, args.dir, args.url)
    (args.dir / "latest.json").write_text(json.dumps(made, indent=2) + "\n", encoding="ascii")
    (args.dir / f"Tomada_{args.version}_x64-setup.exe.sig").unlink()
    print(f"latest.json for {args.version}, SHA-256 {made['sha256']}")


if __name__ == "__main__":
    main()
