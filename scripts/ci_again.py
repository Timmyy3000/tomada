#!/usr/bin/env python3
"""Runs the tests that failed once more, alone, and says which of them only failed by chance.

    cargo nextest run ... --profile ci || python3 scripts/ci_again.py engine -- cargo nextest run ...
    python3 scripts/ci_again.py app --results first.json --again again.json --outside errors.json -- bunx vitest run
    python3 scripts/ci_again.py counted --results first.json --again again.json --least 50
    python3 scripts/ci_again.py list results/ --write second.json [--decide] [--named earlier.json]

A test that passes then makes the job green, and is written down (chance.json, and a note on the run): somebody has to
look at it (ci_chance.py lists them). More than MOST at once are no chance, nor is a fault that is no test's, such as
one of the build. Nothing is left out by this: every test still has to pass.
"""
import argparse, json, os, pathlib, subprocess, sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ci_shards

MOST = 5
NOTE = "Passed on its second try"
FAILED = "Failed test"
ITSELF = " (the file itself)"


def note(kind, title, text):
    """On the run's page, where merge_queue.py and ci_chance.py read it."""
    text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    print(f"::{kind} title={title}::{text}", flush=True)


def verdict(failed, again, out):
    """`again`: runs these tests alone and says which passed. The exit code."""
    failed = sorted(set(failed))
    out.unlink(missing_ok=True)
    if not failed:
        print("what failed was no test, so it isn't tried again")
        return 1
    if len(failed) > MOST:
        print(f"{len(failed)} tests failed, which is no chance: they aren't tried again")
        passed = set()
    else:
        print(f"once more, alone: {', '.join(failed)}", flush=True)
        passed = set(again(failed))
    for test in failed:
        note(*(("warning", NOTE) if test in passed else ("error", FAILED)), test)
    out.write_text(json.dumps(sorted(passed & set(failed))), encoding="utf-8")
    return 0 if set(failed) <= passed else 1


def engine(command, junit):
    results = list(ci_shards.ran([junit])) if junit.is_file() else []
    failed = {" ".join(test): test for test, passed, _ in results if not passed}

    def again(names):
        wanted = " | ".join(f"(binary_id(={failed[n][0]}) & test(={failed[n][1]}))" for n in names)
        after = junit.parent.parent / "again/junit.xml"
        after.unlink(missing_ok=True)
        # The profile `again` runs one at a time and writes to a file of its own.
        done = subprocess.run([*command, "--profile", "again", "-E", wanted])
        ran = [(" ".join(t), passed) for t, passed, _ in ci_shards.ran([after])] if after.is_file() else []
        return {n for n, passed in ran if passed} if done.returncode == 0 or ran else set()
    return verdict(failed, again, junit.parent / "chance.json")


def cases(file):
    """Every test of a report of vitest: its name with its file, and how it went."""
    report = json.loads(file.read_text(encoding="utf-8"))
    root = pathlib.Path.cwd()
    for suite in report["testResults"]:
        name = pathlib.Path(suite["name"])
        name = name.relative_to(root) if name.is_relative_to(root) else name
        for case in suite["assertionResults"]:
            yield f"{name.as_posix()} {case['fullName']}", case["status"]
        # A file that breaks before its first test has none, and says so of itself.
        if suite["status"] == "failed" and not any(c["status"] == "failed" for c in suite["assertionResults"]):
            yield name.as_posix() + ITSELF, "failed"


def app(command, results, again_file, outside):
    # An error outside any test isn't in the report. Then the failed tests aren't all there is, and without the count
    # nobody knows.
    if not outside.is_file() or json.loads(outside.read_text(encoding="utf-8")) != 0:
        print("there were errors outside any test, or nobody counted them: nothing is tried again")
        results = outside.with_name("none")
    failed = [name for name, how in cases(results) if how == "failed"] if results.is_file() else []

    def again(names):
        again_file.unlink(missing_ok=True)
        files = sorted({n.split(" ", 1)[0] for n in names})
        done = subprocess.run([*command, *files, "--no-file-parallelism", "--reporter=default", "--reporter=json", f"--outputFile.json={again_file}"])
        after = dict(cases(again_file)) if again_file.is_file() else {}
        # All of these files have to pass now, also what passed before.
        if done.returncode or any(how == "failed" for how in after.values()):
            return set()
        return {n for n in names if after.get(n) == "passed" or n.endswith(ITSELF)}
    return verdict(failed, again, outside.with_name("chance.json"))


