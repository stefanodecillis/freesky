#!/usr/bin/env python3
"""Working inside a browser that lies behind the window somebody types in all the time.

    scripts/dev.sh tests/desktop/sway.sh tests/desktop/inside.py [CHECK...]
    scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/inside.py [CHECK...]
"""
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time

from PIL import Image

import approve

HERE = os.path.dirname(os.path.abspath(__file__))
PROBE = os.environ.get("FREESKY_PROBE", os.path.join(HERE, "../../target/debug/examples/freesky-probe"))
DESKTOP = os.environ["XDG_CURRENT_DESKTOP"].lower()
TMP = tempfile.mkdtemp(prefix="freesky-inside-")
QUIET = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
TEXT = "Grüße, 5 € für 你好"

PAGE = """<!doctype html><meta charset=utf-8><title>NAME</title><style>body{margin:0;font:16px sans-serif}
.a{position:absolute;box-sizing:border-box}#box{left:400px;top:20px;width:100px;height:100px;background:#c00}
#menu .in{display:none}#menu:hover .in{display:block}</style>
<button class=a style="left:20px;top:20px;width:140px;height:40px" id=b>Pay now</button>
<input class=a style="left:20px;top:80px;width:240px;height:30px" id=t aria-label="Your name">
<input class=a type=password style="left:20px;top:120px;width:240px;height:30px" id=p aria-label="Password">
<input class=a type=checkbox id=c style="left:20px;top:170px;width:20px;height:20px;margin:0" aria-label="I agree">
<select class=a style="left:20px;top:210px;width:200px;height:30px" id=s aria-label="Plan">
<option>Free<option>Team<option>Business<option>Enterprise</select>
<input type=range class=a style="left:20px;top:260px;width:240px;margin:0" id=r min=0 max=100 value=0>
<div class=a id=box></div>
<div class=a id=menu style="left:400px;top:140px;width:120px;height:30px;background:#ccc">menu<div class=in>item</div></div>
<div class=a id=long style="left:20px;top:300px;width:300px;height:100px;overflow:auto"><div style="height:2000px">x</div></div>
<button class=a style="left:400px;top:200px;width:140px;height:40px" id=ask onclick="answer=confirm('Delete this?')">Delete</button>
<a class=a style="left:400px;top:250px" href="other.html" target=_blank id=link>another page</a>
<iframe class=a style="left:400px;top:290px;width:200px;height:80px;border:5px solid" srcdoc="<button
style='position:absolute;left:10px;top:10px;width:120px;height:30px'>Inner</button>"></iframe>
<button class=a style="left:400px;top:390px;width:140px;height:40px"><span role=img aria-label=bin
style="display:inline-block;width:100px;height:20px;background:#888"></span></button>
<label class=a style="left:20px;top:420px" id=lab><span>Remember me</span> <input type=checkbox id=m></label>
<div class=a id=shut style="left:20px;top:460px;width:240px;height:36px"></div>
<button class=a style="left:400px;top:440px;width:140px;height:30px" onclick="window.open('other.html','x','width=300,height=300')">
Pop up</button><div class=a style="left:0;top:2000px;height:1px;width:1px"></div>
<script>const root=shut.attachShadow({mode:'closed'});
root.innerHTML='<input type=password aria-label="Hidden secret" style="width:200px;height:28px">';
// A page that lies about itself.
Document.prototype.elementFromPoint=()=>document.getElementById('box');Element.prototype.closest=()=>null;
let n=0,answer=null;b.onclick=()=>{n++;box.style.background=n%2?'#0000cc':'#cc0000'};
// What the test cannot see from outside: the state, in the title.
setInterval(()=>document.title='NAME '+JSON.stringify([n,t.value,p.value.length,c.checked,s.value,+r.value,
Math.round(document.getElementById('long').scrollTop),getComputedStyle(menu.querySelector('.in')).display,answer]),50)</script>"""


def until(what, f, seconds=5.0):
    end = time.monotonic() + seconds
    while True:
        value = f()
        if value:
            return value
        assert time.monotonic() < end, f"never happened: {what}"
        time.sleep(0.03)


