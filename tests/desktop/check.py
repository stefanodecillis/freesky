#!/usr/bin/env python3
"""Checks FreeSky's real effects inside the running session.

    check.py SUITE...        see SUITES below

Run it through one of the session scripts, for example:
    scripts/dev.sh tests/desktop/sway.sh tests/desktop/check.py input
"""
import array
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import traceback
from collections import Counter

from PIL import Image, ImageChops

import approve

HERE = os.path.dirname(os.path.abspath(__file__))
PROBE = os.environ.get("FREESKY_PROBE", os.path.join(HERE, "../../target/debug/examples/freesky-probe"))
DESKTOP = os.environ["XDG_CURRENT_DESKTOP"].lower()
TMP = tempfile.mkdtemp(prefix="freesky-check-")
load = []
TEXT = "Perché 100€? 你好 🙂"


def until(what, get, seconds=5.0, seen=lambda: None):
    end = time.monotonic() + seconds
    while True:
        value = get()
        if value:
            return value
        if time.monotonic() > end:
            raise AssertionError(f"timed out waiting for {what}, last seen: {seen()!r}")
        time.sleep(0.02)


def agree():
    if DESKTOP in ("kde", "gnome"):
        getattr(approve, DESKTOP)()


def give_up(*_):
    raise AssertionError("no answer within 30 seconds")


signal.signal(signal.SIGALRM, give_up)


