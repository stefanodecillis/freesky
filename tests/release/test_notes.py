import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parents[2] / "scripts/release"))
import notes  # noqa: E402

COMMITS = [
    {"sha": "a" * 40, "subject": "Merge pull request #7 from someone/thing", "inside": [("b" * 40, "Tell @all <b> *now*")]},
    {"sha": "c" * 40, "subject": "Follow the pointer (#6)", "inside": []},
    {"sha": "d" * 40, "subject": "Repair it at once", "inside": []},
    {"sha": "e" * 40, "subject": "Merge branch 'x'", "inside": [("f" * 40, "Begin")]},
]
PULLS = {7: {"title": "A thing", "author": "ada"}, 6: {"title": "Follow", "author": "dependabot[bot]"}}


def page(commits=COMMITS, previous="v0.1.0", channel="stable", new="- **Better.**"):
    return notes.write("o/r", "0.1.1", channel, previous, "v0.1.1", new, notes.group(commits), PULLS)


class Notes(unittest.TestCase):
    def test_every_commit_is_there_once_below_its_pull_request(self):
        text = page()
        self.assertTrue(text.startswith("**4 commits** in 2 pull requests by @ada\n"))
        for sha in "bcdf":
            self.assertEqual(text.count(f"/commit/{sha * 40}"), 1)
        for merge in "ae":
            self.assertNotIn(merge * 40, text)
        self.assertLess(text.index("(#7)"), text.index("b" * 40))
        self.assertIn("- A thing by @ada in #7", text)
        self.assertIn("compare/v0.1.0...v0.1.1", text)
        self.assertIn("releases/download/v0.1.1/FreeSky.dmg", text)

    def test_what_commits_say_stays_text(self):
        text = page()
        self.assertNotIn("@all", text)
        self.assertIn(r"\<b\> \*now\*", text)

    def test_a_page_that_github_would_refuse_leaves_the_commits_to_the_link(self):
        many = [{"sha": f"{n:040x}", "subject": "x" * 60, "inside": []} for n in range(2000)]
        text = page(many)
        self.assertLess(len(text), notes.LIMIT)
        self.assertIn("**2000 commits**", text)
        self.assertIn("All changes since v0.1.0", text)

    def test_the_first_version_links_to_the_whole_history(self):
        self.assertIn("[The whole history](https://github.com/o/r/commits/v0.1.1)", page(previous=""))

    def test_what_is_new_comes_from_the_changelog(self):
        text = "# What is new\n\n## Next\n\n- Soon\n\n## 0.1.10\n\n- Ten\n\n## 0.1.1\n\n- One\n"
        self.assertEqual(notes.changelog(text, "0.1.1"), "- One")
        self.assertEqual(notes.changelog(text, "Next"), "- Soon")
        self.assertEqual(notes.changelog(text, "0.2.0"), "")

    def test_the_changelog_has_the_version_that_comes_next(self):
        root = Path(__file__).parents[2]
        version = notes.re.search(r'^version = "(.+)"$', (root / "Cargo.toml").read_text(), notes.re.M)[1]
        self.assertTrue(notes.changelog((root / "CHANGELOG.md").read_text(), version))


if __name__ == "__main__":
    unittest.main()
