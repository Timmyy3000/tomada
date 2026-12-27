#!/usr/bin/env python3
"""Decides what CI has to run for a commit, and says at the end whether all of it passed.

    python3 scripts/ci_plan.py plan              # writes the parts to $GITHUB_OUTPUT
    python3 scripts/ci_plan.py answer            # reads $NEEDS, the results of every job

A part is left out only when nothing it tests has changed since a commit where CI passed: this one on another branch, or
one before it. The commit just before is not enough, its run may have been red or cancelled. When no such commit is
found, everything runs. So it does on `main`, `feat/redesign` and `release/**`, by hand, and when a run is started again.

On `feat/**` and `ci/**` the engine's part can be only some of the files of tests/: those a change can break. What isn't
known for certain runs. The merge queue runs everything on what is merged (merge_queue.py).
"""
import json, os, pathlib, re, subprocess, sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ci_shards

ALL = {"engine": True, "desktop": True, "native": True}
# Text that no test, build or program reads: test_ci.py looks for one that does. An .md file elsewhere counts as code
# (build.rs hashes all of src/).
WORDS = re.compile(r"docs/.+|[^/]+\.md|\.github/[^/]+\.md|(assets/fonts|desktop|desktop/src/adapter/engine|scripts)/[^/]+\.md")
# Where others' work comes together, beside release/**: everything runs.
WHOLE = ("refs/heads/main", "refs/heads/feat/redesign")
APP = re.compile(r"desktop/.+")
# The app's native part reads nothing outside its folder; the workflow is how it is tested.
NATIVE = re.compile(r"desktop/src-tauri/.+|\.github/workflows/ci\.yml")
# What each job is part of. A job that isn't here must always pass.
PARTS = {"engine-quick": "engine", "engine-unit": "engine", "engine-tests": "engine", "engine-clippy": "engine", "desktop": "desktop", "desktop-engine": "desktop", "host-tests": "native"}


def parts(changed, app_alone):
    """What to run for these changed files; `app_alone`: whether a change to the app may leave out the engine's tests."""
    code = [f for f in changed if not WORDS.fullmatch(f)]
    if not code:
        return {"engine": False, "desktop": False, "native": False}
    native = any(NATIVE.fullmatch(f) for f in code)
    return {"engine": not (app_alone and all(APP.fullmatch(f) for f in code)), "desktop": True, "native": native}


def tests(changed, there):
    """The files of tests/ that these changes can break, or None for all of them. `there`: those that exist."""
    code = [f for f in changed if not WORDS.fullmatch(f) and not APP.fullmatch(f)]
    # Each is a program of its own: what is in one is in no other. test_ci.py looks that none takes in another.
    names = [m[1] if (m := re.fullmatch(r"tests/(\w+)\.rs", f)) else None for f in code]
    if not code or None in names:
        return None
    return sorted(set(names) & set(there)) or None


def plan(event, ref, passed, commits, diff, there=()):
    """The parts, the files of tests/ (None: all), and why. `passed`: where CI passed; `commits`: this one and all before it; `diff`: what differs from one."""
    if event not in ("push", "pull_request") or ref in WHOLE or ref.startswith("refs/heads/release/"):
        return dict(ALL), None, "everything runs here"
    app_alone = event == "push" and ref.startswith(("refs/heads/feat/", "refs/heads/ci/"))
    best, some, why = dict(ALL), None, "no commit up to this one passed"
    much = lambda found, some: (sum(found.values()), len(there) if some is None else len(some))
    for commit in [c for c in commits if c in passed][:20]:
        changed = diff(commit)
        found = parts(changed, app_alone)
        picked = tests(changed, there) if app_alone and found["engine"] else None
        if much(found, picked) < much(best, some) or why.startswith("no "):
            best, some, why = found, picked, f"{len(changed)} files differ from {commit[:10]}, which passed"
    return best, some, why


def jobs(some, most=4):
    """The numbers of the jobs that share them: as many as they fill, a job being good for three minutes of tests."""
    if some is None:
        return list(range(1, most + 1))
    times = json.loads(ci_shards.TIMES.read_text(encoding="utf-8"))
    seconds = sum(s for _, _, s in [(0, 0, load) for load, _ in ci_shards.share(some, times, 1)])
    return list(range(1, min(most, 1 + int(seconds // 180)) + 1))


def answer(needs, wanted):
    """What is wrong with these results: a part that was wanted must have passed, and only another may be skipped."""
    wrong = [f"{job} is not among the results" for job in ["plan", "merge-queue", *PARTS] if job not in needs]
    for job, was in needs.items():
        left_out = wanted.get(PARTS.get(job)) == "false"
        if was["result"] != ("skipped" if left_out else "success"):
            wrong.append(f"{job}: {was['result']}" + (", though it was to be left out" if left_out else ""))
    return wrong


def run(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8").stdout


def main():
    if sys.argv[1:] == ["answer"]:
        needs = json.loads(os.environ["NEEDS"])
        wrong = answer(needs, needs.get("plan", {}).get("outputs", {}))
        print("\n".join(wrong) or "every part passed, or was left out by the plan")
        sys.exit(1 if wrong else 0)
    if sys.argv[1:] != ["plan"]:
        sys.exit(__doc__)
    try:
        event = os.environ["GITHUB_EVENT_NAME"] if os.environ["GITHUB_RUN_ATTEMPT"] == "1" else "again"
        passed = set()
        # Not pull requests: anyone may open one, and what passed there was its own idea of CI. By hand everything runs,
        # and so the merge queue starts it (merge_queue.py): that is where `next` comes from.
        for started in ("push", "workflow_dispatch"):
            query = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/workflows/ci.yml/runs?status=success&event={started}&per_page=100"
            passed |= {r["head_sha"] for r in json.loads(run("gh", "api", query))["workflow_runs"]}
        commits = run("git", "rev-list", "HEAD").split()
        diff = lambda commit: run("git", "diff", "--no-renames", "--name-only", "-z", commit, "HEAD").split("\0")[:-1]
        found, some, why = plan(event, os.environ["GITHUB_REF"], passed, commits, diff, ci_shards.test_files())
    except (subprocess.CalledProcessError, KeyError, ValueError) as e:
        found, some, why = dict(ALL), None, f"what passed before couldn't be read ({e})"
    lines = [f"{part}={str(on).lower()}" for part, on in found.items()]
    lines += [f"tests={' '.join(some or [])}", f"jobs={json.dumps(jobs(some))}"]
    print(*lines, why, sep="\n")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
