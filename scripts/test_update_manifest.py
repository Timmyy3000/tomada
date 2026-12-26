"""Checks update_manifest.py: what an installed Tomada is told, and when it refuses.

    python3 -m unittest scripts/test_update_manifest.py
"""
import base64, hashlib, json, pathlib, sys, tempfile, unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import update_manifest


class UpdateManifest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = pathlib.Path(tmp.name)
        self.exe = self.dir / "Tomada_0.6.0_x64-setup.exe"
        self.exe.write_bytes(b"installer")
        self.pub = base64.b64encode(f"untrusted comment: minisign public key: 0707070707070707\n{self.key()}\n".encode()).decode()

    def key(self, number=7, kind=b"Ed", rest=32):
        """The second line of a key or a signature: its kind, its number and the rest."""
        return base64.b64encode(kind + bytes([number] * 8) + bytes(rest)).decode()

    def sign(self, comment="timestamp:1700000000\tfile:x.exe\tversion:0.6.0", number=7):
        """As `tauri signer sign` writes it."""
        text = f"untrusted comment: signature from tauri secret key\n{self.key(number, b'ED', 64)}\ntrusted comment: {comment}\nabc=\n"
        pathlib.Path(f"{self.exe}.sig").write_text(base64.b64encode(text.encode()).decode(), encoding="ascii")

    def refusal(self, version="0.6.0"):
        with self.assertRaises(SystemExit) as e:
            update_manifest.manifest(version, self.dir, self.pub)
        return str(e.exception)

    def test_names_the_file_of_its_own_release(self):
        self.sign()
        made = update_manifest.manifest("0.6.0", self.dir, self.pub)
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

    def test_refuses_the_signature_of_another_key(self):
        self.sign(number=9)
        self.assertIn("signed with key 0909090909090909, but the app asks for key 0707070707070707", self.refusal())

    def test_reads_the_number_of_the_real_key(self):
        conf = json.loads((pathlib.Path(__file__).parents[1] / "desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(update_manifest.key_id(conf["plugins"]["updater"]["pubkey"], "it"), "0F26C82DA570D651")


if __name__ == "__main__":
    unittest.main()
