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
PULLS = {
    7: {"number": 7, "title": "A thing", "author": "ada", "sha": "a" * 40},
    6: {"number": 6, "title": "Follow", "author": "dependabot[bot]", "sha": "c" * 40},
}


def pull_of(number, sha):
    return PULLS[number] if number in PULLS and PULLS[number]["sha"] == sha else None


def page(commits=COMMITS, previous="v0.1.0", channel="stable", new="- **Better.**", pull_of=pull_of):
    return notes.write("o/r", "0.1.1", channel, previous, "v0.1.1", new, notes.group(commits, pull_of))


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

    def test_nobody_gets_an_address_or_turned_letters_onto_the_page(self):
        text = page([{"sha": "1" * 40, "subject": "See https://evil.example and www.evil.example \u202egpj ~~x~~ &lt;", "inside": []}])
        self.assertNotRegex(text, r"evil\.example(?<!://\u2060evil\.example)(?<!www\u2060\.evil\.example)")
        self.assertNotIn("https://evil", text)
        self.assertNotIn("www.evil", text)
        self.assertNotIn("\u202e", text)
        self.assertIn(r"\~\~x\~\~ \&lt;", text)

    def test_a_number_in_a_subject_is_only_believed_if_that_commit_has_merged_it(self):
        commits = [{"sha": "2" * 40, "subject": "Repair the crash (#7)", "inside": []}, {"sha": "3" * 40, "subject": "Typo (#999)", "inside": []}]
        text = page(commits)
        self.assertNotIn("A thing", text)
        self.assertIn("**Without a pull request**", text)
        self.assertEqual(text.count("/commit/"), 2)

    def test_whoever_has_left_github_is_not_named(self):
        gone = {"number": 7, "title": "A thing", "author": "", "sha": ""}
        self.assertIn("- A thing in #7\n", page(COMMITS[:1], pull_of=lambda number, sha: gone) + "\n")

    def test_a_page_that_github_would_refuse_leaves_the_commits_to_the_link(self):
        many = [{"sha": f"{n:040x}", "subject": "x" * 60, "inside": []} for n in range(2000)]
        text = page(many)
        self.assertLess(len(text), notes.LIMIT)
        self.assertIn("**2000 commits**", text)
        self.assertIn("All changes since v0.1.0", text)
        pulls = [{"sha": f"{n:040x}", "subject": f"{'y' * 60} (#{n})", "inside": []} for n in range(1, 2000)]
        text = page(pulls, pull_of=lambda number, sha: {"number": number, "title": "y" * 60, "author": "ada"})
        self.assertLess(len(text), notes.LIMIT)
        self.assertIn("All changes since v0.1.0", text)

    def test_the_first_version_links_to_the_whole_history(self):
        self.assertIn("[The whole history](https://github.com/o/r/commits/v0.1.1)", page(previous=""))

    def test_what_is_new_comes_from_the_changelog(self):
        text = "# What is new\n\n## Next\n\n- Soon\n\n## 0.1.10\n\n- Ten\n\n## 0.1.1\n\n- One\n"
        self.assertEqual(notes.changelog(text, "0.1.1"), "- One")
        self.assertEqual(notes.changelog(text, "Next"), "- Soon")
        self.assertEqual(notes.changelog(text, "0.2.0"), "")
        self.assertEqual(notes.changelog(text.replace("\n", "\r\n"), "0.1.1"), "- One")

    def test_the_changelog_has_the_version_that_comes_next(self):
        root = Path(__file__).parents[2]
        version = notes.re.search(r'^version = "(.+)"$', (root / "Cargo.toml").read_text(), notes.re.M)[1]
        self.assertTrue(notes.changelog((root / "CHANGELOG.md").read_text(), version))


if __name__ == "__main__":
    unittest.main()
