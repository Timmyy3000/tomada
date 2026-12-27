"""Checks installer_plan.py: when a tag takes the installer built before, and all that keeps it from doing so.

    python3 -m unittest scripts/test_installer_plan.py
"""
import contextlib, copy, hashlib, io, json, os, pathlib, re, subprocess, sys, tempfile, unittest, zipfile
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import draft_release, installer_plan

REPO, COMMIT, TAG = "o/r", "a" * 40, "v1.2.3"
EXE = "Tomada_1.2.3_x64-setup.exe"
RUN = {
    "id": 7, "head_sha": COMMIT, "event": "push", "conclusion": "success", "path": ".github/workflows/installer.yml", "head_branch": "release/v1.2.3",
    "repository": {"full_name": REPO}, "head_repository": {"full_name": REPO}, "html_url": "https://example.com/7",
}


def packed(files):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        for name, content in files.items():
            z.writestr(name, content)
    return data.getvalue()


GOOD = {EXE: b"installer", "SHA256SUMS.txt": f"{hashlib.sha256(b'installer').hexdigest()}  {EXE}\n"}


class Take(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)

    def take(self, runs=(RUN,), files=GOOD, **artifact):
        """Whether the installer is taken, with these runs on GitHub and this artifact in each."""
        data = packed(files)
        entry = {"id": 9, "name": "tomada-windows-installer", "expired": False, "digest": "sha256:" + hashlib.sha256(data).hexdigest(), "workflow_run": {"head_sha": COMMIT}} | artifact
        self.asked = []

        def gh(_, path):
            self.asked.append(path)
            return json.dumps({"artifacts": [entry]} if path.endswith("/artifacts?per_page=100") else {"workflow_runs": list(runs)})

        def download(command, check, stdout):
            self.assertEqual(command, ["gh", "api", "repos/o/r/actions/artifacts/9/zip"])
            stdout.write(data)

        self.dir = self.root / str(len(list(self.root.iterdir())))
        with mock.patch.object(draft_release, "gh", gh), mock.patch.object(installer_plan.subprocess, "run", download), mock.patch.dict(os.environ, RUNNER_TEMP=str(self.root)), contextlib.redirect_stdout(io.StringIO()) as out:
            taken = installer_plan.take(REPO, COMMIT, TAG, self.dir)
        self.out = out.getvalue()
        return taken

    def test_takes_the_release_branchs_installer_of_the_same_commit(self):
        self.assertTrue(self.take())
        self.assertEqual((self.dir / EXE).read_bytes(), b"installer")
        self.assertIn("https://example.com/7", self.out)

    def test_the_newest_of_two_tries_is_taken(self):
        entry = lambda id: {"id": id, "name": "tomada-windows-installer", "expired": False, "digest": "sha256:" + "0" * 64, "workflow_run": {"head_sha": COMMIT}}
        api = lambda path: {"artifacts": [entry(9), entry(11), entry(10)]} if "/artifacts?" in path else {"workflow_runs": [RUN]}
        self.assertEqual(installer_plan.ready(REPO, COMMIT, api)[1]["id"], 11)

    def test_says_which_file_it_is(self):
        self.take()
        self.assertRegex(installer_plan.say(self.dir, "https://example.com/7"), f"{EXE}.* is taken from https://example.com/7(.|\n)*SHA-256 `[0-9a-f]{{64}}`")
        self.assertIn("built here. It is not the file you tried", installer_plan.say(self.dir, ""))

    def test_nothing_else_supplies_it(self):
        for change in (
            {"head_sha": "b" * 40}, {"event": "pull_request"}, {"event": "workflow_dispatch"}, {"conclusion": "failure"}, {"conclusion": None},
            {"head_branch": "feat/release/x"}, {"head_branch": "main"}, {"head_branch": None}, {"path": ".github/workflows/other.yml"},
            {"head_repository": {"full_name": "fork/r"}}, {"repository": {"full_name": "fork/r"}},
        ):
            self.assertFalse(self.take(runs=[copy.deepcopy(RUN) | change]), change)
            self.assertEqual(len(self.asked), 1, "it must not even look at that run's artifacts")
            self.assertFalse(self.dir.exists())
        self.assertFalse(self.take(runs=[]))
        self.assertIn("::warning", self.out)

    def test_builds_when_the_artifact_is_not_what_it_should_be(self):
        for change in ({"expired": True}, {"name": "other"}, {"digest": "sha256:" + "0" * 64}, {"digest": None}, {"workflow_run": {"head_sha": "b" * 40}}):
            self.assertFalse(self.take(**change), change)
        other = "Tomada_1.2.4_x64-setup.exe"
        for files in (
            {}, {EXE: b"installer"}, GOOD | {"extra.txt": b""}, GOOD | {EXE: b"changed"}, GOOD | {"../" + EXE: b"installer"},
            {other: b"installer", "SHA256SUMS.txt": f"{hashlib.sha256(b'installer').hexdigest()}  {other}\n"},
        ):
            self.assertFalse(self.take(files=files), list(files))
            self.assertIn("built again", self.out)

    def test_builds_when_github_does_not_answer(self):
        with mock.patch.object(draft_release, "gh", side_effect=SystemExit("error: gh failed")), contextlib.redirect_stdout(io.StringIO()):
            self.assertFalse(installer_plan.take(REPO, COMMIT, TAG, self.root / "out"))


