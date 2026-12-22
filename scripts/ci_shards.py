#!/usr/bin/env python3
"""Shares the engine's tests out over CI's jobs, and checks afterwards that every one of them ran.

    python3 scripts/ci_shards.py split --list list.json --shards 4 --out shards
    python3 scripts/ci_shards.py verify --list 'a.json' 'b.json' --junit 'one.xml' 'two.xml'
    python3 scripts/ci_shards.py times --junit 'one.xml' 'two.xml' > scripts/ci_test_times.json

A list is what `cargo nextest list --message-format json` prints; a junit file is what a run leaves in
target/nextest/ci. `split` writes a nextest filter per job, shard-1.txt and so on, sharing the tests out by the times
in ci_test_times.json. A test that isn't in there counts as a short one, so the times need no upkeep to be right, only
to be fast: write them again when the jobs drift apart.
"""
import argparse, collections, json, pathlib, re, sys, tomllib
import xml.etree.ElementTree as ET

TIMES = pathlib.Path(__file__).with_name("ci_test_times.json")
SHORT = 0.3
NEXTEST = pathlib.Path(__file__).parent.parent / ".config/nextest.toml"
# What a test that has the machine to itself costs a job, against one that shares it.
ALONE = 1.4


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


def split(tests, times, shards):
    """The longest first, each to the job with the least so far."""
    jobs = [[0.0, i, []] for i in range(shards)]
    programs, names = alone()
    cost = lambda test: times.get("::".join(test), SHORT) * (ALONE if test[0].split("::")[-1] in programs or test[1] in names else 1)
    for test in sorted(tests, key=lambda t: (-cost(t), t)):
        job = min(jobs, key=lambda j: (j[0], j[1]))
        job[0] += cost(test)
        job[2].append(test)
    return [(seconds, sorted(mine)) for seconds, _, mine in jobs]


def filterset(tests):
    programs = collections.defaultdict(list)
    for program, name in tests:
        programs[program].append(f"test(={name})")
    return " | ".join(f"(binary_id(={program}) & ({' | '.join(names)}))" for program, names in sorted(programs.items())) or "none()"


def problems(tests, results):
    """What keeps the results from being one pass of each test."""
    results = list(results)
    count = collections.Counter(test for test, _, _ in results)
    found = [f"listed twice: {'::'.join(t)}" for t, n in collections.Counter(tests).items() if n > 1]
    found += [f"never ran: {'::'.join(t)}" for t in sorted(set(tests) - set(count))]
    found += [f"ran but isn't listed: {'::'.join(t)}" for t in sorted(set(count) - set(tests))]
    found += [f"ran {n} times: {'::'.join(t)}" for t, n in sorted(count.items()) if n > 1]
    found += [f"didn't pass: {'::'.join(t)}" for t, passed, _ in results if not passed]
    return found or ([] if tests else ["no tests were listed"])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("do", choices=["split", "verify", "times"])
    parser.add_argument("--list", nargs="+", default=[])
    parser.add_argument("--junit", nargs="+", default=[])
    parser.add_argument("--shards", type=int, default=1)
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    if args.do == "split":
        args.out.mkdir(parents=True, exist_ok=True)
        times = json.loads(TIMES.read_text(encoding="utf-8")) if TIMES.exists() else {}
        for i, (seconds, tests) in enumerate(split(listed(args.list), times, args.shards), 1):
            (args.out / f"shard-{i}.txt").write_text(filterset(tests), encoding="utf-8")
            print(f"job {i}: {len(tests)} tests, about {seconds:.0f} s one after another")
    elif args.do == "times":
        long = {"::".join(test): round(seconds, 1) for test, _, seconds in ran(args.junit) if seconds >= 1}
        print(json.dumps(long, indent=1, sort_keys=True))
    else:
        tests, results = listed(args.list), list(ran(args.junit))
        found = problems(tests, results)
        for problem in found:
            print(problem)
        if found:
            sys.exit(f"error: {len(tests)} tests listed, {len(results)} results; {len(found)} problems")
        print(f"{len(tests)} tests, each ran once and passed")


if __name__ == "__main__":
    main()
