#!/usr/bin/env python3
"""Decides what a run of the release workflow makes, and from which version on its notes tell.

Reads the workflow's variables (GITHUB_EVENT_NAME, GITHUB_REF, GITHUB_RUN_NUMBER, CHANNEL), Cargo.toml and the tags, and
prints `name=value` lines for GITHUB_OUTPUT. docs/releasing.md explains the channels.
"""

import os
import re
import subprocess
import sys
import time

STABLE = re.compile(r"v(\d+)\.(\d+)\.(\d+)")
NIGHTLY = re.compile(r"v(\d+)\.(\d+)\.(\d+)-nightly\.(\d{8})\.(\d+)")


class Refused(Exception):
    pass


def order(tag):
    """Sorts tags like SemVer: a nightly comes before the finished version of the same number."""
    if found := STABLE.fullmatch(tag):
        return (*map(int, found.groups()), 1, 0, 0)
    if found := NIGHTLY.fullmatch(tag):
        numbers = [int(part) for part in found.groups()]
        return (*numbers[:3], 0, *numbers[3:])
    return None


def plan(event, ref, channel, run, version, tags, new_commits, now):
    """`new_commits(tag)` is the number of commits since that tag."""
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise Refused(f"The version in Cargo.toml has to look like 1.2.3, not {version}.")
    if event == "schedule":
        channel = "nightly"
    elif event == "push":
        channel = "stable"
    if channel in ("stable", "nightly") and event != "push" and ref != "refs/heads/main":
        raise Refused(f"A {channel} version is made from main only. For another branch choose preview.")

    if channel == "stable":
        tag = f"v{version}"
        if event == "push" and ref != f"refs/tags/{tag}":
            raise Refused(f"The tag is {ref.removeprefix('refs/tags/')}, but Cargo.toml says {version}.")
        if event != "push" and tag in tags:
            raise Refused(f"{version} is out already. Raise it with scripts/set-version.sh in a pull request first.")
    else:
        # Cargo.toml says what comes next. Until it is raised after a release, that is one more than the release.
        major, minor, patch = map(int, version.split("."))
        while f"v{major}.{minor}.{patch}" in tags:
            patch += 1
        day = time.strftime("%Y%m%d", time.gmtime(now))
        version = f"{major}.{minor}.{patch}-{channel}.{day}.{run}"
        tag = f"v{version}" if channel == "nightly" else ""

    earlier = [old for old in tags if order(old) and old != tag and (channel != "stable" or STABLE.fullmatch(old))]
    if tag:
        earlier = [old for old in earlier if order(old) < order(tag)]
    previous = max(earlier, key=order, default="")
    due = event != "schedule" or not previous or new_commits(previous) > 0
    return {
        "channel": channel,
        "version": version,
        "tag": tag,
        "previous": previous,
        # Later is newer, on every channel: this is what the updater on macOS goes by.
        "build": int(now),
        "due": str(due).lower(),
    }


def git(*arguments):
    return subprocess.run(["git", *arguments], check=True, capture_output=True, text=True).stdout.strip()


def main():
    with open("Cargo.toml", encoding="utf-8") as cargo:
        version = re.search(r'^version = "(.+)"$', cargo.read(), re.M)[1]
    try:
        result = plan(
            event=os.environ["GITHUB_EVENT_NAME"],
            ref=os.environ["GITHUB_REF"],
            channel=os.environ.get("CHANNEL") or "preview",
            run=os.environ["GITHUB_RUN_NUMBER"],
            version=version,
            tags=git("tag", "--merged", "HEAD").split(),
            new_commits=lambda tag: int(git("rev-list", "--count", f"{tag}..HEAD")),
            now=time.time(),
        )
    except Refused as refused:
        sys.exit(f"::error::{refused}")
    print("\n".join(f"{name}={value}" for name, value in result.items()))


if __name__ == "__main__":
    main()
