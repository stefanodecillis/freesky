#!/usr/bin/env python3
"""What is special about the agent's own desktop: what opens there, and what is left of it.

    scripts/dev.sh tests/desktop/sway.sh tests/desktop/own.py [CHECK...]
    scripts/dev.sh --image browser tests/desktop/sway.sh tests/desktop/own.py       with a browser as well
"""
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
PROBE = os.environ.get("FREESKY_PROBE", os.path.join(HERE, "../../target/debug/examples/freesky-probe"))
RUNTIME = os.environ["XDG_RUNTIME_DIR"]
APPS = os.path.join(os.environ["HOME"], ".local/share/applications")
MARK = b"FREESKY_OWN_DESKTOP="


class Probe:
    def __init__(self, *args):
        self.process = subprocess.Popen([PROBE, *args, "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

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


def install(name, command, **more):
    os.makedirs(APPS, exist_ok=True)
    with open(os.path.join(APPS, f"org.freesky.{name}.desktop"), "w") as entry:
        entry.write(f"[Desktop Entry]\nType=Application\nName=Test {name}\nExec={command}\n")
        entry.writelines(f"{key}={value}\n" for key, value in more.items())


def there(probe):
    """What Sway says of the windows on the agent's desktop."""
    sock = probe("environment")["SWAYSOCK"]
    tree = json.loads(subprocess.run(["swaymsg", "-s", sock, "-t", "get_tree"], capture_output=True, text=True).stdout)

    def walk(node):
        if node.get("pid"):
            yield node["app_id"]
        for child in node["nodes"] + node["floating_nodes"]:
            yield from walk(child)

    return sorted(walk(tree))


def marked():
    """The programs that belong to an agent's desktop."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if MARK in open(f"/proc/{pid}/environ", "rb").read():
                found.append(open(f"/proc/{pid}/comm").read().strip())
        except OSError:
            pass
    return sorted(found)


def users_things():
    """What programs of the user's session have put where they find each other."""
    found = {}
    for folder, _, names in os.walk(RUNTIME):
        if "/freesky-desktop-" in folder:
            continue
        for name in names:
            path = os.path.join(folder, name)
            found[path] = os.lstat(path).st_ino
    return found


def sway():
    """The one that belongs to the agent. The user may have one as well."""
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if open(f"/proc/{pid}/comm").read() == "sway\n" and MARK in open(f"/proc/{pid}/environ", "rb").read():
                return int(pid)
        except OSError:
            pass


def folders():
    return [name for name in os.listdir(RUNTIME) if name.startswith("freesky-desktop-")]


def check_twice():
    """an application that is open at the user's opens there a second time"""
    outside = subprocess.Popen(["gnome-text-editor", "--new-window"], stderr=subprocess.DEVNULL)
    time.sleep(3)
    probe = Probe("--own")
    probe("open Text Editor")
    assert there(probe) == ["org.gnome.TextEditor"]
    probe("open Calculator")
    assert there(probe) == ["org.gnome.Calculator", "org.gnome.TextEditor"]
    assert probe("active")["app_name"] == "Calculator"
    probe("open Text Editor")
    assert probe("active")["app_name"] == "Text Editor" and len(there(probe)) == 2, "it was opened once more"
    outside.kill()
    return probe


def check_handover():
    """what only tells a running program to open a window is noticed, and said"""
    install("Handover", "true")
    install("Boxed", "/usr/bin/flatpak run org.freesky.Boxed")
    probe = Probe("--own")
    began = time.monotonic()
    answer = probe.ask("open Test Handover")
    assert not answer["ok"] and "on the user's desktop already" in answer["error"], answer
    assert time.monotonic() - began < 7
    answer = probe.ask("open Test Boxed")
    assert not answer["ok"] and "Flatpak" in answer["error"], answer
    answer = probe.ask("open Nonsense")
    assert "no application called Nonsense" in answer["error"], answer
    return probe


def check_apart():
    """its programs know nothing of the user's session"""
    out = tempfile.mktemp()
    install("Environment", f'sh -c "env > {out}; busctl --user list --no-legend > {out}.bus; sleep 9"', Terminal="true")
    keys = {"SSH_AUTH_SOCK": "/keys", "GNOME_KEYRING_CONTROL": "/ring", "NIRI_SOCKET": "/niri", "GTK_A11Y": "none"}
    os.environ.update(keys)
    probe = Probe("--own")
    for name in keys:
        del os.environ[name]
    probe("open Test Environment")
    time.sleep(1)
    known = dict(line.rstrip("\n").split("=", 1) for line in open(out) if "=" in line)
    for name in ("WAYLAND_DISPLAY", "SWAYSOCK", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"):
        assert "freesky-desktop-" in known[name], (name, known.get(name))
    assert not {"DISPLAY", "AT_SPI_BUS_ADDRESS", "HYPRLAND_INSTANCE_SIGNATURE", *keys} & known.keys(), known
    names = {line.split()[0] for line in open(f"{out}.bus")}
    assert "org.a11y.Bus" in names, names
    assert not {n for n in names if "secrets" in n or "portal" in n or "dconf" in n or "gvfs" in n}, names
    return probe


def check_end():
    """nothing is left of it, neither when it is closed nor when FreeSky is killed"""
    install("Nap", 'sh -c "setsid sleep 1000 & sleep 1000"', Terminal="true")
    for how in ("closed", "killed"):
        probe = Probe("--own")
        probe("open Text Editor")
        probe("open Test Nap")
        assert {"sleep", "sway", "dbus-daemon"} <= set(marked()), marked()
        if how == "closed":
            probe.close()
            assert not marked() and not folders(), (marked(), folders())
            continue
        probe.process.send_signal(signal.SIGKILL)
        probe.process.wait()
        time.sleep(1.5)
        # A program without a window does not notice. The next FreeSky takes it away.
        assert set(marked()) <= {"sleep"}, marked()
        probe = Probe()
        probe("info")
        time.sleep(1.5)
        assert not marked() and not folders(), (marked(), folders())
        probe.close()


def check_again():
    """if Sway crashes, there is a new one for the next task"""
    probe = Probe("--own")
    for _ in range(3):
        probe("open Calculator")
        os.kill(sway(), signal.SIGKILL)
        # At once, while the first is still being put away.
        probe("switch user")
        probe("switch own")
        assert there(probe) == [], there(probe)
        probe("open Text Editor")
        time.sleep(2.5)
        assert there(probe) == ["org.gnome.TextEditor"] and len(folders()) == 1, (there(probe), folders())
    return probe


def check_users_session():
    """nothing in the user's session is any different afterwards"""
    names = "import gi; gi.require_version('Atspi', '2.0'); from gi.repository import Atspi; " \
            "d = Atspi.get_desktop(0); print([d.get_child_at_index(i).get_name() for i in range(d.get_child_count())])"
    window = subprocess.Popen(["gnome-calculator"], stderr=subprocess.DEVNULL)

    def seen():
        done = subprocess.run(["python3", "-c", names], capture_output=True, text=True)
        return done.stdout or done.stderr

    end = time.monotonic() + 15
    while "gnome-calculator" not in seen():
        assert time.monotonic() < end, f"only {seen()}"
    before = users_things()
    probe = Probe("--own")
    probe("capture 5")
    for name in ("Text Editor", "Calculator"):
        probe(f"open {name}")
    assert len(probe("elements")) > 5
    during = users_things()
    probe.close()
    after = users_things()
    assert before == during == after, (before.items() ^ during.items(), before.items() ^ after.items())
    assert "gnome-calculator" in seen(), "nobody can read the user's windows any more"
    window.kill()


def check_browser():
    """a browser that is open at the user's opens there with a profile of its own"""
    page = tempfile.mktemp(suffix=".html")
    with open(page, "w") as file:
        file.write("<title>0</title><input id=i autofocus style='position:fixed;inset:0;width:100%;height:90%'>"
                   "<script>let n=0;(function f(){n++;requestAnimationFrame(f)})();"
                   "setInterval(()=>{document.title=`fps ${n} text ${i.value}`;n=0},1000)</script>")
    command = "chromium --no-sandbox"  # Containers do not let it build its own.
    outside = subprocess.Popen([*command.split(), "--no-first-run", "about:blank"], stderr=subprocess.DEVNULL)
    time.sleep(4)
    install("Browser", f"{command} --app=file://{page}")
    probe = Probe("--own")
    probe("capture 10")
    probe("open Test Browser")
    time.sleep(3)
    probe("click 600 500")
    probe("type Perché no? 你好")
    time.sleep(2.2)
    title = probe("active")["title"]
    assert "text Perché no? 你好" in title and int(title.split()[1]) > 50, title
    assert probe("focused")["role"] == "text_field", probe("focused")
    outside.kill()
    return probe


CHECKS = {"twice": check_twice, "handover": check_handover, "apart": check_apart, "users": check_users_session,
          "end": check_end, "again": check_again} | ({"browser": check_browser} if shutil.which("chromium") else {})
failures = 0
for check in [CHECKS[name] for name in sys.argv[1:] or CHECKS]:
    try:
        if probe := check():
            probe.close()
        print(f"  ok   own: {check.__doc__}", flush=True)
    except Exception as error:
        failures += 1
        print(f"  FAIL own: {check.__doc__}: {type(error).__name__}: {error}", flush=True)
        for process in subprocess.run(["pgrep", "freesky-probe"], capture_output=True, text=True).stdout.split():
            os.kill(int(process), signal.SIGTERM)
        time.sleep(2)
print(f"{failures} failed" if failures else "all passed", flush=True)
raise SystemExit(bool(failures))
