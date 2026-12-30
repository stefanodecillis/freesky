"""The list of versions for macOS says for whom a version is. Only on a Mac, with a stand-in for what signs it."""

import os
import pathlib
import plistlib
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as tree

SCRIPT = pathlib.Path(__file__).resolve().parents[2] / "scripts/release/appcast.sh"
SPARKLE = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"


@unittest.skipUnless(sys.platform == "darwin", "needs the tools of macOS")
class ListOfVersions(unittest.TestCase):
    def write(self, **environment):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            (root / "FreeSky.app/Contents").mkdir(parents=True)
            with open(root / "FreeSky.app/Contents/Info.plist", "wb") as file:
                plistlib.dump({"CFBundleIdentifier": "dev.freesky.FreeSky", "CFBundleShortVersionString": "0.1.1",
                               "CFBundleVersion": "1798389987", "LSMinimumSystemVersion": "14.0"}, file)
            sign = root / "sign_update"
            sign.write_text("#!/bin/bash\n[[ $* == *.xml ]] || echo 'sparkle:edSignature=\"c2ln\" length=\"3\"'\n")
            sign.chmod(0o755)
            run = subprocess.run(
                [SCRIPT, root / "FreeSky.app", root / "FreeSky-macos.zip", root / "appcast.xml"], input=b"key",
                capture_output=True, env={
                    "PATH": os.environ["PATH"], "FREESKY_DOWNLOADS": "https://example.org/files",
                    "FREESKY_NOTES_URL": "https://example.org/new", "FREESKY_SIGN_UPDATE": str(sign),
                } | environment,
            )
            if run.returncode != 0:
                return None
            item, = tree.parse(root / "appcast.xml").iter("item")
            self.assertEqual(item.findtext(f"{SPARKLE}version"), "1798389987")
            return item

    def test_a_finished_version_is_for_everybody(self):
        self.assertIsNone(self.write(FREESKY_CHANNEL="stable").find(f"{SPARKLE}channel"))

    def test_any_other_only_for_those_who_want_it(self):
        for channel in ("nightly", "preview"):
            self.assertEqual(self.write(FREESKY_CHANNEL=channel).findtext(f"{SPARKLE}channel"), channel)

    def test_it_has_to_be_said(self):
        self.assertIsNone(self.write())


if __name__ == "__main__":
    unittest.main()
