"""Every picture that a document shows is in the repository, and no other."""

import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def tracked(pattern):
    out = subprocess.run(["git", "-C", ROOT, "ls-files", pattern], check=True, capture_output=True, text=True).stdout
    return set(out.splitlines())


def shown():
    found = set()
    for document in tracked("*.md"):
        text = (ROOT / document).read_text(encoding="utf-8")
        for address in re.findall(r"!\[[^\]]*\]\(([^)\s]+)\)", text) + re.findall(r'<img[^>]*\ssrc="([^"]+)"', text):
            if not address.startswith("http"):
                path = (ROOT / document).parent.joinpath(address).resolve()
                found.add(str(path.relative_to(ROOT)))
    return found


class Pictures(unittest.TestCase):
    def test_none_is_missing(self):
        self.assertEqual(sorted(shown() - tracked("*.png") - tracked("*.svg")), [])

    def test_none_is_left_over(self):
        self.assertEqual(sorted(tracked("docs/screenshots/*.png") - shown()), [])


if __name__ == "__main__":
    unittest.main()
