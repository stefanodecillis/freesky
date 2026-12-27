#!/usr/bin/env python3
"""Runs a command while somebody works in a window of the session: they type all the time, and nothing of
that may be lost or end up elsewhere.

    beside.py COMMAND...

    scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/beside.py \\
      env FREESKY_TEST_OWN=1 tests/desktop/check.py input typing
"""
import json
import os
import subprocess
import sys
import tempfile
import time

import approve

HERE = os.path.dirname(os.path.abspath(__file__))
PROBE = os.environ.get("FREESKY_PROBE", os.path.join(HERE, "../../target/debug/examples/freesky-probe"))
DESKTOP = os.environ["XDG_CURRENT_DESKTOP"].lower()
LOG = os.path.join(tempfile.mkdtemp(prefix="freesky-beside-"), "user.log")


def events(*kinds):
    try:
        with open(LOG) as log:
            seen = [json.loads(line) for line in log if line.endswith("\n")]
    except FileNotFoundError:
        return []
    return [event for event in seen if not kinds or event["event"] in kinds]


window = subprocess.Popen(
    [sys.executable, os.path.join(HERE, "target.py"), LOG, "--app-id", "org.user.Window", "--title", "The user"],
    stderr=subprocess.DEVNULL,
)
end = time.monotonic() + 20
while not events("ready") and time.monotonic() < end:
    time.sleep(0.1)
hands = subprocess.Popen([PROBE, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)


def do(line):
    hands.stdin.write(line + "\n")
    hands.stdin.flush()
    answer = json.loads(hands.stdout.readline())
    assert answer["ok"], f"{line!r}: {answer}"


if DESKTOP in ("kde", "gnome"):
    getattr(approve, DESKTOP)()
do("capture 5")
ready = events("ready")[-1]
x, y = ready["places"]["entry"]
do(f"click {ready['origin'][0] + x} {ready['origin'][1] + y}")
do("wait 300")

before, typed = len(events()), ""
work = subprocess.Popen(sys.argv[1:])
while work.poll() is None:
    letter = "abcdefghijklmnopqrstuvwxyz"[len(typed) % 26]
    do(f"type {letter}")
    typed += letter
    time.sleep(0.15)
time.sleep(0.5)
since = events()[before:]
texts = [event["text"] for event in since if event["event"] == "text"]
problems = []
if (texts or [""])[-1] != typed:
    problems.append(f"{len(typed)} letters typed, {len((texts or [''])[-1])} arrived")
if any(event["event"] == "active" and not event["active"] for event in since):
    problems.append("the window lost the keyboard")
if strange := {event["event"] for event in since} - {"text", "key", "key-up", "ready", "active"}:
    problems.append(f"something else arrived: {sorted(strange)}")
window.terminate()
hands.stdin.close()
print(f"the user typed {len(typed)} letters:", "; ".join(problems) or "all is well", flush=True)
sys.exit(1 if problems else work.returncode)
