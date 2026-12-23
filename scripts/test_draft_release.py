"""Checks draft_release.py against a stand-in for `gh`: what it would tell GitHub, and when it refuses.

    python3 -m unittest scripts/test_draft_release.py
"""
import contextlib, hashlib, io, json, os, pathlib, sys, tempfile, unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import draft_release

TAG = "v0.1.0-alpha.1"
EXE = "Tomada_0.1.0-alpha.1_x64-setup.exe"


class DraftRelease(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        self.dir, self.notes = root / "out", root / "notes.md"
        self.dir.mkdir()
        self.notes.write_text("Notes.", encoding="utf-8")
        self.put(EXE, b"installer")
        self.sums(hashlib.sha256(b"installer").hexdigest())

    def put(self, name, data):
        (self.dir / name).write_bytes(data)

    def sums(self, digest, name=EXE):
        self.put("SHA256SUMS.txt", f"{digest}  {name}\n".encode())

    def run_with(self, *existing, tag=TAG, dry=False):
        """The commands sent to gh with these releases on GitHub, over two pages, or the refusal."""
        sent = []

        def gh(*args):
            if args[0] == "api":
                return json.dumps([[{"tag_name": "v0.0.9", "draft": False}], [{"tag_name": TAG, "draft": d} for d in existing]])
            sent.append(args)
            return ""

        argv = ["draft_release.py", "--tag", tag, "--dir", str(self.dir), "--notes", str(self.notes)] + ["--dry-run"] * dry
        with mock.patch.object(draft_release, "gh", gh), mock.patch.object(sys, "argv", argv), mock.patch.dict(os.environ, GITHUB_REPOSITORY="o/r"), contextlib.redirect_stdout(io.StringIO()) as out:
            try:
                draft_release.main()
            except SystemExit as e:
                self.assertEqual(sent, [], "a refusal must change nothing")
                return str(e)
        self.out = out.getvalue()
        return sent

    def test_no_release_yet_makes_one_draft_prerelease(self):
        [command] = self.run_with()
        self.assertEqual(command[:3], ("release", "create", TAG))
        for flag in ("--draft", "--prerelease", "--verify-tag"):
            self.assertIn(flag, command)
        self.assertEqual([pathlib.Path(p).name for p in command[3:5]], [EXE, "SHA256SUMS.txt"])

    def test_takes_along_what_installed_apps_read_if_it_is_for_this_file(self):
        says = {"version": TAG[1:], "sha256": hashlib.sha256(b"installer").hexdigest(), "platforms": {"windows-x86_64": {"url": f"https://x/releases/download/{TAG}/{EXE}", "signature": "s"}}}
        self.put("latest.json", json.dumps(says).encode())
        [command] = self.run_with()
        self.assertEqual([pathlib.Path(p).name for p in command[3:6]], [EXE, "SHA256SUMS.txt", "latest.json"])
        for wrong in ({**says, "version": "0.0.1"}, {**says, "sha256": "0"}, {"version": TAG[1:]}, []):
            self.put("latest.json", json.dumps(wrong).encode())
            self.assertIn("latest.json is not for", self.run_with())

    def test_takes_along_the_macs_file_only_with_its_own_line(self):
        dmg, good = EXE.replace("x64-setup.exe", "aarch64.dmg"), hashlib.sha256(b"installer").hexdigest()
        self.put(dmg, b"mac")
        self.assertIn("does not name exactly", self.run_with())
        line = f"{hashlib.sha256(b'mac').hexdigest()}  {dmg}\n"
        self.put("SHA256SUMS.txt", f"{good}  {EXE}\n{line}".encode())
        [command] = self.run_with()
        self.assertEqual([pathlib.Path(p).name for p in command[3:6]], [EXE, "SHA256SUMS.txt", dmg])
        (self.dir / dmg).unlink()
        self.assertIn("does not name exactly", self.run_with())

    def test_a_rerun_replaces_the_drafts_files_and_makes_no_second_release(self):
        [command] = self.run_with(True)
        self.assertEqual(command[:3], ("release", "upload", TAG))
        self.assertIn("--clobber", command)

    def test_a_published_release_is_never_touched(self):
        self.assertIn("already published", self.run_with(False))

    def test_two_releases_for_the_tag_are_refused(self):
        self.assertIn("2 releases", self.run_with(True, False))

    def test_nothing_it_sends_publishes(self):
        for existing in ((), (True,)):
            for command in self.run_with(*existing):
                self.assertNotIn("--draft=false", command)
                self.assertNotEqual(command[1], "edit")

    def test_a_dry_run_sends_nothing_and_still_refuses(self):
        self.assertEqual(self.run_with(dry=True), [])
        self.assertIn("gh release create", self.out)
        self.assertIn("already published", self.run_with(False, dry=True))

    def test_files_must_be_exactly_the_installer_and_its_hash(self):
        self.sums("0" * 64)
        self.assertIn("does not match", self.run_with())
        self.sums(hashlib.sha256(b"installer").hexdigest(), "other.exe")
        self.assertIn("does not match", self.run_with())
        self.put("Tomada_0.0.0_x64-setup.exe", b"old")
        self.assertIn("expected " + EXE, self.run_with())

    def test_the_tag_names_the_installers_version(self):
        self.assertIn("expected Tomada_0.1.0-alpha.2_x64-setup.exe", self.run_with(tag="v0.1.0-alpha.2"))
        self.assertIn("not a version tag", self.run_with(tag="v1; rm -rf"))

    def test_needs_notes(self):
        self.notes.unlink()
        self.assertIn("no release notes", self.run_with())


if __name__ == "__main__":
    unittest.main()
