#!/usr/bin/env python3
"""Decides whether the Installer workflow has to build, or whether a tag can take the installer that was built before.

    python3 scripts/installer_plan.py --dir out          # writes `build` and `version` to $GITHUB_OUTPUT
    python3 scripts/installer_plan.py --say out          # says in the run's summary which file it is
    python3 scripts/installer_plan.py --version          # says the version, or that there are several
    python3 scripts/installer_plan.py --tests            # waits for the commit's tests, and fails unless they passed

A tag takes the installer of its own commit when this workflow already built and tested it there on a release branch:
the same bytes that were tried, and minutes less. The run must be this repository's own, of installer.yml, started by
a push to release/**, on exactly the tag's commit, and green. A pull request can't start that workflow, and a fork's
runs are in the fork. The download must have the hash GitHub gave it when it was uploaded, and hold exactly the
installer of this version with its checksum file. Otherwise the tag builds, as any other release commit does.

First it checks that the version is the same everywhere, and that a tag names it.
"""
import argparse, hashlib, json, os, pathlib, re, subprocess, sys, time, zipfile

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import draft_release
from draft_release import fail

WORKFLOW = ".github/workflows/installer.yml"
TESTS = ".github/workflows/ci.yml"
ARTIFACT = "tomada-windows-installer"
# What goes into the installer: the app's native part and its settings, the programs beside the app, and how it is built.
# main, next, release branches, tags and runs by hand don't ask: they always build.
PATHS = re.compile(r"\.github/workflows/installer\.yml|desktop/src-tauri/.+|desktop/engine-pin\.json|desktop/agent-host/(?!__tests__/).+|desktop/(package\.json|bun\.lock)|desktop/scripts/(build-agent\.mjs|check-imports\.ps1|check-agent-folder\.mjs|check-claude-npm\.mjs|try-codex\.mjs)|scripts/(test_)?(draft_release|installer_plan|mac_release|engine_release|update_manifest|engine_pin)\.py|docs/releases/.+")


def ask(path):
    return json.loads(draft_release.gh("api", path))


