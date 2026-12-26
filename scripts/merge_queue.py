#!/usr/bin/env python3
"""Merges branches that were read, tested together once.

    python3 scripts/merge_queue.py ready <branch> <commit>    # somebody read exactly this commit: it may go in
    python3 scripts/merge_queue.py withdraw <branch>
    python3 scripts/merge_queue.py status
    python3 scripts/merge_queue.py run [--once]               # the queue itself, one process
    python3 scripts/merge_queue.py numbers                    # whether the contract's number is given everywhere here

It puts what is ready on top of `next`, one after the other, and has CI run in full on the result. When that is green,
`next` moves there. When it is red it finds the branch that did it, lets the others in and leaves that one out. How it
works and what it asks of a branch: docs/development.md.

What it never does: it moves no branch but `next` or `next/...`, forces no push, touches no tag, and takes no commit that
isn't on a branch of this repository, so none of a stranger's pull request.
"""
import argparse, collections, datetime, fcntl, json, os, pathlib, re, shutil, subprocess, sys, time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ci_plan

NEXT = re.compile(r"next(/[A-Za-z0-9][\w.\-]*)?")
BRANCH = re.compile(r"[A-Za-z0-9][\w.\-]*(/[A-Za-z0-9][\w.\-]*)*")
READY = "refs/queue/ready/"
# Not "ci/...": a push there would start CI, and the queue starts it itself.
TRIAL = "queue/"
WORKFLOWS = {"ci.yml": None, "windows.yml": "engine"}
# Branches tried together. With more, a red run says too little.
MOST = 8
CONTRACT = "src/contract.rs"
NUMBER = re.compile(r'^(pub const CONTRACT_VERSION: &str = ")(\d+\.\d+\.\d+)(";)$', re.M)
# What a branch writes for the number it doesn't know yet, in the contract, the docs, the tests and the app: a version
# above every other, so that all of it works on the branch as it will later. Written in two parts here, as this isn't one.
OPEN = "0." + "999.0"
# The same as three numbers with commas, as a program can have it.
OPEN_PARTS = re.compile(r"\b0(\s*,\s*)999(\s*,\s*)0\b")
# The page that explains it.
EXPLAINS = "docs/development.md"
HUNK = re.compile(r"^<<<<<<< [^\n]*\n(.*?)^=======\n(.*?)^>>>>>>> [^\n]*\n", re.M | re.S)
TOPICS = re.compile(r'"How-tos and trouble\. Topics: [^"]*"')
# Made by a script from other files: whatever a branch has there is made anew.
MADE = {"docs/agent-guide.md": "scripts/agent_guide.py"}

Mark = collections.namedtuple("Mark", "branch commit ref")


class Stop(Exception):
    """Somebody has to look before the queue goes on."""


class Clash(Exception):
    """A branch that doesn't go on top of the others by itself."""


# ------------------------------------------------------------------ what to try next, and who did it

def suspicion(files, tests):
    """How much a branch that changed these files looks like the cause of these failed tests."""
    stems = {part for test in tests for part in re.split(r"[^\w\-]+", test) if len(part) > 2}
    points = 0
    for file in files:
        path = pathlib.PurePosixPath(file)
        name = path.name.split(".")[0]
        if name in stems or path.parent.name in stems:
            points += 3 if file.startswith("tests/") or "__tests__" in file or ".test." in file else 2
    return points


def could(files, parts):
    """Whether a branch with these files can break one of these parts of CI. Unknown parts: every branch can."""
    touched = {part for part, on in ci_plan.parts(files, True).items() if on}
    return not parts or not parts <= set(ci_plan.ALL) or bool(touched & parts)


