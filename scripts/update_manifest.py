#!/usr/bin/env python3
"""Write latest.json, which an installed Tomada reads to update itself (desktop/src-tauri/src/update.rs).

    python3 scripts/update_manifest.py --version 0.6.0 --dir out [--url <address of the installer>] [--conf <tauri.conf.json>]

`--dir` holds Tomada_<version>_x64-setup.exe, SHA256SUMS.txt and the installer's signature, <installer>.sig, made with
`tauri signer sign --app-version <version>`. The installer is not changed. The signature file goes into latest.json and is
removed: draft_release.py takes exactly what a release has.

This checks that everything belongs together, the key by its number, not the signature itself: the app has the last word.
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


def key_id(text, what):
    """The number of the key in what `tauri signer` writes, a public key or a signature: eight bytes, made with the key."""
    try:
        line = base64.b64decode(text, validate=True).decode("utf-8").splitlines()[1]
        found = base64.b64decode(line, validate=True)
    except (binascii.Error, UnicodeDecodeError, IndexError):
        fail(f"{what} isn't one of tauri signer")
    if len(found) < 10:
        fail(f"{what} isn't one of tauri signer")
    return found[2:10][::-1].hex().upper()


def manifest(version, folder, pubkey, url=None):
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
    # Else every installed Tomada would take the update for somebody else's.
    ours, used = key_id(pubkey, "pubkey in tauri.conf.json"), key_id(signature, "the signature")
    if ours != used:
        fail(f"the installer is signed with key {used}, but the app asks for key {ours}")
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
    parser.add_argument("--conf", type=pathlib.Path, default=pathlib.Path("desktop/src-tauri/tauri.conf.json"))
    parser.add_argument("--url")
    args = parser.parse_args()
    pubkey = json.loads(args.conf.read_text(encoding="utf-8"))["plugins"]["updater"]["pubkey"]
    made = manifest(args.version, args.dir, pubkey, args.url)
    (args.dir / "latest.json").write_text(json.dumps(made, indent=2) + "\n", encoding="ascii")
    (args.dir / f"Tomada_{args.version}_x64-setup.exe.sig").unlink()
    print(f"latest.json for {args.version}, SHA-256 {made['sha256']}")


if __name__ == "__main__":
    main()
