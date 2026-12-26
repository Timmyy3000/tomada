"""Tries merge_queue.py on a small made-up repository, with a stand-in for GitHub's machines.

    python3 -m unittest scripts/test_merge_queue.py
"""
import json, os, pathlib, subprocess, sys, tempfile, unittest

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
        self.repo, self.rules, self.started, self.cancelled, self.how = repo, rules, [], [], {}

    def start(self, branch):
        self.started.append(self.repo.git("ls-remote", "origin", f"refs/heads/{branch}").split()[0])

    def state(self, commit):
        if commit in self.how:
            return self.how[commit], [], []
        files = set(self.repo.git("ls-tree", "-r", "--name-only", commit).split("\n"))
        wrong = [w for rule in self.rules if (w := rule(files))]
        return ("red", sorted({p for p, _ in wrong}), sorted({t for _, t in wrong})) if wrong else ("green", [], [])

    def cancel(self, commit):
        self.cancelled.append(commit)

    def passed(self, commit):
        return False


class World:
    def __init__(self, folder, rules=()):
        self.folder = pathlib.Path(folder)
        self.env = {**os.environ, "GIT_CONFIG_GLOBAL": str(self.folder / "gitconfig"), "GIT_CONFIG_SYSTEM": os.devnull}
        (self.folder / "gitconfig").write_text("[user]\n name = T\n email = t@example.com\n[init]\n defaultBranch = main\n[advice]\n detachedHead = false\n")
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

    def test_the_one_that_looks_like_it_costs_one_run_more(self):
        w = self.world(has("bad", test="tomada::bad it_fails"))
        for name in ("a", "b", "bad", "c", "d"):
            w.branch(name, {f"src/{name}.rs": name})
        w.run()
        self.assertEqual(len(w.ci.started), 2)
        self.assertEqual({n for n in ("a", "b", "bad", "c", "d") if f"src/{n}.rs" in w.names()}, {"a", "b", "c", "d"})
        self.said(w, "LEFT OUT: bad at", "tomada::bad it_fails")
        self.assertEqual([r for r in w.refs() if "queue" in r], [])

    def test_a_change_to_the_app_is_not_the_cause_of_a_red_engine(self):
        w = self.world(has("x", test="tomada::other that_says_nothing"))
        for name in "pqr":
            w.branch(name, {f"desktop/src/{name}.ts": name})
        w.branch("x", {"src/x.rs": "x"})
        w.run()
        self.assertEqual(len(w.ci.started), 2)
        self.assertLessEqual({f"desktop/src/{n}.ts" for n in "pqr"}, w.names())
        self.said(w, "LEFT OUT: x at")

    def test_without_a_sign_it_halves(self):
        for bad in (0, 3, 7):
            w = self.world(has(f"n{bad}", test="tomada::zz nothing_to_go_by"))
            for i in range(8):
                w.branch(f"feat/n{i}", {f"src/n{i}.rs": str(i)})
            w.run()
            # All, three halves, and what was not in the half that was red.
            self.assertLessEqual(len(w.ci.started), 6, f"{bad}: {w.said}")
            self.assertEqual({i for i in range(8) if f"src/n{i}.rs" in w.names()}, set(range(8)) - {bad})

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
        self.assertEqual(w.git("cat-file", "-p", "origin/next:tests/A.rs"), 'assert_eq!(v, "0.73.0");')
        w.git("checkout", "-q", "--detach", "origin/next")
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
        [mark] = [m for m in w.repo.marks() if m.branch == "b"]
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
        self.assertEqual([m.branch for m in w.repo.marks()], ["a"])
        self.assertEqual([s for s in w.said if "LEFT" in s], [])

    def test_a_run_that_was_lost_is_started_once_more(self):
        w = self.world()
        w.branch("a", {"src/a.rs": "a"})
        w.queue().step()
        w.ci.how[w.ci.started[0]] = "lost"
        w.queue().step()
        self.assertEqual(len(w.ci.started), 2)
        with self.assertRaisesRegex(mq.Stop, "twice"):
            w.queue().step()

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
        w.git("push", "-q", "origin", f"{evil}:{mq.READY}20270101T000000000000Z/a")
        w.git("push", "-q", "origin", f"{evil}:{mq.READY}whatever")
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
