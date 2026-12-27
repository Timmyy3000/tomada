"""Checks what CI decides for itself: ci_plan.py and ci_shards.py.

    python3 -m unittest scripts/test_ci.py
"""
import json, os, pathlib, re, subprocess, sys, tempfile, unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
import ci_plan, ci_shards

ENGINE, APP, WORDS = "src/render.rs", "desktop/src/app/App.tsx", "docs/audio.md"
NOTHING, APP_ONLY, NOT_NATIVE, ALL = ({"engine": e, "desktop": d, "native": n} for e, d, n in ((False, False, False), (False, True, False), (True, True, False), (True, True, True)))


class Plan(unittest.TestCase):
    def plan(self, ref, changed, event="push", passed=("base",)):
        """`changed`: the files that differ from each earlier commit, newest first."""
        return ci_plan.plan(event, ref, set(passed), list(changed), lambda c: changed[c], ["a", "b", "c"])[0]

    def test_words_alone_run_nothing(self):
        for files in ([WORDS], ["README.md", "docs/releases/v1.0.0.md", "desktop/README.md"], []):
            self.assertEqual(self.plan("refs/heads/feat/x", {"base": files}), NOTHING)
        self.assertEqual(self.plan("refs/pull/1/merge", {"base": [WORDS]}, event="pull_request"), NOTHING)

    def test_main_and_releases_run_everything(self):
        for ref in ("refs/heads/main", "refs/heads/release/v1.0.0", "refs/heads/feat/redesign"):
            for file in (WORDS, APP):
                self.assertEqual(self.plan(ref, {"base": [file]}), ALL)

    def test_by_hand_and_again_run_everything(self):
        for event in ("workflow_dispatch", "again"):
            self.assertEqual(self.plan("refs/heads/ci/x", {"base": []}, event=event), ALL)

    def test_the_app_alone_leaves_out_the_engines_tests_on_feature_branches(self):
        for ref in ("refs/heads/feat/x", "refs/heads/feat/redesign-home", "refs/heads/ci/x"):
            self.assertEqual(self.plan(ref, {"base": [APP, WORDS]}), APP_ONLY)
        self.assertEqual(self.plan("refs/heads/ui2/x", {"base": [APP]}), NOT_NATIVE)
        self.assertEqual(self.plan("refs/pull/1/merge", {"base": [APP]}, event="pull_request"), NOT_NATIVE)

    def test_anything_else_runs_all_but_the_apps_native_tests(self):
        for file in (ENGINE, "Cargo.lock", "src/notes.md", "tests/a.md", "fixtures/x.md", "scripts/ci_plan.py", ".config/nextest.toml"):
            self.assertEqual(self.plan("refs/heads/feat/x", {"base": [WORDS, file]}), NOT_NATIVE, file)

    def test_what_a_red_or_cancelled_run_left_untested_still_runs(self):
        changed = {"red": [WORDS], "base": [WORDS, ENGINE]}
        self.assertEqual(self.plan("refs/heads/feat/x", changed), NOT_NATIVE)
        self.assertEqual(self.plan("refs/heads/feat/x", changed, passed=()), ALL)
        self.assertEqual(self.plan("refs/heads/feat/x", changed, passed=("red", "base")), NOTHING)

    def some(self, changed, ref="refs/heads/feat/x", event="push", passed=("base",)):
        return ci_plan.plan(event, ref, set(passed), list(changed), lambda c: changed[c], ["a", "b", "c"])[1]

    def test_a_change_to_test_files_runs_those(self):
        self.assertEqual(self.some({"base": ["tests/b.rs", "tests/a.rs", APP, WORDS]}), ["a", "b"])
        # Everything where everything belongs, and where it isn't certain.
        for more in (ENGINE, "tests/studio/mod.rs", "tests/fixtures/x.png", "tests/notes.md", "Cargo.toml", "scripts/x.py", ".config/nextest.toml", "examples/make_media.rs"):
            self.assertIsNone(self.some({"base": ["tests/a.rs", more]}), more)
        self.assertIsNone(self.some({"base": ["tests/a.rs"]}, ref="refs/heads/main"))
        self.assertIsNone(self.some({"base": ["tests/a.rs"]}, ref="refs/heads/queue/1", event="workflow_dispatch"))
        self.assertIsNone(self.some({"base": ["tests/a.rs"]}, ref="refs/pull/1/merge", event="pull_request"))
        self.assertIsNone(self.some({"base": ["tests/a.rs"]}, passed=()))
        # One that was taken away has nothing to run.
        self.assertEqual(self.some({"base": ["tests/a.rs", "tests/gone.rs"]}), ["a"])
        self.assertIsNone(self.some({"base": ["tests/gone.rs"]}))
        # The commit with the least to do that passed counts.
        self.assertEqual(self.some({"near": ["tests/a.rs"], "base": ["tests/a.rs", ENGINE]}, passed=("near", "base")), ["a"])
        self.assertEqual(self.some({"near": ["tests/a.rs"], "base": ["tests/a.rs", "tests/b.rs"]}, passed=("base",)), ["a", "b"])

    def test_no_test_file_is_in_another(self):
        """What ci_plan.tests takes for certain."""
        for file in (ROOT / "tests").glob("*.rs"):
            text = file.read_text(encoding="utf-8")
            taken = re.findall(r'(?:#\[path\s*=\s*|include(?:_str|_bytes)?!\(\s*)"([^"]+)"', text) + [f"{m}.rs" for m in re.findall(r"^\s*mod (\w+);", text, re.M)]
            self.assertEqual([t for t in taken if (file.parent / t).resolve().parent == file.parent and (file.parent / t).is_file()], [], file.name)

    def test_the_jobs_are_as_many_as_there_is_work(self):
        self.assertEqual(ci_plan.jobs(None), [1, 2, 3, 4])
        self.assertEqual(ci_plan.jobs(["memory"]), [1])
        self.assertLessEqual(len(ci_plan.jobs(ci_shards.test_files())), 4)

    def test_no_code_reads_the_words(self):
        code = [f for f in subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout.split("\n") if re.search(r"\.(rs|tsx?|mjs|json|toml)$", f)]
        self.assertGreater(len(code), 200)
        reads = re.compile(r"""(include_(str|bytes)!|read_to_string|fs::read|readFile\w*|import)\b[^;\n]*(\bdocs/|\.md["'?])""")
        self.assertEqual([f for f in code if reads.search((ROOT / f).read_text(encoding="utf-8"))], [])


