"""Checks update_manifest.py: what an installed Tomada is told, and when it refuses.

    python3 -m unittest scripts/test_update_manifest.py
"""
import base64, hashlib, pathlib, sys, tempfile, unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import update_manifest


class UpdateManifest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = pathlib.Path(tmp.name)
        self.exe = self.dir / "Tomada_0.6.0_x64-setup.exe"
        self.exe.write_bytes(b"installer")

    def sign(self, comment="timestamp:1700000000\tfile:x.exe\tversion:0.6.0"):
        """As `tauri signer sign` writes it."""
        text = f"untrusted comment: signature from tauri secret key\nRUQ=\ntrusted comment: {comment}\nabc=\n"
        pathlib.Path(f"{self.exe}.sig").write_text(base64.b64encode(text.encode()).decode(), encoding="ascii")

    def refusal(self, version="0.6.0"):
        with self.assertRaises(SystemExit) as e:
            update_manifest.manifest(version, self.dir)
        return str(e.exception)

    def test_names_the_file_of_its_own_release(self):
        self.sign()
        made = update_manifest.manifest("0.6.0", self.dir)
        self.assertEqual(made["version"], "0.6.0")
        self.assertEqual(made["sha256"], hashlib.sha256(b"installer").hexdigest())
        self.assertEqual(made["platforms"]["windows-x86_64"]["url"], "https://github.com/Timmyy3000/tomada/releases/download/v0.6.0/Tomada_0.6.0_x64-setup.exe")

    def test_refuses_what_does_not_belong_together(self):
        self.assertIn("no Tomada_0.6.0_x64-setup.exe.sig", self.refusal())
        self.sign("timestamp:1700000000\tfile:x.exe\tversion:0.5.0")
        self.assertIn("signed for version 0.5.0, not 0.6.0", self.refusal())
        self.sign("timestamp:1700000000\tfile:x.exe")
        self.assertIn("signed for version None", self.refusal())
        pathlib.Path(f"{self.exe}.sig").write_text("not base64!", encoding="ascii")
        self.assertIn("isn't one of tauri signer", self.refusal())
        self.assertIn("is not a version", self.refusal("../0.6.0"))


if __name__ == "__main__":
    unittest.main()
