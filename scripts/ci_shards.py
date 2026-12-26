#!/usr/bin/env python3
"""Shares the engine's tests out over CI's jobs, and checks afterwards that every one of them ran.

    python3 scripts/ci_shards.py share --job 1 --jobs 4
    python3 scripts/ci_shards.py verify --list 'a.json' 'b.json' --junit 'one.xml' 'two.xml' [--again 'again.xml']
    python3 scripts/ci_shards.py times --junit 'one.xml' 'two.xml' > scripts/ci_test_times.json

`share` prints the cargo arguments for one job's files of tests/, shared out by the times in ci_test_times.json. A file
that isn't in there counts as a short one, so the times need no upkeep to be right, only to be fast: write them again
when the jobs drift apart. A list is what `cargo nextest list --message-format json` prints; a junit file is what a run
leaves in target/nextest/ci, and `--again` those of the second tries (ci_again.py). `verify` also wants every program that holds tests to be in one of the lists.
"""
import argparse, collections, json, pathlib, re, sys, tomllib
import xml.etree.ElementTree as ET

TIMES = pathlib.Path(__file__).with_name("ci_test_times.json")
# What a file costs for being built and started, whatever is in it.
FILE = 2.0
ROOT = pathlib.Path(__file__).resolve().parent.parent
NEXTEST = ROOT / ".config/nextest.toml"
# What a test that has the machine to itself costs a job, against one that shares it with three others: nextest runs as
# many as there are processors, and GitHub's machines have four.
ALONE = 4


def listed(paths):
    """Every test of these lists, as (program, name). Ignored ones are left out: cargo test doesn't run them either."""
    tests = []
    for path in paths:
        for program, suite in json.loads(pathlib.Path(path).read_text(encoding="utf-8"))["rust-suites"].items():
            tests += [(program, name) for name, case in suite["testcases"].items() if not case["ignored"]]
    return tests


def ran(paths):
    """Every test in these junit files, as ((program, name), passed, seconds)."""
    for path in paths:
        for suite in ET.parse(path).getroot().iter("testsuite"):
            for case in suite.iter("testcase"):
                bad = any(case.find(tag) is not None for tag in ("failure", "error", "skipped", "flakyFailure", "rerunFailure"))
                yield (suite.get("name"), case.get("name")), not bad, float(case.get("time") or 0)


def alone():
    """The programs and the tests .config/nextest.toml gives the machine to."""
    filters = " ".join(o["filter"] for o in tomllib.loads(NEXTEST.read_text(encoding="utf-8"))["profile"]["default"]["overrides"])
    return set(re.findall(r"binary\((\w+)\)", filters)), set(re.findall(r"test\(=(\w+)\)", filters))


def test_files(root=ROOT):
    """The programs cargo makes of tests/: one per file, and one per folder with a main.rs."""
    return sorted([f.stem for f in (root / "tests").glob("*.rs")] + [f.parent.name for f in (root / "tests").glob("*/main.rs")])


def share(files, times, jobs):
    """The longest first, each to the job with the least so far."""
    programs, names = alone()
    cost = dict.fromkeys(files, FILE)
    for test, seconds in times.items():
        file, name = test.split("::")[1], test.split("::")[-1]
        if file in cost:
            cost[file] += seconds * (ALONE if file in programs or name in names else 1)
    loads = [[0.0, i, []] for i in range(jobs)]
    for file in sorted(files, key=lambda f: (-cost[f], f)):
        job = min(loads)
        job[0] += cost[file]
        job[2].append(file)
    return [(seconds, sorted(mine)) for seconds, _, mine in loads]


def problems(tests, results, programs=(), wanted=(), again=()):
    """What keeps the results from being one pass of each test, of all the programs that were wanted."""
    results = list(results)
    count = collections.Counter(test for test, _, _ in results)
    found = [f"listed twice: {'::'.join(t)}" for t, n in collections.Counter(tests).items() if n > 1]
    found += [f"no job built {p}" for p in sorted(set(wanted) - set(programs))]
    found += [f"never ran: {'::'.join(t)}" for t in sorted(set(tests) - set(count))]
    found += [f"ran but isn't listed: {'::'.join(t)}" for t in sorted(set(count) - set(tests))]
    found += [f"ran {n} times: {'::'.join(t)}" for t, n in sorted(count.items()) if n > 1]
    second = {t for t, passed, _ in again if passed}
    found += [f"didn't pass: {'::'.join(t)}" for t, passed, _ in results if not passed and t not in second]
    return found or ([] if tests else ["no tests were listed"])


def programs_in(paths):
    return [p for path in paths for p in json.loads(pathlib.Path(path).read_text(encoding="utf-8"))["rust-suites"]]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("do", choices=["share", "verify", "times"])
    parser.add_argument("--list", nargs="*", default=[])
    parser.add_argument("--junit", nargs="*", default=[])
    parser.add_argument("--again", nargs="*", default=[])
    parser.add_argument("--only", default="", help="these files of tests/, with spaces between; empty: all")
    parser.add_argument("--job", type=int, default=1)
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    files = test_files()
    if args.only:
        gone = set(args.only.split()) - set(files)
        if gone:
            sys.exit(f"error: there is no tests/{sorted(gone)[0]}.rs")
        files = sorted(set(args.only.split()))
    if args.do == "share":
        jobs = share(files, json.loads(TIMES.read_text(encoding="utf-8")), args.jobs)
        for i, (seconds, files) in enumerate(jobs, 1):
            print(f"job {i}: {len(files)} files, about {seconds:.0f} s one after another", file=sys.stderr)
        print(*(f"--test={file}" for file in jobs[args.job - 1][1]))
    elif args.do == "times":
        long = {"::".join(test): round(seconds, 1) for test, _, seconds in ran(args.junit) if seconds >= 1}
        print(json.dumps(long, indent=1, sort_keys=True))
    else:
        tests, results = listed(args.list), list(ran(args.junit))
        wanted = ["tomada", "tomada::bin/tomada-mcp", *(f"tomada::{file}" for file in files)]
        found = problems(tests, results, programs_in(args.list), wanted, list(ran(args.again)))
        for problem in found:
            print(f"::error::{problem}")
        if found:
            sys.exit(f"error: {len(tests)} tests listed, {len(results)} results; {len(found)} problems")
        print(f"{len(tests)} tests, each ran and passed" + (f", {sum(1 for _ in ran(args.again))} of them on a second try" if args.again else ""))


if __name__ == "__main__":
    main()
