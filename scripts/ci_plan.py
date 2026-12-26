#!/usr/bin/env python3
"""Decides what CI has to run for a commit, and says at the end whether all of it passed.

    python3 scripts/ci_plan.py plan              # writes the parts to $GITHUB_OUTPUT
    python3 scripts/ci_plan.py answer            # reads $NEEDS, the results of every job

A part is left out only when nothing it tests has changed since a commit where CI passed: this one on another branch, or
one before it. The commit just before is not enough, its run may have been red or cancelled. When no such commit is
found, everything runs. So it does on `main`, `feat/redesign` and `release/**`, by hand, and when a run is started again.
"""
import json, os, re, subprocess, sys

ALL = {"engine": True, "desktop": True}
# Text that no test, build or program reads: test_ci.py looks for one that does. An .md file elsewhere counts as code
# (build.rs hashes all of src/).
WORDS = re.compile(r"docs/.+|[^/]+\.md|\.github/[^/]+\.md|(assets/fonts|desktop|desktop/src/adapter/engine|scripts)/[^/]+\.md")
# Where others' work comes together, beside release/**: everything runs.
WHOLE = ("refs/heads/main", "refs/heads/feat/redesign")
APP = re.compile(r"desktop/.+")
# What each job is part of. A job that isn't here must always pass.
PARTS = {"engine-quick": "engine", "engine-unit": "engine", "engine-tests": "engine", "engine-clippy": "engine", "desktop": "desktop", "desktop-engine": "desktop"}


def parts(changed, app_alone):
    """What to run for these changed files; `app_alone`: whether a change to the app may leave out the engine's tests."""
    code = [f for f in changed if not WORDS.fullmatch(f)]
    if not code:
        return {"engine": False, "desktop": False}
    if app_alone and all(APP.fullmatch(f) for f in code):
        return {"engine": False, "desktop": True}
    return dict(ALL)


def plan(event, ref, passed, commits, diff):
    """The parts, and why. `passed`: where CI passed; `commits`: this one and all before it; `diff`: what differs from one."""
    if event not in ("push", "pull_request") or ref in WHOLE or ref.startswith("refs/heads/release/"):
        return dict(ALL), "everything runs here"
    app_alone = event == "push" and ref.startswith(("refs/heads/feat/", "refs/heads/ci/"))
    best, why = dict(ALL), "no commit up to this one passed"
    for commit in [c for c in commits if c in passed][:20]:
        changed = diff(commit)
        found = parts(changed, app_alone)
        if sum(found.values()) < sum(best.values()) or why.startswith("no "):
            best, why = found, f"{len(changed)} files differ from {commit[:10]}, which passed"
    return best, why


def answer(needs, wanted):
    """What is wrong with these results: a part that was wanted must have passed, and only another may be skipped."""
    wrong = [f"{job} is not among the results" for job in ["plan", *PARTS] if job not in needs]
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
        found, why = plan(event, os.environ["GITHUB_REF"], passed, commits, diff)
    except (subprocess.CalledProcessError, KeyError, ValueError) as e:
        found, why = dict(ALL), f"what passed before couldn't be read ({e})"
    lines = [f"{part}={str(on).lower()}" for part, on in found.items()]
    print(*lines, why, sep="\n")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