def counted(results, again_file, least):
    """Every test of the report ran and passed, at the latest on its second try."""
    second = list(cases(again_file)) if again_file.is_file() else []
    after = {name for name, how in second if how == "passed"}
    all_ = list(cases(results))
    # One that broke before its first test has its tests only in the second run, and all of them have to have passed.
    broke = {name.split(" ", 1)[0] for name, _ in all_ if name.endswith(ITSELF)}
    all_ = [(name, how) for name, how in all_ if not name.endswith(ITSELF) or not any(n.split(" ", 1)[0] == name.split(" ", 1)[0] for n, _ in second)]
    all_ += [(name, how) for name, how in second if name.split(" ", 1)[0] in broke]
    wrong = [f"{how}: {name}" for name, how in all_ if how != "passed" and name not in after]
    print(*wrong, f"{len(all_)} tests, {len(wrong)} not passed", sep="\n")
    return 1 if wrong or len(all_) < least else 0


def main():
    args, _, command = (lambda a: (a[:a.index("--")], "--", a[a.index("--") + 1:]) if "--" in a else (a, "", []))(sys.argv[1:])
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("do", choices=["engine", "app", "counted", "list"])
    parser.add_argument("where", nargs="?", type=pathlib.Path)
    parser.add_argument("--junit", type=pathlib.Path, default=pathlib.Path("target/nextest/ci/junit.xml"))
    parser.add_argument("--results", type=pathlib.Path)
    parser.add_argument("--again", type=pathlib.Path)
    parser.add_argument("--least", type=int, default=1)
    parser.add_argument("--outside", type=pathlib.Path, help="how many errors were outside any test: desktop/scripts/outside-errors.mjs")
    parser.add_argument("--decide", action="store_true", help="a second try is no yes by itself")
    parser.add_argument("--named", type=pathlib.Path, help="what an earlier attempt of this run named, so that somebody saw it")
    parser.add_argument("--write", type=pathlib.Path)
    args = parser.parse_args(args)
    if args.do == "engine":
        return engine(command, args.junit)
    if args.do == "app":
        return app(command, args.results, args.again, args.outside)
    if args.do == "counted":
        return counted(args.results, args.again, args.least)
    tests = [t for file in sorted(args.where.rglob("chance.json")) for t in json.loads(file.read_text(encoding="utf-8"))] if args.where.is_dir() else []
    seen = set(json.loads(args.named.read_text(encoding="utf-8"))) if args.named and args.named.is_file() else set()
    for test in tests:
        note("warning", NOTE, test)
    new = sorted(set(tests) - seen)
    if tests and os.environ.get("GITHUB_STEP_SUMMARY"):
        # On top of the run's page, so that nobody has to look for it.
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as page:
            page.write(f"### {NOTE}\n\n" + "".join(f"- `{t.replace('`', chr(39))}`{'' if t in new or not args.decide else ' (decided in an earlier attempt)'}\n" for t in sorted(set(tests))))
            if args.decide and new:
                page.write("\nThis keeps the run red until somebody decides. If it is no fault of the release: **Re-run failed jobs**.\n")
    if args.write and (tests or seen):
        args.write.write_text(json.dumps(sorted({*tests, *seen})), encoding="utf-8")
    if args.decide and new:
        print("On a release branch a second try hides nothing: somebody decides about each of these tests. If this is no "
              f"fault of the release, \"Re-run failed jobs\" on this run's page says so, and the answer is yes then: {', '.join(new)}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