def events(log, *kinds):
    try:
        with open(log) as lines:
            seen = [json.loads(line) for line in lines if line.endswith("\n")]
    except FileNotFoundError:
        return []
    return [event for event in seen if not kinds or event["event"] in kinds]


class Probe:
    def __init__(self):
        self.process = subprocess.Popen([PROBE, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def ask(self, line):
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())

    def __call__(self, line):
        answer = self.ask(line)
        assert answer["ok"], f"{line!r}: {answer['error']}"
        return answer["value"]

    def close(self):
        self.process.stdin.close()
        self.process.wait(20)


class Browser:
    """The user's, with a page of theirs open. `asks`: it has the switch on, as a person would have it."""

    def __init__(self, name="Theirs", door=True, asks=False):
        self.profile = tempfile.mkdtemp(prefix="profile-", dir=TMP)
        self.page = os.path.join(self.profile, "page.html")
        for page, title in ((self.page, name), (os.path.join(self.profile, "other.html"), "Other")):
            with open(page, "w") as out:
                out.write(PAGE.replace("NAME", title))
        more = ["--remote-debugging-port=0"] if door and not asks else []
        if asks:
            with open(os.path.join(self.profile, "Local State"), "w") as state:
                json.dump({"devtools": {"remote_debugging": {"user-enabled": True}}}, state)
        self.process = subprocess.Popen(
            ["chromium", "--ozone-platform=wayland", "--no-sandbox", "--no-first-run", "--disable-gpu",
             "--password-store=basic", f"--user-data-dir={self.profile}", *more, "file://" + self.page], **QUIET)
        until("the browser", lambda: os.path.islink(os.path.join(self.profile, "SingletonLock")), 20)
        if door or asks:
            until("its door", lambda: os.path.exists(os.path.join(self.profile, "DevToolsActivePort")), 20)
        time.sleep(2.5)

    def close(self):
        self.process.terminate()
        self.process.wait(10)


class User:
    """Fills the screen with a window and types in it until the end."""

    def __init__(self):
        self.log = os.path.join(TMP, f"user-{time.monotonic_ns()}")
        self.window = subprocess.Popen(
            [sys.executable, os.path.join(HERE, "target.py"), self.log, "--app-id", "org.user.Window"], **QUIET)
        ready = until("the user's window", lambda: events(self.log, "ready"), 20)[-1]
        self.hands = Probe()
        if DESKTOP in ("kde", "gnome"):
            getattr(approve, DESKTOP)()
        self.hands("capture 5")
        x, y = ready["places"]["entry"]
        self.hands(f"click {ready['origin'][0] + x} {ready['origin'][1] + y}")
        time.sleep(0.4)
        self.before, self.typed, self.goes_on = len(events(self.log)), "", True
        self.thread = threading.Thread(target=self.type)
        self.thread.start()

    def type(self):
        while self.goes_on:
            letter = "abcdefghijklmnopqrstuvwxyz"[len(self.typed) % 26]
            self.hands(f"type {letter}")
            self.typed += letter
            time.sleep(0.12)

    def close(self):
        """Says what they would have noticed."""
        self.goes_on = False
        self.thread.join()
        time.sleep(0.5)
        since = events(self.log)[self.before:]
        self.window.terminate()
        self.hands.close()
        texts = [event["text"] for event in since if event["event"] == "text"]
        assert (texts or [""])[-1] == self.typed, f"{len(self.typed)} letters typed, {(texts or [''])[-1]!r} arrived"
        lost = sum(event["event"] == "active" and not event["active"] for event in since)
        assert not lost, f"their window lost the keyboard {lost} times"
        strange = {event["event"] for event in since} - {"text", "key", "key-up", "ready", "active"}
        assert not strange, f"something else arrived there: {sorted(strange)}"
        return len(self.typed)


class Inside:
    """The agent, in the page."""

    def __init__(self, probe, name="chromium"):
        self.probe = probe
        self.window = probe(f"inside {name}")
        self.notes = lambda: probe("notes")

    def state(self):
        title = self.probe("active")["title"]
        return json.loads(title[title.index("["):]) if "[" in title else None

    def has(self, what, index, value):
        until(f"{what}, {self.state()}", lambda: (self.state() or [None] * 9)[index] == value, 3)

    def go(self, address):
        self.probe("press mod l")
        self.probe(f"type {address}")
        self.probe("press enter")
        until("the page", lambda: self.state() is not None, 5)

    def picture(self):
        """As the core does it: it looks, then looks away."""
        path = os.path.join(TMP, "frame.ppm")
        self.probe("capture 30")
        self.probe(f"frame {path}")
        self.probe("pause")
        return Image.open(path).convert("RGB")


def look(inside, x, y):
    return inside.picture().getpixel((x, y))


def near(a, b):
    return all(abs(x - y) < 30 for x, y in zip(a, b))


def check_work(probe):
    """everything one does in a page, while somebody types in the window over it"""
    browser, user = Browser(), None
    # The first time the desktop asks, in a window that has to have the keyboard.
    Inside(probe)
    probe("leave")
    try:
        user = User()
        time.sleep(3)  # A covered window is put to sleep only after a while.
        inside = Inside(probe)
        assert inside.window["app_name"].lower().startswith("chromium"), inside.window
        [display] = probe("displays")
        assert display["bounds"]["w"] > 600 and display["bounds"]["x"] == 0, display
        inside.go("file://" + browser.page)
        for turn in range(3):
            probe("click 90 40")
            inside.has("a click", 0, turn + 1)
            seen = look(inside, 450, 70)
            assert near(seen, (0, 0, 204) if turn % 2 == 0 else (204, 0, 0)), f"an old picture: {seen}"
        at = probe("at 90 40")
        assert (at["role"], at["name"], at["enabled"]) == ("button", "Pay now", True), at
        probe("click 100 95")
        probe(f"type {TEXT}")
        inside.has("text", 1, TEXT)
        focus = probe("focused")
        assert (focus["role"], focus["name"]) == ("text_field", "Your name"), focus
        probe("press mod a")
        probe("type x")
        inside.has("text over a selection", 1, "x")
        probe("press tab")
        until("the next field", lambda: probe("focused")["role"] == "password_field", 2)
        probe("type secret")
        inside.has("a password", 2, 6)
        probe("click 30 180")
        inside.has("a check box", 3, True)
        probe("click 100 225")
        until("the entries", lambda: "Free | Team | Business | Enterprise" in inside.notes(), 2)
        probe("type Bus")
        probe("press enter")
        inside.has("a list", 4, "Business")
        assert "A list is open" not in inside.notes()
        probe("drag 28 268 200 268")
        assert until("a drag", lambda: inside.state()[5] > 40, 3)
        probe("scroll 100 350 0 3")
        assert until("scrolling", lambda: inside.state()[6] > 100, 3)
        probe("move 450 150")
        inside.has("hovering", 7, "block")
        # What an icon, a label and a closed component belong to, whatever the page says about itself.
        assert probe("at 440 410")["role"] == "button", probe("at 440 410")
        assert probe("at 60 430")["role"] == "check_box", probe("at 60 430")
        hidden = probe("at 60 476")
        assert (hidden["role"], hidden["name"]) == ("password_field", "Hidden secret"), hidden
        probe("click 60 476")
        focus = probe("focused")
        assert (focus["role"], focus["name"]) == ("password_field", "Hidden secret"), focus
        # The same once the page itself is scrolled.
        probe("scroll 700 300 0 1")
        until("the page to scroll", lambda: (probe("at 90 40") or {}).get("name") != "Pay now", 2)
        moved = until("the button elsewhere", lambda: next((y for y in range(0, 40, 4) if (probe(f"at 440 {410 - 100 + y - 20}")
                                                            or {}).get("role") == "button"), None) is not None, 2)
        assert moved
        probe("press home")
        probe("click 700 300")
        probe("press home")
        until("the top of the page", lambda: (probe("at 90 40") or {}).get("name") == "Pay now", 3)
        # The page glides to its place.
        until("the button in a frame", lambda: ((e := probe("at 460 320")) or {}).get("name") == "Inner"
              and e["role"] == "button", 3)
        note(f"the user typed {user.close()} letters, all is well")
        user = None
    finally:
        probe("leave")
        user and user.close()
        browser.close()


def check_browser(probe):
    """what belongs to the browser and not to the page"""
    browser = Browser()
    try:
        inside = Inside(probe)
        assert "2 \"FreeSky\" (this one)" in inside.notes() and "1 \"Theirs" in inside.notes(), inside.notes()
        inside.go("file://" + browser.page)
        probe("click 470 220")
        until("the question", lambda: "Delete this?" in inside.notes(), 3)
        focus = probe("focused")
        assert (focus["role"], focus["name"]) == ("button", "Delete this?"), focus
        assert "waits" in probe.ask("click 90 40")["error"]
        inside.picture()  # There still is one.
        probe("press enter")
        inside.has("the answer", 8, True)
        probe("click 470 220")
        until("the question", lambda: "Delete this?" in inside.notes(), 3)
        probe("press escape")
        inside.has("the answer", 8, False)
        # A page it opens lies over the first, and that is where one goes on.
        probe("click 440 258")
        until("the other page", lambda: probe("active")["title"].startswith("Other"), 5)
        probe("click 90 40")
        inside.has("a click there", 0, 1)
        probe("press mod w")
        until("the page before", lambda: not probe("active")["title"].startswith("Other"), 3)
        inside.has("the page before", 0, 0)
        # What it opens in a window of its own comes as a tab, or it would lie on the user's screen.
        count = windows()
        probe("click 470 455")
        until("the page it opened", lambda: probe("active")["title"].startswith("Other"), 5)
        assert windows() == count, "a window opened on the user's screen"
        probe("press mod w")
        until("the page before", lambda: not probe("active")["title"].startswith("Other"), 3)
        # In the address bar nothing reaches the page, whose field still has the focus.
        probe("click 100 95")
        probe("press mod l")
        for keys in ("mod v", "mod enter"):
            assert "address bar" in probe.ask(f"press {keys}")["error"], keys
            probe("release")  # As the core does after a step that failed.
        probe("press shift a")
        assert 'It has "A"' in inside.notes(), inside.notes()
        probe("press escape")
        inside.has("nothing in the field", 1, "")
        inside.go("file://" + os.path.join(browser.profile, "other.html"))
        until("the other address", lambda: probe("active")["title"].startswith("Other"), 5)
        probe("press alt left")
        until("the page before", lambda: not probe("active")["title"].startswith("Other"), 5)
        # The user's own tab: one can go there, and it stays.
        probe("press mod 1")
        inside.has("the user's page", 0, 0)
        assert "this tab is the user's" in probe.ask("press mod w")["error"]
        for keys in ("mod p", "mod f", "menu"):
            assert "whole_screen" in probe.ask(f"press {keys}")["error"], keys
        assert "whole_screen" in probe.ask("click 90 40 right")["error"]
        probe("press mod t")
        assert "address bar. It is empty" in inside.notes()
        assert "could not open" in probe_enter(probe, "type nothing.invalid")
    finally:
        probe("leave")
        browser.close()


def windows():
    if DESKTOP == "sway":
        text = subprocess.run(["swaymsg", "-r", "-t", "get_tree"], capture_output=True, text=True).stdout
        return text.count('"app_id": "chromium"')
    if DESKTOP == "hyprland":
        return subprocess.run(["hyprctl", "-j", "clients"], capture_output=True, text=True).stdout.count('"address"')
    return None


def probe_enter(probe, line):
    probe(line)
    return probe.ask("press enter").get("error", "")


def outputs():
    """Displays the user could find."""
    if DESKTOP == "sway":
        text = subprocess.run(["swaymsg", "-r", "-t", "get_outputs"], capture_output=True, text=True).stdout
    elif DESKTOP == "hyprland":
        text = subprocess.run(["hyprctl", "-j", "monitors"], capture_output=True, text=True).stdout
    else:
        return []
    return sorted(output["name"] for output in json.loads(text))


def check_after(probe):
    """what is left when it has gone: nothing of its own, everything of the user's"""
    before = outputs()
    whole = probe("displays")
    browser = Browser()
    try:
        for _ in range(2):
            inside = Inside(probe)
            assert len(probe("displays")) == 1 and probe("displays") != whole
            probe("leave")
            assert probe("displays") == whole and outputs() == before
        inside = Inside(probe)
        assert "3 \"" not in inside.notes(), f"empty tabs were left: {inside.notes()}"
        inside.go("file://" + browser.page)
        probe("leave")
        inside = Inside(probe)
        assert "3 \"FreeSky\" (this one)" in inside.notes(), f"a page it has found goes on being there: {inside.notes()}"
        probe("leave")
        if before:
            # Even if it dies, the window comes back.
            other = Probe()
            Inside(other)
            assert outputs() != before
            other.process.send_signal(signal.SIGKILL)
            until("the end of the display", lambda: outputs() == before, 5)
    finally:
        probe("leave")
        browser.close()


def check_end(probe):
    """the browser is closed meanwhile"""
    browser = Browser()
    Inside(probe)
    browser.close()
    until("an error", lambda: not probe.ask("capture 10")["ok"], 5)
    error = probe.ask("capture 10")["error"]
    assert "closed" in error, error
    probe("leave")
    assert probe("displays")


def check_refusal(probe):
    """where there is no way in, it says what the user can do"""
    browser = Browser(door=False)
    try:
        error = probe.ask("inside chromium")["error"]
        assert "chrome://inspect" in error, error
        if DESKTOP != "sway":
            error = probe.ask("inside Text Editor")["error"]
            assert "only work inside a browser" in error, error
        assert "no application called" in probe.ask("inside no such thing")["error"]
    finally:
        browser.close()


def check_question(probe):
    """Sway only: the browser asks its user first, and nobody else can say yes"""
    if DESKTOP != "sway":
        return note("not on this desktop")
    browser, hands = Browser(asks=True), Probe()
    hands("capture 5")

    def enter():
        answers = []
        thread = threading.Thread(target=lambda: answers.append(probe.ask("inside chromium")), daemon=True)
        thread.start()
        time.sleep(2.5)
        assert not answers, f"it went in without a yes: {answers}"
        return thread, answers

    # The browser does not describe this box. These are its places in a window of 1280x800.
    places = {"Cancel": "697 333", "Allow": "791 333"}

    def answer(name, thread):
        hands(f"click {places[name]}")
        thread.join(8)
        assert not thread.is_alive(), f"{name} was not heard"

    try:
        thread, answers = enter()
        answer("Cancel", thread)
        assert answers and "has not allowed it" in answers[0]["error"], answers
        thread, answers = enter()
        answer("Allow", thread)
        assert answers and answers[0]["ok"], answers
        probe("leave")
        # It is remembered for as long as FreeSky keeps the connection.
        begun = time.monotonic()
        probe("inside chromium")
        assert time.monotonic() - begun < 2.5
    finally:
        hands.close()
        browser.close()


def install(name, command):
    folder = os.path.join(os.environ["HOME"], ".local/share/applications")
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, f"{name}.desktop"), "w") as entry:
        entry.write(f"[Desktop Entry]\nType=Application\nName={name.rsplit('.', 1)[1]}\nExec={command}\n")