class Said(unittest.TestCase):
    def test_the_question_names_the_last_release_without_versions(self):
        """Tomada before the release that brought "Use as the main version" can't open a project after it. Here and not
        with the app's tests, as those don't run when only the changelog changed."""
        parts = re.split(r"^## ", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), flags=re.M)[1:]
        brought = next(i for i, part in enumerate(parts) if "**Use as the main version** takes one over" in part)
        last = parts[brought + 1].split()[0] + " and older can"
        self.assertIn(f"Tomada {last}'t open", parts[brought], "CHANGELOG.md")
        self.assertIn(f"Tomada {last}’t open", (ROOT / "desktop/src/app/VersionMenu.tsx").read_text(encoding="utf-8"), "VersionMenu.tsx")


class Actions(unittest.TestCase):
    def test_every_action_is_pinned_to_a_commit(self):
        """A tag or a branch of somebody else's repository can be moved to other code; a commit can't."""
        files = [*(ROOT / ".github").rglob("*.yml"), *(ROOT / ".github").rglob("*.yaml")]
        used = [u for f in files for u in re.findall(r"^[\s-]*uses:\s*(.+?)\s*$", f.read_text(encoding="utf-8"), re.M)]
        self.assertGreater(len(used), 20)
        self.assertEqual([u for u in used if not re.fullmatch(r"\./.+|[\w.-]+/[\w./-]+@[0-9a-f]{40} # \S.*", u)], [])


