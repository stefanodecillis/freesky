#!/usr/bin/env python3
"""Writes the text of a release page: what is new, the downloads, every pull request and every commit.

    notes.py --repo OWNER/NAME --version 0.1.0 --channel stable --previous v0.0.9 [--commit HEAD]

What is new comes from CHANGELOG.md. Pull requests and commits come from git and GitHub (`gh`), so nothing is missing.
Titles and subjects are written by anybody who takes part, so they stay plain text here.
"""

import argparse
import json
import re
import subprocess
import sys
import time
import unicodedata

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
    for part in re.split(r"^## ", text.replace("\r\n", "\n"), flags=re.M)[1:]:
        heading, _, body = part.partition("\n")
        if heading.strip().split(" ")[0] == title:
            return body.strip()
    return ""


def group(commits, pull_of):
    """First-parent commits as (pull request or None, [(sha, subject)]).

    `pull_of(number, sha)` is the pull request that this very commit has merged, or None: a subject can name any number."""
    groups = []
    for commit in commits:
        merged, squashed = MERGED.match(commit["subject"]), SQUASHED.match(commit["subject"])
        number = int(merged[1]) if merged else int(squashed[2]) if squashed else None
        pull = pull_of(number, commit["sha"]) if number else None
        if pull and merged:
            groups.append((pull, commit["inside"]))
        elif pull:
            groups.append((pull, [(commit["sha"], squashed[1])]))
        elif groups and groups[-1][0] is None:
            groups[-1][1].extend(commit["inside"] or [(commit["sha"], commit["subject"])])
        else:
            groups.append((None, list(commit["inside"]) or [(commit["sha"], commit["subject"])]))
    return groups


def escape(text):
    """Plain text: no HTML, mention or link, and nothing that turns the direction of the letters around."""
    text = "".join(c for c in text if c == " " or not unicodedata.category(c).startswith(("C", "Z")) or c == "\u00a0")
    text = re.sub(r"([\\`*_~\[\]<>|&])", r"\\\1", text)
    # An invisible joint: GitHub sees no address, name or number any more.
    text = re.sub(r"(?i)(:(?=//)|www(?=\.))", "\\1\u2060", text)
    return re.sub(r"([@#])(?=\w)", "\\1\u2060", text)


def by(pull):
    return f" by @{pull['author']}" if re.fullmatch(r"[A-Za-z0-9-]+(\[bot\])?", pull["author"] or "") else ""


def write(repo, version, channel, previous, tag, new, groups):
    address = f"https://github.com/{repo}"
    install = "curl -fsSL https://freesky.dev/install.sh | sh"
    if channel == "nightly":
        install = "curl -fsSL https://freesky.dev/install.sh | FREESKY_CHANNEL=nightly sh"
    count = sum(len(commits) for _, commits in groups)
    listed = [pull for pull, _ in groups if pull]
    people = sorted({pull["author"] for pull in listed if by(pull) and not pull["author"].endswith("[bot]")}, key=str.lower)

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
    before = list(parts)
    if listed:
        lines = [f"- {escape(pull['title'])}{by(pull)} in #{pull['number']}" for pull in listed]
        parts.append("## Pull requests\n\n" + "\n".join(lines))
    compared = f"{address}/compare/{previous}...{tag}" if previous else f"{address}/commits/{tag}"
    link = f"[All changes since {previous}]({compared})" if previous else f"[The whole history]({compared})"

    blocks = []
    for pull, commits in groups:
        title = f"**{escape(pull['title'])}** (#{pull['number']})" if pull else "**Without a pull request**"
        rows = "\n".join(f"- [`{sha[:7]}`]({address}/commit/{sha}) {escape(subject)}" for sha, subject in commits)
        blocks.append(f"{title}\n\n{rows}")
    everything = f"<details>\n<summary>Every commit</summary>\n\n" + "\n\n".join(blocks) + "\n\n</details>"
    # What does not fit is behind the link.
    texts = ["\n\n".join(chosen) for chosen in ([*parts, everything, link], [*parts, link], [*before, link])]
    return next((text for text in texts if len(text) <= LIMIT), f"{texts[-1][:LIMIT - len(link) - 2]}\n\n{link}") + "\n"


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def log(*arguments):
    # Not by lines: a subject can have signs in it that count as the end of one.
    records = run("git", "log", "-z", "--format=%H%x1f%P%x1f%s", *arguments).split("\0")
    return [record.split("\x1f", 2) for record in records if record]


def read_commits(previous, commit):
    found = []
    for sha, parents, subject in log("--first-parent", f"{previous}..{commit}" if previous else commit):
        first, *others = parents.split() or [""]
        inside = [(s, t) for s, _, t in log("--no-merges", others[0], f"^{first}")] if others else []
        found.append({"sha": sha, "subject": subject, "inside": inside})
    return found


def ask_github(repo, number, sha):
    """The pull request with this number, if it was merged by this commit. A subject can also name an issue, or the pull
    request of a stranger that nobody has merged."""
    for pause in (2, 10, 0):
        found = subprocess.run(["gh", "api", f"repos/{repo}/pulls/{number}"], capture_output=True, text=True)
        if not found.returncode or "HTTP 404" in found.stderr:
            break
        time.sleep(pause)
    else:
        # Everything is built and signed by now, and the commit is on the page anyway.
        print(f"::warning::GitHub does not say what #{number} is: {found.stderr.strip()[-200:]}", file=sys.stderr)
    pull = json.loads(found.stdout) if not found.returncode else {}
    if not pull.get("merged_at") or pull.get("merge_commit_sha") != sha:
        return None
    return {"number": number, "title": pull["title"], "author": (pull["user"] or {}).get("login", "")}


def main():
    parser = argparse.ArgumentParser()
    for name in ("repo", "version", "channel"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("--previous", default="")
    parser.add_argument("--commit", default="HEAD")
    chosen = parser.parse_args()
    groups = group(read_commits(chosen.previous, chosen.commit), lambda number, sha: ask_github(chosen.repo, number, sha))
    with open("CHANGELOG.md", encoding="utf-8") as file:
        new = changelog(file.read(), "Next" if chosen.channel == "nightly" else chosen.version)
    print(write(chosen.repo, chosen.version, chosen.channel, chosen.previous, f"v{chosen.version}", new, groups), end="")


if __name__ == "__main__":
    main()
