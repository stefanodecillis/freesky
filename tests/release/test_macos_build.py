"""macos/build-app.sh takes only the versions that are written down. What would build has a stand-in."""

import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parents[2] / "macos/build-app.sh"


@unittest.skipUnless(sys.platform == "darwin", "needs the tools of macOS")
class OnlyWhatWasLookedAt(unittest.TestCase):
    def test_nothing_newer_gets_in(self):
        for options in ([], ["--universal"]):
            with tempfile.TemporaryDirectory() as folder:
                root = pathlib.Path(folder)
                for name, code in (("cargo", 0), ("swift", 1)):
                    (root / name).write_text(f'#!/bin/bash\necho "{name} $*" >> "{root}/ran"\nexit {code}\n')
                    (root / name).chmod(0o755)
                subprocess.run([SCRIPT, *options, "--output", root / "FreeSky.app"], capture_output=True,
                               env={"PATH": f"{root}:{os.environ['PATH']}", "HOME": folder, "TMPDIR": folder})
                cargo, swift = (root / "ran").read_text().splitlines()
            self.assertIn(" --locked ", cargo)
            self.assertIn(" --only-use-versions-from-resolved-file ", swift)


if __name__ == "__main__":
    unittest.main()