def check_seat(probe):
    """Sway only: any application, with a pointer and a keyboard of the agent's own"""
    if DESKTOP != "sway":
        return note("not on this desktop")
    log, paper = os.path.join(TMP, "form"), os.path.join(TMP, "note.txt")
    target = os.path.join(HERE, "target.py")
    install("org.freesky.Form", f"python3 {target}")
    open(paper, "w").close()
    form = [sys.executable, target, log, "--app-id", "org.freesky.Form", "--windowed", "800x420"]
    early = subprocess.Popen(form, **QUIET)
    until("the form", lambda: events(log, "ready"), 20)
    error = probe.ask("inside Form")["error"]
    assert "was opened before" in error, error
    early.kill()
    early.wait()
    form = subprocess.Popen(form, **QUIET)
    editor = subprocess.Popen(["gnome-text-editor", "-s", paper], env={**os.environ, "GTK_USE_PORTAL": "0"}, **QUIET)
    until("the form", lambda: events(log, "ready"), 20)
    time.sleep(2)
    before, user = outputs(), User()
    places = {}
    try:
        probe("inside Form")
        until("its new size", lambda: events(log, "ready")[-1]["size"][0] > 1000, 5)
        # Nothing has been clicked yet. If this went to the user, they would find it in their text.
        probe("type x")
        origin = probe("active")["bounds"]
        ready = events(log, "ready")[-1]
        # The frame around it is Sway's, and its own size is known.
        left, top = origin["x"] + (origin["w"] - ready["size"][0]) / 2, origin["y"] + origin["h"] - ready["size"][1]
        places = {name: f"{left + x:.0f} {top + y:.0f}" for name, (x, y) in ready["places"].items()}
        for turn in range(3):
            probe(f"click {places['button']}")
            until("a click", lambda: len(events(log, "clicked")) == turn + 1, 2)
        probe("capture 10")
        probe("pause")
        until("its name", lambda: (probe(f"at {places['button']}") or {}).get("name") == "Press me", 2)
        probe(f"click {places['entry']}")
        probe("press mod a")
        probe(f"type {TEXT}")
        until("the text", lambda: events(log, "text")[-1]["text"] == TEXT, 3)
        probe(f"click {places['tick']}")
        until("the tick", lambda: events(log, "ticked"), 2)
        probe(f"click {places['choice']}")
        time.sleep(0.5)
        probe("press down")
        probe("press enter")
        until("the choice", lambda: events(log, "chosen"), 2)
        path = os.path.join(TMP, "frame.ppm")
        probe("capture 30")
        probe(f"frame {path}")
        probe("pause")
        assert Image.open(path).size == (1280, 800)
        # Straight on to another application.
        probe("leave")
        probe("inside Text Editor")
        time.sleep(0.5)
        middle = "{x:.0f} {y:.0f}".format(**dict(zip("xy", (lambda b: (b["x"] + b["w"] / 2, b["y"] + b["h"] / 2))(
            probe("active")["bounds"]))))
        probe(f"click {middle}")
        probe(f"type {TEXT}")
        probe("press mod s")
        until("the file", lambda: open(paper).read().strip() == TEXT, 4)
        probe("press mod shift s")
        time.sleep(1.5)  # Its dialog opens, and must not open where the user is.
        probe("press escape")
        probe("leave")
        assert outputs() == before, outputs()
        tree = subprocess.run(["swaymsg", "-r", "-t", "get_workspaces"], capture_output=True, text=True).stdout
        assert len(json.loads(tree)) == 1, "the windows are not back where they were"
        note(f"the user typed {user.close()} letters, all is well")
        user = None
    finally:
        probe("leave")
        user and user.close()
        form.kill()
        editor.kill()


CHECKS = {name.removeprefix("check_"): check for name, check in list(globals().items()) if name.startswith("check_")}


def note(text):
    print("     ", text, flush=True)


def main():
    chosen = sys.argv[1:] or list(CHECKS)
    failed = 0
    asked = approve.share("FreeSky - Chromium") if DESKTOP in ("gnome", "kde") else []
    for name in chosen:
        probe = Probe()
        try:
            begun = time.monotonic()
            CHECKS[name](probe)
            print(f"ok     {name}: {CHECKS[name].__doc__} ({time.monotonic() - begun:.0f} s)", flush=True)
        except Exception as error:  # noqa: BLE001
            failed += 1
            print(f"FAILED {name}: {type(error).__name__}: {error}", flush=True)
        finally:
            probe.close()
            subprocess.run(["pkill", "chromium"], check=False)
            time.sleep(0.5)
    if DESKTOP in ("gnome", "kde"):
        note(f"the desktop asked {len(asked)} times which window to share")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
