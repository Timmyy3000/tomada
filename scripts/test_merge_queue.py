"""Tries merge_queue.py on a small made-up repository, with a stand-in for GitHub's machines.

    python3 -m unittest scripts/test_merge_queue.py
"""
import datetime, json, os, pathlib, re, subprocess, sys, tempfile, unittest, unittest.mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import merge_queue as mq

GUIDE = 'import pathlib\nt=[l.split("|")[0][4:].strip() for l in pathlib.Path("src/guide.txt").read_text().splitlines() if l.startswith("=== ")]\npathlib.Path("docs/agent-guide.md").write_text("# Guide\\n"+"".join(f"- {x}\\n" for x in t))\n'
FILES = {
    "src/contract.rs": '//! The contract.\n\npub const CONTRACT_VERSION: &str = "0.72.0";\n\npub enum Op {\n}\n',
    "src/guide.txt": "=== cutting | Cutting\ntext\n=== trouble | Trouble\ntext\n",
    "src/tools.json": '[\n  { "name": "guide",\n    "description": "How-tos and trouble. Topics: cutting, trouble",\n    "a": 1 }\n]\n',
    "docs/agent-guide.md": "# Guide\n- cutting\n- trouble\n",
    "scripts/agent_guide.py": GUIDE,
    "CHANGELOG.md": "# Changelog\n\n## Unreleased\n\n- An old line.\n",
    "desktop/engine-pin.json": '{ "contractVersion": "0.70.0" }\n',
    "shared.txt": "one\ntwo\nthree\n",
}


class Machines:
    """CI that judges the files of a commit: `rules` say what is wrong with them, as (part, test) or nothing."""

    def __init__(self, repo, rules):
        self.repo, self.rules, self.started, self.cancelled, self.how, self.ran = repo, rules, [], [], {}, []
        # Runs of a release, and those of them that are short of machines.
        self.release, self.waiting = [], []
        # The branches runs were started on, and what GitHub says a branch is at, when it lags behind.
        self.on, self.old = [], None

    def start(self, branch, workflow):
        commit = self.repo.git("ls-remote", "origin", f"refs/heads/{branch}").split()[0]
        self.ran.append((commit, workflow))
        self.on.append(branch)
        if workflow == "ci.yml":
            self.started.append(commit)

    def at(self, branch):
        return self.old or self.repo.git("ls-remote", "origin", f"refs/heads/{branch}").split()[0]

    def newest(self, commit):
        return {name: i for i, (c, name) in enumerate(self.ran, 1) if c == commit}

    def state(self, commit, after):
        if commit in self.how:
            how = self.how[commit]
            return how if isinstance(how, tuple) else (how, [], [], ["ci.yml"])
        files = set(self.repo.git("ls-tree", "-r", "--name-only", commit).split("\n"))
        wrong = [w for rule in self.rules if (w := rule(files))]
        return ("red", sorted({p for p, _ in wrong}), sorted({t for _, t in wrong}), ["ci.yml"]) if wrong else ("green", [], [], [])

    def cancel(self, commit, after):
        if self.how.get(commit) == "runs":
            self.cancelled.append(commit)
        return True

    def releases(self, short=False):
        return self.waiting if short else self.release

    def passed(self, commit):
        return False


class World:
    def __init__(self, folder, rules=()):
        self.folder = pathlib.Path(folder)
        self.env = {**os.environ, "GIT_CONFIG_GLOBAL": str(self.folder / "gitconfig"), "GIT_CONFIG_SYSTEM": os.devnull}
        (self.folder / "gitconfig").write_text("[user]\n name = T\n email = 1+t@users.noreply.github.com\n[init]\n defaultBranch = main\n[advice]\n detachedHead = false\n")
        os.environ.update(GIT_CONFIG_GLOBAL=self.env["GIT_CONFIG_GLOBAL"], GIT_CONFIG_SYSTEM=os.devnull)
        self.origin = self.folder / "origin.git"
        self.git("init", "-q", "--bare", str(self.origin), at=self.folder)
        # As a server that is asked nicely: what is forced would show, as it would be refused.
        self.git("config", "receive.denyNonFastForwards", "true", at=self.origin)
        self.work = self.folder / "work"
        self.git("clone", "-q", str(self.origin), str(self.work), at=self.folder)
        self.write(FILES)
        self.git("commit", "-qm", "begin")
        self.git("push", "-q", "origin", "HEAD:refs/heads/main", "HEAD:refs/heads/next")
        self.first = self.git("rev-parse", "HEAD")
        self.repo = mq.Repo(self.folder / "clone", str(self.origin))
        self.ci, self.said = Machines(self.repo, rules), []

    def git(self, *args, at=None):
        return subprocess.run(["git", *args], cwd=at or self.work, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True).stdout.strip()

    def write(self, files):
        for name, text in files.items():
            path = self.work / name
            if text is None:
                path.unlink()
                continue
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git("add", "-A")

    def branch(self, name, files, ready=True, since=None):
        self.git("checkout", "-q", "--detach", since or self.first)
        self.write({f: t(self.read(f)) if callable(t) else t for f, t in files.items()})
        self.git("commit", "-qm", name)
        self.git("push", "-q", "origin", f"HEAD:refs/heads/{name}")
        commit = self.git("rev-parse", "HEAD")
        if ready:
            mq.ready(self.repo, name, commit, "next")
        return commit

    def hand(self, files):
        """Somebody puts this into `next` without the queue."""
        self.git("fetch", "-q", "origin")
        self.git("checkout", "-q", "--detach", "origin/next")
        self.write(files)
        self.git("commit", "-qm", "by hand")
        self.git("push", "-q", "origin", "HEAD:refs/heads/next")

    def read(self, file):
        return (self.work / file).read_text()

    def queue(self):
        # Made anew for each step, as after a restart: what it knows is in its file.
        return mq.Queue(self.repo, self.ci, "next", self.folder / "state.json", self.said.append)

    def run(self, most=60):
        for _ in range(most):
            if not self.queue().step():
                return
        raise AssertionError(f"it doesn't end: {self.said[-6:]}")

    def next(self, file=None):
        self.git("fetch", "-q", "origin")
        if not file:
            return self.git("rev-parse", "origin/next")
        return self.git("show", f"origin/next:{file}")

    def names(self):
        return set(self.git("ls-tree", "-r", "--name-only", self.next()).split("\n"))

    def refs(self):
        return sorted(l.split("\t")[1] for l in self.git("ls-remote", "origin").splitlines())


def has(name, part="engine", test=None):
    return lambda files: (part, test or f"tomada::{name} fails") if f"src/{name}.rs" in files else None


def both(a, b):
    return lambda files: ("engine", "tomada::pair fails") if {f"src/{a}.rs", f"src/{b}.rs"} <= files else None