def head():
    """The commit that is checked out: a tag's, also where the tag is an object of its own."""
    return subprocess.run(["git", "rev-parse", "HEAD^{commit}"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()


def version(ref, root=pathlib.Path(".")):
    """The app's version, the same in its three files, and the tag's when there is one."""
    read = lambda name: (root / name).read_text(encoding="utf-8")
    app = json.loads(read("desktop/src-tauri/tauri.conf.json"))["version"]
    package = json.loads(read("desktop/package.json"))["version"]
    crate = re.search(r'^version = "(.+)"', read("desktop/src-tauri/Cargo.toml"), re.M)[1]
    if package != app or crate != app:
        fail(f"the versions differ: tauri.conf.json {app}, package.json {package}, Cargo.toml {crate}")
    if ref.startswith("refs/tags/"):
        tag = ref.removeprefix("refs/tags/")
        if tag != f"v{app}":
            fail(f"tag {tag} doesn't match the app's version {app} (tauri.conf.json): tag v{app}, or change the version first")
        if not (root / f"docs/releases/v{app}.md").is_file():
            fail(f"docs/releases/v{app}.md, the release's text, isn't there")
    return app


def must_build(event, ref, changed):
    if event != "push" or ref in ("refs/heads/main", "refs/heads/next") or ref.startswith(("refs/heads/release/", "refs/tags/")):
        return True
    return any(PATHS.fullmatch(f) for f in changed())


def ready(repo, commit, api):
    """The newest run that built this commit's installer, with its artifact; or None, and why."""
    runs = api(f"repos/{repo}/actions/workflows/installer.yml/runs?head_sha={commit}&event=push&status=success&per_page=100")["workflow_runs"]
    good = [
        r for r in runs
        if r["head_sha"] == commit and r["event"] == "push" and r["conclusion"] == "success" and r["path"] == WORKFLOW
        and (r["head_branch"] or "").startswith("release/")
        and r["repository"]["full_name"] == repo and r["head_repository"]["full_name"] == repo
    ]
    why = "no release branch has a green installer run on this commit"
    for run in sorted(good, key=lambda r: r["id"], reverse=True):
        found = api(f"repos/{repo}/actions/runs/{run['id']}/artifacts?per_page=100")["artifacts"]
        found = [a for a in found if a["name"] == ARTIFACT]
        # A run that was started again can have one from each try.
        newest = max(found, key=lambda a: a["id"], default=None)
        if newest and not newest["expired"] and newest["workflow_run"]["head_sha"] == commit and re.fullmatch(r"sha256:[0-9a-f]{64}", newest.get("digest") or ""):
            return run, newest
        why = f"run {run['id']} has no installer to take"
    return None, why


def tests(repo, commit, api):
    """What CI says of this commit, on main or a release branch: "passed", "running", or why not."""
    runs = api(f"repos/{repo}/actions/workflows/ci.yml/runs?head_sha={commit}&event=push&per_page=100")["workflow_runs"]
    runs = [
        r for r in runs
        if r["head_sha"] == commit and r["event"] == "push" and r["path"] == TESTS and re.fullmatch("main|release/.+", r["head_branch"] or "")
        and r["repository"]["full_name"] == repo and r["head_repository"]["full_name"] == repo
    ]
    for run in runs:
        if run["conclusion"] == "success":
            jobs = api(f"repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100")["jobs"]
            if any(j["name"] == "CI passed" and j["conclusion"] == "success" for j in jobs):
                print(f"The tests of {commit} passed on {run['head_branch']}: {run['html_url']}")
                return "passed"
    if any(r["status"] != "completed" for r in runs):
        return "running"
    return "CI didn't pass on this commit: " + ", ".join(r["html_url"] for r in runs) if runs else "CI never ran on this commit on main or a release branch"


def wait_for_tests(repo, commit, api, minutes=30):
    for _ in range(minutes * 2):
        said = tests(repo, commit, api)
        if said == "passed":
            return
        if said != "running":
            fail(f"{said}. No draft is made")
        print("the tests are still running", flush=True)
        time.sleep(30)
    fail(f"the tests didn't end within {minutes} minutes. Start this job again when they have")


def unpack(archive, digest, tag, folder):
    """The artifact's files, after checking that it is what was uploaded and holds this version's installer alone."""
    with open(archive, "rb") as file:
        got = "sha256:" + hashlib.file_digest(file, "sha256").hexdigest()
    if got != digest:
        fail(f"the downloaded artifact is {got}, GitHub has {digest}")
    folder.mkdir(parents=True)
    with zipfile.ZipFile(archive) as files:
        names = files.namelist()
        if sorted(names) != sorted([f"Tomada_{tag[1:]}_x64-setup.exe", draft_release.SUMS]):
            fail(f"the artifact holds {', '.join(names) or 'nothing'}")
        files.extractall(folder)
    draft_release.files(tag, folder)


def take(repo, commit, tag, folder):
    """Put the installer that was built before into `folder`, and return its run's address. None when there is none."""
    try:
        run, artifact = ready(repo, commit, ask)
        if not run:
            print(f"::warning title=The installer is built again::{artifact}. This is not the file that was tried")
            return None
        archive = pathlib.Path(os.environ.get("RUNNER_TEMP", "/tmp")) / "installer.zip"
        with open(archive, "wb") as out:
            subprocess.run(["gh", "api", f"repos/{repo}/actions/artifacts/{artifact['id']}/zip"], check=True, stdout=out)
        unpack(archive, artifact["digest"], tag, folder)
    except (SystemExit, KeyError, ValueError, OSError, subprocess.CalledProcessError, zipfile.BadZipFile) as e:
        print(f"::warning title=The installer is built again::the one built before can't be used ({e}). This is not the file that was tried")
        return None
    print(f"The installer of {commit}, built and tested on {run['head_branch']}: {run['html_url']}")
    return run["html_url"]


def say(folder, taken):
    """One line for the run's summary: which file this is."""
    digest, name = (folder / draft_release.SUMS).read_text(encoding="ascii").split()
    if taken:
        return f"**{name}** is taken from {taken}: the file that was built and tested there.\n\nSHA-256 `{digest}`\n"
    return f"**{name}** was built here. It is not the file you tried from another run.\n\nSHA-256 `{digest}`\n"


def built(repo, branch, api):
    """The commits this branch has a green run and an installer of, the newest first."""
    for a in api(f"repos/{repo}/actions/artifacts?name={ARTIFACT}&per_page=100")["artifacts"]:
        of = a["workflow_run"]
        if of["head_branch"] == branch and of["head_repository_id"] == of["repository_id"]:
            run = api(f"repos/{repo}/actions/runs/{of['id']}")
            if run["conclusion"] == "success" and run["path"] == WORKFLOW:
                yield of["head_sha"]


def git(*args):
    return subprocess.run(["git", *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")


def left():
    """Where this branch left `next` or `main`, whichever it was later: what is in there isn't its own."""
    found = None
    for trunk in ("origin/main", "origin/next"):
        base = git("merge-base", trunk, "HEAD").stdout.strip()
        if base and (not found or not git("merge-base", "--is-ancestor", found, base).returncode):
            found = base
    return found


def changed(repo, branch, api=ask):
    """What this branch changed itself, and since its last installer when it has one. Not since the last push: that one's
    run may have been cancelled, or red."""
    try:
        since = [left(), next(built(repo, branch, api), None)]
    except (SystemExit, KeyError, ValueError) as e:
        print(f"what was built before couldn't be read ({e})")
        return [WORKFLOW]
    print(f"compared with where it began, {since[0] or 'unknown'}, and with its last installer, {since[1] or 'none'}")
    diffs = [git("diff", "--no-renames", "--name-only", "-z", commit, "HEAD") for commit in since if commit]
    if not since[0] or any(d.returncode for d in diffs):
        # Not known: build.
        return [WORKFLOW]
    return sorted(set.intersection(*(set(d.stdout.split("\0")[:-1]) for d in diffs)))


def main():
    parser = argparse.ArgumentParser()
    todo = parser.add_mutually_exclusive_group(required=True)
    todo.add_argument("--dir", type=pathlib.Path, help="where a ready installer goes; must not exist")
    todo.add_argument("--tests", action="store_true")
    todo.add_argument("--say", type=pathlib.Path, help="the folder with the installer; $TAKEN: the run it is from, if any")
    todo.add_argument("--version", action="store_true")
    args = parser.parse_args()
    if args.version:
        print(version(os.environ["GITHUB_REF"]))
        return
    if args.say:
        text = say(args.say, os.environ.get("TAKEN"))
        print(text)
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            out.write(text)
        return
    if args.tests:
        return wait_for_tests(os.environ["GITHUB_REPOSITORY"], head(), ask)
    ref = os.environ["GITHUB_REF"]
    app = version(ref)
    taken = None
    build = must_build(os.environ["GITHUB_EVENT_NAME"], ref, lambda: changed(os.environ["GITHUB_REPOSITORY"], ref.removeprefix("refs/heads/")))
    if ref.startswith("refs/tags/"):
        taken = take(os.environ["GITHUB_REPOSITORY"], head(), f"v{app}", args.dir)
        build = not taken
    lines = f"build={str(build).lower()}\nversion={app}\ntaken={taken or ''}\n"
    print(lines, end="")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write(lines)


if __name__ == "__main__":
    main()
