import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parents[2] / "scripts/release"))
import plan  # noqa: E402

NOW = 1798700000  # 31 December 2026
MAIN = "refs/heads/main"


def made(event="workflow_dispatch", ref=MAIN, channel="nightly", version="0.1.0", tags=(), commits=1, **more):
    return plan.plan(event, ref, channel, "12", version, list(tags), lambda tag: commits, NOW, **more)


class Plan(unittest.TestCase):
    def test_a_nightly_comes_before_the_version_it_leads_to(self):
        first = made()
        self.assertEqual((first["version"], first["tag"]), ("0.1.0-nightly.20261231.12", "v0.1.0-nightly.20261231.12"))
        after = made(tags=["v0.1.0", first["tag"]])
        self.assertEqual(after["version"], "0.1.1-nightly.20261231.12")
        tags = [after["tag"], "v0.1.0", first["tag"], "v0.1.1"]
        self.assertEqual(sorted(tags, key=plan.order), [first["tag"], "v0.1.0", after["tag"], "v0.1.1"])

    def test_notes_begin_at_the_last_version_of_the_same_kind(self):
        tags = ["v0.1.0", "v0.1.1-nightly.20261230.9", "v0.0.9", "v0.1.1-nightly.20261230.10"]
        self.assertEqual(made(tags=tags)["previous"], "v0.1.1-nightly.20261230.10")
        self.assertEqual(made(channel="stable", version="0.1.1", tags=tags)["previous"], "v0.1.0")
        self.assertEqual(made(channel="stable")["previous"], "")

    def test_a_stable_version_is_made_once_and_from_main(self):
        with self.assertRaisesRegex(plan.Refused, "out already"):
            made(channel="stable", tags=["v0.1.0"])
        with self.assertRaisesRegex(plan.Refused, "from main only"):
            made(channel="stable", ref="refs/heads/other")
        with self.assertRaisesRegex(plan.Refused, "Cargo.toml says 0.1.0"):
            made(event="push", ref="refs/tags/v0.2.0")
        self.assertEqual(made(event="push", ref="refs/tags/v0.1.0", tags=["v0.1.0"])["tag"], "v0.1.0")

    def test_a_tag_counts_only_for_what_has_been_merged_and_only_once(self):
        tag = {"event": "push", "ref": "refs/tags/v0.1.0", "tags": ["v0.1.0"]}
        with self.assertRaisesRegex(plan.Refused, "not in main"):
            made(**tag, on_main=False)
        with self.assertRaisesRegex(plan.Refused, "out already"):
            made(**tag, is_out=lambda tag: tag == "v0.1.0")
        with self.assertRaisesRegex(plan.Refused, "out already"):
            made(channel="stable", everywhere=["v0.1.0"])
        self.assertEqual(made(everywhere=["v0.1.0"])["version"], "0.1.1-nightly.20261231.12")

    def test_an_older_version_never_takes_the_place_of_a_newer_one(self):
        out = ["v0.1.0", "v0.2.0", "v0.2.1-nightly.20261230.9", "nightly", "speech-granite-5.0-470m"]
        self.assertEqual(plan.newest("v0.2.1", out), {"latest": "true", "nightly": "true"})
        self.assertEqual(plan.newest("v0.1.1", out), {"latest": "false", "nightly": "false"})
        self.assertEqual(plan.newest("v0.2.1-nightly.20261230.8", out), {"latest": "false", "nightly": "false"})
        self.assertEqual(plan.newest("v0.2.1-nightly.20261231.10", out), {"latest": "false", "nightly": "true"})
        self.assertEqual(plan.newest("v0.1.0", []), {"latest": "true", "nightly": "true"})

    def test_no_nightly_without_a_change(self):
        tags = ["v0.1.0-nightly.20261230.9"]
        self.assertEqual(made(event="schedule", channel="", tags=tags, commits=0)["due"], "false")
        self.assertEqual(made(event="schedule", channel="", tags=tags, commits=2)["due"], "true")
        self.assertEqual(made(event="schedule", channel="")["due"], "true")
        self.assertEqual(made(tags=tags, commits=0)["due"], "true", "whoever asks for one gets it")

    def test_a_preview_is_never_a_release(self):
        preview = made(channel="preview", ref="refs/heads/other")
        self.assertEqual((preview["version"], preview["tag"]), ("0.1.0-preview.20261231.12", ""))
        self.assertEqual(preview["build"], NOW)


if __name__ == "__main__":
    unittest.main()
