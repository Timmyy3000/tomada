import unittest

from engine_release import wrong

GOOD = b"\0x\0tomada-release:0.9.0:app\0y"


class EngineRelease(unittest.TestCase):
    def test_one_that_knows_it_is_right(self):
        self.assertIsNone(wrong(GOOD, "0.9.0", "app", "0.69.0"))

    def test_one_that_does_not_or_says_another_is_wrong(self):
        for engine, version, installed in [(b"", "0.9.0", "app"), (GOOD, "0.9.1", "app"), (GOOD, "0.9.0", "npm"), (GOOD + b"tomada-release:0.8.0:app", "0.9.0", "app"), (GOOD, "v0.9.0", "app"), (GOOD, "", "app"), (GOOD, "0.9.0", "")]:
            self.assertIsNotNone(wrong(engine, version, installed, "0.69.0"), (version, installed))

    def test_a_build_that_is_no_release_has_an_engine_that_knows_no_version(self):
        self.assertIsNone(wrong(b"\0tomada-release:\0", "none", "app", "0.74.0"))
        self.assertIn("no release", wrong(GOOD, "none", "app", "0.74.0"))

    def test_an_older_engine_is_only_right_in_an_older_version(self):
        self.assertIsNone(wrong(b"", "0.8.1", "app", "0.61.0"))
        self.assertIn("move the pin", wrong(b"", "0.9.0", "app", "0.64.0"))


if __name__ == "__main__":
    unittest.main()