class Native(unittest.TestCase):
    """The app's native part is tested when it changed, and always where a release can come from."""

    plan = Plan.plan

    def test_only_when_something_there_changed(self):
        native = "desktop/src-tauri/src/lib.rs"
        self.assertEqual(self.plan("refs/heads/feat/x", {"base": [native]}), APP_ONLY | {"native": True})
        self.assertEqual(self.plan("refs/heads/feat/x", {"base": [native, "src/a.rs"]}), ALL)
        self.assertEqual(self.plan("refs/heads/feat/x", {"base": [".github/workflows/ci.yml"]}), ALL)
        self.assertEqual(self.plan("refs/heads/feat/x", {"base": ["src/a.rs", "desktop/src/a.ts"]}), NOT_NATIVE)

    def test_always_where_a_release_comes_from(self):
        """A tag asks for "CI passed" on main or its release branch: these tests must be in that."""
        for ref in ("refs/heads/main", "refs/heads/release/0.9.1"):
            self.assertEqual(self.plan(ref, {"base": []}), ALL)
        self.assertEqual(self.plan("refs/heads/queue/next/1", {"base": []}, event="workflow_dispatch"), ALL)
        self.assertEqual(ci_plan.PARTS["host-tests"], "native")

    def test_it_reads_nothing_outside_its_folder(self):
        folder = ROOT / "desktop/src-tauri"
        for file in folder.rglob("*.rs"):
            if "target" not in file.relative_to(folder).parts:
                for path in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', file.read_text(encoding="utf-8")):
                    self.assertTrue((file.parent / path).resolve().is_relative_to(folder), f"{file}: {path}")


class Answer(unittest.TestCase):
    def answer(self, parts, **results):
        needs = {"plan": {"result": "success"}, "merge-queue": {"result": "success"}} | {job: {"result": "success" if parts[part] else "skipped"} for job, part in ci_plan.PARTS.items()}
        for job, result in results.items():
            needs[job.replace("_", "-")] = {"result": result}
        return ci_plan.answer(needs, {part: str(on).lower() for part, on in parts.items()})

    def test_yes_when_every_part_passed_or_was_left_out(self):
        for parts in (ALL, NOT_NATIVE, APP_ONLY, NOTHING):
            self.assertEqual(self.answer(parts), [])

    def test_no_when_a_part_failed_or_never_started(self):
        for result in ("failure", "cancelled", "skipped"):
            self.assertEqual(len(self.answer(ALL, engine_tests=result)), 1, result)
        self.assertEqual(len(self.answer(APP_ONLY, desktop="skipped")), 1)
        # The app's native tests: a no when they failed, and when they were left out though they were wanted.
        for result in ("failure", "cancelled", "skipped"):
            self.assertEqual(len(self.answer(ALL, host_tests=result)), 1, result)
        self.assertEqual(len(self.answer(NOTHING, merge_queue="failure")), 1)

    def test_no_when_the_plan_failed(self):
        needs = {"plan": {"result": "failure"}, "merge-queue": {"result": "success"}} | {job: {"result": "skipped"} for job in ci_plan.PARTS}
        self.assertEqual(len(ci_plan.answer(needs, {})), 1 + len(ci_plan.PARTS))
        self.assertTrue(ci_plan.answer({}, {}))

    def test_the_workflows_last_job_waits_for_every_other(self):
        text = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        jobs = re.findall(r"^  ([\w-]+):$", text[text.index("\njobs:") :], re.M)
        self.assertEqual(sorted(jobs), sorted(["plan", "merge-queue", *ci_plan.PARTS, "passed"]))
        needs = re.search(r"needs: \[(.+)\]", text[text.index("\n  passed:") :])[1].split(", ")
        self.assertEqual(sorted(needs), sorted(["plan", "merge-queue", *ci_plan.PARTS]))