class Probe:
    """One FreeSky connection. A second one is, to the first, somebody else."""

    def __init__(self):
        self.process = subprocess.Popen([PROBE, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def ask(self, line):
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()
        signal.alarm(30)
        answer = self.process.stdout.readline()
        signal.alarm(0)
        assert answer, f"the probe died on {line!r}"
        return json.loads(answer)

    def __call__(self, line):
        answer = self.ask(line)
        assert answer["ok"], f"{line!r}: {answer.get('error')}"
        self.ms = answer["ms"]
        return answer["value"]

    def picture(self, display=""):
        path = os.path.join(TMP, "frame.ppm")
        info = self(f"frame {path} {display}")
        image = Image.open(path)
        image.load()
        os.unlink(path)
        return image, info

    def close(self):
        self.process.stdin.close()
        self.process.wait(10)


class Target:
    count = 0

    def __init__(self, *args, python=sys.executable):
        Target.count += 1
        self.wire = os.path.join(TMP, f"target-{Target.count}.wire")
        self.path = os.path.join(TMP, f"target-{Target.count}.log")
        open(self.path, "w").close()
        self.process = subprocess.Popen(
            [python, os.path.join(HERE, "target.py"), self.path, *args], stderr=open(self.wire, "w"),
            env={**os.environ, "WAYLAND_DEBUG": "client"},
        )
        ready = until("the target window", lambda: self.events("ready"), 20)[-1]
        self.origin = ready["origin"]
        self.size = ready["size"]
        self.scale = ready["scale"]

    def events(self, *kinds, since=0):
        with open(self.path) as log:
            events = [json.loads(line) for line in log if line.endswith("\n")]
        return [e for e in events[since:] if not kinds or e["event"] in kinds]

    def mark(self):
        return len(self.events())

    def place(self, name, dx=0, dy=0):
        x, y = self.events("ready")[-1]["places"][name]
        return f"{self.origin[0] + x + dx} {self.origin[1] + y + dy}"

    def commits(self):
        """When the window drew something, in milliseconds on the program's own clock."""
        with open(self.wire, errors="replace") as wire:
            found = [re.match(r"\[ *([0-9.]+)\].*wl_surface.*\.commit\(", line) for line in wire]
        return [float(match[1]) for match in found if match]

    def settle(self, seconds=0.7):
        """Waits until the window has been idle and has drawn nothing for a while. Asks nobody, because asking
        the compositor for a picture may be what makes it draw."""
        def busy():
            with open(self.path + ".beat") as beat:
                return time.monotonic() - float(beat.read() or 0) > 0.25

        end, count, since = time.monotonic() + 20, len(self.commits()), time.monotonic()
        while time.monotonic() - since < seconds:
            assert time.monotonic() < end, "the window never stopped drawing"
            time.sleep(0.05)
            now = len(self.commits())
            if now != count or busy():
                count, since = now, time.monotonic()

    def text(self):
        events = self.events("text")
        return events[-1]["text"] if events else ""

    def close(self):
        self.process.kill()
        self.process.wait()


def near(color, wanted, slack=12):
    return all(abs(a - b) <= slack for a, b in zip(color[:3], wanted))


def keep(probe, display):
    """Saves what was captured where a person can look at it. These are test windows only."""
    folder = os.environ.get("FREESKY_KEEP")
    image, info = probe.picture(display["id"])
    if folder:
        image.save(os.path.join(folder, f"{DESKTOP}-{info['display']}.png"))
    return info


def pixel(probe, display, x, y):
    """The colour shown at a logical position."""
    image, _ = probe.picture(display["id"])
    bounds = display["bounds"]
    return image.getpixel(
        (int((x - bounds["x"]) * image.width / bounds["w"]), int((y - bounds["y"]) * image.height / bounds["h"]))
    )


# Every check gets a probe that is already capturing and a target that fills the first display.


def check_click(probe, target):
    """a click hits a known button"""
    mark = target.mark()
    probe(f"click {target.place('button')}")
    until("the button", lambda: target.events("clicked", since=mark))


def check_text(probe, target):
    """accents, currency, Chinese and emoji arrive intact"""
    probe(f"click {target.place('entry')}")
    probe("press ctrl a")
    probe("press backspace")
    probe(f"type {TEXT}")
    until("the text", lambda: target.text() == TEXT, 10, target.text)


def check_shortcut(probe, target):
    """shortcuts reach the application"""
    probe(f"click {target.place('entry')}")
    probe("press ctrl a")
    probe("type one two")
    until("the text", lambda: target.text() == "one two")
    probe("press ctrl backspace")
    until("a word to go", lambda: target.text() == "one ")
    probe("press ctrl A")
    probe("press delete")
    until("the text to go", lambda: target.text() == "")


def check_double_click(probe, target):
    """a double click counts as one"""
    mark = target.mark()
    probe(f"click {target.place('pad')} left 2")
    until("two presses", lambda: [e["n"] for e in target.events("press", since=mark)] == [1, 2])
    time.sleep(0.6)


def check_right_click(probe, target):
    """the right and middle buttons are themselves"""
    mark = target.mark()
    probe(f"click {target.place('pad')} right")
    probe(f"click {target.place('pad')} middle")
    until("two presses", lambda: [e["button"] for e in target.events("press", since=mark)] == [3, 2])


def check_drag(probe, target):
    """a drag covers the distance"""
    mark = target.mark()
    probe(f"drag {target.place('pad', -100, -20)} {target.place('pad', 100, 20)}")
    drag = until("the drag", lambda: target.events("drag", since=mark))[-1]
    assert abs(drag["dx"] - 200) <= 2 and abs(drag["dy"] - 40) <= 2, drag


def check_scroll(probe, target):
    """scrolling goes the right way, by the right amount"""
    for notches in ("0 3", "0 -2", "2 0"):
        mark = target.mark()
        probe(f"scroll {target.place('roll')} {notches}")
        until("scrolling", lambda: target.events("scroll", since=mark))
        time.sleep(0.2)
        events = target.events("scroll", since=mark)
        total = [sum(e["dx"] for e in events), sum(e["dy"] for e in events)]
        assert total == [float(n) for n in notches.split()], (notches, total)


def check_release_all(probe, target):
    """release_all lets go of keys, modifiers and buttons"""
    probe(f"move {target.place('pad')}")
    mark = target.mark()
    probe("hold ctrl")
    probe("hold shift")
    probe(f"down {target.place('pad')}")
    until("the press", lambda: target.events("press", since=mark))
    probe("release")
    ups = until("releases", lambda: len(e := target.events("key-up", since=mark)) >= 2 and e)
    assert {e["key"] for e in ups} == {"Control_L", "Shift_L"}, ups
    until("the button to go up", lambda: target.events("release", since=mark))
    mark = target.mark()
    probe("press x")
    key = until("a key", lambda: target.events("key", since=mark))[0]
    assert key["key"] == "x" and key["state"] == 0, key
    probe("release")


def check_colours(probe, target):
    """captured pixels show the right colour in the right place"""
    display = next(d for d in probe("displays") if [d["bounds"]["x"], d["bounds"]["y"]] == target.origin)
    x, y = map(float, target.place("swatch").split())
    until("red", lambda: near(pixel(probe, display, x, y), (255, 0, 0)), seen=lambda: keep(probe, display))
    for dx, dy, wanted in ((-48, -28, (255, 0, 0)), (48, 28, (255, 0, 0)), (-54, 0, (0x1E, 0x6F, 0xD9)),
                           (0, 34, (0x1E, 0x6F, 0xD9))):
        found = pixel(probe, display, x + dx, y + dy)
        assert near(found, wanted), (dx, dy, found, wanted)


def check_rate(probe, target):
    """a changing screen is captured fast enough"""
    spinner = subprocess.Popen([sys.executable, os.path.join(HERE, "spinner.py")], stderr=subprocess.DEVNULL)
    try:
        time.sleep(1.5)
        fps = max(probe("rate 2")["fps"].values())
        note(f"{fps:.0f} frames/s with a 30 fps limit")
        assert fps >= 15, fps
    finally:
        spinner.kill()
        spinner.wait()


def check_latency(probe, target):
    """input is accepted quickly"""
    times = []
    for step in range(60):
        probe(f"move {200 + step * 3} {300 + step}")
        times.append(probe.ms)
    times.sort()
    note(f"move: median {times[30]:.2f} ms, p95 {times[57]:.2f} ms")
    # And what matters to a person: from asking to the application having seen it.
    delays = []
    for step in range(20):
        mark = target.mark()
        start = time.monotonic()
        probe(f"move {300 + step * 10} {200 + step * 5}")
        seen = until("motion", lambda: target.events("motion", since=mark))[0]
        delays.append((seen["t"] - start) * 1000)
    delays.sort()
    note(f"until the application sees it: median {delays[10]:.1f} ms")


def check_own_input(probe, target):
    """our own input is never taken for a person"""
    probe("watch")
    probe("activity")
    for _ in range(3):
        probe(f"drag {target.place('pad', -100, -20)} {target.place('pad', 100, 20)}")
        probe(f"click {target.place('entry')}")
        probe("type hello")
        probe(f"scroll {target.place('roll')} 0 1")
        probe("press ctrl a")
        time.sleep(0.4)
    time.sleep(1)
    seen = probe("activity")
    assert seen == [], seen


def check_foreign_input(probe, target):
    """somebody else's pointer and keys are noticed"""
    probe("watch")
    probe(f"move {target.place('pad')}")
    time.sleep(0.6)
    probe("activity")
    other = Probe()
    try:
        until_seen = lambda: probe("activity")  # noqa: E731
        for step in range(8):
            other(f"move {400 + step * 9} {300 + step * 5}")
            time.sleep(0.03)
        until("the pointer to be noticed", until_seen, 2)
        time.sleep(1)
        probe("activity")
        for _ in range(4):
            other("press shift")
            time.sleep(0.05)
        until("the keyboard to be noticed", until_seen, 2)
    finally:
        other.close()


def check_displays(probe, _):
    """every display is where it should be, at its scale, and works"""
    count = int(os.environ.get("FREESKY_TEST_OUTPUTS", 1))
    scale = float(os.environ.get("FREESKY_TEST_SCALE", 1))
    displays = probe("displays")
    note([(d["name"], d["bounds"], d["scale"], d["primary"]) for d in displays])
    assert len(displays) == count and sum(d["primary"] for d in displays) == 1
    assert all(abs(d["scale"] - scale) < 0.005 for d in displays)
    probe("watch")
    probe("activity")
    for index in range(count):
        target = Target("--monitor", str(index))
        try:
            time.sleep(0.5)
            display = next(d for d in displays if [d["bounds"]["x"], d["bounds"]["y"]] == target.origin)
            image, _ = probe.picture(display["id"])
            assert abs(image.width - display["bounds"]["w"] * scale) <= 2, (image.size, display)
            for check in (check_click, check_drag, check_colours, check_text):
                check(probe, target)
            check_corners(probe, target)
        finally:
            target.close()
            time.sleep(0.3)
    seen = probe("activity")
    assert seen == [], f"our own input was taken for a person: {seen}"


def check_corners(probe, target):
    """the pointer lands exactly where it was sent"""
    width, height = target.events("ready")[-1]["size"]
    for x, y in ((3, 3), (width - 4, 5), (width - 4, height - 4), (5, height - 4), (width / 2 + 0.4, height / 2)):
        mark = target.mark()
        probe(f"move {target.origin[0] + x} {target.origin[1] + y}")
        seen = until("motion", lambda: target.events("motion", since=mark))[-1]
        assert abs(seen["x"] - x) <= 1.01 and abs(seen["y"] - y) <= 1.01, (x, y, seen)


SUITES = {
    "displays": [check_displays],
    "input": [check_click, check_text, check_shortcut, check_double_click, check_right_click, check_drag, check_scroll,
              check_release_all],
    "capture": [check_colours, check_rate, check_latency],
    "takeover": [check_own_input, check_foreign_input],
}


def check_elements(probe, target):
    """controls are found by position, with their names and roles, in time"""
    times = []

    def at(name):
        found = probe(f"at {target.place(name)}")
        times.append(probe.ms)
        return found

    button = until("the button", lambda: at("button"), 10)
    # The first look has to find out which programs there are. After that it is quick.
    times.clear()
    assert (button["role"], button["name"], button["enabled"]) == ("button", "Press me", True), button
    x, y = map(float, target.place("button").split())
    box = button["bounds"]
    assert abs(box["x"] + box["w"] / 2 - x) <= 2 and abs(box["y"] + box["h"] / 2 - y) <= 2, (box, x, y)
    secret, entry, dead = at("secret"), at("entry"), at("dead")
    assert secret["role"] == "password_field", secret
    assert entry["role"] == "text_field", entry
    assert dead["name"] == "Unavailable" and not dead["enabled"], dead
    note(f"element_at: slowest {max(times):.1f} ms")
    assert max(times) < 50, times


def check_focus(probe, target):
    """the focused control and the list of controls are right"""
    for name, role in (("entry", "text_field"), ("secret", "password_field"), ("entry", "text_field")):
        probe(f"click {target.place(name)}")
        until(role, lambda: (probe("focused") or {}).get("role") == role, seen=lambda: probe("focused"))
    found = probe("elements 50")
    roles = {(e["role"], e["name"]) for e in found}
    assert ("button", "Press me") in roles and "password_field" in {e["role"] for e in found}, roles
    assert all(e["bounds"] for e in found)
    assert len(probe("elements 2")) == 2


def make_room(change="disable"):
    """Sway keeps new windows behind one that is fullscreen."""
    if DESKTOP == "sway":
        subprocess.run(["swaymsg", f'[app_id="org.freesky.Target"] fullscreen {change}'], stdout=subprocess.DEVNULL)


def check_window(probe, target):
    """the active window is known, and where it is"""
    make_room()
    small = Target("--app-id", "org.freesky.Small", "--title", "Small one", "--windowed", "500x400")
    try:
        window = until("the window", lambda: (w := probe("active")) and w["title"] == "Small one" and w, 5,
                       lambda: probe("active"))
        note(window)
        if DESKTOP != "gnome":
            assert window["app_id"] == "org.freesky.Small"
        # GTK draws nothing around an undecorated window, so its content fills the bounds.
        bounds = window["bounds"]
        small.origin = [bounds["x"] + (bounds["w"] - small.size[0]) / 2, bounds["y"] + bounds["h"] - small.size[1]]
        found = until("the button", lambda: probe(f"at {small.place('button')}"))
        assert found["name"] == "Press me", found
        check_click(probe, small)
    finally:
        small.close()
        time.sleep(0.3)


def colours(probe):
    image, info = probe.picture()
    return {color for count, color in image.getcolors(1 << 24) if count > 2000}, info


def check_excluded(probe, target):
    """an excluded application is never in a picture, and everything else still is"""
    purple = (0x80, 0x00, 0xFF)
    make_room()
    # A program is known by its name, and this one's would be python3.
    program = os.path.join(TMP, "keepassxc")
    shutil.copy(os.path.realpath(sys.executable), program)
    os.environ.setdefault("PYTHONHOME", sys.base_prefix)
    probe("capture 30 org.keepassxc.KeePassXC")
    until("a picture", lambda: near(max(colours(probe)[0], key=lambda c: near(c, (30, 111, 217))), (30, 111, 217)))
    vault = Target("--app-id", "org.keepassxc.KeePassXC", "--windowed", "500x400", "--color", "8000ff", python=program)
    try:
        end = time.monotonic() + 2.5
        while time.monotonic() < end:
            seen, info = colours(probe)
            assert not any(near(color, purple) for color in seen), info
            time.sleep(0.03)
        if DESKTOP == "gnome":
            assert info["age_ms"] > 1500, f"the capture should have paused: {info}"
        else:
            assert (0, 0, 0) in seen and any(near(color, (30, 111, 217)) or color != (0, 0, 0) for color in seen)
        probe("capture 30")
        until("the window, now that it is not excluded", lambda: any(near(c, purple) for c in colours(probe)[0]))
        probe("capture 30 org.keepassxc.KeePassXC")
    finally:
        vault.close()
    until("pictures again", lambda: any(near(c, (30, 111, 217)) for c in colours(probe)[0]) and
          colours(probe)[1]["age_ms"] < 3000, 6, lambda: colours(probe))
    probe("capture 30")


def check_open(probe, target):
    """applications open by name, and are focused when they already run"""
    make_room()
    probe("open Calculator")
    window = until("the calculator", lambda: (w := probe("active")) and "alculator" in w["app_id"] and w, 15,
                   lambda: probe("active"))
    note(window)
    assert probe.ask("open no such thing")["error"].startswith("no application called no such thing is installed")
    if DESKTOP != "gnome":
        probe("open org.gnome.TextEditor")
        until("the editor", lambda: (w := probe("active")) and "TextEditor" in w["app_id"], 15)
        probe("open calculator")
        until("the calculator again", lambda: "alculator" in probe("active")["app_id"], 3)
    subprocess.run(["pkill", "-f", "gnome-calculator|gnome-text-editor"], check=False)
    time.sleep(0.5)


def check_clipboard(probe, target):
    """the clipboard survives typing what the keyboard does not have"""
    probe(f"click {target.place('entry')}")
    for step in ("press ctrl a", "type keep me", "press ctrl a", "press ctrl c", "press end"):
        probe(step)
    # Copying takes the application a moment, and nothing says when it is done.
    time.sleep(0.2)
    probe("type 你")
    until("the character", lambda: target.text() == "keep me你", seen=target.text)
    time.sleep(0.8)
    probe("press ctrl a")
    probe("press ctrl v")
    until("the old clipboard", lambda: target.text() == "keep me", seen=target.text)


def check_layout(probe, target):
    """text is right on another keyboard layout, and shortcuts too"""
    if DESKTOP == "gnome":
        subprocess.run(["gsettings", "set", "org.gnome.desktop.input-sources", "sources",
                        "[('xkb', 'it'), ('xkb', 'us')]"], check=True)
    elif DESKTOP == "kde":
        with open(os.path.expanduser("~/.config/kxkbrc"), "w") as config:
            config.write("[Layout]\nLayoutList=it,us\nUse=true\n")
        subprocess.run(["busctl", "--user", "emit", "/Layouts", "org.kde.keyboard", "reloadConfig"], check=True)
    time.sleep(1.5)
    probe(f"click {target.place('entry')}")
    probe("press ctrl a")
    text = "È già {più} @casa/~ [100€] zy"
    probe(f"type {text}")
    until("the text", lambda: target.text() == text, 10, target.text)
    probe("press ctrl a")
    probe("press delete")
    until("nothing", lambda: target.text() == "", seen=target.text)


def check_lost(probe, target):
    """a session the user ends stays ended until it is asked for again"""
    target.close()
    getattr(approve, f"{DESKTOP}_stop")()
    until("the pictures to end", lambda: probe("rate 0.1")["ended"])
    for _ in range(2):
        answer = probe.ask("move 100 100")
        assert "the desktop session ended" in answer.get("error", ""), answer
    agree()
    probe("capture 30")
    probe("move 100 100")
    until("pictures again", lambda: colours(probe))


def check_pause(probe, target):
    """a pause keeps the session, asks nobody again, and does not bring back a closed one"""
    waits = []
    for n in range(5):
        probe("pause")
        until("the pictures to end", lambda: probe("rate 0.1")["ended"])
        probe(f"move {100 + n} 100")
        begun = time.monotonic()
        probe("capture 30")
        until("a picture", lambda: colours(probe))
        waits.append(round((time.monotonic() - begun) * 1000))
    note(f"a new start takes {waits} ms")
    assert sorted(waits)[2] < 1000, waits
    if DESKTOP not in ("kde", "gnome"):
        return
    target.close()
    probe("pause")
    closed = lambda: "ended" in probe.ask("move 100 100").get("error", "")  # noqa: E731
    for _ in range(3):
        if not closed():
            getattr(approve, f"{DESKTOP}_stop")()
            time.sleep(1)
    assert closed()
    answer = probe.ask("capture 30")
    assert "the desktop session ended" in answer.get("error", ""), answer
    # Asked for by the user again, and not by a task that goes on.
    agree()
    probe("capture 30")
    until("pictures again", lambda: colours(probe))


def sound_server():
    """A speaker that goes nowhere, whose sound is the microphone."""
    if not os.path.exists(os.path.join(os.environ["XDG_RUNTIME_DIR"], "pipewire-0")):
        for program in ("pipewire", "wireplumber"):
            subprocess.Popen([program], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.7)
    subprocess.Popen(["pipewire-pulse"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    pactl = lambda *args: subprocess.run(["pactl", *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)  # noqa: E731
    until("the sound server", lambda: pactl("info").returncode == 0)
    pactl("load-module", "module-null-sink", "sink_name=nowhere", "rate=48000")
    pactl("load-module", "module-remap-source", "master=nowhere.monitor", "source_name=echo")
    until("the speaker", lambda: pactl("set-default-sink", "nowhere").returncode == 0)
    until("the microphone", lambda: pactl("set-default-source", "echo").returncode == 0)
    time.sleep(0.5)


def recorded(seconds):
    """Records the speaker. Returns a function that gives when it was not silent."""
    path = os.path.join(TMP, "speaker.wav")
    command = ["parecord", "-d", "nowhere.monitor", "--format=s16le", "--channels=1", "--rate=48000",
               "--latency-msec=10", "--file-format=wav", path]
    recorder = subprocess.Popen(command, stderr=subprocess.DEVNULL)

    def finish():
        time.sleep(seconds)
        recorder.terminate()
        recorder.wait()
        with open(path, "rb") as file:
            samples = array.array("h", file.read()[44:][: 1 << 24])
        loud = [index for index, sample in enumerate(samples) if abs(sample) > 200]
        return (loud[-1] - loud[0]) / 48 if loud else 0

    return finish


def check_no_sound(probe, _):
    """without a sound server the error says so"""
    if os.path.exists(os.path.join(os.environ["XDG_RUNTIME_DIR"], "pipewire-0")):
        return note("there is one here")
    for command in ("tone 100", "listen 1"):
        assert "PipeWire" in probe.ask(command)["error"]


def check_speaker(probe, _):
    """playback stops at once, and says how much was heard"""
    sound_server()
    finish = recorded(0.4)
    time.sleep(0.3)
    probe("tone 3000")
    time.sleep(1)
    heard = probe("silence")
    audible = finish()
    note(f"heard {heard} ms by our count, {audible:.0f} ms on the recording")
    assert 700 < audible < 1200 and abs(heard - audible) < 60, (heard, audible)
    assert probe("silence") == 0
    finish = recorded(0.9)
    time.sleep(0.3)
    for _ in range(5):
        probe("tone 100")
    audible = finish()
    heard = probe("silence")
    note(f"in five parts: heard {heard} ms, {audible:.0f} ms on the recording")
    assert heard == 500 and abs(audible - 500) < 15, (heard, audible)


def check_microphone(probe, _):
    """the microphone arrives at the rate asked for, in short pieces"""
    for rate in (16000, 24000):
        probe("tone 2500")
        found = probe(f"listen 1.5 {rate}")
        probe("silence")
        note(found)
        assert 20 <= found["chunk_ms"]["min"] and found["chunk_ms"]["max"] <= 100, found
        assert abs(found["pitch"] - 440) < 25 and found["peak"] > 5000, found
        assert abs(found["seconds"] - 1.5) < 0.2, found


def check_keyring(probe, _):
    """keys are kept in the keyring, or refused if there is none"""
    if DESKTOP == "gnome":
        daemon = ["gnome-keyring-daemon", "--replace", "--unlock", "--components=secrets"]
        subprocess.run(daemon, input="test", text=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        assert probe("keyring") == {"was_empty": True, "kept": True, "deleted": True}
    else:
        error = probe.ask("keyring")["error"]
        assert "no keyring is running" in error and "key_env" in error, error


def check_shortcuts(probe, _):
    """global shortcuts are heard, or refused where there are none"""
    keys = ("super shift space", "ctrl alt escape", "super alt shift space")
    if DESKTOP == "gnome":
        # GNOME uses the first two of those itself.
        keys = ("super alt space", "super alt escape", "super alt shift space")
        approve.gnome_shortcuts()
    answer = probe.ask("shortcuts " + " ".join(key.replace(" ", "+") for key in keys))
    note(answer)
    if DESKTOP == "sway":
        assert "freesky toggle" in answer["error"], answer
        return
    assert answer["ok"], answer
    probe(f"press {keys[0]}")
    assert probe("pressed") == "Open"
    probe(f"press {keys[1]}")
    assert probe("pressed") == "Stop"
    probe(f"press {keys[2]}")
    assert probe("pressed") == "Mute"


def still_picture(probe):
    """What is really on the screen, from somebody else. Only wlroots lets anyone look."""
    path = os.path.join(TMP, "grim.ppm")
    subprocess.run(["grim", "-t", "ppm", path], check=True)
    with Image.open(path) as image:
        return image.convert("RGB")


def check_still(probe, target):
    """the last picture shows the last change, once everything is still"""
    rounds, late, pauses = int(os.environ.get("FREESKY_TEST_ROUNDS", 20)), [], []
    display = probe("displays")[0]
    x, y = map(float, target.place("lamp").split())
    for step in range(rounds):
        mark, drawn = target.mark(), len(target.commits())
        # Opening the list and closing it, too, but not with a key: GTK then shows the
        # focus and hides it three seconds later, in the middle of the next round.
        clicks = (1, 2, 0, 0)[step % 4]
        for _ in range(clicks):
            probe(f"click {target.place('tick')}")
            time.sleep(0.01 + 0.012 * (step % 5))
        if clicks:
            until("the click", lambda: len(target.events("ticked", since=mark)) == clicks, 20)
        else:
            probe(f"click {target.place('choice')}")
        time.sleep(0.3)
        target.settle()
        image, info = probe.picture(display["id"])
        times = target.commits()[drawn:]
        pauses += [after - before for before, after in zip(times, times[1:])]
        on = (target.events("ticked") or [{"on": False}])[-1]["on"]
        lamp = image.getpixel((int(x * image.width / display["bounds"]["w"]), int(y * image.height / display["bounds"]["h"])))
        wrong = not near(lamp, (255, 255, 0) if on else (64, 0, 64))
        if DESKTOP == "sway":
            wrong = wrong or ImageChops.difference(image, still_picture(probe)).getbbox()
        if wrong:
            late.append((step, clicks, info["seq"], info["age_ms"], wrong))
    note(f"{len(late)} of {rounds} were behind. Between two drawings of one change the application paused "
         f"up to {max(pauses, default=0):.0f} ms")
    assert not late, late


class Program:
    """A test program that is not the usual target."""

    def __init__(self, script, *args):
        self.log = os.path.join(TMP, f"program-{time.monotonic_ns()}.log")
        open(self.log, "w").close()
        self.process = subprocess.Popen([sys.executable, os.path.join(HERE, script), self.log, *args],
                                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.ready = until("the program", lambda: [e for e in self.events() if e["event"] == "ready"], 25)[-1]

    def events(self):
        with open(self.log) as log:
            return [json.loads(line) for line in log if line.endswith("\n")]

    def close(self):
        self.process.kill()
        self.process.wait()
        time.sleep(0.4)


def name_at(probe, x, y):
    found = probe(f"situation {x} {y}")["target"]
    return found and (found["name"] or f"({found['role']})")


def check_popups(probe, _):
    """what is open on top is found, and never what is behind it"""
    gtk3 = os.path.exists("/usr/lib/x86_64-linux-gnu/girepository-1.0/Gtk-3.0.typelib")
    cases = [("4", kind) for kind in ("dropdown", "popover", "inside", "menu", "entry")]
    cases += [("3", kind) for kind in ("dropdown", "menu", "entry")] if gtk3 else []
    expected = {"dropdown": {"Free", "Team", "Business"}, "popover": {"Copy link", "Mark as read"},
                "inside": {"Rename"}, "menu": {"First", "Second", "More"}, "entry": {"Insert Emoji"}}
    problems = []
    for version, kind in cases:
        program = Program("popups.py", *(["--gtk3"] if version == "3" else []))
        try:
            # The pointer changes what it is over, so it is there before the first picture.
            x, y = program.ready["places"][kind]
            probe(f"move {x} {y}")
            time.sleep(0.8)
            closed, _ = probe.picture()
            probe(f"click {x} {y} {'right' if kind == 'entry' else 'left'}")
            time.sleep(1.2)
            opened, _ = probe.picture()
            # Below the row of openers: a pressed button changes as well.
            row = int(program.ready["row"]) + 8
            box = ImageChops.difference(closed, opened).crop((0, row, *opened.size)).getbbox()
            assert box, f"GTK {version} {kind}: nothing opened"
            left, top, right, bottom = box[0] + 14, box[1] + row + 14, box[2] - 14, box[3] + row - 14
            inside = []
            # What is unknown may be asked again. What is wrong stays wrong.
            for _ in range(3):
                inside += [name_at(probe, left + (right - left) * i / 5, top + (bottom - top) * j / 9)
                           for i in range(6) for j in range(10)]
                if version == "3" or expected[kind] <= set(inside):
                    break
            outside = [name_at(probe, x, y) for x in (30, 400, 800, 1250) for y in (300, 520, 760)
                       if not (left - 30 < x < right + 30 and top - 30 < y < bottom + 30)]
            wrong = [name for name in inside if name and name.startswith("Delete ")]
            note(f"GTK {version} {kind}: inside {sorted({str(n) for n in inside})}, "
                 f"beside it {sum(n is None for n in outside)} of {len(outside)} unknown")
            if wrong:
                problems.append(f"GTK {version} {kind}: {len(wrong)} of {len(inside)} were behind it, {set(wrong)}")
            if version == "4" and not expected[kind] <= set(inside):
                problems.append(f"GTK {version} {kind}: {expected[kind] - set(inside)} not found")
            # One may miss the deadline on a busy machine. None may be something else.
            known = [name for name in outside if name]
            if version == "4" and (len(known) < len(outside) - 1 or not all(n.startswith("Delete ") for n in known)):
                problems.append(f"GTK {version} {kind}: beside it {outside}")
        finally:
            program.close()
    assert not problems, "; ".join(problems)


def check_names(probe, _):
    """every control has its name, asked as the core asks, before and after typing"""
    rounds = int(os.environ.get("FREESKY_TEST_ROUNDS", 12))
    make_room()
    program = Program("../tasks/form.py")
    try:
        time.sleep(1)
        # Some desktops have the application draw its own title bar.
        controls = [e for e in probe("elements 50")
                    if e["role"] in ("button", "check_box", "text_field") and e["name"] != "Close"]
        assert len(controls) == 6, controls
        middle = lambda e: (e["bounds"]["x"] + e["bounds"]["w"] / 2, e["bounds"]["y"] + e["bounds"]["h"] / 2)  # noqa: E731
        city = next(e for e in controls if e["name"] == "City")
        unknown, wrong, times = Counter(), [], []
        for phase in ("before typing", "right after typing", "three seconds later"):
            if phase == "right after typing":
                probe("click {} {}".format(*middle(city)))
                probe("type Roma")
            elif phase == "three seconds later":
                time.sleep(3)
            for _ in range(rounds):
                for control in controls:
                    answer = probe("situation {} {}".format(*middle(control)))
                    times.append(answer["target_ms"])
                    if not answer["target"]:
                        unknown[phase, control["name"]] += 1
                    elif answer["target"]["name"] != control["name"]:
                        wrong.append((control["name"], answer["target"]))
        times.sort()
        note(f"{sum(unknown.values())} of {len(times)} unknown, median {times[len(times) // 2]:.1f} ms, "
             f"p95 {times[int(len(times) * 0.95)]:.1f} ms, slowest {times[-1]:.1f} ms")
        assert not wrong, wrong
        # The deadline stays, so a starved machine may miss it now and then.
        assert sum(unknown.values()) <= (0.06 if load else 0.01) * len(times), unknown
    finally:
        program.close()


def check_context(probe, _):
    """a right click opens a menu that stays open, and an entry can be chosen by a click and with keys"""
    gtk3 = os.path.exists("/usr/lib/x86_64-linux-gnu/girepository-1.0/Gtk-3.0.typelib")
    problems = []
    for version in ("4", "3") if gtk3 else ("4",):
        program = Program("context.py", *(["--gtk3"] if version == "3" else []))
        try:
            x, y = program.ready["at"]
            used = lambda: [e["name"] for e in program.events() if e["event"] == "used"]  # noqa: E731
            is_open = lambda: ([e["open"] for e in program.events() if e["event"] == "menu"] or [False])[-1]  # noqa: E731
            for way in ("click", "keys", "escape"):
                label = f"GTK {version}, {way}"
                # Already where it will be, so that the pointer is no part of what changes.
                probe(f"move {x} {y}")
                time.sleep(0.6)
                closed, _ = probe.picture()
                count = len(used())
                probe(f"click {x} {y} right")
                # As long as a model thinks.
                time.sleep(2.5)
                if not is_open():
                    problems.append(f"{label}: the menu is not open after 2.5 s")
                    continue
                opened, _ = probe.picture()
                # Only around the pointer: some desktops change something elsewhere meanwhile.
                left, top = x - 80, y - 10
                box = ImageChops.difference(closed, opened).crop((left, top, x + 220, y + 200)).getbbox()
                assert box, f"{label}: the menu is not in the picture"
                box = (box[0] + left, box[1] + top, box[2] + left, box[3] + top)
                if way == "click":
                    # Three rows of one height: the middle is the second.
                    probe(f"click {(box[0] + box[2]) // 2} {(box[1] + box[3]) // 2}")
                elif way == "keys":
                    # GTK 4 has the first entry chosen already, GTK 3 none.
                    for key in ("down",) * (1 if version == "4" else 2) + ("enter",):
                        probe(f"press {key}")
                        time.sleep(0.15)
                else:
                    probe("press escape")
                time.sleep(0.8)
                got = used()[count:]
                note(f"{label}: menu {box}, chosen {got}, open afterwards {is_open()}")
                if got != ([] if way == "escape" else ["Beta"]) or is_open():
                    problems.append(f"{label}: chosen {got}, open afterwards {is_open()}")
                    probe("press escape")
        finally:
            program.close()
    assert not problems, "; ".join(problems)


SUITES |= {
    "popups": [check_popups],
    "context": [check_context],
    "names": [check_names],
    "still": [check_still],
    "audio": [check_no_sound, check_speaker, check_microphone],
    "services": [check_keyring, check_shortcuts],
    "access": [check_elements, check_focus, check_window],
    "apps": [check_open, check_excluded],
    "typing": [check_clipboard, check_layout],
    "lost": [check_lost],
    "pause": [check_pause],
}


def note(text):
    print(f"       {text}", flush=True)


def install():
    """Portals only know applications that have a .desktop file and exist."""
    folder = os.path.expanduser("~/.local/share/applications")
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "org.freesky.Probe.desktop"), "w") as entry:
        entry.write(f"[Desktop Entry]\nType=Application\nName=FreeSky probe\nExec={os.path.abspath(PROBE)}\n")
    time.sleep(0.5)


def main():
    failures = 0
    install()
    probe = Probe()
    print(probe("info")["capabilities"], flush=True)
    if not {"audio"} >= set(sys.argv[1:]):
        agree()
        probe("capture 30")
    target = Target() if not {"displays", "audio", "services", "popups", "names", "context"} >= set(sys.argv[1:]) else None
    time.sleep(0.5)
    busy = [sys.executable, "-c", "while True: pass"]
    load.extend(subprocess.Popen(busy) for _ in range(int(os.environ.get("FREESKY_TEST_LOAD", 0))))
    for name in sys.argv[1:]:
        for check in SUITES[name]:
            make_room("enable")
            try:
                check(probe, target)
                print(f"  ok   {name}: {check.__doc__}", flush=True)
            except Exception as error:
                failures += 1
                print(f"  FAIL {name}: {check.__doc__}: {error}", flush=True)
                traceback.print_tb(error.__traceback__)
                if probe.process.poll() is not None:
                    break
                probe.ask("release")
    for busy in load:
        busy.kill()
    if target:
        target.close()
    probe.close()
    print(f"{failures} failed" if failures else "all passed", flush=True)
    sys.exit(bool(failures))


main()