class Tests(unittest.TestCase):
    """A tag's draft waits for the tests of its commit."""

    def said(self, *runs, job="success"):
        def api(path):
            return {"jobs": [{"name": "CI passed", "conclusion": job}]} if "/jobs?" in path else {"workflow_runs": list(runs)}

        with contextlib.redirect_stdout(io.StringIO()):
            return installer_plan.tests(REPO, COMMIT, api)

    good = RUN | {"path": ".github/workflows/ci.yml", "status": "completed"}

    def test_passed_on_main_or_a_release_branch(self):
        for branch in ("main", "release/v1.2.3"):
            self.assertEqual(self.said(self.good | {"head_branch": branch}), "passed")

    def test_nothing_else_counts(self):
        for change in (
            {"head_branch": "feat/x"}, {"head_branch": "ci/main"}, {"head_branch": None}, {"event": "pull_request"}, {"event": "workflow_dispatch"},
            {"head_sha": "b" * 40}, {"path": ".github/workflows/installer.yml"}, {"head_repository": {"full_name": "fork/r"}},
        ):
            self.assertIn("never ran", self.said(self.good | change), change)
        self.assertIn("didn't pass", self.said(self.good | {"conclusion": "failure"}))
        self.assertIn("didn't pass", self.said(self.good, job="failure"))
        self.assertIn("never ran", self.said())

    def test_waits_while_they_run_and_then_refuses_a_red_one(self):
        running = self.good | {"status": "in_progress", "conclusion": None}
        self.assertEqual(self.said(running), "running")
        answers = iter([running, running, self.good | {"conclusion": "failure"}])
        with mock.patch.object(installer_plan.time, "sleep") as slept, contextlib.redirect_stdout(io.StringIO()), self.assertRaisesRegex(SystemExit, "didn't pass"):
            installer_plan.wait_for_tests(REPO, COMMIT, lambda _: {"workflow_runs": [next(answers)]})
        self.assertEqual(slept.call_count, 2)
        with mock.patch.object(installer_plan.time, "sleep"), contextlib.redirect_stdout(io.StringIO()), self.assertRaisesRegex(SystemExit, "within 1 minutes"):
            installer_plan.wait_for_tests(REPO, COMMIT, lambda _: {"workflow_runs": [running]}, minutes=1)