class Shards(unittest.TestCase):
    tests = [("tomada", "a"), ("tomada", "m::b"), ("tomada::x", "a"), ("tomada::x", "c")]

    def test_every_file_is_in_exactly_one_job(self):
        files = ci_shards.test_files()
        self.assertGreater(len(files), 40)
        times = json.loads(ci_shards.TIMES.read_text(encoding="utf-8"))
        for jobs in (1, 2, 4, 99):
            self.assertEqual(sorted(f for _, mine in ci_shards.share(files, times, jobs) for f in mine), files)
        self.assertEqual(ci_shards.share(["a", "b", "c"], {"tomada::c::x": 9}, 2), [(11.0, ["c"]), (4.0, ["a", "b"])])

    def test_what_runs_alone_counts_as_all_that_could_run_beside_it(self):
        self.assertIn("prewarm", ci_shards.alone()[0])
        times = {f"tomada::{file}::x": 40 for file in ("prewarm", "a", "b", "c", "d")}
        self.assertEqual([mine for _, mine in ci_shards.share(["a", "b", "c", "d", "prewarm"], times, 2)], [["prewarm"], ["a", "b", "c", "d"]])

    def test_cargo_finds_the_tests_by_itself(self):
        self.assertNotRegex((ROOT / "Cargo.toml").read_text(encoding="utf-8"), r"\[\[(test|bench)\]\]|autotests|\[workspace\]")

    def test_a_program_no_job_built_is_missed(self):
        good = [(t, True, 0.1) for t in self.tests]
        self.assertEqual(ci_shards.problems(self.tests, good, ["tomada"], ["tomada", "tomada::new"]), ["no job built tomada::new"])

    def test_each_test_must_have_run_once_and_passed(self):
        good = [(t, True, 0.1) for t in self.tests]
        self.assertEqual(ci_shards.problems(self.tests, good), [])
        for bad in (good[1:], good + good[:1], good[1:] + [(self.tests[0], False, 0.1)], good + [(("tomada", "new"), True, 0.1)]):
            self.assertEqual(len(ci_shards.problems(self.tests, bad)), 1)
        self.assertTrue(ci_shards.problems([], []))

    def test_reads_what_nextest_writes(self):
        with tempfile.TemporaryDirectory() as tmp:
            junit, tests = pathlib.Path(tmp, "j.xml"), pathlib.Path(tmp, "l.json")
            junit.write_text('<testsuites><testsuite name="tomada::x"><testcase name="a" time="1.5"/><testcase name="c" time="2"><failure/></testcase></testsuite></testsuites>')
            tests.write_text(json.dumps({"rust-suites": {"tomada::x": {"testcases": {"a": {"ignored": False}, "c": {"ignored": True}}}}}))
            self.assertEqual(list(ci_shards.ran([junit])), [(("tomada::x", "a"), True, 1.5), (("tomada::x", "c"), False, 2.0)])
            self.assertEqual(ci_shards.listed([tests]), [("tomada::x", "a")])


