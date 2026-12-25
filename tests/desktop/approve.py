"""Agrees to FreeSky's remote control session on behalf of the owner of a test session.

Only for the private sessions the scripts next to this file start. Nothing in the
product can do this: it uses the test session's own compositor interfaces.
"""
import json
import subprocess
import threading
import time


def kde():
    """Plasma has a permission store for programs its user trusts beforehand."""
    subprocess.run(
        ["busctl", "--user", "call", "org.freedesktop.impl.portal.PermissionStore",
         "/org/freedesktop/impl/portal/PermissionStore", "org.freedesktop.impl.portal.PermissionStore",
         "SetPermission", "sbssas", "kde-authorized", "true", "remote-desktop", "", "1", "yes"],
        check=True, stdout=subprocess.DEVNULL,
    )


class Mutter:
    """Somebody else's hands: Mutter's own remote control interface."""

    BUS = "org.gnome.Mutter.RemoteDesktop"

    def __init__(self):
        from gi.repository import Gio, GLib

        self.GLib, self.bus = GLib, Gio.bus_get_sync(Gio.BusType.SESSION)
        self.flags = Gio.DBusCallFlags.NONE
        path = self._call("/org/gnome/Mutter/RemoteDesktop", self.BUS, "CreateSession")[0]
        self.session = path
        self._call(path, self.BUS + ".Session", "Start")

    def _call(self, path, interface, method, signature=None, *args):
        body = self.GLib.Variant(signature, args) if signature else None
        return self.bus.call_sync(self.BUS, path, interface, method, body, None, self.flags, 5000, None)

    def key(self, *syms):
        for down, order in ((True, syms), (False, tuple(reversed(syms)))):
            for sym in order:
                self._call(self.session, self.BUS + ".Session", "NotifyKeyboardKeysym", "(ub)", sym, down)

    def nudge(self, dx, dy):
        self._call(self.session, self.BUS + ".Session", "NotifyPointerMotionRelative", "(dd)", dx, dy)

    def stop(self):
        self._call(self.session, self.BUS + ".Session", "Stop")


def dialog():
    """The portal's dialog, found through its accessible controls."""
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    desktop = Atspi.get_desktop(0)
    for index in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(index)
        if app and "portal" in (app.get_name() or ""):
            for child in range(app.get_child_count()):
                yield app.get_child_at_index(child)


def walk(node, depth=0):
    if node is None or depth > 25:
        return
    yield node
    for index in range(min(node.get_child_count(), 200)):
        yield from walk(node.get_child_at_index(index), depth + 1)


def describe():
    return [(n.get_role_name(), n.get_name(), [s.value_nick for s in n.get_state_set().get_states()])
            for window in dialog() for n in walk(window)]


def gnome():
    """Answers the dialog in the background, with the keyboard, as a person would."""
    threading.Thread(target=_answer, daemon=True).start()


def _answer():
    import os

    end = time.monotonic() + 20
    hands = None
    while time.monotonic() < end:
        try:
            controls = describe()
        except Exception:
            controls = []
        if controls:
            if os.environ.get("FREESKY_SHOW_DIALOG"):
                print(json.dumps(controls, indent=0), flush=True)
            hands = hands or Mutter()
            return
        time.sleep(0.2)
