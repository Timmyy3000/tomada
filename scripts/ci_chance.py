#!/usr/bin/env python3
"""Lists the tests that failed by chance: those that passed on their second try in CI, the most frequent first.

    python3 scripts/ci_chance.py [--days 7]

Each is a fault, of the test or of what it tests. Whoever works through the list mends it; there is no other way off it.
"""
import argparse, collections, datetime, json, subprocess

NOTE = "Passed on its second try"


def gh(path):
    return json.loads(subprocess.run(["gh", "api", path], check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8").stdout)


def found(runs, jobs, notes):
    """Of each test the runs it needed a second try in, the newest first."""
    out = collections.defaultdict(list)
    for run in runs:
        for job in jobs(run):
            # The last job has the notes of all the others.
            if job["name"] == "CI passed":
                for note in notes(job):
                    if note.get("title") == NOTE:
                        out[note["message"]].append(run)
    return sorted(out.items(), key=lambda kv: (-len(kv[1]), kv[0]))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--days", type=int, default=7)
    since = datetime.date.today() - datetime.timedelta(days=parser.parse_args().days)
    runs, page = [], 1
    while True:
        more = [r for r in gh(f"repos/{{owner}}/{{repo}}/actions/workflows/ci.yml/runs?status=completed&created=>={since}&per_page=100&page={page}")["workflow_runs"]]
        # A stranger's pull request could write what it likes.
        runs += [r for r in more if r["event"] != "pull_request" and r["conclusion"] != "cancelled"]
        if len(more) < 100:
            break
        page += 1
    list_ = found(runs, lambda r: gh(f"repos/{{owner}}/{{repo}}/actions/runs/{r['id']}/jobs?per_page=100")["jobs"], lambda j: gh(f"repos/{{owner}}/{{repo}}/check-runs/{j['id']}/annotations?per_page=50"))
    print(f"{len(runs)} runs since {since}, {len(list_)} tests that failed by chance")
    for test, where in list_:
        print(f"{len(where):4}  {test}\n      last {where[0]['created_at'][:10]}: {where[0]['html_url']}")


if __name__ == "__main__":
    main()
