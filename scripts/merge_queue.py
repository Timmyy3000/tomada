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
isn't on a branch of this repository, so none of a stranger's pull request. It runs no program out of a branch.
"""
import argparse, collections, datetime, difflib, fcntl, json, os, pathlib, re, shutil, subprocess, sys, time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ci_plan

NEXT = re.compile(r"next(/[A-Za-z0-9][\w.\-]*)?")
BRANCH = re.compile(r"[A-Za-z0-9][\w.\-]*(/[A-Za-z0-9][\w.\-]*)*")
READY = "refs/queue/ready/"
# Not "ci/...": a push there would start CI, and the queue starts it itself. Each round is on the branch of the same name:
# GitHub gives a branch the caches of that name and of `main`, and no others, so a new name each time compiled everything
# anew and filled the store with what nobody could read.
TRIAL = "queue/"
WORKFLOWS = {"ci.yml": None, "windows.yml": "engine"}
# The jobs that only say how the others went.
ANSWERS = ("CI passed", "Windows passed")
# Whose runs go before the queue's: those of a release, by the branch or the tag they are of.
RELEASE = re.compile(r"v\d.*|release/.+")
# Every job waits for its machine for a moment. Only after this many seconds one is short of machines.
SHORT = 60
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
CHANGES = "CHANGELOG.md"
UNRELEASED = "## Unreleased"
# Whose the merges are. Said here, so that no setting of the computer counts: everyone can read what is in a commit.
NAME, ADDRESS = "Timmyy3000", "59262737+Timmyy3000@users.noreply.github.com"
WHO = {"GIT_AUTHOR_NAME": NAME, "GIT_AUTHOR_EMAIL": ADDRESS, "GIT_COMMITTER_NAME": NAME, "GIT_COMMITTER_EMAIL": ADDRESS}
PUBLIC = "@users.noreply.github.com"

Mark = collections.namedtuple("Mark", "branch commit ref")


def plain(target):
    """A branch as one part of a ref's name: `next/0.9` can't be beside what is under `next`."""
    return target.replace("/", "+")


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

def open_in(folder, *commit):
    """The files of a tree, as they lie there or as a commit has them, that have a contract number that isn't given yet."""
    done = subprocess.run(["git", "grep", "-z", "-l", "-I", "-E", r"(^|[^0-9.])0\.999\.0([^0-9]|$)|(^|[^0-9])0[[:space:]]*,[[:space:]]*999[[:space:]]*,[[:space:]]*0([^0-9]|$)", *commit, "--", ".", f":!{EXPLAINS}"], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="surrogateescape", timeout=300)
    if done.returncode not in (0, 1):
        raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
    return [name.removeprefix(f"{commit[0]}:" if commit else "") for name in done.stdout.split("\0")[:-1]]


def parted(text):
    """A changelog as its title, the lines that aren't released, wherever and under however many headings, and the released
    versions as they are."""
    title, news, released = [], [], []
    at = title
    for line in text.splitlines(keepends=True):
        if line.startswith("## "):
            at = released
            if line.strip() == UNRELEASED:
                news.append([])
                at = news[-1]
                continue
        at.append(line)
    news = [part for part in ("".join(lines).strip("\n") for lines in news) if part.strip()]
    return "".join(title).strip("\n"), "\n".join(news).splitlines(), "".join(released)


def changelog(base, theirs, ours, say=lambda what: None):
    """What a branch did to the changelog, done to ours. What it adds is unreleased, whatever was released meanwhile: it goes
    under one heading, above the newest version. The released ones stay as they are in ours. `say` is told what to look at."""
    (title_was, was, old), (title_theirs, wanted, theirs_old), (title, news, released) = map(parted, (base, theirs, ours))
    if theirs_old.rstrip() != old.rstrip():
        raise Clash(f"it changes a released version in {CHANGES}: those stay as they are, and what is new goes under \"{UNRELEASED}\" at the top")
    if title_theirs != title_was:
        if title != title_was:
            raise Clash(f"it clashes in {CHANGES}, in its title")
        title = title_theirs
    news = wanted if news == was else added(was, wanted, news, say)
    heading = news or any(line.strip() == UNRELEASED for line in ours.splitlines())
    top = [title, *([UNRELEASED] if heading else []), *(["\n".join(news)] if news else [])]
    return "\n\n".join(top) + ("\n\n" + released if released else "\n")


