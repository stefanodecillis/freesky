#!/usr/bin/env python3
"""Writes the text of a release page: what is new, the downloads, every pull request and every commit.

    notes.py --repo OWNER/NAME --version 0.1.0 --channel stable --previous v0.0.9 [--commit HEAD]

What is new comes from CHANGELOG.md. Pull requests and commits come from git and GitHub (`gh`), so nothing is missing.
"""

import argparse
import json
import re
import subprocess

# GitHub refuses more than 125,000 characters.
LIMIT = 120_000
MERGED = re.compile(r"Merge pull request #(\d+) from ")
SQUASHED = re.compile(r"^(.*) \(#(\d+)\)$")
DOWNLOADS = """## Download

| | |
|---|---|
| **macOS 14 or newer** | [FreeSky.dmg]({files}/FreeSky.dmg) |
| **Linux**, x86_64 | [freesky-linux-x86_64.tar.gz]({files}/freesky-linux-x86_64.tar.gz) |
| **Linux**, arm64 | [freesky-linux-aarch64.tar.gz]({files}/freesky-linux-aarch64.tar.gz) |

Or in a terminal, on both systems: `{install}`

FreeSky updates itself. To check a download by hand: `gh attestation verify FreeSky.dmg -R {repo}`"""


def changelog(text, title):
    """The part of CHANGELOG.md below `## title`, or nothing."""
    for part in re.split(r"^## ", text, flags=re.M)[1:]:
        heading, _, body = part.partition("\n")
        if heading.split(" ")[0] == title:
            return body.strip()
    return ""


def group(commits):
    """First-parent commits as (number of the pull request or None, title, [(sha, subject)])."""
    groups = []
    for commit in commits:
        merged, squashed = MERGED.match(commit["subject"]), SQUASHED.match(commit["subject"])
        if merged:
            groups.append((int(merged[1]), None, commit["inside"]))
        elif squashed:
            groups.append((int(squashed[2]), squashed[1], [(commit["sha"], squashed[1])]))
        elif groups and groups[-1][0] is None:
            groups[-1][2].extend(commit["inside"] or [(commit["sha"], commit["subject"])])
        else:
            groups.append((None, None, list(commit["inside"]) or [(commit["sha"], commit["subject"])]))
    return groups


def escape(text):
    """Commit subjects are plain text: no accidental HTML, mention or link."""
    text = re.sub(r"([\\`*_\[\]<>|])", r"\\\1", text)
    return re.sub(r"([@#])(?=\w)", "\\1\u2060", text)


def write(repo, version, channel, previous, tag, new, groups, pulls):
    address = f"https://github.com/{repo}"
    install = "curl -fsSL https://freesky.dev/install.sh | sh"
    if channel == "nightly":
        install = "curl -fsSL https://freesky.dev/install.sh | FREESKY_CHANNEL=nightly sh"
    count = sum(len(commits) for _, _, commits in groups)
    listed = [(number, pulls[number]) for number, _, _ in groups if number]
    people = sorted({pull["author"] for _, pull in listed if pull["author"] and not pull["author"].endswith("[bot]")}, key=str.lower)

    head = f"**{count} commit{'s' * (count != 1)}**"
    if listed:
        head += f" in {len(listed)} pull request{'s' * (len(listed) != 1)}"
    if people:
        head += " by " + ", ".join(f"@{person}" for person in people)
    parts = [head]
    if channel == "nightly":
        parts.append("> Made automatically from the newest state. It may have faults that a finished version has not.")
    if new:
        parts.append(f"## What is new\n\n{new}")
    parts.append(DOWNLOADS.format(files=f"{address}/releases/download/{tag}", install=install, repo=repo))
    if listed:
        lines = [f"- {escape(pull['title'])} by @{pull['author']} in #{number}" for number, pull in listed]
        parts.append("## Pull requests\n\n" + "\n".join(lines))
    compared = f"{address}/compare/{previous}...{tag}" if previous else f"{address}/commits/{tag}"
    link = f"[All changes since {previous}]({compared})" if previous else f"[The whole history]({compared})"

    blocks = []
    for number, _, commits in groups:
        title = f"**{escape(pulls[number]['title'])}** (#{number})" if number else "**Without a pull request**"
        rows = "\n".join(f"- [`{sha[:7]}`]({address}/commit/{sha}) {escape(subject)}" for sha, subject in commits)
        blocks.append(f"{title}\n\n{rows}")
    everything = f"<details>\n<summary>Every commit</summary>\n\n" + "\n\n".join(blocks) + "\n\n</details>"
    text = "\n\n".join([*parts, everything, link])
    return (text if len(text) <= LIMIT else "\n\n".join([*parts, link])) + "\n"


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def log(*arguments):
    lines = run("git", "log", "--format=%H%x00%P%x00%s", *arguments).splitlines()
    return [line.split("\0") for line in lines]


def read_commits(previous, commit):
    found = []
    for sha, parents, subject in log("--first-parent", f"{previous}..{commit}" if previous else commit):
        first, *others = parents.split() or [""]
        inside = [(s, t) for s, _, t in log("--no-merges", others[0], f"^{first}")] if others else []
        found.append({"sha": sha, "subject": subject, "inside": inside})
    return found


def main():
    parser = argparse.ArgumentParser()
    for name in ("repo", "version", "channel"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("--previous", default="")
    parser.add_argument("--commit", default="HEAD")
    chosen = parser.parse_args()
    groups = group(read_commits(chosen.previous, chosen.commit))
    pulls = {}
    for number in {number for number, _, _ in groups if number}:
        pull = json.loads(run("gh", "api", f"repos/{chosen.repo}/pulls/{number}"))
        pulls[number] = {"title": pull["title"], "author": (pull["user"] or {}).get("login", "")}
    with open("CHANGELOG.md", encoding="utf-8") as file:
        new = changelog(file.read(), "Next" if chosen.channel == "nightly" else chosen.version)
    print(write(chosen.repo, chosen.version, chosen.channel, chosen.previous, f"v{chosen.version}", new, groups, pulls), end="")


if __name__ == "__main__":
    main()
