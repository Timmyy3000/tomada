#!/usr/bin/env python3
"""Says which engine a build of the app or of the npm packages takes, for installer.yml, mac-app.yml and npm.yml.

    python3 scripts/engine_pin.py            # writes `commit`, `sources` and `release` to $GITHUB_OUTPUT

On `main`, release branches and version tags it is the one in desktop/engine-pin.json, and that has to be the engine of the
commit itself: the same sources and the same contract. Else this fails, so a pin nobody raised can't ship.

Everywhere else a build takes the engine of its own commit, whatever the pin says: engine-pin.json is written anew before
the app is built. `release` is then `no`, and the engine isn't told a version, so it sends nothing (docs/telemetry.md) and
is never taken for a release's.

`sources` is one short name for all the engine is made of, for the caches: commits with the same engine share it.
"""
import argparse, hashlib, json, os, pathlib, re, subprocess, sys

PIN = pathlib.Path("desktop/engine-pin.json")
MADE_OF = ["src", "assets", "build.rs", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]


def fail(why):
    sys.exit(f"error: {why}")


def released(ref):
    """Whether what is built from here is given to people."""
    return ref == "refs/heads/main" or ref.startswith(("refs/heads/release/", "refs/tags/"))


def git(root, *args):
    done = subprocess.run(["git", *args], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
    return done.stdout if done.returncode == 0 else None


def parts(root, commit):
    """What the engine is made of at a commit: each part with git's own hash of it."""
    listed = git(root, "ls-tree", commit, "--", *MADE_OF)
    if listed is None:
        # A checkout of one commit has no other.
        git(root, "fetch", "--quiet", "--depth", "1", "origin", commit)
        listed = git(root, "ls-tree", commit, "--", *MADE_OF)
    if not listed:
        fail(f"commit {commit} isn't here and can't be fetched")
    return dict(reversed(line.split(" ", 2)[2].split("\t")) for line in listed.splitlines())


def contract(root, commit):
    said = re.search(r'^pub const CONTRACT_VERSION: &str = "([\d.]+)";', git(root, "show", f"{commit}:src/contract.rs") or "", re.M)
    return said[1] if said else fail(f"src/contract.rs at {commit} names no contract")


def choose(ref, root=pathlib.Path(".")):
    """The engine's commit, the name of its sources, and whether this is a release's."""
    head = git(root, "rev-parse", "HEAD^{commit}").strip()
    own = parts(root, head)
    name = hashlib.sha256(json.dumps(own, sort_keys=True).encode()).hexdigest()[:20]
    if not released(ref):
        (root / PIN).write_text(json.dumps({"engineCommit": head, "contractVersion": contract(root, head)}, indent=2) + "\n", encoding="utf-8", newline="\n")
        return head, name, False
    pin = json.loads((root / PIN).read_text(encoding="utf-8"))
    commit = pin["engineCommit"]
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        fail(f"{PIN} names no commit: {commit!r}")
    at_pin = parts(root, commit)
    other = [p for p in MADE_OF if at_pin.get(p) != own.get(p)]
    if other:
        fail(f"{PIN} names the engine at {commit[:8]}, and this commit has another: {', '.join(other)} differ. Raise the pin to a commit with this engine")
    if pin["contractVersion"] != contract(root, commit):
        fail(f"{PIN} says contract {pin['contractVersion']}, and the engine it names has {contract(root, commit)}")
    return commit, name, True


def main():
    argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter).parse_args()
    root = pathlib.Path(__file__).resolve().parent.parent
    commit, name, release = choose(os.environ["GITHUB_REF"], root)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write(f"commit={commit}\nsources={name}\nrelease={'yes' if release else 'no'}\n")
    print(f"the engine at the pin, {commit}: the same as this commit's" if release else f"this commit's own engine, {commit}. Not for a release")


if __name__ == "__main__":
    main()