def entries(lines):
    """Where each entry of a changelog begins and ends: a point with the lines that belong to it."""
    begins = [i for i, line in enumerate(lines) if line.strip() and (line.startswith(("- ", "* ", "#")) or not line[0].isspace() and (not i or not lines[i - 1].strip()))]
    # What a comparison cut off from its first line is no entry of its own, and stays with nothing left out.
    begins = [0, *begins] if lines and 0 not in begins else begins
    return list(zip(begins, [*begins[1:], len(lines)]))


def words(lines):
    """An entry without the empty lines round and in it."""
    return [line for line in lines if line.strip()]


def alike(one, other):
    """Whether two entries are one that was reworded. Those in the changelog that aren't share a third of their words at most."""
    return difflib.SequenceMatcher(None, " ".join(one).split(), " ".join(other).split(), autojunk=False).ratio() >= 0.5


def added(was, wanted, news, say=lambda what: None):
    """The unreleased lines of ours with what a branch did to them."""
    out = list(news)
    known = [words(was[a:b]) for a, b in entries(was)]
    for what, i1, i2, j1, j2 in difflib.SequenceMatcher(None, was, wanted, autojunk=False).get_opcodes():
        old, new = was[i1:i2], wanted[j1:j2]
        # Empty lines are no reason to keep anything out.
        if what == "equal" or not "".join(old + new).strip():
            continue
        if old:
            found = [i for i in range(len(out) - len(old) + 1) if out[i:i + len(old)] == old]
            if len(found) != 1:
                raise Clash(f"it clashes in {CHANGES}: it changes a line that isn't there as it was, or is released by now")
            out[found[0]:found[0] + len(old)] = []
        # After the line it came after, or else at the end. What takes the place of another goes where that was.
        before = next((line for line in reversed(wanted[:j1]) if line.strip()), None)
        at = found[0] if old else 0 if before is None else out.index(before) + 1 if before in out else len(out)
        if not old and j1 and not wanted[j1 - 1].strip() and at < len(out) and not out[at].strip():
            at += 1
        # Each on its own: a branch that has another one in it brings that one's too, and they can be here already.
        for a, b in entries(new):
            entry, there = words(new[a:b]), [(words(out[c:d]), c) for c, d in entries(out)]
            # The same on both sides is once, and what came after it still does. One that is only like another one stays.
            same = [c for other, c in there if other == entry]
            if same:
                at = same[0] + len(entry)
                continue
            for other, _ in there:
                if other not in known and alike(entry, other):
                    say(f"{CHANGES} has two entries that may be one, reworded. Both are kept: {entry[0][:80]!r} and {other[0][:80]!r}")
            out[at:at] = new[a:b]
            at += b - a
    return "\n".join(out).strip("\n").splitlines()