class Again(unittest.TestCase):
    """The second try, with a stand-in for nextest and for vitest."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)

    def junit(self, name, results):
        file = self.folder / f"target/nextest/{name}/junit.xml"
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text('<testsuites>' + "".join(f'<testsuite name="tomada::{p}"><testcase name="{t}" time="1">{"" if good else "<failure/>"}</testcase></testsuite>' for p, t, good in results) + '</testsuites>')
        return file

    def engine(self, first, second=None):
        """The exit code, what was asked for, and what is written on the run."""
        made = self.junit("made", second or [])
        again = [sys.executable, "-c", f"import pathlib,shutil,sys; pathlib.Path('asked').write_text(' '.join(sys.argv[1:])); a=pathlib.Path('target/nextest/again'); a.mkdir(exist_ok=True); shutil.copy({str(made)!r}, a/'junit.xml'); sys.exit({0 if second and all(g for *_, g in second) else 100})"]
        if first is not None:
            self.junit("ci", first)
        done = subprocess.run([sys.executable, str(ROOT / "scripts/ci_again.py"), "engine", "--", *again], cwd=self.folder, stdout=subprocess.PIPE, text=True)
        asked = self.folder / "asked"
        return done.returncode, asked.read_text() if asked.is_file() else None, done.stdout

    def test_what_passes_alone_is_green_and_written_down(self):
        code, asked, said = self.engine([("a", "x", True), ("b", "y::z", False)], [("b", "y::z", True)])
        self.assertEqual(code, 0)
        self.assertEqual(asked, "--profile again -E (binary_id(=tomada::b) & test(=y::z))")
        self.assertIn("::warning title=Passed on its second try::tomada::b y::z", said)
        chance = self.folder / "target/nextest/ci/chance.json"
        self.assertEqual(json.loads(chance.read_text()), ["tomada::b y::z"])
        listed = subprocess.run([sys.executable, str(ROOT / "scripts/ci_again.py"), "list", str(self.folder)], stdout=subprocess.PIPE, text=True).stdout
        self.assertIn("::warning title=Passed on its second try::tomada::b y::z", listed)
        # Where a person decides it is no yes, and still named. With nothing to decide it is one.
        done = subprocess.run([sys.executable, str(ROOT / "scripts/ci_again.py"), "list", str(self.folder), "--decide"], stdout=subprocess.PIPE, text=True)
        self.assertEqual((done.returncode, "::warning title=Passed on its second try::tomada::b y::z" in done.stdout), (1, True))
        # What an earlier attempt named, somebody saw before starting the next. Another test is new to them.
        kept = self.folder / "second.json"
        attempt = lambda: subprocess.run([sys.executable, str(ROOT / "scripts/ci_again.py"), "list", str(self.folder / "target"), "--decide", "--named", str(kept), "--write", str(kept)], stdout=subprocess.DEVNULL, env={**os.environ, "GITHUB_STEP_SUMMARY": str(page)}).returncode
        page = self.folder / "page.md"
        self.assertEqual(attempt(), 1)
        self.assertRegex(page.read_text(), r"second try\n\n- `tomada::b y::z`\n\n.*Re-run failed jobs")
        page.unlink()
        self.assertEqual(attempt(), 0)
        self.assertRegex(page.read_text(), r"- `tomada::b y::z` \(decided in an earlier attempt\)\n$")
        chance.write_text('["tomada::other w"]')
        self.assertEqual((attempt(), attempt()), (1, 0))
        self.assertEqual(json.loads(kept.read_text()), ["tomada::b y::z", "tomada::other w"])
        chance.write_text("[]")
        kept.unlink()
        self.assertEqual((attempt(), kept.exists()), (0, False))

    def test_what_fails_twice_is_red(self):
        code, _, said = self.engine([("b", "y", False), ("c", "z", False)], [("b", "y", True), ("c", "z", False)])
        self.assertEqual(code, 1)
        self.assertIn("::error title=Failed test::tomada::c z", said)
        # Asked for and never run is not passed either.
        self.assertEqual(self.engine([("b", "y", False), ("c", "z", False)], [("b", "y", True)])[0], 1)

    def test_many_at_once_or_no_test_at_all_is_no_chance(self):
        many = [("b", f"t{i}", False) for i in range(6)]
        self.assertEqual(self.engine(many, [(p, t, True) for p, t, _ in many])[:2], (1, None))
        self.assertEqual(self.engine([("a", "x", True)], [("a", "x", True)])[:2], (1, None))
        (self.folder / "target/nextest/ci/junit.xml").unlink()
        self.assertEqual(self.engine(None, [("a", "x", True)])[:2], (1, None))

    def test_the_count_at_the_end_knows_of_the_second_try(self):
        tests = [("tomada::a", "x"), ("tomada::b", "y")]
        first = [(tests[0], True, 1), (tests[1], False, 1)]
        self.assertEqual(ci_shards.problems(tests, first), ["didn't pass: tomada::b::y"])
        self.assertEqual(ci_shards.problems(tests, first, again=[(tests[1], True, 1)]), [])
        self.assertEqual(ci_shards.problems(tests, first, again=[(tests[1], False, 1)]), ["didn't pass: tomada::b::y"])
        # One that only ran the second time was never in the first run.
        self.assertEqual(ci_shards.problems(tests, first[:1], again=[(tests[1], True, 1)]), ["never ran: tomada::b::y"])

    def app(self, first, second, code=0, outside=0):
        report = lambda files: json.dumps({"testResults": [{"name": str(self.folder / f), "status": "failed" if not all(ok for _, ok in cases) or not cases else "passed", "assertionResults": [{"fullName": n, "status": "passed" if ok else "failed"} for n, ok in cases]} for f, cases in files.items()]})
        (self.folder / "first.json").write_text(report(first))
        (self.folder / "made.json").write_text(report(second))
        (self.folder / "errors.json").write_text(str(outside)) if outside is not None else (self.folder / "errors.json").unlink()
        (self.folder / "asked").unlink(missing_ok=True)
        again = [sys.executable, "-c", f"import pathlib,shutil,sys; pathlib.Path('asked').write_text(' '.join(a for a in sys.argv[1:] if not a.startswith('-'))); shutil.copy('made.json','again.json'); sys.exit({code})"]
        ours = [sys.executable, str(ROOT / "scripts/ci_again.py")]
        done = subprocess.run([*ours, "app", "--results", "first.json", "--again", "again.json", "--outside", "errors.json", "--", *again], cwd=self.folder, stdout=subprocess.PIPE, text=True)
        counted = subprocess.run([*ours, "counted", "--results", "first.json", "--again", "again.json", "--least", "2"], cwd=self.folder, stdout=subprocess.PIPE, text=True)
        asked = self.folder / "asked"
        return done.returncode, asked.read_text() if asked.is_file() else None, counted.returncode

    def test_the_apps_files_are_tried_again_whole(self):
        first = {"a.test.ts": [("one", True)], "b.test.ts": [("two", False), ("three", True)]}
        self.assertEqual(self.app(first, {"b.test.ts": [("two", True), ("three", True)]}), (0, "b.test.ts", 0))
        self.assertEqual(self.app(first, {"b.test.ts": [("two", False), ("three", True)]}, 1), (1, "b.test.ts", 1))
        # What passed before fails now, or an error outside of any test: not green.
        self.assertEqual(self.app(first, {"b.test.ts": [("two", True), ("three", False)]}, 1)[0], 1)
        self.assertEqual(self.app(first, {"b.test.ts": [("two", True), ("three", True)]}, 1)[0], 1)
        # A file that broke before its first test counts with the tests it has then.
        self.assertEqual(self.app({"c.test.ts": []}, {"c.test.ts": [("four", True), ("five", True)]}), (0, "c.test.ts", 0))
        self.assertEqual(self.app({"c.test.ts": []}, {"c.test.ts": []}, 1), (1, "c.test.ts", 1))
        # An error outside any test in the first run, or nobody counted: no second try.
        good = {"b.test.ts": [("two", True), ("three", True)]}
        self.assertEqual(self.app(first, good, outside=1)[:2], (1, None))
        self.assertEqual(self.app(first, good, outside=None)[:2], (1, None))

    def test_the_list_counts_runs(self):
        import ci_chance
        kept = lambda i, tests, repo=1, expired=False: {"id": i, "created_at": f"2026-12-{i:02}", "expired": expired, "tests": tests, "workflow_run": {"id": i, "repository_id": 1, "head_repository_id": repo}}
        listed = ci_chance.found([kept(1, ["a", "b"]), kept(2, ["a"]), kept(3, ["c"], repo=2), kept(4, ["d"], expired=True)], lambda k: k["tests"])
        self.assertEqual([k["id"] for k in listed[0][1]], [2, 1])
        self.assertEqual([(t, len(w)) for t, w in listed], [("a", 2), ("b", 1)])


if __name__ == "__main__":
    unittest.main()