class Plan(unittest.TestCase):
    def test_releases_main_and_runs_by_hand_always_build(self):
        for event, ref in (("push", "refs/heads/main"), ("push", "refs/heads/next"), ("push", "refs/heads/release/v1"), ("push", "refs/tags/v1.2.3"), ("workflow_dispatch", "refs/heads/feat/x")):
            self.assertTrue(installer_plan.must_build(event, ref, list), ref)

    def test_a_feature_branch_builds_when_what_goes_in_changed(self):
        for file, builds in (("desktop/src-tauri/src/lib.rs", True), ("desktop/engine-pin.json", True), ("docs/releases/v1.md", True), ("desktop/agent-host/codex.ts", True), ("desktop/scripts/build-agent.mjs", True), ("desktop/bun.lock", True), ("desktop/src-tauri/tauri.release.conf.json", True), (".github/workflows/installer.yml", True), ("desktop/agent-host/__tests__/codex.test.ts", False), ("src/store.rs", False), ("desktop/src/app/App.tsx", False), ("docs/audio.md", False)):
            self.assertEqual(installer_plan.must_build("push", "refs/heads/feat/x", lambda: ["README.md", file]), builds, file)

    def test_compares_with_the_last_installer_not_the_last_push(self):
        artifact = lambda id, sha, branch="feat/x", repo=1: {"workflow_run": {"id": id, "head_sha": sha, "head_branch": branch, "head_repository_id": repo, "repository_id": 1}}
        runs = {5: "failure", 4: "success", 3: "success", 2: "success"}
        found = [artifact(5, "red"), artifact(4, "fork", repo=2), artifact(3, "other", "feat/y"), artifact(2, "good")]
        api = lambda path: {"artifacts": found} if "/artifacts?" in path else {"conclusion": runs[int(path.rsplit("/", 1)[1])], "path": installer_plan.WORKFLOW}
        self.assertEqual(list(installer_plan.built(REPO, "feat/x", api)), ["good"])
        with contextlib.redirect_stdout(io.StringIO()):
            # A commit that isn't here any more, and no answer from GitHub: build.
            self.assertEqual(installer_plan.changed(REPO, "feat/x", api), [installer_plan.WORKFLOW])
            self.assertEqual(installer_plan.changed(REPO, "feat/x", mock.Mock(side_effect=SystemExit("no"))), [installer_plan.WORKFLOW])

    def test_what_is_in_next_already_is_not_the_branchs_own(self):
        with tempfile.TemporaryDirectory() as tmp:
            git = lambda *a: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=1+t@users.noreply.github.com", *a], cwd=tmp, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True).stdout.strip()

            def commit(file, text="x"):
                path = pathlib.Path(tmp, file)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
                git("add", "-A"), git("commit", "-qm", file)
                return git("rev-parse", "HEAD")

            def own(*last):
                ours = [{"workflow_run": {"id": 1, "head_sha": sha, "head_branch": "feat/x", "head_repository_id": 1, "repository_id": 1}} for sha in last]
                api = lambda path: {"artifacts": ours} if "/artifacts?" in path else {"conclusion": "success", "path": installer_plan.WORKFLOW}
                with contextlib.redirect_stdout(io.StringIO()):
                    return installer_plan.changed(REPO, "feat/x", api)

            git("init", "-q"), git("update-ref", "refs/remotes/origin/main", commit("README.md"))
            git("update-ref", "refs/remotes/origin/next", commit("desktop/src-tauri/next.rs"))
            before, here = git("rev-parse", "HEAD"), os.getcwd()
            self.addCleanup(os.chdir, here)
            os.chdir(tmp)
            commit("desktop/src/page.tsx")
            self.assertEqual(own(), ["desktop/src/page.tsx"])
            built = commit("desktop/src-tauri/own.rs")
            self.assertEqual(own(), ["desktop/src-tauri/own.rs", "desktop/src/page.tsx"])
            # Since its last installer nothing of its own went in, though `next` brought something along.
            git("checkout", "-q", "--detach", before)
            git("update-ref", "refs/remotes/origin/next", commit("desktop/src-tauri/later.rs"))
            git("checkout", "-q", "--detach", built), git("merge", "-q", "--no-edit", "origin/next")
            commit("docs/x.md")
            self.assertEqual(own(built), ["docs/x.md"])
            # Without `next` it is compared with main, and without either it builds.
            git("update-ref", "-d", "refs/remotes/origin/next")
            self.assertIn("desktop/src-tauri/next.rs", own())
            git("update-ref", "-d", "refs/remotes/origin/main")
            self.assertEqual(own(), [installer_plan.WORKFLOW])

    def test_a_tag_goes_by_the_native_tests_too(self):
        """They are in ci.yml, and "CI passed" is what `--tests` asks for."""
        read = lambda name: (pathlib.Path(__file__).resolve().parent.parent / ".github/workflows" / name).read_text(encoding="utf-8")
        self.assertNotIn("host-tests", read("installer.yml"))
        self.assertRegex(read("ci.yml"), r"name: CI passed\n    needs: \[[^\]]*\bhost-tests\b")
        check = read("installer.yml").split("\n  release-check:")[1].split("\n  sign:")[0]
        self.assertRegex(check, r"if: startsWith\(github\.ref, 'refs/tags/v'\)\n        env:\n          GH_TOKEN: .*\n        run: python3 scripts/installer_plan\.py --tests")

    def test_one_version_everywhere_and_a_tag_that_matches_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            (root / "desktop/src-tauri").mkdir(parents=True)
            (root / "docs/releases").mkdir(parents=True)

            def app(conf="1.2.3", package="1.2.3", crate="1.2.3"):
                (root / "desktop/src-tauri/tauri.conf.json").write_text(json.dumps({"version": conf}))
                (root / "desktop/package.json").write_text(json.dumps({"version": package}))
                (root / "desktop/src-tauri/Cargo.toml").write_text(f'[package]\nname = "x"\nversion = "{crate}"\n[dependencies]\nserde = {{ version = "1" }}\n')

            app()
            self.assertEqual(installer_plan.version("refs/heads/feat/x", root), "1.2.3")
            with self.assertRaisesRegex(SystemExit, "release's text"):
                installer_plan.version("refs/tags/v1.2.3", root)
            (root / "docs/releases/v1.2.3.md").write_text("Notes.")
            self.assertEqual(installer_plan.version("refs/tags/v1.2.3", root), "1.2.3")
            with self.assertRaisesRegex(SystemExit, "doesn't match"):
                installer_plan.version("refs/tags/v1.2.4", root)
            for other in ({"conf": "1.2.4"}, {"package": "1.2.4"}, {"crate": "1.2.4"}):
                app(**other)
                with self.assertRaisesRegex(SystemExit, "versions differ"):
                    installer_plan.version("refs/heads/feat/x", root)

    def test_only_the_release_job_may_write(self):
        text = (pathlib.Path(__file__).resolve().parent.parent / installer_plan.WORKFLOW).read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"^ +[\w-]+: write.*$", text, re.M), ["      contents: write"])
        self.assertGreater(text.index("contents: write"), text.index("\n  release:"))
        self.assertNotIn("pull_request", text)


if __name__ == "__main__":
    unittest.main()
