import json
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import engine_pin

ROOT = pathlib.Path(__file__).resolve().parent.parent


class EnginePin(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name)
        self.git("init", "-q")
        self.engine = self.commit({"src/contract.rs": 'pub const CONTRACT_VERSION: &str = "0.74.0";\n', "src/a.rs": "one", "Cargo.toml": "x"})

    def git(self, *args):
        said = subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=1+t@users.noreply.github.com", "-c", "core.autocrlf=false", *args], cwd=self.root, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        return said.stdout.strip()

    def commit(self, files):
        for name, text in files.items():
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "x")
        return self.git("rev-parse", "HEAD")

    def pinned(self, commit, contract="0.74.0"):
        return {"desktop/engine-pin.json": json.dumps({"engineCommit": commit, "contractVersion": contract})}

    def refused(self, ref="refs/heads/release/0.9.2"):
        with self.assertRaises(SystemExit) as why:
            engine_pin.choose(ref, self.root)
        return str(why.exception)

    def test_a_release_takes_the_pin_when_it_is_the_engine_of_its_commit(self):
        release = self.commit({**self.pinned(self.engine), "CHANGELOG.md": "new"})
        self.assertNotEqual(release, self.engine)
        for ref in ("refs/heads/main", "refs/heads/release/0.9.2", "refs/tags/v0.9.2"):
            commit, _, is_release = engine_pin.choose(ref, self.root)
            self.assertEqual((commit, is_release), (self.engine, True), ref)
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_a_pin_nobody_raised_stops_a_release(self):
        self.commit({**self.pinned(self.engine), "src/a.rs": "two"})
        for ref in ("refs/heads/main", "refs/heads/release/0.9.2", "refs/tags/v0.9.2"):
            self.assertIn("src differ", self.refused(ref))
        self.commit({"src/a.rs": "one", "Cargo.lock": "new"})
        self.assertIn("Cargo.lock differ", self.refused())

    def test_a_wrong_contract_or_no_commit_stops_it_too(self):
        self.commit(self.pinned(self.engine, "0.73.0"))
        self.assertIn("contract 0.73.0", self.refused())
        self.commit(self.pinned("next"))
        self.assertIn("names no commit", self.refused())
        self.commit(self.pinned("0" * 40))
        self.assertIn("can't be fetched", self.refused())

    def test_every_other_build_has_its_own_engine_whatever_the_pin_says(self):
        head = self.commit({**self.pinned(self.engine, "0.1.0"), "src/a.rs": "two"})
        for ref in ("refs/heads/next", "refs/heads/feat/release/x", "refs/heads/ci/main", "refs/pull/1/merge", ""):
            commit, _, is_release = engine_pin.choose(ref, self.root)
            self.assertEqual((commit, is_release), (head, False), ref)
            self.assertEqual(json.loads((self.root / engine_pin.PIN).read_text()), {"engineCommit": head, "contractVersion": "0.74.0"})

    def test_the_same_engine_has_the_same_name(self):
        name = lambda: engine_pin.choose("refs/heads/next", self.root)[1]
        self.commit(self.pinned(self.engine))
        first = name()
        self.commit({"desktop/x.ts": "new"})
        self.assertEqual(name(), first)
        self.commit({"src/a.rs": "two"})
        self.assertNotEqual(name(), first)

    def test_the_file_is_written_as_the_app_has_it(self):
        self.commit(self.pinned(self.engine))
        engine_pin.choose("refs/heads/next", self.root)
        written, real = (self.root / engine_pin.PIN).read_text(), (ROOT / engine_pin.PIN).read_text(encoding="utf-8")
        shape = lambda text: re.sub(r"[0-9a-f]{40}|\d+\.\d+\.\d+", "·", text)
        self.assertEqual(shape(written), shape(real))

    def test_all_the_engine_reads_when_it_is_built_is_in_the_list(self):
        for file in (ROOT / "src").rglob("*.rs"):
            for path in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', file.read_text(encoding="utf-8")):
                inside = (file.parent / path).resolve().relative_to(ROOT).parts[0]
                self.assertIn(inside, engine_pin.MADE_OF, f"{file.name} includes {path}")


class Workflows(unittest.TestCase):
    """What the workflows must hold, whoever changes them next."""

    def read(self, name):
        return (ROOT / ".github/workflows" / name).read_text(encoding="utf-8")

    def test_each_asks_which_engine_and_tells_only_a_release_its_version(self):
        for name in ("installer.yml", "mac-app.yml", "npm.yml"):
            text = self.read(name)
            self.assertIn("scripts/engine_pin.py", text, name)
            self.assertNotIn("engineCommit", text, name)
            self.assertIn("|| 'none' }}", text, name)
            for line in re.findall(r"TOMADA_RELEASE: (.+)", text):
                self.assertRegex(line, r"^\$\{\{ steps\.pin\.outputs\.release == 'yes' && format\('tomada-release:", name)

    def test_only_main_and_next_write_caches(self):
        for name in ("installer.yml", "mac-app.yml", "npm.yml"):
            text = self.read(name)
            self.assertIn("KEEPS_CACHES: ${{ github.ref == 'refs/heads/main' || github.ref == 'refs/heads/next' }}", text, name)
            self.assertNotRegex(text, r"actions/cache@", f"{name}: actions/cache writes at the end of every run. Use restore and save")
            steps = re.split(r"\n      - ", text)
            for step in steps:
                if "actions/cache/save@" in step:
                    self.assertIn("env.KEEPS_CACHES == 'true'", step, name)
                if "oven-sh/setup-bun@" in step:
                    self.assertIn("no-cache: ${{ env.KEEPS_CACHES != 'true' }}", step, name)
                if "Swatinem/rust-cache@" in step:
                    self.assertIn("save-if: ${{ env.KEEPS_CACHES == 'true' }}", step, name)


if __name__ == "__main__":
    unittest.main()