def choose(red, files, parts, tests):
    """Of branches that are red together, those to try next: not all of them, and at least one.

    `files`: what each changed; `parts` and `tests`: what failed. The ones that can't have done it are always among them,
    so that they go in with the first green run.
    """
    able = [m for m in red if could(files[m.branch], parts)] or list(red)
    points = sorted(((suspicion(files[m.branch], tests), m.branch) for m in able), reverse=True)
    if len(able) == 1:
        blamed = {able[0].branch}
    elif points[0][0] > 0 and points[0][0] >= 2 * points[1][0]:
        blamed = {points[0][1]}
    else:
        blamed = {m.branch for m in able[(len(able) + 1) // 2:]}
    return [m for m in red if m.branch not in blamed]


# ------------------------------------------------------------------ git

def open_in(folder):
    """The files of a tree, as they lie there, that have a contract number that isn't given yet."""
    done = subprocess.run(["git", "grep", "-z", "-l", "-I", "-E", r"(^|[^0-9.])0\.999\.0([^0-9]|$)|(^|[^0-9])0[[:space:]]*,[[:space:]]*999[[:space:]]*,[[:space:]]*0([^0-9]|$)", "--", ".", f":!{EXPLAINS}"], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="surrogateescape")
    if done.returncode not in (0, 1):
        raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
    return done.stdout.split("\0")[:-1]


class Repo:
    """A clone of the queue's own, so that nobody's work is in its way."""

    def __init__(self, folder, url):
        self.folder = pathlib.Path(folder)
        if not (self.folder / ".git").exists():
            subprocess.run(["git", "clone", "-q", "--no-checkout", url, str(self.folder)], check=True)
        # New lines of both sides, one after the other. Only here: a person who merges by hand sees the clash.
        (self.folder / ".git/info").mkdir(exist_ok=True)
        (self.folder / ".git/info/attributes").write_text("CHANGELOG.md merge=union\n", encoding="utf-8")

    def git(self, *args, ok=(0,), **more):
        done = subprocess.run(["git", "-c", "merge.conflictStyle=merge", "-c", "core.hooksPath=/dev/null", *args], cwd=self.folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="surrogateescape", **more)
        if done.returncode not in ok:
            raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
        return done.stdout

    def says(self, *args):
        """Whether git answers yes."""
        return subprocess.run(["git", *args], cwd=self.folder, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0

    def fetch(self):
        self.git("fetch", "-q", "--prune", "--no-tags", "origin", "+refs/heads/*:refs/remotes/origin/*", f"+{READY}*:{READY}*")

    def head(self, branch):
        return self.git("rev-parse", "-q", "--verify", f"refs/remotes/origin/{branch}^{{commit}}", ok=(0, 1)).strip() or None

    def before(self, commit, other):
        return self.says("merge-base", "--is-ancestor", commit, other)

    def marks(self):
        """What is ready, the oldest mark first. The ref's name has the time and the branch, and nothing else is known."""
        found = []
        for line in self.git("for-each-ref", "--format=%(objectname) %(refname)", READY).splitlines():
            commit, ref = line.split(" ", 1)
            stamp, _, branch = ref.removeprefix(READY).partition("/")
            if re.fullmatch(r"\d{8}T\d{12}Z", stamp) and BRANCH.fullmatch(branch):
                found.append(Mark(branch, commit, ref))
        latest = {m.branch: m for m in found}
        return [m for m in found if latest[m.branch] == m]

    def ours(self, commit):
        """Whether it is on a branch of this repository: GitHub gives out the commits of strangers' pull requests as well."""
        return bool(self.git("for-each-ref", "--contains", commit, "--format=x", "refs/remotes/origin/").strip())

    def files(self, commit, onto):
        """What a commit changes since it left `onto`."""
        base = self.git("merge-base", onto, commit).strip()
        return self.git("diff", "--no-renames", "--name-only", "-z", base, commit).split("\0")[:-1]

    def at(self, commit, file):
        return self.git("show", f"{commit}:{file}", ok=(0, 128))

    # -------------------------------------------------------------- one branch on top

    def merge(self, onto, mark, title):
        """The commit that has `mark` on top of `onto`."""
        self.git("checkout", "-q", "--force", "--detach", onto)
        self.git("clean", "-q", "-fdx")
        base = self.git("merge-base", onto, mark.commit).strip()
        self.git("merge", "-q", "--no-ff", "--no-commit", mark.commit, ok=(0, 1))
        for file in self.git("diff", "--name-only", "--diff-filter=U", "-z").split("\0")[:-1]:
            self.settle(file)
        self.number(onto, mark.commit, base)
        for file, script in MADE.items():
            if (self.folder / script).is_file():
                done = subprocess.run([sys.executable, script], cwd=self.folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=120)
                if done.returncode:
                    raise Clash(f"{script} fails: {done.stdout.strip()[-300:]}")
        self.git("add", "-A")
        self.git("commit", "-q", "--no-verify", "--allow-empty", "-m", title)
        return self.git("rev-parse", "HEAD").strip()

    def settle(self, file):
        """A clash that has one right answer."""
        path = self.folder / file
        if file in MADE and path.is_file():
            # Made anew below; until then either will do.
            self.git("checkout", "--ours", "--", file)
            return
        text = path.read_text(encoding="utf-8", errors="surrogateescape") if path.is_file() else ""

        def one(hunk):
            ours, theirs = hunk[1], hunk[2]
            if file == CONTRACT and all(NUMBER.fullmatch(side.strip("\n")) for side in (ours, theirs)):
                return ours
            if file == "src/tools.json" and TOPICS.sub("", ours) == TOPICS.sub("", theirs) != ours:
                return TOPICS.sub(lambda _: self.topics(), ours)
            raise Clash(f"it clashes in {file}")

        settled, count = HUNK.subn(one, text)
        if not count:
            raise Clash(f"it clashes in {file}")
        path.write_text(settled, encoding="utf-8", errors="surrogateescape")

    def topics(self):
        names = re.findall(r"^=== ([^|\n]+?) \|", (self.folder / "src/guide.txt").read_text(encoding="utf-8"), re.M)
        return f'"How-tos and trouble. Topics: {", ".join(names)}"'

    def number(self, onto, commit, base):
        """The contract's number is given here: the next one, wherever the branch left it open."""
        of = lambda text: (NUMBER.search(text) or [None] * 3)[2]
        was, theirs, ours = (of(self.at(c, CONTRACT)) for c in (base, commit, onto))
        path = self.folder / CONTRACT
        if not (theirs and ours and path.is_file()):
            return
        if theirs not in (was, OPEN):
            raise Clash(f"it raises the contract to {theirs}: the queue gives the number, so write {OPEN} there and wherever else it stands")
        new = ours
        if theirs == OPEN:
            major, minor, _ = ours.split(".")
            new = f"{major}.{int(minor) + 1}.0"
        text, count = NUMBER.subn(rf"\g<1>{new}\g<3>", path.read_text(encoding="utf-8"))
        if count != 1:
            raise Clash(f"{CONTRACT} has {count} contract numbers")
        path.write_text(text, encoding="utf-8")
        for name in self.open():
            if theirs != OPEN:
                raise Clash(f"{name} has {OPEN}, and the branch doesn't raise the contract in {CONTRACT}")
            path = self.folder / name
            # As bytes, as reading it as text would change the ends of its lines.
            text = path.read_bytes().decode("utf-8", "surrogateescape")
            text = OPEN_PARTS.sub(lambda m: m[1].join(["0", new.split(".")[1]]) + m[2] + "0", re.sub(rf"(?<![\d.]){re.escape(OPEN)}(?!\d)", new, text))
            path.write_bytes(text.encode("utf-8", "surrogateescape"))
        left = self.open()
        if left:
            raise Clash(f"{OPEN} is still in {', '.join(left)}")

    def open(self):
        """The files that have a number that isn't given yet."""
        self.git("add", "-A")
        return open_in(self.folder)

    def stack(self, onto, marks, title):
        """All of them on top of each other: the last commit, those that are in it, and those that aren't, each with why."""
        tip, inside, out = onto, [], []
        for mark in marks:
            try:
                if not self.ours(mark.commit):
                    raise Clash("its commit is on no branch of this repository")
                if self.before(mark.commit, tip):
                    inside.append(mark)
                    continue
                tip = self.merge(tip, mark, title(mark))
                inside.append(mark)
            except Clash as e:
                out.append((mark, str(e)))
            except subprocess.TimeoutExpired as e:
                out.append((mark, f"{e.cmd[-1]} doesn't end"))
        self.git("reset", "-q", "--hard")
        return tip, inside, out

    # -------------------------------------------------------------- what others see

    def push(self, commit, ref):
        """Only ever forward: the server refuses anything else, and nothing here asks it to do otherwise."""
        self.git("push", "-q", "origin", f"{commit}:{ref}")

    def drop(self, ref):
        if not ref.startswith((READY, f"refs/heads/{TRIAL}")):
            raise Stop(f"{ref} isn't the queue's to delete")
        self.git("push", "-q", "origin", f":{ref}", ok=(0, 1))


# ------------------------------------------------------------------ CI

class GitHub:
    """CI on GitHub, started and read with gh."""

    def __init__(self, repo):
        self.repo = repo

    def gh(self, *args):
        return subprocess.run(["gh", *args], cwd=self.repo.folder, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8").stdout

    def start(self, branch):
        for workflow in WORKFLOWS:
            self.gh("workflow", "run", workflow, "--ref", branch)

    def runs(self, commit):
        """The latest run of each workflow that was started by hand on a commit, which is one of everything."""
        latest = {}
        for run in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs?head_sha={commit}&event=workflow_dispatch&per_page=50"))["workflow_runs"]:
            name = run["path"].split("@")[0].rsplit("/", 1)[-1]
            if name in WORKFLOWS and run["id"] > latest.get(name, {"id": 0})["id"]:
                latest[name] = run
        return latest

    def state(self, commit):
        """`waits`, `runs`, `green`, `red` or `lost`, and of a red one the parts and the tests that failed."""
        runs = self.runs(commit)
        if set(runs) != set(WORKFLOWS):
            return "waits", [], []
        failed = [r for r in runs.values() if r["status"] == "completed" and r["conclusion"] != "success"]
        bad = [r for r in failed if r["conclusion"] in ("failure", "timed_out", "startup_failure")]
        if bad:
            # One is enough to know: the machines are for the next try.
            return ("red", *self.why(bad))
        if any(r["status"] != "completed" for r in runs.values()):
            return "runs", [], []
        return ("lost" if failed else "green"), [], []

    def why(self, runs):
        parts, tests = set(), set()
        for run in runs:
            for job in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs/{run['id']}/jobs?per_page=100"))["jobs"]:
                name = job["name"].split(" (")[0]
                if job["conclusion"] in ("success", "skipped", None) or name == "CI passed":
                    continue
                part = WORKFLOWS[run["path"].split("@")[0].rsplit("/", 1)[-1]] or ci_plan.PARTS.get(name, name)
                parts.add(part)
                for note in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/check-runs/{job['id']}/annotations?per_page=50")):
                    if note.get("title") == "Failed test":
                        tests.add(note["message"])
        return sorted(parts), sorted(tests)

    def cancel(self, commit):
        for run in self.runs(commit).values():
            if run["status"] != "completed":
                subprocess.run(["gh", "run", "cancel", str(run["id"])], cwd=self.repo.folder, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def passed(self, commit):
        """Whether everything ran on a commit and passed, whoever started it."""
        good = set()
        for run in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs?head_sha={commit}&status=success&per_page=100"))["workflow_runs"]:
            if run["event"] == "workflow_dispatch" and run["head_repository"]["full_name"] == run["repository"]["full_name"]:
                good.add(run["path"].split("@")[0].rsplit("/", 1)[-1])
        return set(WORKFLOWS) <= good


# ------------------------------------------------------------------ the queue

class Queue:
    def __init__(self, repo, ci, target, store, tell=print):
        if not NEXT.fullmatch(target):
            raise Stop(f"the queue moves `next` or `next/...` and nothing else, not {target!r}")
        self.repo, self.ci, self.target, self.store, self.tell = repo, ci, target, pathlib.Path(store), tell
        # `now`: what is being tried; `red`: branches known to be red together on top of `next`; `green`: the last commit that passed.
        self.state = {"n": 0, "now": None, "red": None, "green": None, "parts": [], "tests": []}
        if self.store.is_file():
            self.state.update(json.loads(self.store.read_text(encoding="utf-8")))

    def save(self):
        new = self.store.with_suffix(".new")
        new.write_text(json.dumps(self.state, indent=1), encoding="utf-8")
        new.replace(self.store)

    def step(self):
        """One look at things. Whether there is anything under way."""
        self.repo.fetch()
        head = self.repo.head(self.target)
        if not head:
            raise Stop(f"there is no branch {self.target}")
        marks = self.repo.marks()
        now = self.state["now"]
        if not now:
            return self.begin(head, marks)
        trying = [Mark(*m) for m in now["marks"]]
        if head != now["base"] or any(m not in marks for m in trying):
            why = f"{self.target} was moved by somebody else" if head != now["base"] else "a mark was changed or withdrawn"
            self.end(cancel=True)
            self.state["red"] = None
            self.save()
            self.tell(f"begins again: {why}")
            return self.begin(head, marks)
        how, parts, tests = self.ci.state(now["tip"])
        if how == "green":
            return self.green(now, trying)
        if how == "red":
            return self.red(now, trying, parts, tests)
        if how == "lost" or how == "waits" and time.time() - now["since"] > 1800:
            if now["tries"] >= 2:
                raise Stop(f"CI on {now['branch']} was cancelled or never came, twice")
            now["tries"] += 1
            now["since"] = time.time()
            self.save()
            self.tell(f"CI on {now['branch']} was cancelled or never came: once more")
            self.ci.start(now["branch"])
        return True

    def begin(self, head, marks):
        """The next try: of what is known to be red a part, otherwise all that is ready."""
        known = [Mark(*m) for m in self.state["red"] or []]
        # Known of all of them together: without one it says nothing any more.
        red = known if all(m in marks for m in known) else []
        if len(red) == 1:
            if self.known_green(head):
                return self.blame(red[0], head)
            return self.attempt(head, [])
        if len(red) > 1:
            files = {m.branch: self.repo.files(m.commit, head) for m in red}
            return self.attempt(head, choose(red, files, set(self.state["parts"]), self.state["tests"]))
        self.state["red"] = None
        return self.attempt(head, marks[:MOST]) if marks else False

    def attempt(self, head, marks):
        tip, inside, out = self.repo.stack(head, marks, lambda m: f"Merge {m.branch} into {self.target}")
        for mark, why in out:
            self.leave_out(mark, why)
        if marks and tip == head:
            # Nothing new in any of them.
            for mark in inside:
                self.repo.drop(mark.ref)
                self.tell(f"{mark.branch} is in {self.target} already")
            return bool(out or inside)
        self.state["n"] += 1
        branch = f"{TRIAL}{self.state['n']}"
        self.state["now"] = {"branch": branch, "base": head, "tip": tip, "marks": [list(m) for m in inside], "since": time.time(), "tries": 1}
        # Before the push: a run nobody remembers would be one nobody ends.
        self.save()
        self.repo.push(tip, f"refs/heads/{branch}")
        self.ci.start(branch)
        self.tell(f"tries {branch}: {', '.join(m.branch for m in inside) or self.target + ' alone'} on {head[:10]}")
        return True

    def end(self, cancel=False):
        now, self.state["now"] = self.state["now"], None
        if cancel:
            self.ci.cancel(now["tip"])
        self.repo.drop(f"refs/heads/{now['branch']}")

    def green(self, now, trying):
        if now["tip"] != now["base"]:
            try:
                self.repo.push(now["tip"], f"refs/heads/{self.target}")
            except subprocess.CalledProcessError:
                # Somebody was faster: the next look sees it and begins again.
                self.tell(f"{self.target} could not be moved to {now['tip'][:10]}")
                return True
        self.state["green"] = now["tip"]
        for mark in trying:
            self.repo.drop(mark.ref)
        if self.state["red"]:
            self.state["red"] = [m for m in self.state["red"] if Mark(*m) not in trying] or None
        self.end()
        self.save()
        if trying:
            self.tell(f"GREEN: {self.target} is {now['tip'][:10]}, with {', '.join(m.branch for m in trying)}")
        return True

    def red(self, now, trying, parts, tests):
        self.end(cancel=True)
        if not trying:
            self.save()
            raise Stop(f"{self.target} itself is red at {now['base'][:10]}: {self.failed(parts, tests)}")
        self.state.update(red=[list(m) for m in trying], parts=parts, tests=tests)
        self.save()
        if len(trying) > 1:
            self.tell(f"RED together: {', '.join(m.branch for m in trying)}: {self.failed(parts, tests)}")
        return True

    def failed(self, parts, tests):
        return ", ".join(tests[:5]) + (f" and {len(tests) - 5} more" if len(tests) > 5 else "") if tests else f"in {', '.join(parts) or 'CI'}"

    def known_green(self, head):
        return head == self.state["green"] or self.ci.passed(head)

    def blame(self, mark, head):
        self.state["red"] = None
        self.leave_out(mark, f"RED on {self.target} {head[:10]}: {self.failed(self.state['parts'], self.state['tests'])}")
        return True

    def leave_out(self, mark, why):
        self.repo.drop(mark.ref)
        self.save()
        self.tell(f"LEFT OUT: {mark.branch} at {mark.commit[:10]}, {why}. Mark it again when that is mended")


def ready(repo, branch, commit, target):
    if not BRANCH.fullmatch(branch) or NEXT.fullmatch(branch) or branch == "main" or branch.startswith(("release/", TRIAL)):
        raise Stop(f"{branch!r} is no branch the queue takes")
    repo.fetch()
    head = repo.head(branch)
    if not head:
        raise Stop(f"this repository has no branch {branch}")
    if not re.fullmatch(r"[0-9a-f]{7,40}", commit):
        raise Stop("name the commit that was read, not a branch: a branch can move on")
    whole = repo.git("rev-parse", "-q", "--verify", f"{commit}^{{commit}}", ok=(0, 1, 128)).strip()
    if not whole or not repo.before(whole, head):
        raise Stop(f"{commit} isn't on {branch}")
    if repo.before(whole, repo.head(target) or whole + "^"):
        raise Stop(f"{commit[:10]} is in {target} already")
    old = [m for m in repo.marks() if m.branch == branch]
    repo.push(whole, f"{READY}{datetime.datetime.now(datetime.timezone.utc):%Y%m%dT%H%M%S%f}Z/{branch}")
    for mark in old:
        repo.drop(mark.ref)
    more = "" if whole == head else f". {branch} has newer commits, which nobody read: they stay out"
    return f"{branch} is ready at {whole[:10]}{more}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("do", choices=["ready", "withdraw", "status", "run", "numbers"])
    parser.add_argument("what", nargs="*")
    parser.add_argument("--next", default=os.environ.get("TOMADA_NEXT", "next"), help="the branch the others go into (TOMADA_NEXT)")
    parser.add_argument("--folder", default=os.environ.get("TOMADA_QUEUE", "~/.cache/tomada-merge-queue"), help="the queue's own clone and what it remembers (TOMADA_QUEUE)")
    parser.add_argument("--once", action="store_true", help="until nothing is ready any more")
    parser.add_argument("--every", type=int, default=60, help="seconds between two looks")
    parser.add_argument("--tell", help="a program that gets each message on its input, beside the log")
    args = parser.parse_args()
    if args.do == "numbers":
        left = open_in(pathlib.Path(__file__).resolve().parent.parent)
        sys.exit(f"error: {OPEN}, which stands for a contract number the merge queue gives, is in {', '.join(left)}" if left else 0)
    folder = pathlib.Path(args.folder).expanduser()
    folder.mkdir(parents=True, exist_ok=True)
    here = pathlib.Path(__file__).resolve().parent
    url = subprocess.run(["git", "remote", "get-url", "origin"], cwd=here, check=True, stdout=subprocess.PIPE, text=True).stdout.strip()

    def tell(what):
        line = f"{datetime.datetime.now(datetime.timezone.utc):%Y-%m-%d %H:%M} {what}"
        print(line, flush=True)
        with open(folder / "log.txt", "a", encoding="utf-8") as log:
            log.write(line + "\n")
        if args.tell:
            subprocess.run([args.tell], input=line, text=True, timeout=120)

    try:
        if not NEXT.fullmatch(args.next):
            raise Stop(f"the queue moves `next` or `next/...` and nothing else, not {args.next!r}")
        if args.do != "run":
            # Beside the queue's own, which may be at work in it.
            repo = Repo(folder / "marks", url)
            if args.do == "ready" and len(args.what) == 2:
                return print(ready(repo, *args.what, args.next))
            repo.fetch()
            if args.do == "withdraw" and len(args.what) == 1:
                mine = [m for m in repo.marks() if m.branch == args.what[0]]
                for mark in mine:
                    repo.drop(mark.ref)
                return print(f"{args.what[0]} was {'withdrawn' if mine else 'not marked'}")
            if args.do == "status" and not args.what:
                state = json.loads((folder / "state.json").read_text(encoding="utf-8")) if (folder / "state.json").is_file() else {}
                now = state.get("now")
                print(f"{args.next} is {(repo.head(args.next) or 'not there')[:10]}")
                print(f"tries {now['branch']} since {(time.time() - now['since']) / 60:.0f} min: {', '.join(m[0] for m in now['marks'])}" if now else "tries nothing")
                for mark in repo.marks():
                    print(f"ready: {mark.branch} at {mark.commit[:10]}")
                return None
            parser.error("ready <branch> <commit>, withdraw <branch>, status, or run")
        lock = open(folder / "lock", "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            raise Stop("another queue is running in this folder")
        repo = Repo(folder / "clone", url)
        queue = Queue(repo, GitHub(repo), args.next, folder / "state.json", tell)
        trouble = 0
        while True:
            try:
                busy, trouble = queue.step(), 0
            except (subprocess.CalledProcessError, ValueError, KeyError) as e:
                # The network, or GitHub: that passes. What doesn't is for a person.
                trouble += 1
                said = (getattr(e, "stderr", None) or str(e)).strip()[-300:]
                print(f"trouble {trouble}: {said}", file=sys.stderr, flush=True)
                if trouble >= 20:
                    raise Stop(f"twenty times in a row: {said}")
                busy = True
            if not busy and args.once:
                return None
            if not busy or queue.state["now"] or trouble:
                time.sleep(args.every)
    except Stop as e:
        if args.do == "run":
            tell(f"STOPPED: {e}")
        sys.exit(f"error: {e}")


if __name__ == "__main__":
    main()
