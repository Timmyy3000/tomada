#!/usr/bin/env python3
"""Puts the Mac's file beside the Windows installer for a release, if there is one that was built and tried.

    python3 scripts/mac_release.py find --tag v0.6.0 --dir mac       # writes `file` and `sha256` to $GITHUB_OUTPUT
    python3 scripts/mac_release.py add --tag v0.6.0 --dir out --mac mac --sha256 <what find said>

The .dmg comes from a run of mac-app.yml on the tag's own commit, started by a push to a release branch, in which both the
build and the trial on a clean Mac passed: the very file that was tried. Its download must have the hash GitHub gave it
when it was uploaded, and hold exactly this version's .dmg.

A Mac that never came must not hold up a release. So neither command fails: without such a file they say why, as a warning
in the log, and the release goes out with Windows alone.
"""
import argparse, hashlib, json, os, pathlib, shutil, subprocess, sys, zipfile

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import draft_release, installer_plan

WORKFLOW = ".github/workflows/mac-app.yml"
ARTIFACT = "tomada-mac"
JOBS = ("build", "try")


class NoMac(Exception):
    """Why there is no file for the Mac."""


def ask(path):
    return json.loads(draft_release.gh("api", path))


def digest(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def find(repo, commit, api):
    """The newest run that built and tried this commit's .dmg, with its artifact."""
    runs = api(f"repos/{repo}/actions/workflows/mac-app.yml/runs?head_sha={commit}&event=push&per_page=100")["workflow_runs"]
    runs = [
        r for r in runs
        if r["head_sha"] == commit and r["event"] == "push" and r["path"] == WORKFLOW and (r["head_branch"] or "").startswith("release/")
        and r["repository"]["full_name"] == repo and r["head_repository"]["full_name"] == repo
    ]
    if not runs:
        raise NoMac("no release branch has a Mac run on this commit")
    why = None
    for run in sorted(runs, key=lambda r: r["id"], reverse=True):
        jobs = {j["name"]: j["conclusion"] or j["status"] for j in api(f"repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100")["jobs"]}
        if run["conclusion"] != "success" or any(jobs.get(j) != "success" for j in JOBS):
            why = why or f"the Mac run isn't green ({', '.join(f'{j}: {jobs.get(j, 'never started')}' for j in JOBS)}): {run['html_url']}"
            continue
        found = [a for a in api(f"repos/{repo}/actions/runs/{run['id']}/artifacts?per_page=100")["artifacts"] if a["name"] == ARTIFACT]
        # A run that was started again can have one from each try.
        newest = max(found, key=lambda a: a["id"], default=None)
        if newest and not newest["expired"] and newest["workflow_run"]["head_sha"] == commit and (newest.get("digest") or "").startswith("sha256:"):
            return run, newest
        why = why or f"the Mac run has no file to take any more: {run['html_url']}"
    raise NoMac(why)


def unpack(archive, wanted, tag, folder):
    """The .dmg out of the artifact, after checking that it is what was uploaded and nothing else."""
    if f"sha256:{digest(archive)}" != wanted:
        raise NoMac(f"the downloaded file isn't what GitHub has ({wanted})")
    name = draft_release.dmg(tag)
    with zipfile.ZipFile(archive) as files:
        if files.namelist() != [name]:
            raise NoMac(f"the Mac's artifact holds {', '.join(files.namelist()) or 'nothing'}, not {name}")
        folder.mkdir(parents=True, exist_ok=True)
        files.extract(name, folder)
    return folder / name


def add(tag, folder, mac, sha256):
    """Put the .dmg beside the installer and its line into SHA256SUMS.txt: both or neither."""
    name = draft_release.dmg(tag)
    if not (mac / name).is_file():
        raise NoMac(f"{name} didn't arrive")
    if digest(mac / name) != sha256:
        raise NoMac(f"{name} isn't the file that was found before")
    sums = folder / draft_release.SUMS
    lines = [l for l in sums.read_text(encoding="ascii").splitlines() if not l.endswith(f"  {name}")]
    shutil.copyfile(mac / name, folder / name)
    sums.write_bytes("".join(f"{l}\n" for l in [*lines, f"{sha256}  {name}"]).encode("ascii"))


def without(why):
    print(f"::warning title=The release has no file for the Mac::{why}. Windows goes out alone. To add the Mac, get its run green, then start the job mac-file of this run again")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("do", choices=["find", "add"])
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dir", required=True, type=pathlib.Path)
    parser.add_argument("--mac", type=pathlib.Path)
    parser.add_argument("--sha256")
    args = parser.parse_args()
    try:
        if args.do == "add":
            add(args.tag, args.dir, args.mac, args.sha256)
            print(f"{draft_release.dmg(args.tag)} goes out too, SHA-256 {args.sha256}")
            return
        repo = os.environ["GITHUB_REPOSITORY"]
        run, artifact = find(repo, installer_plan.head(), ask)
        archive = pathlib.Path(os.environ.get("RUNNER_TEMP", "/tmp")) / "mac.zip"
        with open(archive, "wb") as out:
            subprocess.run(["gh", "api", f"repos/{repo}/actions/artifacts/{artifact['id']}/zip"], check=True, stdout=out)
        file = unpack(archive, artifact["digest"], args.tag, args.dir)
        said = f"**{file.name}** is taken from {run['html_url']}: the file that was built and tried there.\n\nSHA-256 `{digest(file)}`\n"
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            out.write(f"file=yes\nsha256={digest(file)}\n")
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            out.write(said)
        print(said)
    except NoMac as e:
        without(e)
    except (SystemExit, KeyError, TypeError, ValueError, OSError, subprocess.CalledProcessError, zipfile.BadZipFile) as e:
        without(f"looking for it failed ({e})")


if __name__ == "__main__":
    main()
