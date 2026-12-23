"""Checks mac_release.py: which Mac run it takes, and that whatever is wrong leaves the Windows release as it was.

    python3 -m unittest scripts/test_mac_release.py
"""
import contextlib, hashlib, io, os, pathlib, sys, tempfile, unittest, zipfile
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import draft_release, mac_release

TAG, COMMIT, DMG, EXE = "v0.6.0", "c" * 40, "Tomada_0.6.0_aarch64.dmg", "Tomada_0.6.0_x64-setup.exe"
sha = lambda data: hashlib.sha256(data).hexdigest()


def run(id=1, conclusion="success", **more):
    own = {"full_name": "o/r"}
    return {"id": id, "head_sha": COMMIT, "event": "push", "path": mac_release.WORKFLOW, "head_branch": "release/v0.6.0", "conclusion": conclusion,
            "repository": own, "head_repository": own, "html_url": f"https://x/{id}", **more}


def api(runs, jobs=None, artifacts=None):
    """GitHub with these runs. `jobs`: how build and try went, by run."""
    def ask(path):
        if "/workflows/mac-app.yml/runs" in path:
            return {"workflow_runs": runs}
        id = int(path.split("/runs/")[1].split("/")[0])
        if "/jobs" in path:
            build, tried = (jobs or {}).get(id, ("success", "success"))
            return {"jobs": [{"name": n, "conclusion": c, "status": "queued"} for n, c in (("build", build), ("try", tried)) if c != "none"]}
        good = [{"id": id * 10 + n, "name": "tomada-mac", "expired": False, "digest": f"sha256:{n}", "workflow_run": {"head_sha": COMMIT}} for n in (1, 2)]
        return {"artifacts": good if artifacts is None else artifacts}
    return ask


class Find(unittest.TestCase):
    def why(self, *args, **more):
        with self.assertRaises(mac_release.NoMac) as e:
            mac_release.find("o/r", COMMIT, api(*args, **more))
        return str(e.exception)

    def test_takes_the_newest_green_run_and_its_last_file(self):
        got, artifact = mac_release.find("o/r", COMMIT, api([run(1), run(3), run(2)]))
        self.assertEqual((got["id"], artifact["id"]), (3, 32))
        # A newer run that isn't green doesn't hide an older one that is.
        self.assertEqual(mac_release.find("o/r", COMMIT, api([run(1), run(2, "failure")], {2: ("success", "failure")}))[0]["id"], 1)

    def test_says_what_is_missing(self):
        self.assertIn("no release branch", self.why([]))
        self.assertIn("try: cancelled", self.why([run(1, "cancelled")], {1: ("success", "cancelled")}))
        self.assertIn("try: queued", self.why([run(1, None)], {1: ("success", None)}))
        self.assertIn("build: failure, try: never started", self.why([run(1, "failure")], {1: ("failure", "none")}))
        # A run called green in which nothing was tried.
        self.assertIn("try: skipped", self.why([run(1)], {1: ("success", "skipped")}))
        self.assertIn("no file to take", self.why([run(1)], artifacts=[]))

    def test_takes_no_run_from_elsewhere(self):
        for wrong in ({"head_branch": "feat/mac"}, {"head_sha": "d" * 40}, {"event": "workflow_dispatch"}, {"head_repository": {"full_name": "someone/r"}}, {"path": ".github/workflows/other.yml"}):
            self.assertIn("no release branch", self.why([run(1, **wrong)]), wrong)


class Files(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = pathlib.Path(tmp.name)
        self.out, self.mac = self.root / "out", self.root / "mac"
        self.out.mkdir(), self.mac.mkdir()
        (self.out / EXE).write_bytes(b"windows")
        (self.out / "SHA256SUMS.txt").write_bytes(f"{sha(b'windows')}  {EXE}\n".encode())

    def zip(self, **files):
        with zipfile.ZipFile(self.root / "a.zip", "w") as z:
            for name, data in files.items():
                z.writestr(name.replace("_dmg", ".dmg"), data)
        return self.root / "a.zip"

    def add(self, digest):
        argv = ["mac_release.py", "add", "--tag", TAG, "--dir", str(self.out), "--mac", str(self.mac), "--sha256", digest]
        with mock.patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO()) as said:
            mac_release.main()
        return said.getvalue()

    def test_unpacks_only_this_versions_file_as_it_was_uploaded(self):
        good = self.zip(**{DMG: b"mac"})
        self.assertEqual(mac_release.unpack(good, f"sha256:{mac_release.digest(good)}", TAG, self.root / "new").read_bytes(), b"mac")
        with self.assertRaisesRegex(mac_release.NoMac, "isn't what GitHub has"):
            mac_release.unpack(good, "sha256:0", TAG, self.root / "new")
        for files in ({"Tomada_0.5.0_aarch64.dmg": b"old"}, {DMG: b"mac", "more.txt": b"x"}, {}):
            other = self.zip(**files)
            with self.assertRaisesRegex(mac_release.NoMac, "holds"):
                mac_release.unpack(other, f"sha256:{mac_release.digest(other)}", TAG, self.root / "new")

    def test_both_files_make_a_release_also_when_added_twice(self):
        (self.mac / DMG).write_bytes(b"mac")
        for _ in range(2):
            self.assertIn("goes out too", self.add(sha(b"mac")))
        self.assertEqual((self.out / "SHA256SUMS.txt").read_text(), f"{sha(b'windows')}  {EXE}\n{sha(b'mac')}  {DMG}\n")
        self.assertEqual([pathlib.Path(p).name for p in draft_release.files(TAG, self.out)], [EXE, "SHA256SUMS.txt", DMG])

    def test_a_wrong_or_missing_file_leaves_windows_as_it_was(self):
        self.assertIn("::warning title=The release has no file for the Mac::", self.add(sha(b"mac")))
        (self.mac / DMG).write_bytes(b"other")
        self.assertIn("isn't the file that was found", self.add(sha(b"mac")))
        self.assertEqual([pathlib.Path(p).name for p in draft_release.files(TAG, self.out)], [EXE, "SHA256SUMS.txt"])

    def test_looking_for_it_never_fails_the_release(self):
        env = {"GITHUB_REPOSITORY": "o/r"}
        def broken(*_):
            sys.exit("error: gh api failed")
        for ask in (broken, api([]), lambda _: {}):
            with mock.patch.object(mac_release, "ask", ask), mock.patch.dict(os.environ, env), mock.patch.object(sys, "argv", ["x", "find", "--tag", TAG, "--dir", str(self.mac)]), contextlib.redirect_stdout(io.StringIO()) as said:
                mac_release.main()
            self.assertIn("Windows goes out alone", said.getvalue())


if __name__ == "__main__":
    unittest.main()