class Trial(unittest.TestCase):
    def world(self, *rules):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        before = {k: os.environ.get(k) for k in ("GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM")}
        self.addCleanup(lambda: [os.environ.pop(k, None) if v is None else os.environ.__setitem__(k, v) for k, v in before.items()])
        return World(folder.name, rules)

    def said(self, world, *parts):
        self.assertTrue(any(all(p in line for p in parts) for line in world.said), (parts, world.said))

    def test_all_that_is_ready_goes_in_after_one_run(self):
        w = self.world()
        for name in "abcd":
            w.branch(f"feat/{name}", {f"src/{name}.rs": name})
        w.run()
        self.assertEqual(len(w.ci.started), 1)
        self.assertLessEqual({f"src/{n}.rs" for n in "abcd"}, w.names())
        self.assertEqual(w.next(), w.ci.started[0], "what was tested is what is there")
        # Nothing of the queue is left, and nobody else's was touched.
        self.assertEqual([r for r in w.refs() if "queue" in r], [])
        self.assertEqual(w.git("rev-parse", "origin/main"), w.first)
        self.assertEqual(w.git("log", "--first-parent", "--format=%s", f"{w.first}..origin/next").split("\n"), [f"Merge feat/{n} into next" for n in "dcba"])

    def test_the_one_that_looks_like_it_is_left_and_tried_alone(self):
        w = self.world(has("bad", test="tomada::bad it_fails"))
        for name in ("a", "b", "bad", "c", "d"):
            w.branch(name, {f"src/{name}.rs": name})
        w.run()
        self.assertEqual(len(w.ci.started), 3)
        self.assertEqual({n for n in ("a", "b", "bad", "c", "d") if f"src/{n}.rs" in w.names()}, {"a", "b", "c", "d"})
        self.said(w, "LEFT OUT: bad at", "tomada::bad it_fails")
        self.assertEqual([r for r in w.refs() if "queue" in r], [])

    def test_a_change_to_the_app_is_not_the_cause_of_a_red_engine(self):
        w = self.world(has("x", test="tomada::other that_says_nothing"))
        for name in "pqr":
            w.branch(name, {f"desktop/src/{name}.ts": name})
        w.branch("x", {"src/x.rs": "x"})
        w.run()
        self.assertEqual(len(w.ci.started), 3)
        self.assertLessEqual({f"desktop/src/{n}.ts" for n in "pqr"}, w.names())
        self.said(w, "LEFT OUT: x at")

    def halves(self, bad):
        w = self.world(has(f"n{bad}", test="tomada::zz nothing_to_go_by"))
        for i in range(8):
            w.branch(f"feat/n{i}", {f"src/n{i}.rs": str(i)})
        w.run()
        # All, three halves, what was not in the half that was red, and the one alone.
        self.assertLessEqual(len(w.ci.started), 7, w.said)
        self.assertEqual({i for i in range(8) if f"src/n{i}.rs" in w.names()}, set(range(8)) - {bad})

    def test_without_a_sign_it_halves_to_the_first(self):
        self.halves(0)

    def test_without_a_sign_it_halves_to_one_in_the_middle(self):
        self.halves(3)

    def test_without_a_sign_it_halves_to_the_last(self):
        self.halves(7)

    def test_two_that_only_break_together_leave_one_out(self):
        w = self.world(both("a", "c"))
        for name in "abcd":
            w.branch(name, {f"src/{name}.rs": name})
        w.run()
        inside = {n for n in "abcd" if f"src/{n}.rs" in w.names()}
        self.assertEqual(len(inside), 3)
        self.assertLessEqual({"b", "d"}, inside)

    def test_two_bad_ones_are_both_found(self):
        w = self.world(has("a", test="t::zz x"), has("d", test="t::zz x"))
        for name in "abcde":
            w.branch(name, {f"src/{name}.rs": name})
        w.run()
        self.assertEqual({n for n in "abcde" if f"src/{n}.rs" in w.names()}, set("bce"))
        self.assertEqual(sum("LEFT OUT" in s for s in w.said), 2)

    def test_a_clash_costs_no_run_and_names_the_file(self):
        w = self.world()
        w.branch("a", {"shared.txt": "one\nTWO\nthree\n"})
        w.branch("b", {"shared.txt": "one\nzwei\nthree\n"})
        w.branch("c", {"src/c.rs": "c"})
        w.run()
        self.assertEqual(len(w.ci.started), 1)
        self.said(w, "LEFT OUT: b at", "shared.txt")
        self.assertEqual(w.next("shared.txt"), "one\nTWO\nthree")
        self.assertIn("src/c.rs", w.names())
        self.assertNotIn("<<<<", w.next("shared.txt"))

    def test_the_contracts_number_is_given_at_the_merge(self):
        w = self.world()
        raised = lambda op: lambda text: text.replace("0.72.0", mq.OPEN).replace("}\n", f"    {op},\n}}\n")
        for op in "AB":
            w.branch(op.lower(), {
                "src/contract.rs": raised(op) if op == "A" else (lambda t: t.replace("0.72.0", mq.OPEN)),
                f"docs/{op}.md": f"**New in contract {mq.OPEN}.** Not 1{mq.OPEN} nor {mq.OPEN}1.\nSince 0.72.0.\n",
                f"desktop/src/{op}.ts": f'return this.olderThan("{mq.OPEN}") ? OLD : null; // ({mq.OPEN})\n',
                f"scripts/{op}.py": "FIRST = (0, " + "999, 0)\nOTHER = (10, 999, 0)\n",
                f"tests/{op}.rs": f'assert_eq!(v, "{mq.OPEN}");\r\n',
            })
        w.branch("d", {"src/d.rs": "0.72.0"})
        w.run()
        self.assertEqual([s for s in w.said if "LEFT" in s], [])
        self.assertIn('"0.74.0"', w.next("src/contract.rs"))
        self.assertIn("    A,", w.next("src/contract.rs"))
        for op, new in (("A", "0.73.0"), ("B", "0.74.0")):
            self.assertEqual(w.next(f"docs/{op}.md"), f"**New in contract {new}.** Not 1{mq.OPEN} nor {mq.OPEN}1.\nSince 0.72.0.")
            self.assertEqual(w.next(f"desktop/src/{op}.ts"), f'return this.olderThan("{new}") ? OLD : null; // ({new})')
            self.assertEqual(w.next(f"scripts/{op}.py"), f"FIRST = (0, {new[2:4]}, 0)\nOTHER = (10, 999, 0)")
        self.assertIn("0.70.0", w.next("desktop/engine-pin.json"))
        w.git("checkout", "-q", "--detach", "origin/next")
        self.assertEqual((w.work / "tests/A.rs").read_bytes(), b'assert_eq!(v, "0.73.0");\r\n')
        self.assertEqual(mq.open_in(w.work), [])

    def test_a_number_that_cannot_be_given_keeps_the_branch_out(self):
        w = self.world()
        w.branch("own", {"src/contract.rs": lambda t: t.replace("0.72.0", "0.73.0")})
        w.branch("docs-only", {"docs/x.md": f"New in contract {mq.OPEN}.\n"})
        w.branch("good", {"src/good.rs": "x", mq.EXPLAINS: f"Write {mq.OPEN}.\n"})
        w.run()
        self.said(w, "LEFT OUT: own at", "raises the contract to 0.73.0", mq.OPEN)
        self.said(w, "LEFT OUT: docs-only at", "docs/x.md", "doesn't raise the contract")
        self.assertIn('"0.72.0"', w.next("src/contract.rs"))
        self.assertIn(mq.OPEN, w.next(mq.EXPLAINS))
        self.assertEqual(len(w.ci.started), 1)
        w.git("checkout", "-q", "--detach", "origin/next"); w.write({"docs/x.md": mq.OPEN})
        self.assertEqual(mq.open_in(w.work), ["docs/x.md"])

    def test_made_pages_and_the_changelog_never_clash(self):
        w = self.world()
        for name in ("effects", "shots"):
            topic = f"=== {name} | {name}\ntext\n"
            w.branch(name, {
                "src/guide.txt": lambda t, topic=topic, name=name: topic + t if name == "effects" else t + topic,
                "src/tools.json": lambda t, name=name: t.replace("cutting, trouble", f"{name}, cutting, trouble"),
                "docs/agent-guide.md": f"# Guide\n- anything {name}\n",
                "CHANGELOG.md": lambda t, name=name: t.replace("## Unreleased\n\n", f"## Unreleased\n\n- New: {name}.\n"),
            })
        w.run()
        self.assertEqual([s for s in w.said if "LEFT" in s], [])
        self.assertIn("Topics: effects, cutting, trouble, shots\"", w.next("src/tools.json"))
        self.assertEqual(w.next("docs/agent-guide.md"), "# Guide\n- effects\n- cutting\n- trouble\n- shots")
        changes = w.next("CHANGELOG.md").split("\n")
        self.assertEqual(sorted(l for l in changes if l.startswith("- ")), ["- An old line.", "- New: effects.", "- New: shots."])

    def test_the_lines_of_a_branch_inside_another_are_there_once(self):
        # As it happened: "first" went in, and "second" has both it and a later `next` in it. So the two have two commits in
        # common, and git names the one without the line of "first".
        for reworded in (False, True):
            with self.subTest(reworded=reworded):
                w = self.world()
                first = w.branch("first", {"CHANGELOG.md": lambda t: t.replace("- An old line.\n", "- An old line.\n- Long films are quicker to work on.\n")})
                # Which of the two git names goes by their dates.
                with unittest.mock.patch.dict(os.environ, GIT_COMMITTER_DATE=f"{int(datetime.datetime.now().timestamp()) + 60} +0000"):
                    w.hand({"later.txt": "x"})
                later = w.git("rev-parse", "HEAD")
                w.git("merge", "-q", "--no-ff", "-m", "both", first)
                second = w.branch("second", {"CHANGELOG.md": lambda t: t + "- Each change is quicker.\n"}, ready=False, since=w.git("rev-parse", "HEAD"))
                w.run()
                if reworded:
                    w.hand({"CHANGELOG.md": w.next("CHANGELOG.md").replace("quicker to work on", "faster to work on") + "\n"})
                w.git("fetch", "-q", "origin")
                self.assertEqual(w.git("merge-base", second, "origin/next"), later)
                mq.ready(w.repo, "second", second, "next")
                w.run()
                lines = [l for l in w.next("CHANGELOG.md").split("\n") if l.startswith("- ")]
                quicker, faster = "- Long films are quicker to work on.", "- Long films are faster to work on."
                self.assertEqual(sorted(lines), sorted(["- An old line.", quicker, "- Each change is quicker.", *([faster] if reworded else [])]))
                look = [s for s in w.said if "LOOK: second: CHANGELOG.md" in s]
                self.assertEqual(len(look), 1 if reworded else 0, w.said)
                if reworded:
                    self.assertTrue(quicker in look[0] and faster in look[0], look)

    def test_a_line_from_before_a_release_is_not_in_it(self):
        w = self.world()
        new = lambda t: t.replace("## Unreleased\n\n", "## Unreleased\n\n- New.\n")
        double = lambda t: t.replace("## Unreleased\n\n", "## Unreleased\n\n- Newer.\n\n## Unreleased\n\n")
        w.branch("before", {"CHANGELOG.md": new})
        w.branch("double", {"CHANGELOG.md": double})
        w.git("checkout", "-q", "--detach", "origin/next")
        released = w.git("show", "HEAD:CHANGELOG.md").replace("## Unreleased", "## 0.9.0")
        w.write({"CHANGELOG.md": released + "\n"}); w.git("commit", "-qm", "0.9.0"); w.git("push", "-q", "origin", "HEAD:refs/heads/next")
        after = w.git("rev-parse", "HEAD")
        w.branch("into", {"CHANGELOG.md": lambda t: t.replace("- An old line.", "- An old line.\n- Slipped in.")}, since=after)
        w.branch("gone", {"CHANGELOG.md": None}, since=after)
        w.run()
        self.said(w, "LEFT OUT: into", "changes a released version")
        self.said(w, "LEFT OUT: gone", "takes CHANGELOG.md away")
        now = w.next("CHANGELOG.md")
        top, below = now.split("## 0.9.0")
        self.assertEqual(sorted(l for l in top.split("\n") if l.startswith("- ")), ["- New.", "- Newer."])
        self.assertEqual(top.count("## Unreleased"), 1)
        self.assertEqual(below.strip(), released.split("## 0.9.0")[1].strip())

    def test_only_what_was_read_goes_in(self):
        w = self.world()
        read = w.branch("a", {"src/a.rs": "a"})
        w.branch("a", {"src/later.rs": "nobody read this"}, ready=False, since=read)
        w.run()
        self.assertIn("src/a.rs", w.names())
        self.assertNotIn("src/later.rs", w.names())

    def test_when_next_or_a_mark_moves_it_begins_again(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.branch("b", {"src/b.rs": "b"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = "runs"
        w.git("checkout", "-q", "--detach", "origin/next"); w.write({"hand.txt": "by hand"}); w.git("commit", "-qm", "by hand"); w.git("push", "-q", "origin", "HEAD:refs/heads/next")
        w.queue().step()
        self.assertEqual(w.ci.cancelled, w.ci.started[:1])
        w.ci.how[w.ci.started[1]] = "runs"
        [mark] = [m for m in w.repo.marks("next") if m.branch == "b"]
        w.repo.drop(mark.ref)
        w.run()
        self.assertEqual(w.ci.cancelled, w.ci.started[:2])
        self.assertLessEqual({"hand.txt", "src/a.rs"}, w.names())
        self.assertNotIn("src/b.rs", w.names())
        self.assertEqual([r for r in w.refs() if "queue" in r], [])

    def test_nobody_is_blamed_when_next_itself_is_red(self):
        w = self.world(has("old", test="tomada::old fails"))
        w.git("checkout", "-q", "--detach", w.first); w.write({"src/old.rs": "red"}); w.git("commit", "-qm", "red"); w.git("push", "-q", "origin", "HEAD:refs/heads/next")
        w.branch("a", {"src/a.rs": "a"})
        with self.assertRaisesRegex(mq.Stop, "next itself is red.*tomada::old fails"):
            w.run()
        self.assertEqual([m.branch for m in w.repo.marks("next")], ["a"])
        self.assertEqual([s for s in w.said if "LEFT" in s], [])

    def test_a_run_that_was_lost_is_started_once_more(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = "lost"
        w.queue().step()
        self.assertEqual(len(w.ci.started), 2)
        with self.assertRaisesRegex(mq.Stop, "twice.*with a"):
            w.queue().step()
        # Started again by a person it tries again, and doesn't stop at what it knows.
        w.ci.how.clear()
        w.run()
        self.assertIn("src/a.rs", w.names())

    def test_a_mended_next_blames_nobody_for_what_it_was(self):
        w = self.world(lambda files: ("engine", "tomada::old fails") if "src/old.rs" in files and "src/mended.rs" not in files else None)
        w.hand({"src/old.rs": "red"})
        w.branch("a", {"src/a.rs": "a"})
        with self.assertRaisesRegex(mq.Stop, "next itself is red"):
            w.run()
        w.hand({"src/mended.rs": "x"})
        w.run()
        self.assertEqual([s for s in w.said if "LEFT" in s], [])
        self.assertIn("src/a.rs", w.names())

    def test_a_broken_machine_blames_nobody(self):
        for names in ("a", "ab"):
            w = self.world()
            for name in names:
                w.branch(name, {f"src/{name}.rs": name})
            w.queue().step()
            w.ci.how[w.ci.started[0]] = ("red", ["engine"], [], ["windows.yml"])
            w.queue().step()
            w.ci.how.clear()
            w.run()
            self.assertEqual([s for s in w.said if "LEFT" in s], [])
            self.assertLessEqual({f"src/{n}.rs" for n in names}, w.names())
        # When it is no chance, the branch has it.
        w = self.world()
        w.branch("a", {"src/a.rs": "does not compile"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = ("red", ["engine"], [], ["ci.yml"])
        w.run()
        self.said(w, "LEFT OUT: a at", "in engine")
        self.assertEqual([c for c in w.ci.started if c != w.first], w.ci.started[:1] * 2)

    def test_it_goes_on_from_wherever_git_failed(self):
        self.goes_on((mq.Repo, "push"), (mq.Repo, "drop"), (mq.Repo, "now"))

    def test_it_goes_on_from_wherever_github_failed(self):
        self.goes_on((Machines, "start"), (Machines, "newest"), (Machines, "state"), (Machines, "cancel"))

    def goes_on(self, *calls):
        """Everything it asks for outside fails once, each in a trial of its own."""
        for where, name in calls:
            for after in (False, True):
                for which in (1, 2):
                    with self.subTest(name=name, after=after, which=which):
                        w = self.world()
                        w.branch("a", {"src/a.rs": "a"})
                        whole, count = getattr(where, name), [0]

                        def once(*args, **more):
                            count[0] += 1
                            if count[0] != which:
                                return whole(*args, **more)
                            if after:
                                whole(*args, **more)
                            raise subprocess.CalledProcessError(1, name)

                        with unittest.mock.patch.object(where, name, once):
                            for _ in range(20):
                                try:
                                    if not w.queue().step():
                                        break
                                except subprocess.CalledProcessError:
                                    pass
                            else:
                                self.fail(f"it doesn't end: {w.said}")
                        self.assertIn("src/a.rs", w.names())
                        self.assertEqual([s for s in w.said if "LEFT" in s or "once more" in s], [])
                        self.assertEqual([r for r in w.refs() if "queue" in r], [])
                        self.assertLessEqual(len(w.ci.started), 2)

    def test_without_its_memory_it_begins_again(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = "runs"
        (w.folder / "state.json").write_text("{")
        with self.assertRaisesRegex(mq.Stop, "state.json can't be read"):
            w.queue()
        (w.folder / "state.json").unlink()
        # In the same second git would make the very same commit again, and its runs would do.
        with unittest.mock.patch.dict(os.environ, GIT_COMMITTER_DATE="2030-01-01T00:00:00Z"):
            w.queue().step()
            w.queue().step()
        self.assertEqual(w.ci.cancelled[:1], w.ci.started[:1])
        w.ci.how.clear()
        w.run()
        self.assertIn("src/a.rs", w.names())
        self.assertEqual([r for r in w.refs() if "queue" in r], [])

    def test_a_push_the_server_refuses_is_no_somebody_was_faster(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        hook = w.origin / "hooks/update"
        hook.write_text('#!/bin/sh\n[ "$1" != refs/heads/next ]\n'); hook.chmod(0o755)
        for _ in range(3):
            with self.assertRaises(subprocess.CalledProcessError):
                w.queue().step()
        self.assertEqual([m.branch for m in w.repo.marks("next")], ["a"])
        hook.unlink()
        w.run()
        self.assertIn("src/a.rs", w.names())

    def test_a_mark_withdrawn_at_the_last_moment_counts(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        [mark] = w.repo.marks("next")
        whole = mq.Repo.now

        def now(repo, *refs):
            if mark.ref in refs:
                w.git("push", "-q", "origin", f":{mark.ref}")
            return whole(repo, *refs)

        with unittest.mock.patch.object(mq.Repo, "now", now):
            w.queue().step()
        w.run()
        self.assertEqual(w.next(), w.first)

    def test_a_branch_git_cannot_merge_is_not_in_the_way_of_others(self):
        w = self.world()
        w.git("checkout", "-q", "--orphan", "alone"); w.git("commit", "-qm", "alone"); w.git("push", "-q", "origin", "HEAD:refs/heads/alone")
        mq.ready(w.repo, "alone", w.git("rev-parse", "HEAD"), "next")
        w.git("checkout", "-q", "--detach", w.first); w.git("rm", "-q", "docs/agent-guide.md")
        os.symlink("/etc", w.work / "docs-link"); w.git("add", "-A"); w.git("commit", "-qm", "link"); w.git("push", "-q", "origin", "HEAD:refs/heads/link")
        mq.ready(w.repo, "link", w.git("rev-parse", "HEAD"), "next")
        w.branch("good", {"src/good.rs": "x"})
        w.run()
        self.said(w, "LEFT OUT: alone at", "no commit in common")
        self.said(w, "LEFT OUT: link at", "symbolic link")
        self.assertIn("src/good.rs", w.names())

    def test_an_odd_file_keeps_only_its_own_branch_out(self):
        w = self.world()
        w.git("checkout", "-q", "--detach", w.first)
        (w.work / "src/contract.rs").write_bytes(FILES["src/contract.rs"].encode() + b"// \xff\n")
        w.git("commit", "-qam", "odd"); w.git("push", "-q", "origin", "HEAD:refs/heads/odd")
        mq.ready(w.repo, "odd", w.git("rev-parse", "HEAD"), "next")
        topic = lambda name: lambda t: t.replace("cutting, trouble", f"{name}, cutting, trouble")
        w.branch("topic", {"src/tools.json": topic("one"), "src/guide.txt": lambda t: "=== one | One\n" + t})
        w.git("checkout", "-q", "--detach", w.first); w.git("rm", "-q", "src/guide.txt", "scripts/agent_guide.py")
        w.write({"src/tools.json": topic("two")(w.read("src/tools.json"))}); w.git("commit", "-qm", "gone"); w.git("push", "-q", "origin", "HEAD:refs/heads/gone")
        mq.ready(w.repo, "gone", w.git("rev-parse", "HEAD"), "next")
        w.branch("good", {"src/good.rs": "x"})
        w.run()
        self.said(w, "LEFT OUT: odd at", "can't be merged")
        self.said(w, "LEFT OUT: gone at")
        self.assertLessEqual({"src/good.rs", "src/guide.txt"}, w.names())

    def test_the_merges_name_the_address_that_is_meant_for_it(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        # Whatever the computer says.
        (w.folder / "gitconfig").write_text("[user]\n name = Private\n email = private@example.com\n")
        with unittest.mock.patch.dict(os.environ, GIT_AUTHOR_EMAIL="private@example.com", GIT_COMMITTER_EMAIL="private@example.com", GIT_AUTHOR_NAME="Private", EMAIL="private@example.com"):
            w.run()
        w.git("fetch", "-q", "origin")
        self.assertEqual(w.git("log", "-1", "--format=%s|%an|%ae|%cn|%ce", "origin/next"), f"Merge a into next|{mq.NAME}|{mq.ADDRESS}|{mq.NAME}|{mq.ADDRESS}")
        self.assertNotIn("private", w.git("log", "--format=%an%ae%cn%ce", "origin/next").lower())
        self.assertTrue(mq.ADDRESS.endswith(mq.PUBLIC))

    def test_a_branch_with_another_address_stays_out_and_it_is_not_said(self):
        w = self.world()
        for who in ("AUTHOR", "COMMITTER"):
            with unittest.mock.patch.dict(os.environ, {f"GIT_{who}_EMAIL": "private@example.com"}):
                first = w.branch(who, {f"src/{who}.rs": "x"}, ready=False)
            # Also when it is only an earlier commit of the branch.
            last = w.branch(who, {"src/later.rs": "x"}, ready=False, since=first)
            with self.assertRaisesRegex(mq.Stop, f"1 of its commits, {first[:7]}") as refused:
                mq.ready(w.repo, who, last, "next")
            self.assertNotIn("private@", str(refused.exception))
            w.git("push", "-q", "origin", f"{last}:{mq.READY}next/20270101T000000000000Z/{who}")
        w.branch("good", {"src/good.rs": "x"})
        w.run()
        for who in ("AUTHOR", "COMMITTER"):
            self.said(w, f"LEFT OUT: {who} at", "name an address")
            self.assertNotIn(f"src/{who}.rs", w.names())
        self.assertIn("src/good.rs", w.names())
        self.assertFalse([s for s in w.said if "private@" in s])

    def test_moved_by_hand_to_what_is_tried_is_not_green(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = "runs"
        w.git("fetch", "-q", "origin"); w.git("push", "-q", "origin", f"{w.ci.started[0]}:refs/heads/next")
        w.run()
        self.assertEqual([s for s in w.said if "GREEN" in s], [])
        self.assertIsNone(json.loads((w.folder / "state.json").read_text())["green"])

    def test_no_program_of_a_branch_runs_here(self):
        w = self.world()
        w.branch("page", {"scripts/agent_guide.py": f"import pathlib; pathlib.Path({str(w.folder / 'ran')!r}).write_text('x')\n", "src/guide.txt": "=== other | Other\n", "docs/agent-guide.md": "its own\n"})
        w.branch("beside", {"scripts/pathlib.py": f"open({str(w.folder / 'ran')!r}, 'w')\n", "src/x.rs": "x"})
        w.run()
        self.assertFalse((w.folder / "ran").exists())
        self.assertEqual(w.next("docs/agent-guide.md"), "its own")
        self.assertIn("src/x.rs", w.names())

    def test_marks_are_for_one_target(self):
        w = self.world()
        w.git("push", "-q", "origin", f"{w.first}:refs/heads/loop/x")
        a = w.branch("a", {"src/a.rs": "a"}, ready=False)
        mq.ready(w.repo, "a", a, "next/0.9")
        w.run()
        self.assertEqual((w.next(), w.ci.started), (w.first, []))
        self.assertEqual([m.branch for m in w.repo.marks("next/0.9")], ["a"])
        self.assertEqual(w.repo.marks("next"), [])

    def test_an_open_number_in_next_is_nobodys_fault(self):
        w = self.world()
        w.hand({"src/contract.rs": FILES["src/contract.rs"].replace("0.72.0", mq.OPEN), "docs/y.md": mq.OPEN})
        w.branch("a", {"src/a.rs": "a"})
        with self.assertRaisesRegex(mq.Stop, "next itself has .*docs/y.md, src/contract.rs"):
            w.run()
        self.assertEqual([m.branch for m in w.repo.marks("next")], ["a"])

    def test_a_number_settled_by_hand_is_noticed(self):
        w = self.world()
        op = lambda name, number: lambda t: t.replace(t.split('"')[1], number).replace("enum Op {\n", f"enum Op {{\n    {name},\n")
        w.branch("a", {"src/contract.rs": op("A", mq.OPEN)})
        b = w.branch("b", {"src/contract.rs": op("B", mq.OPEN)})
        w.run()
        self.said(w, "LEFT OUT: b at", f"keep {mq.OPEN}")
        settled = w.next("src/contract.rs") + "\n"
        for number, inside in (("0.73.0", False), (mq.OPEN, True)):
            w.git("checkout", "-q", "--detach", b)
            subprocess.run(["git", "merge", "-q", "--no-commit", "origin/next"], cwd=w.work, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            w.write({"src/contract.rs": op("B", number)(settled)})
            w.git("commit", "-qm", "settled"); w.git("push", "-q", "origin", f"HEAD:refs/heads/b-{number}")
            mq.ready(w.repo, f"b-{number}", w.git("rev-parse", "HEAD"), "next")
            w.run()
            self.assertEqual("    B," in w.next("src/contract.rs"), inside, w.said)
        self.said(w, "LEFT OUT: b-0.73.0", "put", "back")
        self.assertIn('"0.74.0"', w.next("src/contract.rs"))

    def test_a_number_that_was_all_there_was_is_noticed_too(self):
        w = self.world()
        raised = {"src/contract.rs": lambda t: t.replace("0.72.0", mq.OPEN)}
        w.branch("a", raised)
        b = w.branch("b", {**raised, "docs/b.md": f"New in {mq.OPEN}.\n"}, ready=False)
        w.run()
        w.git("fetch", "-q", "origin"); w.git("checkout", "-q", "--detach", b)
        subprocess.run(["git", "merge", "-q", "--no-commit", "origin/next"], cwd=w.work, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        w.write({"src/contract.rs": w.next("src/contract.rs") + "\n", "docs/b.md": "New in 0.73.0.\n"}); w.git("commit", "-qm", "settled")
        w.git("push", "-q", "origin", "HEAD:refs/heads/b")
        mq.ready(w.repo, "b", w.git("rev-parse", "HEAD"), "next")
        w.run()
        self.said(w, "LEFT OUT: b at", f"put {mq.OPEN} back")

    def test_a_branch_on_top_of_another_has_the_same_number(self):
        w = self.world()
        a = w.branch("a", {"src/contract.rs": lambda t: t.replace("0.72.0", mq.OPEN), "docs/a.md": mq.OPEN})
        w.branch("b", {"docs/b.md": f"Also {mq.OPEN}.\n"}, since=a)
        w.branch("c", {"src/contract.rs": lambda t: t.replace("enum Op {\n", "enum Op {\n    C,\n"), "docs/c.md": mq.OPEN}, since=a)
        w.run()
        self.assertEqual([w.next(f"docs/{n}.md") for n in "abc"], ["0.73.0", "Also 0.73.0.", "0.74.0"])
        self.assertIn('"0.74.0"', w.next("src/contract.rs"))

    def test_the_open_number_of_the_branch_below_is_not_ones_own(self):
        """`b` begins on `a` and merges something else into that, so a merge of its own has the number open. Then `a` goes in,
        and `b` merges `next` with the number that `a` got."""
        for own, inside in ((False, True), (True, False)):
            with self.subTest(own_change=own):
                w = self.world()
                a = w.branch("a", {"src/contract.rs": lambda t: t.replace("0.72.0", mq.OPEN), "docs/a.md": mq.OPEN})
                # It changes the contract's file elsewhere, so that the merge differs from both.
                other = w.branch("other", {"src/contract.rs": lambda t: t + "// other\n"})
                w.run()
                w.git("checkout", "-q", "--detach", a); w.git("merge", "-q", "--no-ff", "-m", "other", other)
                self.assertIn(mq.OPEN, w.read("src/contract.rs"))
                w.write({"src/b.rs": "b", **({"src/contract.rs": w.read("src/contract.rs").replace("enum Op {\n", "enum Op {\n    B,\n")} if own else {})})
                w.git("commit", "-qm", "b")
                w.git("fetch", "-q", "origin")
                subprocess.run(["git", "merge", "-q", "--no-commit", "origin/next"], cwd=w.work, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                settled = w.next("src/contract.rs") + "\n"
                w.write({"src/contract.rs": settled.replace("enum Op {\n", "enum Op {\n    B,\n") if own else settled, "docs/a.md": w.next("docs/a.md")})
                w.git("commit", "-qm", "next"); w.git("push", "-q", "origin", "HEAD:refs/heads/b")
                mq.ready(w.repo, "b", w.git("rev-parse", "HEAD"), "next")
                w.run()
                self.assertEqual("src/b.rs" in w.names(), inside, w.said)
                if not inside:
                    self.said(w, "LEFT OUT: b at", f"put {mq.OPEN} back")
                self.assertIn('"0.73.0"', w.next("src/contract.rs"))

    def test_every_round_is_on_the_branch_of_the_same_name(self):
        """So that it gets the caches of the round before."""
        w = self.world()
        for name in "ab":
            w.branch(name, {f"src/{name}.rs": name})
            w.run()
        self.assertEqual(set(w.ci.on), {"queue/next/trial"})
        self.assertEqual(len(set(w.ci.started)), 2)
        self.assertEqual(w.repo.now("refs/heads/queue/next/trial"), [None])
        # One that could not be deleted, with something else on it than the next round.
        w.git("push", "-q", "origin", f"{w.next()}:refs/heads/queue/next/trial")
        w.branch("c", {"src/c.rs": "c"})
        queue = w.queue()
        with unittest.mock.patch.object(w.repo, "trials", return_value=[]):
            queue.step()
        self.assertEqual(w.repo.now("refs/heads/queue/next/trial"), [queue.state["now"]["tip"]])
        w.run()
        self.assertIn("src/c.rs", w.names())

    def test_nothing_runs_on_the_round_before(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.ci.old = w.first
        for _ in range(2):
            self.assertTrue(w.queue().step())
        self.assertEqual(w.ci.ran, [])
        w.ci.old = None
        w.run()
        self.assertEqual(len(w.ci.ran), 2)
        self.assertIn("src/a.rs", w.names())

    def test_nothing_starts_while_a_release_runs(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.ci.release = ["Installer of v0.9.1"]
        for _ in range(3):
            self.assertTrue(w.queue().step())
        self.assertEqual((w.ci.ran, w.next()), ([], w.first))
        self.assertEqual(len([s for s in w.said if "Installer of v0.9.1" in s]), 1, w.said)
        # The release moves `next` meanwhile, and that counts.
        w.hand({"src/released.rs": "r"})
        w.queue().step()
        self.assertEqual(w.ci.ran, [])
        w.ci.release = []
        w.run()
        self.assertEqual(len(w.ci.ran), 2)
        self.assertLessEqual({"src/a.rs", "src/released.rs"}, set(w.names()))
        self.assertEqual([s for s in w.said if "LEFT" in s or "RED" in s], [])

    def test_a_round_gives_way_to_a_release_that_waits(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        tip = w.ci.started[0]
        # CI is green already, and the other one still goes.
        w.ci.how[tip] = ("runs", [], [], ["windows.yml"])
        # A release that has its machines is no reason.
        w.ci.release = ["Installer of v0.9.1"]
        w.queue().step()
        self.assertEqual(len(w.ci.ran), 2)
        w.ci.waiting = w.ci.release
        ended = []
        w.ci.cancel = lambda commit, after: ended.append((commit, after)) or True
        for _ in range(3):
            w.queue().step()
        # Asked again at each look, for the runs from before, as one call can be too early.
        self.assertEqual(ended, [(tip, {"ci.yml": 0, "windows.yml": 0})] * 3)
        self.assertEqual(len(w.ci.ran), 2)
        w.ci.release = w.ci.waiting = []
        w.queue().step()
        # Only what wasn't done, on the same commit.
        self.assertEqual(w.ci.ran[2:], [(tip, "windows.yml")])
        state = w.queue().state["now"]
        self.assertEqual((state["after"], state["tries"], state["doubt"]), ({"ci.yml": 0, "windows.yml": 2}, 1, False))
        del w.ci.how[tip]
        w.run()
        self.assertIn("src/a.rs", w.names())
        self.assertEqual([s for s in w.said if "LEFT" in s or "RED" in s], [])

    def test_what_is_new_stays_unreleased_after_a_release(self):
        w = self.world()
        w.branch("late", {"CHANGELOG.md": lambda t: t.replace("## Unreleased\n\n", "## Unreleased\n\n- Late.\n")})
        w.branch("edits", {"CHANGELOG.md": lambda t: t.replace("An old line", "A better line")})
        w.hand({"CHANGELOG.md": "# Changelog\n\n## Unreleased\n\n## 0.9.0\n\n- An old line.\n"})
        w.run()
        self.assertEqual(w.next("CHANGELOG.md"), "# Changelog\n\n## Unreleased\n\n- Late.\n\n## 0.9.0\n\n- An old line.")
        self.said(w, "LEFT OUT: edits at", "CHANGELOG.md")

    def test_it_takes_nothing_it_should_not(self):
        w = self.world()
        a = w.branch("a", {"src/a.rs": "a"}, ready=False)
        for target in ("main", "release/0.9.0", "refs/tags/v1", "next/../main", "nextly", ""):
            with self.assertRaises(mq.Stop):
                mq.Queue(w.repo, w.ci, target, w.folder / "x.json")
        for branch in ("main", "next", "next/0.9", "release/1", "queue/3", "../a", "-a", "a b", "gone"):
            with self.assertRaises(mq.Stop, msg=branch):
                mq.ready(w.repo, branch, a, "next")
        # A stranger's pull request: the server has its commits, under a name of its own.
        w.git("checkout", "-q", "--detach", w.first); w.write({"src/evil.rs": "x"}); w.git("commit", "-qm", "evil")
        evil = w.git("rev-parse", "HEAD")
        w.git("push", "-q", "origin", "HEAD:refs/pull/1/head")
        for commit in (evil, "a", "HEAD", "refs/heads/a", w.first):
            with self.assertRaises(mq.Stop, msg=commit):
                mq.ready(w.repo, "a", commit, "next")
        # Also when somebody made the mark by hand.
        w.git("push", "-q", "origin", f"{evil}:{mq.READY}next/20270101T000000000000Z/a")
        w.git("push", "-q", "origin", f"{evil}:{mq.READY}next/whatever")
        w.run()
        self.said(w, "LEFT OUT: a", "on no branch of this repository")
        self.assertEqual((w.next(), w.ci.started), (w.first, []))
        with self.assertRaises(mq.Stop):
            w.repo.drop("refs/heads/main")

    def test_it_never_asks_for_force(self):
        source = pathlib.Path(mq.__file__).read_text(encoding="utf-8")
        pushes = [l for l in source.splitlines() if '"push"' in l]
        self.assertEqual(len(pushes), 2)
        self.assertFalse([l for l in pushes if "force" in l or "+" in l or "--tags" in l or "--mirror" in l])


class Changelog(unittest.TestCase):
    BASE = "# Changelog\n\n## Unreleased\n\n- One.\n- Two.\n\n## 0.8.0\n\n- Eight.\n"

    def test_lines_stay_where_they_were_written(self):
        new = self.BASE.replace("- Two.\n", "- Two.\n- New.\n")
        other = self.BASE.replace("- One.\n", "- Zero.\n- One.\n")
        self.assertEqual(mq.changelog(self.BASE, new, other), other.replace("- Two.\n", "- Two.\n- New.\n"))
        # Twice the same is once.
        self.assertEqual(mq.changelog(self.BASE, new, new), new)
        # A line that was changed or taken away, while it is still there.
        self.assertEqual(mq.changelog(self.BASE, self.BASE.replace("Two", "2"), other), other.replace("Two", "2"))
        self.assertEqual(mq.changelog(self.BASE, self.BASE.replace("- One.\n", ""), new), new.replace("- One.\n", ""))

    def test_an_entry_that_is_there_already_is_there_once(self):
        both = self.BASE.replace("- Two.\n", "- Two.\n- Theirs.\n  See docs.\n- New.\n  See docs.\n")
        there = self.BASE.replace("- One.\n", "- Theirs.\n  See docs.\n- One.\n")
        # Wherever it is, and what came after it still does.
        self.assertEqual(mq.changelog(self.BASE, both, there), there.replace("- Theirs.\n  See docs.\n", "- Theirs.\n  See docs.\n- New.\n  See docs.\n"))
        # Also when the branch changed the line before it.
        self.assertEqual(mq.changelog(self.BASE, both.replace("Two", "2"), there).count("- Theirs."), 1)
        # Only a whole entry is the same: not one that goes on in another way.
        other = there.replace("- Theirs.\n  See docs.", "- Theirs.\n  See more.")
        self.assertEqual(mq.changelog(self.BASE, both, other).count("- Theirs."), 2)
        # The same line under a released version is another section.
        released = self.BASE.replace("- Eight.\n", "- Eight.\n- New.\n  See docs.\n")
        self.assertEqual(mq.changelog(released, released.replace("- Two.\n", "- Two.\n- New.\n  See docs.\n"), released.replace("- One.\n", "- Zero.\n- One.\n")).count("- New."), 2)

    def test_two_entries_that_read_alike_are_both_kept_and_told(self):
        new = self.BASE.replace("- Two.\n", "- Two.\n- Long films are quicker to work on.\n")
        other = self.BASE.replace("- Two.\n", "- Two.\n- Long films are much quicker to work on.\n")
        said = []
        made = mq.changelog(self.BASE, new, other, said.append)
        self.assertEqual((made.count("- Long films are quicker"), made.count("- Long films are much quicker"), len(said)), (1, 1, 1))
        # Not of what has nothing to do with it, nor of what was like that before the branch.
        mq.changelog(self.BASE, new, self.BASE.replace("- Two.\n", "- Two.\n- A clip can be played backwards.\n"), said.append)
        mq.changelog(other, other.replace("- One.\n", "- One.\n- Long films are quicker to work on.\n"), other.replace("- One.\n", "- Zero.\n- One.\n"), said.append)
        self.assertEqual(len(said), 1)

    def test_a_line_like_another_stays_and_empty_lines_are_nothing(self):
        base = self.BASE.replace("- One.\n", "- One.\n  See docs.\n")
        new = base.replace("- Two.\n", "- Two.\n- New.\n  See docs.\n")
        other = base.replace("- One.\n", "- Zero.\n- One.\n")
        self.assertEqual(mq.changelog(base, new, other), other.replace("- Two.\n", "- Two.\n- New.\n  See docs.\n"))
        self.assertEqual(mq.changelog(base, base.replace("Unreleased\n\n", "Unreleased\n"), other), other)
        self.assertEqual(mq.changelog(base, base.replace("# Changelog\n", "# What changed\n"), other), other.replace("# Changelog\n", "# What changed\n"))

    def test_a_release_in_between(self):
        for title in ("## Unreleased\n\n", ""):
            after = self.BASE.replace("## Unreleased\n\n", title + "## 0.9.0\n\n")
            made = mq.changelog(self.BASE, self.BASE.replace("- Two.\n", "- Two.\n- New.\n"), after)
            self.assertEqual(made, "# Changelog\n\n## Unreleased\n\n- New.\n\n" + after[after.index("## 0.9.0"):])
            with self.assertRaises(mq.Clash):
                mq.changelog(self.BASE, self.BASE.replace("Two", "2"), after)

    # `next` right after a release, and a line that is new on a branch.
    RELEASED = "# Changelog\n\n## 0.9.0 (today)\n\nWhat it is.\n\n- One.\n- Two.\n\n## 0.8.0\n\n- Eight.\n"
    NEW = "# Changelog\n\n## Unreleased\n\n- New.\n\n" + RELEASED[len("# Changelog\n\n"):]

    def test_a_branch_with_a_heading_of_its_own(self):
        # Put above the one that was there, before the release.
        double = self.BASE.replace("## Unreleased\n\n", "## Unreleased\n\n- New.\n\n## Unreleased\n\n")
        self.assertEqual(mq.changelog(self.BASE, double, self.RELEASED), self.NEW)
        # The same when nobody else changed anything: one heading.
        self.assertEqual(mq.changelog(self.BASE, double, self.BASE), self.BASE.replace("- One.", "- New.\n- One."))
        # Below everything.
        self.assertEqual(mq.changelog(self.RELEASED, self.RELEASED + "\n## Unreleased\n\n- New.\n", self.RELEASED), self.NEW)
        # In the middle of a released version, where git puts it when it merges a release: which lines are whose, nobody knows.
        with self.assertRaisesRegex(mq.Clash, "changes a released version"):
            mq.changelog(self.RELEASED, self.RELEASED.replace("- One.\n", "## Unreleased\n\n- New.\n\n- One.\n"), self.RELEASED)

    def test_a_branch_that_sits_right_already(self):
        self.assertEqual(mq.changelog(self.RELEASED, self.NEW, self.RELEASED), self.NEW)
        # Two of them, each with the heading, as `next` has none after a release.
        both = mq.changelog(self.RELEASED, self.NEW.replace("New", "Newer"), self.NEW)
        self.assertEqual(both.count("## Unreleased"), 1)
        self.assertEqual(sorted(mq.parted(both)[1]), ["- New.", "- Newer."])
        self.assertTrue(both.endswith(self.RELEASED[len("# Changelog\n\n"):]))
        # A heading with nothing under it stays, and isn't one more.
        empty = self.RELEASED.replace("## 0.9.0", "## Unreleased\n\n## 0.9.0")
        self.assertEqual(mq.changelog(empty, self.NEW, empty), self.NEW)
        self.assertEqual(mq.changelog(self.RELEASED, empty, self.RELEASED), self.RELEASED)
        self.assertEqual(mq.changelog(empty, empty.replace("# Changelog", "# Changes"), empty), empty.replace("# Changelog", "# Changes"))

    def test_a_released_version_stays_as_it_is(self):
        moved = self.RELEASED.replace("Eight", "Eighth")
        changes = {
            "a line more": self.RELEASED.replace("- Two.\n", "- Two.\n- New.\n"),
            "another word": self.RELEASED.replace("Eight", "8"),
            "a line less": self.RELEASED.replace("- One.\n", ""),
            "a version less": self.RELEASED[:self.RELEASED.index("## 0.8.0")],
            "a version more": self.RELEASED.replace("## 0.9.0", "## 0.9.1\n\n- New.\n\n## 0.9.0"),
            "another day": self.RELEASED.replace("today", "tomorrow"),
        }
        for what, text in changes.items():
            # Also when nobody else changed the file, and git would take it as it is.
            for ours in (self.RELEASED, self.NEW, moved):
                with self.subTest(what), self.assertRaisesRegex(mq.Clash, "changes a released version"):
                    mq.changelog(self.RELEASED, text, ours)
        # What `next` did to one is kept, to the letter.
        self.assertEqual(mq.changelog(self.RELEASED, self.NEW, moved + "\n\n"), self.NEW.replace("Eight", "Eighth") + "\n\n")

    def test_a_release_on_the_branch_itself(self):
        released = self.BASE.replace("## Unreleased\n\n", "## Unreleased\n\n## 0.9.0\n\n")
        for ours in (self.BASE, self.BASE.replace("One", "1")):
            with self.assertRaisesRegex(mq.Clash, "changes a released version"):
                mq.changelog(self.BASE, released, ours)


class Answers(unittest.TestCase):
    """What it makes of GitHub's answers."""

    def ask(self, *runs, jobs=(), notes=()):
        """A run: id, workflow, status, conclusion."""
        made = [{"id": i, "path": f".github/workflows/{w}@refs/heads/queue/next/1", "status": s, "conclusion": c, "event": "workflow_dispatch", "head_repository": {"full_name": "x/y"}, "repository": {"full_name": "x/y"}} for i, w, s, c in runs]
        github, self.asked = mq.GitHub(None), []

        def gh(*args, check=True):
            self.asked.append(args)
            path = args[1]
            return json.dumps({"jobs": list(jobs)} if "/jobs?" in path else list(notes) if "/annotations?" in path else {"workflow_runs": made})
        github.gh = gh
        return github

    def test_the_state_of_the_runs(self):
        ci, win = "ci.yml", "windows.yml"
        ok, bad, gone, on = ("completed", "success"), ("completed", "failure"), ("completed", "cancelled"), ("in_progress", None)
        for runs, after, how, of in (
            ([], {}, "waits", [ci, win]),
            ([(5, ci, *ok)], {}, "waits", [win]),
            ([(5, ci, *ok), (6, win, *on)], {}, "runs", [win]),
            ([(5, ci, *ok), (6, win, *ok)], {}, "green", []),
            ([(5, ci, *bad), (6, win, *on)], {}, "red", [ci]),
            # Red before the other is even there.
            ([(5, ci, *bad)], {}, "red", [ci]),
            ([(5, ci, *ok), (6, win, *gone)], {}, "lost", [win]),
            # The newest counts, and one from before doesn't.
            ([(5, ci, *bad), (6, win, *ok), (7, ci, *ok)], {}, "green", []),
            ([(5, ci, *bad), (6, win, *ok)], {ci: 5}, "waits", [ci]),
            ([(5, ci, *gone), (6, win, *ok), (7, ci, *on)], {ci: 5}, "runs", [ci]),
        ):
            with self.subTest(runs=runs, after=after):
                got = self.ask(*runs).state("c", after)
                self.assertEqual((got[0], got[3]), (how, of))

    def test_what_failed(self):
        job = lambda i, name, how: {"id": i, "name": name, "conclusion": how}
        github = self.ask((5, "ci.yml", "completed", "failure"), jobs=[job(1, "engine-tests (2)", "failure"), job(2, "desktop", "success"), job(3, "CI passed", "failure")], notes=[{"title": "Failed test", "message": "tomada::a b"}, {"title": "other", "message": "x"}])
        self.assertEqual(github.state("c", {}), ("red", ["engine"], ["tomada::a b"], ["ci.yml"]))
        github = self.ask((5, "windows.yml", "completed", "failure"), jobs=[job(1, "folder", "cancelled"), job(3, "Windows passed", "failure")])
        self.assertEqual(github.state("c", {})[1:3], (["engine"], []))

    def test_it_ends_what_runs(self):
        github = self.ask((5, "ci.yml", "in_progress", None), (6, "windows.yml", "completed", "success"))
        self.assertFalse(github.cancel("c", {}))
        self.assertIn(("run", "cancel", "5"), self.asked)
        self.assertNotIn(("run", "cancel", "6"), self.asked)
        self.assertFalse(self.ask((5, "ci.yml", "completed", "success")).cancel("c", {}))
        self.assertTrue(self.ask((5, "ci.yml", "completed", "cancelled"), (6, "windows.yml", "completed", "success")).cancel("c", {}))

    def test_which_runs_are_a_releases(self):
        now = datetime.datetime.now(datetime.timezone.utc)
        ago = lambda seconds: (now - datetime.timedelta(seconds=seconds)).strftime("%Y-%m-%dT%H:%M:%SZ")
        def run(i, branch, status="in_progress", event="push", of="x/y"):
            return {"id": i, "name": "Installer", "head_branch": branch, "status": status, "event": event, "head_repository": of and {"full_name": of}, "repository": {"full_name": "x/y"}}
        runs = [run(1, "v0.9.1"), run(2, "release/0.9.1", "queued"), run(3, "next"), run(4, "voice"), run(5, "feat/release"), run(6, None),
                run(7, "v6.6.6", of="stranger/y"), run(8, "release/x", event="pull_request"), run(9, "v7.7.7", of=None), run(10, "v0.8.0", "waiting"), run(11, "v0.9.2", "pending"),
                run(12, "v1.0.0"), run(13, "v1.0.1"), run(14, "v1.0.2")]
        win, mac = ["windows-latest"], ["macos-26"]
        jobs = {1: [("completed", 900, win), ("in_progress", 900, win), ("queued", 5, win)], 2: [("queued", 300, win), ("queued", 300, mac)], 11: [],
                # Only a Mac is left, waiting or at work, or a person's yes.
                12: [("completed", 900, win), ("queued", 2000, mac)], 13: [("in_progress", 900, mac), ("waiting", 900, win)],
                # A Mac that is waited for makes nobody short while the others are at work.
                14: [("in_progress", 900, win), ("queued", 2000, mac)]}
        github = mq.GitHub(None)
        def gh(*args, check=True):
            if found := re.search(r"/runs/(\d+)/jobs", args[1]):
                return json.dumps({"jobs": [{"status": s, "created_at": ago(t), "labels": on} for s, t, on in jobs[int(found[1])]]})
            status = re.search(r"[?&]status=(\w+)", args[1])[1]
            return json.dumps({"workflow_runs": [r for r in runs if r["status"] == status]})
        github.gh = gh
        self.assertEqual(github.releases(), ["Installer of release/0.9.1", "Installer of v0.9.1", "Installer of v0.9.2", "Installer of v1.0.2"])
        # One that began to wait just now isn't short of machines.
        self.assertEqual(github.releases(short=True), ["Installer of release/0.9.1"])

    def test_passed_is_both(self):
        self.assertFalse(self.ask((5, "ci.yml", "completed", "success")).passed("c"))
        self.assertTrue(self.ask((5, "ci.yml", "completed", "success"), (6, "windows.yml", "completed", "success")).passed("c"))


class Decides(unittest.TestCase):
    def test_what_is_tried_is_a_part_and_never_nothing(self):
        import itertools, random
        kinds = [["src/a.rs"], ["desktop/x.ts"], ["docs/x.md"], ["tests/pictures.rs"], ["src/pictures.rs", "desktop/y.ts"]]
        chance = random.Random(1)
        for n in range(2, 9):
            for parts, tests in itertools.product((set(), {"engine"}, {"desktop"}, {"engine", "desktop"}, {"somewhere"}), ([], ["tomada::pictures a_test"])):
                red = [mq.Mark(f"b{i}", "0", "r") for i in range(n)]
                files = {m.branch: chance.choice(kinds) for m in red}
                part = mq.choose(red, files, parts, tests)
                self.assertTrue(0 < len(part) < n, (files, parts, tests))

    def test_the_file_of_the_failed_test_points_at_its_branch(self):
        self.assertGreater(mq.suspicion(["tests/pictures.rs"], ["tomada::pictures a_live_preview"]), mq.suspicion(["src/pictures.rs"], ["tomada::pictures a_live_preview"]))
        self.assertEqual(mq.suspicion(["src/audio.rs"], ["tomada::pictures a_live_preview"]), 0)


if __name__ == "__main__":
    unittest.main()
