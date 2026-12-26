"""Checks what CI decides for itself: ci_plan.py and ci_shards.py.

    python3 -m unittest scripts/test_ci.py
"""
import json, pathlib, re, subprocess, sys, tempfile, unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
import ci_plan, ci_shards

ENGINE, APP, WORDS = "src/render.rs", "desktop/src/app/App.tsx", "docs/audio.md"
NOTHING, APP_ONLY, ALL = ({"engine": e, "desktop": d} for e, d in ((False, False), (False, True), (True, True)))


class Plan(unittest.TestCase):
    def plan(self, ref, changed, event="push", passed=("base",)):
        """`changed`: the files that differ from each earlier commit, newest first."""
        return ci_plan.plan(event, ref, set(passed), list(changed), lambda c: changed[c])[0]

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
        self.assertEqual(self.plan("refs/heads/ui2/x", {"base": [APP]}), ALL)
        self.assertEqual(self.plan("refs/pull/1/merge", {"base": [APP]}, event="pull_request"), ALL)

    def test_anything_else_runs_everything(self):
        for file in (ENGINE, "Cargo.lock", ".github/workflows/ci.yml", "src/notes.md", "tests/a.md", "fixtures/x.md", "scripts/ci_plan.py", ".config/nextest.toml"):
            self.assertEqual(self.plan("refs/heads/feat/x", {"base": [WORDS, file]}), ALL, file)

    def test_what_a_red_or_cancelled_run_left_untested_still_runs(self):
        changed = {"red": [WORDS], "base": [WORDS, ENGINE]}
        self.assertEqual(self.plan("refs/heads/feat/x", changed), ALL)
        self.assertEqual(self.plan("refs/heads/feat/x", changed, passed=()), ALL)
        self.assertEqual(self.plan("refs/heads/feat/x", changed, passed=("red", "base")), NOTHING)

    def test_no_code_reads_the_words(self):
        code = [f for f in subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout.split("\n") if re.search(r"\.(rs|tsx?|mjs|json|toml)$", f)]
        self.assertGreater(len(code), 200)
        reads = re.compile(r"""(include_(str|bytes)!|read_to_string|fs::read|readFile\w*|import)\b[^;\n]*(\bdocs/|\.md["'?])""")
        self.assertEqual([f for f in code if reads.search((ROOT / f).read_text(encoding="utf-8"))], [])


class Actions(unittest.TestCase):
    def test_every_action_is_pinned_to_a_commit(self):
        """A tag or a branch of somebody else's repository can be moved to other code; a commit can't."""
        files = [*(ROOT / ".github").rglob("*.yml"), *(ROOT / ".github").rglob("*.yaml")]
        used = [u for f in files for u in re.findall(r"^[\s-]*uses:\s*(.+?)\s*$", f.read_text(encoding="utf-8"), re.M)]
        self.assertGreater(len(used), 20)
        self.assertEqual([u for u in used if not re.fullmatch(r"\./.+|[\w.-]+/[\w./-]+@[0-9a-f]{40} # \S.*", u)], [])


class Answer(unittest.TestCase):
    def answer(self, parts, **results):
        needs = {"plan": {"result": "success"}} | {job: {"result": "success" if parts[part] else "skipped"} for job, part in ci_plan.PARTS.items()}
        for job, result in results.items():
            needs[job.replace("_", "-")] = {"result": result}
        return ci_plan.answer(needs, {part: str(on).lower() for part, on in parts.items()})

    def test_yes_when_every_part_passed_or_was_left_out(self):
        for parts in (ALL, APP_ONLY, NOTHING):
            self.assertEqual(self.answer(parts), [])

    def test_no_when_a_part_failed_or_never_started(self):
        for result in ("failure", "cancelled", "skipped"):
            self.assertEqual(len(self.answer(ALL, engine_tests=result)), 1, result)
        self.assertEqual(len(self.answer(APP_ONLY, desktop="skipped")), 1)

    def test_no_when_the_plan_failed(self):
        needs = {"plan": {"result": "failure"}} | {job: {"result": "skipped"} for job in ci_plan.PARTS}
        self.assertEqual(len(ci_plan.answer(needs, {})), 1 + len(ci_plan.PARTS))
        self.assertTrue(ci_plan.answer({}, {}))

    def test_the_workflows_last_job_waits_for_every_other(self):
        text = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        jobs = re.findall(r"^  ([\w-]+):$", text[text.index("\njobs:") :], re.M)
        self.assertEqual(sorted(jobs), sorted(["plan", *ci_plan.PARTS, "passed"]))
        needs = re.search(r"needs: \[(.+)\]", text[text.index("\n  passed:") :])[1].split(", ")
        self.assertEqual(sorted(needs), sorted(["plan", *ci_plan.PARTS]))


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


if __name__ == "__main__":
    unittest.main()
