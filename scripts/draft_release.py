#!/usr/bin/env python3
"""Put a built installer on a draft GitHub release, for the Installer workflow.

    python3 scripts/draft_release.py --tag v0.1.0-alpha.1 --dir out [--dry-run]

`--dir` holds exactly the installer, Tomada_<version>_x64-setup.exe,
SHA256SUMS.txt with its hash, once updates are signed latest.json
(scripts/update_manifest.py), and when a Mac has built and tried it,
Tomada_<version>_aarch64.dmg with its line in SHA256SUMS.txt
(scripts/mac_release.py). The text is docs/releases/<tag>.md.

It never publishes. No release for the tag: it makes a draft, marked as a
pre-release. A draft: its files are replaced and its text is left as it
is. A published release, or more than one for the tag: it changes nothing and
fails. `--dry-run` checks everything and prints what it would do.

Uses `gh`, with GH_TOKEN and GITHUB_REPOSITORY from the environment. GitHub
lists drafts only to a token that may write.
"""
import argparse, hashlib, json, os, pathlib, re, subprocess, sys

SUMS = "SHA256SUMS.txt"
LATEST = "latest.json"


def fail(why):
    sys.exit(f"error: {why}")


def gh(*args):
    done = subprocess.run(["gh", *args], stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if done.returncode:
        fail(f"gh {' '.join(args[:3])} failed")
    return done.stdout


def dmg(tag):
    return f"Tomada_{tag[1:]}_aarch64.dmg"


def files(tag, folder):
    """The installer, its checksum file, the Mac's file and what installed apps read, if they are there, after checking them."""
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", tag):
        fail(f"{tag!r} is not a version tag")
    installer = folder / f"Tomada_{tag[1:]}_x64-setup.exe"
    found = sorted(p.name for p in folder.iterdir())
    signed = LATEST in found
    mac = [folder / dmg(tag)] * (dmg(tag) in found)
    if found != sorted([installer.name, SUMS] + [m.name for m in mac] + [LATEST] * signed):
        fail(f"expected {installer.name} and {SUMS} in {folder}, found {', '.join(found) or 'nothing'}")
    digest = hashlib.sha256(installer.read_bytes()).hexdigest()
    said = (folder / SUMS).read_text(encoding="ascii")
    if said.splitlines()[:1] != [f"{digest}  {installer.name}"]:
        fail(f"{SUMS} does not match {installer.name}, whose SHA-256 is {digest}")
    if said != "".join(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in [installer, *mac]):
        fail(f"{SUMS} does not name exactly {', '.join(f.name for f in [installer, *mac])} with their hashes")
    if signed:
        try:
            says = json.loads((folder / LATEST).read_text(encoding="ascii"))
            one = says["platforms"]["windows-x86_64"]
            good = says["version"] == tag[1:] and says["sha256"] == digest and one["url"].endswith(f"/releases/download/{tag}/{installer.name}") and bool(one["signature"])
        except (ValueError, KeyError, TypeError):
            good = False
        if not good:
            fail(f"{LATEST} is not for {installer.name}")
    return [str(installer), str(folder / SUMS)] + [str(m) for m in mac] + [str(folder / LATEST)] * signed


def releases(repo, tag):
    """Every release of the tag, drafts too: a draft has no page of its own to look up."""
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/releases?per_page=100"))
    return [r for page in pages for r in page if r["tag_name"] == tag]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dir", required=True, type=pathlib.Path)
    parser.add_argument("--notes", type=pathlib.Path, help="default: docs/releases/<tag>.md")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    repo = os.environ["GITHUB_REPOSITORY"]
    assets = files(args.tag, args.dir)
    notes = args.notes or pathlib.Path("docs/releases") / f"{args.tag}.md"
    if not notes.is_file() or not notes.read_text(encoding="utf-8").strip():
        fail(f"no release notes at {notes}")

    known = releases(repo, args.tag)
    if len(known) > 1:
        fail(f"{len(known)} releases have the tag {args.tag}; delete the extra drafts first")
    if known and not known[0]["draft"]:
        fail(f"{args.tag} is already published; its files are never replaced. Release a new version instead")
    if known:
        left = {a["name"] for a in known[0].get("assets", [])} - {pathlib.Path(a).name for a in assets}
        if left:
            print(f"::warning title=The draft holds more than this::{', '.join(sorted(left))} was there before and stays. {SUMS} doesn't name it")
        what = f"replaced the files of the draft {args.tag}"
        command = ["release", "upload", args.tag, *assets, "--clobber", "--repo", repo]
    else:
        what = f"made a draft pre-release {args.tag}"
        command = ["release", "create", args.tag, *assets, "--draft", "--prerelease", "--verify-tag", "--title", f"Tomada {args.tag[1:]}", "--notes-file", str(notes), "--repo", repo]
    if args.dry_run:
        print("dry run, nothing changed. Would run: gh " + " ".join(command))
        return
    gh(*command)
    print(f"{what}. Publish it by hand after checking the installer.")


if __name__ == "__main__":
    main()
