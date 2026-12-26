#!/usr/bin/env python3
"""Lists the tests that failed by chance: those that passed on their second try in CI, the most frequent first.

    python3 scripts/ci_chance.py [--days 7]

Each is a fault, of the test or of what it tests. Whoever works through the list mends it; there is no other way off it.
CI keeps what it is made from for 30 days.
"""
import argparse, collections, datetime, io, json, subprocess, zipfile


def gh(path):
    return subprocess.run(["gh", "api", path], check=True, stdout=subprocess.PIPE).stdout


def found(kept, tests):
    """Of each test the runs it needed a second try in, the newest first. `kept`: what the runs kept (`second-tries` in ci.yml)."""
    out = collections.defaultdict(list)
    for one in sorted(kept, key=lambda k: k["created_at"], reverse=True):
        run = one["workflow_run"]
        # A stranger's pull request could write what it likes.
        if run["head_repository_id"] == run["repository_id"] and not one["expired"]:
            for test in tests(one):
                out[test].append(one)
    return sorted(out.items(), key=lambda kv: (-len(kv[1]), kv[0]))


def inside(one):
    with zipfile.ZipFile(io.BytesIO(gh(f"repos/{{owner}}/{{repo}}/actions/artifacts/{one['id']}/zip"))) as kept:
        return json.loads(kept.read("second-tries.json"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--days", type=int, default=7)
    since = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=parser.parse_args().days)).strftime("%Y-%m-%dT%H:%M:%SZ")
    kept, page = [], 1
    while True:
        more = json.loads(gh(f"repos/{{owner}}/{{repo}}/actions/artifacts?name=second-tries&per_page=100&page={page}"))["artifacts"]
        kept += [one for one in more if one["created_at"] >= since]
        if len(more) < 100:
            break
        page += 1
    list_ = found(kept, inside)
    print(f"since {since[:10]}: {len(list_)} tests that failed by chance")
    for test, where in list_:
        print(f"{len(where):4}  {test}\n      last {where[0]['created_at'][:10]}: run {where[0]['workflow_run']['id']} on {where[0]['workflow_run']['head_branch']}")


if __name__ == "__main__":
    main()
