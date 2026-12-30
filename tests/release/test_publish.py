"""publish.sh with a stand-in for `gh` that writes down what it was asked for."""

import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FILES = re.search(r"files=\((.*?)\)", (ROOT / "scripts/release/publish.sh").read_text(), re.S)[1].split()
GH = f"""#!{sys.executable}
import os, sys
asked = " ".join(sys.argv[1:])
with open(os.environ["ASKED"], "a") as log: log.write(asked + "\\n")
if asked.startswith("release list"):
    if "-nightly[.]" in asked and os.environ["FAILS"] == "clean-up": sys.exit(1)
    print("" if "-nightly[.]" in asked else os.environ["OUT"].replace(" ", "\\n"))
elif asked.startswith("release view nightly"): sys.exit("nightly" not in os.environ["OUT"].split())
elif asked.startswith("release view"):
    if not os.environ["DRAFT"]: sys.exit(1)
    print(os.environ["DRAFT"])
elif os.environ["FAILS"] and asked.startswith(os.environ["FAILS"]): sys.exit(1)
"""


@unittest.skipUnless(sys.platform == "linux", "it runs on Linux only")
class Publish(unittest.TestCase):
    def publish(self, version="0.1.0", channel="stable", out="", draft="", fails="", without=None, extra=None):
        with tempfile.TemporaryDirectory() as directory:
            folder, tools = Path(directory, "out"), Path(directory, "bin")
            folder.mkdir()
            tools.mkdir()
            (tools / "gh").write_text(GH)
            (tools / "gh").chmod(0o755)
            for name in {*FILES, *([extra] if extra else [])} - {without}:
                (folder / name).write_text("x")
            asked = Path(directory, "asked")
            asked.touch()
            environment = {
                "PATH": f"{tools}:{os.environ['PATH']}", "ASKED": str(asked), "OUT": out, "DRAFT": draft, "FAILS": fails,
                "FREESKY_VERSION": version, "FREESKY_CHANNEL": channel, "GITHUB_SHA": "a" * 40, "GH_REPO": "o/r",
            }
            done = subprocess.run([ROOT / "scripts/release/publish.sh", folder, "notes.md"], env=environment, capture_output=True, text=True)
            return done, asked.read_text().replace(str(folder), "out")

    def test_everything_is_there_before_anybody_sees_it(self):
        done, asked = self.publish()
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        made, shown = asked.index("release create v0.1.0 --draft"), asked.index("release edit v0.1.0 --draft=false --latest=true")
        self.assertLess(made, shown)
        self.assertLess(shown, asked.index("release upload nightly"))
        self.assertTrue(all(f"out/{name}" in asked[made:shown] for name in FILES))

    def test_nothing_goes_out_if_a_file_is_missing_or_one_too_many(self):
        for wrong in ({"without": "FreeSky.dmg"}, {"extra": "freesky"}, {"extra": ".env"}):
            done, asked = self.publish(**wrong)
            self.assertEqual((done.returncode, asked), (1, ""), wrong)
            self.assertIn("::error::", done.stdout)

    def test_a_late_or_older_version_takes_nobodys_place(self):
        done, asked = self.publish("0.1.1", out="v0.1.0 v0.2.0 nightly")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("release edit v0.1.1 --draft=false --latest=false", asked)
        self.assertNotIn("release upload nightly", asked)
        done, asked = self.publish("0.2.1-nightly.20261230.8", "nightly", out="v0.2.0 v0.2.1-nightly.20261230.9 nightly")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertNotIn("release upload nightly", asked)

    def test_what_is_out_is_never_touched_and_a_draft_begins_again(self):
        done, asked = self.publish(draft="false")
        self.assertEqual(done.returncode, 1)
        self.assertNotRegex(asked, "create|edit|delete|upload")
        done, asked = self.publish(draft="true")
        self.assertEqual(done.returncode, 0)
        self.assertLess(asked.index("release delete v0.1.0"), asked.index("release create v0.1.0"))

    def test_a_nightly_is_never_what_everybody_gets_and_a_preview_never_goes_out(self):
        done, asked = self.publish("0.1.1-nightly.20261231.4", "nightly", out="v0.1.0 nightly")
        self.assertEqual(done.returncode, 0)
        self.assertNotIn("--latest=true", asked)
        self.assertIn("release upload nightly", asked)
        done, asked = self.publish("0.1.1-preview.20261231.4", "preview")
        self.assertEqual(done.returncode, 1)
        self.assertNotIn("create", asked)

    def test_a_feed_that_fails_is_said_after_the_version_is_out(self):
        done, asked = self.publish(fails="release upload")
        self.assertEqual(done.returncode, 1)
        self.assertIn("v0.1.0 is out, but", done.stdout)
        self.assertIn("--draft=false", asked)

    def test_a_version_that_is_out_does_not_fail_because_of_the_clean_up(self):
        done, asked = self.publish(fails="clean-up")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("::warning::The old nightly versions", done.stdout)
        self.assertIn("release upload nightly", asked)


if __name__ == "__main__":
    unittest.main()