class Repo:
    """A clone of the queue's own, so that nobody's work is in its way."""

    def __init__(self, folder, url):
        self.folder = pathlib.Path(folder)
        if not (self.folder / ".git").exists():
            subprocess.run(["git", "clone", "-q", "--no-checkout", url, str(self.folder)], check=True, timeout=1800)
        # What a person should know of a merge, though it needs nobody.
        self.notes = []

    def git(self, *args, ok=(0,)):
        done = subprocess.run(["git", "-c", "merge.conflictStyle=merge", "-c", "core.hooksPath=/dev/null", *args], cwd=self.folder, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", errors="surrogateescape", timeout=600, env={**os.environ, **WHO, "GIT_TERMINAL_PROMPT": "0"})
        if done.returncode not in ok:
            raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
        return done.stdout

    def says(self, *args):
        """Whether git answers yes."""
        return subprocess.run(["git", *args], cwd=self.folder, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600).returncode == 0

    def fetch(self):
        self.git("fetch", "-q", "--prune", "--no-tags", "origin", "+refs/heads/*:refs/remotes/origin/*", f"+{READY}*:{READY}*")

    def head(self, branch):
        return self.git("rev-parse", "-q", "--verify", f"refs/remotes/origin/{branch}^{{commit}}", ok=(0, 1)).strip() or None

    def before(self, commit, other):
        return self.says("merge-base", "--is-ancestor", commit, other)

    def marks(self, target):
        """What is ready for `target`, the oldest mark first. The ref's name has the time and the branch, and nothing else is known."""
        where = f"{READY}{plain(target)}/"
        found = []
        for line in self.git("for-each-ref", "--format=%(objectname) %(refname)", where).splitlines():
            commit, ref = line.split(" ", 1)
            stamp, _, branch = ref.removeprefix(where).partition("/")
            if re.fullmatch(r"\d{8}T\d{12}Z", stamp) and BRANCH.fullmatch(branch):
                found.append(Mark(branch, commit, ref))
        latest = {m.branch: m for m in found}
        return [m for m in found if latest[m.branch] == m]

    def ours(self, commit):
        """Whether it is on a branch of this repository: GitHub gives out the commits of strangers' pull requests as well."""
        return bool(self.git("for-each-ref", "--contains", commit, "--format=x", "refs/remotes/origin/").strip())

    def trials(self, target):
        """The branches there are that a queue for `target` tried something on."""
        return self.git("for-each-ref", "--format=%(refname:lstrip=3)", f"refs/remotes/origin/{TRIAL}{plain(target)}/").split()

    def private(self, commit, onto):
        """What is wrong with the addresses in the commits that would come in, without saying one: this is printed."""
        lines = [line.split("\0") for line in self.git("log", "--no-mailmap", "--format=%h%x00%ae%x00%ce", commit, f"^{onto}").splitlines()]
        found = [short for short, *both in lines if not all(address.endswith(PUBLIC) for address in both)]
        return f"{len(found)} of its commits, {', '.join(found[:3])}{' and more' if len(found) > 3 else ''}, name an address that isn't one of ...{PUBLIC}, which everyone could read then" if found else ""

    def files(self, commit, onto):
        """What a commit changes since it left `onto`."""
        base = self.git("merge-base", onto, commit).strip()
        return self.git("diff", "--no-renames", "--name-only", "-z", base, commit).split("\0")[:-1]

    def at(self, commit, file):
        return self.git("show", f"{commit}:{file}", ok=(0, 128))

    # -------------------------------------------------------------- one branch on top

    def merge(self, onto, mark, title, trusted):
        """The commit that has `mark` on top of `onto`. `trusted`: the one whose programs may run here."""
        self.git("checkout", "-q", "--force", "--detach", onto)
        self.git("clean", "-q", "-fdx")
        base = self.git("merge-base", onto, mark.commit, ok=(0, 1)).strip()
        if not base:
            raise Clash("it has no commit in common with the others")
        # What is written here through one could land anywhere.
        if re.search(r"^:\d{6} (120000|160000) ", self.git("diff", "--raw", "--no-renames", base, mark.commit), re.M):
            raise Clash("it adds a symbolic link or a repository inside this one")
        self.git("merge", "-q", "--no-ff", "--no-commit", mark.commit, ok=(0, 1))
        clashed = self.git("diff", "--name-only", "--diff-filter=U", "-z").split("\0")[:-1]
        was, theirs, ours = (self.at(c, CHANGES) for c in (base, mark.commit, onto))
        if was and ours and not theirs:
            raise Clash(f"it takes {CHANGES} away")
        if was and theirs and ours and theirs != was:
            (self.folder / CHANGES).write_bytes(changelog(was, theirs, ours, lambda what: self.notes.append(f"{mark.branch}: {what}")).encode("utf-8", "surrogateescape"))
            clashed = [file for file in clashed if file != CHANGES]
        for file in clashed:
            self.settle(file)
        self.number(onto, mark, base)
        for file, script in MADE.items():
            # Only the script that is in `next`. When a branch changes it, its page is made by whoever wrote that, and CI looks.
            if not self.blob(trusted, script) or self.blob(trusted, script) != self.blob("", script):
                if file in clashed:
                    raise Clash(f"it clashes in {file}")
                continue
            # Alone with its files: no keys, and nothing it could load from beside it.
            done = subprocess.run([sys.executable, "-I", script], cwd=self.folder, env={"PATH": os.environ["PATH"]}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=120)
            if done.returncode:
                raise Clash(f"{script} fails: {done.stdout.strip()[-300:]}")
        self.git("add", "-A")
        self.git("commit", "-q", "--no-verify", "--allow-empty", "-m", title)
        return self.git("rev-parse", "HEAD").strip()

    def blob(self, commit, file):
        """What a file is in a commit, or in what is about to be one."""
        return self.git("rev-parse", "-q", "--verify", f"{commit}:{file}", ok=(0, 1, 128)).strip()

    def settle(self, file):
        """A clash that has one right answer."""
        path = self.folder / file
        if file in MADE and path.is_file():
            # Made anew below; until then either will do.
            self.git("checkout", "--ours", "--", file)
            return
        text = path.read_text(encoding="utf-8", errors="surrogateescape") if path.is_file() else ""

        keep = f" (keep {OPEN} as the contract's number when you settle that)" if file == CONTRACT else ""

        def one(hunk):
            ours, theirs = hunk[1], hunk[2]
            if file == CONTRACT and all(NUMBER.fullmatch(side.strip("\n")) for side in (ours, theirs)):
                return ours
            if file == "src/tools.json" and TOPICS.sub("", ours) == TOPICS.sub("", theirs) != ours:
                return TOPICS.sub(lambda _: self.topics(), ours)
            raise Clash(f"it clashes in {file}{keep}")

        settled, count = HUNK.subn(one, text)
        if not count:
            raise Clash(f"it clashes in {file}{keep}")
        path.write_text(settled, encoding="utf-8", errors="surrogateescape")

    def topics(self):
        names = re.findall(r"^=== ([^|\n]+?) \|", (self.folder / "src/guide.txt").read_text(encoding="utf-8"), re.M)
        return f'"How-tos and trouble. Topics: {", ".join(names)}"'

    def number(self, onto, mark, base):
        """The contract's number is given here: the next one, wherever the branch left it open."""
        of = lambda text: (NUMBER.search(text) or [None] * 3)[2]
        was, theirs, ours = (of(self.at(c, CONTRACT)) for c in (base, mark.commit, onto))
        path = self.folder / CONTRACT
        if not (theirs and ours and path.is_file()):
            return
        if theirs not in (was, OPEN):
            raise Clash(f"it raises the contract to {theirs}: the queue gives the number, so write {OPEN} there and wherever else it stands")
        changed = self.at(base, CONTRACT) != self.at(mark.commit, CONTRACT)
        if theirs != OPEN:
            # Also when nothing else is left of the change: the number alone can have been it.
            earlier = self.git("rev-list", "--full-history", f"{onto}..{mark.commit}", "--", CONTRACT).split()
            left_open = lambda c: of(self.at(c, CONTRACT)) == OPEN
            # A branch on top of another one has that one's open number in its commits, which is given by now. Without a change
            # of its own to the contract, only a commit that brought one in counts.
            if any(left_open(c) and (changed or not any(map(left_open, self.git("rev-parse", f"{c}^@").split()))) for c in earlier):
                raise Clash(f"it had {OPEN} for the contract's number, which is {theirs} now: put {OPEN} back, as the queue gives the number. If it doesn't change the contract any more, make it a new branch without those commits")
            if changed:
                self.notes.append(f"{mark.branch} changes {CONTRACT} and leaves the contract's number")
        new = ours
        # On top of a branch that has its number by now, it means that one, unless it changes more.
        if theirs == OPEN and (was != OPEN or changed):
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
                if wrong := self.private(mark.commit, tip):
                    raise Clash(wrong)
                tip = self.merge(tip, mark, title(mark), onto)
                inside.append(mark)
            except Clash as e:
                out.append((mark, str(e)))
            except (subprocess.CalledProcessError, OSError, ValueError) as e:
                # Of this branch, if the same clone can do the same without it.
                self.git("checkout", "-q", "--force", "--detach", tip)
                self.git("commit", "-q", "--no-verify", "--allow-empty", "-m", "nothing")
                out.append((mark, f"it can't be merged: {(getattr(e, 'stderr', None) or str(e)).strip()[-300:]}"))
        self.git("reset", "-q", "--hard")
        return tip, inside, out

    # -------------------------------------------------------------- what others see

    def push(self, commit, ref, *without):
        """Only ever forward: the server refuses anything else, and nothing here asks it to do otherwise. With it the marks
        in `without` go, all or nothing."""
        self.git("push", "-q", "--atomic", "origin", f"{commit}:{ref}", *(f":{mark}" for mark in without))

    def now(self, *refs):
        """Which commits the server has them at, at this moment. None: it hasn't."""
        there = dict(reversed(line.split("\t")) for line in self.git("ls-remote", "origin", *refs).splitlines())
        return [there.get(ref) for ref in refs]

    def drop(self, ref):
        if not ref.startswith((READY, f"refs/heads/{TRIAL}")):
            raise Stop(f"{ref} isn't the queue's to delete")
        self.git("push", "-q", "origin", f":{ref}", ok=(0, 1))


# ------------------------------------------------------------------ CI

class GitHub:
    """CI on GitHub, started and read with gh."""

    def __init__(self, repo):
        self.repo = repo

    def gh(self, *args, check=True):
        return subprocess.run(["gh", *args], cwd=self.repo.folder, check=check, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", timeout=120).stdout

    def start(self, branch, workflow):
        self.gh("workflow", "run", workflow, "--ref", branch)

    def at(self, branch):
        """Which commit GitHub would start a run of this branch on. That can lag behind what was pushed."""
        return json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/git/ref/heads/{branch}"))["object"]["sha"]

    def runs(self, commit, after):
        """The latest run of each workflow that was started by hand on a commit, which is one of everything. `after`: of each
        workflow the last run that was there before, which isn't meant."""
        latest = {}
        for run in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs?head_sha={commit}&event=workflow_dispatch&per_page=50"))["workflow_runs"]:
            name = run["path"].split("@")[0].rsplit("/", 1)[-1]
            if name in WORKFLOWS and run["id"] > max(after.get(name) or 0, latest.get(name, {"id": 0})["id"]):
                latest[name] = run
        return latest

    def newest(self, commit):
        return {name: run["id"] for name, run in self.runs(commit, {}).items()}

    def state(self, commit, after):
        """`waits`, `runs`, `green`, `red` or `lost`; of a red one the parts and the tests that failed; and the workflows that
        this is because of: with `runs` those that aren't done."""
        runs = self.runs(commit, after)
        failed = {n: r for n, r in runs.items() if r["status"] == "completed" and r["conclusion"] != "success"}
        bad = {n: r for n, r in failed.items() if r["conclusion"] in ("failure", "timed_out", "startup_failure")}
        if bad:
            # One is enough to know: the machines are for the next try.
            return ("red", *self.why(bad.values()), sorted(bad))
        if missing := sorted(set(WORKFLOWS) - set(runs)):
            return "waits", [], [], missing
        if any(r["status"] != "completed" for r in runs.values()):
            return "runs", [], [], sorted(n for n, r in runs.items() if r["status"] != "completed")
        return ("lost" if failed else "green"), [], [], sorted(failed)

    def why(self, runs):
        parts, tests = set(), set()
        for run in runs:
            for job in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs/{run['id']}/jobs?per_page=100"))["jobs"]:
                name = job["name"].split(" (")[0]
                if job["conclusion"] in ("success", "skipped", None) or name in ANSWERS:
                    continue
                part = WORKFLOWS[run["path"].split("@")[0].rsplit("/", 1)[-1]] or ci_plan.PARTS.get(name, name)
                parts.add(part)
                for note in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/check-runs/{job['id']}/annotations?per_page=50")):
                    if note.get("title") == "Failed test":
                        tests.add(note["message"])
        return sorted(parts), sorted(tests)

    def cancel(self, commit, after):
        """Whether there is nothing left to end. GitHub shows a run only some seconds after it was started."""
        runs = self.runs(commit, after)
        for run in runs.values():
            if run["status"] != "completed":
                self.gh("run", "cancel", str(run["id"]), check=False)
        return set(runs) == set(WORKFLOWS) and all(r["status"] == "completed" for r in runs.values())

    def releases(self, short=False):
        """The runs of releases with a job that waits for a machine or has one. `short`: only those with one that waits. The jobs
        for a Mac don't count: the queue uses none, so it takes none away, and they can wait for long. Neither does one that
        waits for a person's yes."""
        found = {}
        for status in ("queued", "in_progress", "pending"):
            for run in json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs?status={status}&per_page=100"))["workflow_runs"]:
                # A stranger's pull request can come from a branch of any name.
                own = (run["head_repository"] or {}).get("full_name") == run["repository"]["full_name"]
                if own and run["event"] != "pull_request" and RELEASE.fullmatch(run["head_branch"] or ""):
                    found[run["id"]] = f"{run['name']} of {run['head_branch']}"
        return sorted({name for run, name in found.items() if self.needs(run, short)})

    def needs(self, run, short):
        jobs = json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/actions/runs/{run}/jobs?per_page=100"))["jobs"]
        here = [job for job in jobs if job["status"] in ("queued", "in_progress") and not any(label.lower().startswith("macos") for label in job["labels"])]
        made = lambda job: datetime.datetime.fromisoformat(job["created_at"].replace("Z", "+00:00")).timestamp()
        if short:
            return any(job["status"] == "queued" and time.time() - made(job) > SHORT for job in here)
        # One without any jobs has only just begun.
        return bool(here or not jobs)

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
        # `now`: what is being tried; `red`: branches known to be red together on top of `base`, or one that was `alone`;
        # `green`: the last commit that passed; `stale`: runs nobody needs any more.
        self.state = {"n": 0, "now": None, "red": None, "base": None, "alone": False, "green": None, "parts": [], "tests": [], "stale": []}
        if self.store.is_file():
            try:
                self.state.update(json.loads(self.store.read_text(encoding="utf-8")))
            except ValueError as e:
                raise Stop(f"{self.store} can't be read ({e}). Without it the queue begins again, so it may be deleted")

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
        self.sweep()
        marks = self.repo.marks(self.target)
        now = self.state["now"]
        if not now:
            return self.begin(head, marks)
        trying = [Mark(*m) for m in now["marks"]]
        if now["passed"] and head == now["tip"] != now["base"]:
            # Moved, and then this process ended.
            return self.done(now, trying)
        if head != now["base"] or any(m not in marks for m in trying):
            why = f"{self.target} was moved by somebody else" if head != now["base"] else "a mark was changed or withdrawn"
            self.end()
            self.state["red"] = None
            self.save()
            self.tell(f"begins again: {why}")
            return self.begin(head, marks)
        if now["wanted"]:
            return self.start()
        how, parts, tests, of = self.ci.state(now["tip"], now["after"])
        if how == "green":
            return self.green(now, trying)
        if how == "red":
            # A machine can break as well. With no test to name, one alone gets a second run before anybody is blamed; of
            # several, the one that is left is tried alone anyway.
            if len(trying) < 2 and not tests and not now["doubt"]:
                now["doubt"] = True
                self.tell(f"RED in round {self.state['n']}, {self.failed(parts, tests)}, and no test failed: once more")
                return self.again(of)
            return self.red(now, trying, parts, tests)
        if how == "lost" or how == "waits" and time.time() - now["since"] > 1800:
            if now["tries"] >= 2:
                self.end()
                self.save()
                raise Stop(f"CI in round {self.state['n']} was cancelled or never came, twice: {', '.join(of)}, with {', '.join(m.branch for m in trying) or self.target + ' alone'}")
            now["tries"] += 1
            self.tell(f"CI in round {self.state['n']} was cancelled or never came: once more")
            return self.again(of)
        if how == "runs" and (short := self.ci.releases(short=True)):
            # Both are there, so nothing that was just started is overlooked. What is green already stays so.
            now.update(held=True, ended=dict(now["after"]))
            self.tell(f"GIVES WAY in round {self.state['n']}: {', '.join(short)} waits for a machine. It goes on afterwards")
            return self.again(of)
        return True

    def begin(self, head, marks):
        """The next try: of what is known to be red a part, otherwise all that is ready."""
        # Only one queue runs, so a trial that is there still was forgotten: it ended in between, or lost its file.
        for branch in self.repo.trials(self.target):
            self.state["stale"].append([self.repo.head(branch), {}, time.time()])
            self.repo.drop(f"refs/heads/{branch}")
        known = [Mark(*m) for m in self.state["red"] or []]
        # Known of all of them together, and on this commit: otherwise it says nothing any more.
        red = known if self.state["base"] == head and all(m in marks for m in known) else []
        if len(red) == 1:
            if not self.state["alone"]:
                return self.attempt(head, red)
            if self.known_green(head):
                return self.blame(red[0], head)
            return self.attempt(head, [])
        if red:
            files = {m.branch: self.repo.files(m.commit, head) for m in red}
            return self.attempt(head, choose(red, files, set(self.state["parts"]), self.state["tests"]))
        self.state["red"] = None
        return self.attempt(head, marks[:MOST]) if marks else False

    def attempt(self, head, marks):
        if left := open_in(self.repo.folder, head):
            raise Stop(f"{self.target} itself has {OPEN} in {', '.join(left)}: put the contract's number there")
        self.repo.notes.clear()
        tip, inside, out = self.repo.stack(head, marks, lambda m: f"Merge {m.branch} into {self.target}")
        for mark, why in out:
            self.leave_out(mark, why)
        if marks and tip == head:
            # Nothing new in any of them.
            for mark in inside:
                self.tell(f"{mark.branch} is in {self.target} already")
                self.repo.drop(mark.ref)
            return bool(out or inside)
        self.state["stale"] = [s for s in self.state["stale"] if s[0] != tip]
        self.state["n"] += 1
        branch = f"{TRIAL}{plain(self.target)}/trial"
        self.state["now"] = {"branch": branch, "base": head, "tip": tip, "marks": [list(m) for m in inside], "tries": 1, "doubt": False, "passed": False, "after": {}, "wanted": [], "since": 0}
        self.tell(f"tries round {self.state['n']}, {tip[:10]}: {', '.join(m.branch for m in inside) or self.target + ' alone'} on {head[:10]}")
        for note in self.repo.notes:
            self.tell(f"LOOK: {note}")
        return self.again(list(WORKFLOWS))

    def again(self, workflows):
        """Has these run, whatever ran before."""
        now = self.state["now"]
        now["after"].update({name: None for name in workflows})
        now["wanted"] = list(workflows)
        self.save()
        return self.start()

    def start(self):
        """What is still to be started, when no release needs the machines. It can end after any line and go on from there."""
        now = self.state["now"]
        if now.get("ended") is not None:
            # Each look again, until GitHub has ended them.
            self.ci.cancel(now["tip"], now["ended"])
        if going := self.ci.releases():
            if not now.get("held"):
                now["held"] = True
                self.save()
                self.tell(f"WAITS with round {self.state['n']}: the release goes first, {', '.join(going)}")
            return True
        if now.get("held"):
            self.tell(f"goes on with round {self.state['n']}: the release is through")
        now.update(held=False, ended=None)
        ref = f"refs/heads/{now['branch']}"
        if (there := self.repo.now(ref)) != [now["tip"]]:
            if there != [None]:
                # The round before, which couldn't be deleted then. A push over it would need force.
                self.repo.drop(ref)
            self.repo.push(now["tip"], ref)
        if self.ci.at(now["branch"]) != now["tip"]:
            # It would run on the round before. The next look tries again.
            return True
        there = self.ci.newest(now["tip"])
        for name in now["wanted"]:
            # What ran on this commit before isn't what is waited for.
            if now["after"][name] is None:
                now["after"][name] = there.get(name, 0)
        self.save()
        for name in list(now["wanted"]):
            if there.get(name, 0) == now["after"][name]:
                self.ci.start(now["branch"], name)
            now["wanted"].remove(name)
            now["since"] = time.time()
            self.save()
        return True

    def sweep(self):
        """Ends the runs nobody needs, until GitHub has shown and ended each."""
        keep = [s for s in self.state["stale"] if not self.ci.cancel(s[0], s[1]) and time.time() - s[2] < 600]
        if keep != self.state["stale"]:
            self.state["stale"] = keep
            self.save()

    def end(self):
        now, self.state["now"] = self.state["now"], None
        self.state["stale"].append([now["tip"], now["after"], time.time()])
        self.save()
        self.repo.drop(f"refs/heads/{now['branch']}")
        self.sweep()

    def green(self, now, trying):
        if now["tip"] != now["base"]:
            if self.repo.now(f"refs/heads/{self.target}", *(m.ref for m in trying)) != [now["base"], *(m.commit for m in trying)]:
                # Somebody moved it or withdrew a mark. The next look sees it and begins again.
                return True
            now["passed"] = True
            self.save()
            # When this is refused, it comes back until somebody looks.
            self.repo.push(now["tip"], f"refs/heads/{self.target}", *(m.ref for m in trying))
        return self.done(now, trying)

    def done(self, now, trying):
        self.state["green"] = now["tip"]
        for mark in trying:
            self.repo.drop(mark.ref)
        if trying:
            self.tell(f"GREEN: {self.target} is {now['tip'][:10]}, with {', '.join(m.branch for m in trying)}")
            # What is left of those that were red together was red on top of what is in `next` now.
            self.state.update(red=[m for m in self.state["red"] or [] if Mark(*m) not in trying] or None, base=now["tip"], alone=False)
        self.end()
        return True

    def red(self, now, trying, parts, tests):
        self.end()
        if not trying:
            raise Stop(f"{self.target} itself is red at {now['base'][:10]}: {self.failed(parts, tests)}")
        self.state.update(red=[list(m) for m in trying], base=now["base"], alone=len(trying) == 1, parts=parts, tests=tests)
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
        # Said first: once the mark is gone nothing else would.
        self.tell(f"LEFT OUT: {mark.branch} at {mark.commit[:10]}, {why}. Mark it again when that is mended")
        self.repo.drop(mark.ref)
        self.save()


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
    if repo.head(target) and (wrong := repo.private(whole, repo.head(target))):
        raise Stop(wrong)
    old = [m for m in repo.marks(target) if m.branch == branch]
    repo.push(whole, f"{READY}{plain(target)}/{datetime.datetime.now(datetime.timezone.utc):%Y%m%dT%H%M%S%f}Z/{branch}")
    for mark in old:
        repo.drop(mark.ref)
    more = "" if whole == head else f". {branch} has newer commits, which nobody read: they stay out"
    return f"{branch} is ready for {target} at {whole[:10]}{more}"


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
            try:
                subprocess.run([args.tell], input=line, text=True, timeout=120, check=True)
            except (OSError, subprocess.SubprocessError) as e:
                print(f"--tell didn't work, so this is only in {folder / 'log.txt'}: {e}", file=sys.stderr, flush=True)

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
                mine = [m for m in repo.marks(args.next) if m.branch == args.what[0]]
                for mark in mine:
                    repo.drop(mark.ref)
                return print(f"{args.what[0]} was {'withdrawn' if mine else 'not marked'}")
            if args.do == "status" and not args.what:
                state = json.loads((folder / "state.json").read_text(encoding="utf-8")) if (folder / "state.json").is_file() else {}
                now = state.get("now")
                print(f"{args.next} is {(repo.head(args.next) or 'not there')[:10]}")
                since = "waits for a release" if now and now.get("held") else f"since {(time.time() - now['since']) / 60:.0f} min" if now else ""
                print(f"tries round {state.get('n')}, {since}: {', '.join(m[0] for m in now['marks'])}" if now else "tries nothing")
                for mark in repo.marks(args.next):
                    print(f"ready: {mark.branch} at {mark.commit[:10]}")
                return None
            parser.error("ready <branch> <commit>, withdraw <branch>, status, or run")
        # One on this computer, whatever its folder and its target: only one full run at a time.
        one = pathlib.Path("~/.cache/tomada-merge-queue.lock").expanduser()
        one.parent.mkdir(exist_ok=True)
        lock = open(one, "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            raise Stop("another queue is running on this computer")
        repo = Repo(folder / "clone", url)
        queue = Queue(repo, GitHub(repo), args.next, folder / "state.json", tell)
        trouble = 0
        while True:
            try:
                busy, trouble = queue.step(), 0
            except (subprocess.SubprocessError, OSError, ValueError, KeyError) as e:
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
