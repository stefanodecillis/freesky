"""Agrees to FreeSky's remote control session on behalf of the owner of a test session.

Only for the private sessions the scripts next to this file start. Nothing in the
product can do this: it uses the test session's own compositor interfaces.
"""
import subprocess
import threading
import time


def kde():
    """Plasma has a permission store for programs its user trusts beforehand."""
    if not trays:
        trays.append(kde_tray())
    for app in ("", "org.freesky.Probe"):
        subprocess.run(
            ["busctl", "--user", "call", "org.freedesktop.impl.portal.PermissionStore",
             "/org/freedesktop/impl/portal/PermissionStore", "org.freedesktop.impl.portal.PermissionStore",
             "SetPermission", "sbssas", "kde-authorized", "true", "remote-desktop", app, "1", "yes"],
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

    def click(self, x, y):
        """Presses the button. Letting go may no longer be possible afterwards."""
        interface = self.BUS + ".Session"
        for dx, dy in ((-9999.0, -9999.0), (float(x), float(y))):
            self._call(self.session, interface, "NotifyPointerMotionRelative", "(dd)", dx, dy)
            time.sleep(0.1)
        self._call(self.session, interface, "NotifyPointerButton", "(ib)", 0x110, True)

    def stop(self):
        try:
            self._call(self.session, self.BUS + ".Session", "Stop")
        except self.GLib.Error:
            pass  # Stopped along with everybody else's.


TAB, SPACE = 0xFF09, 0x20


def gnome_shortcuts():
    """Presses Add in the dialog that offers new shortcuts."""
    threading.Thread(target=_add_shortcuts, daemon=True).start()


def _add_shortcuts():
    program = "shortcuts-provider"
    end = time.monotonic() + 15
    while not any(name == "Add" for _, name, *_ in _controls(program)):
        if time.monotonic() > end:
            return
        time.sleep(0.1)
    hands = Mutter()
    time.sleep(0.5)
    for _ in range(20):
        hands.key(TAB)
        time.sleep(0.06)
        if any(name == "Add" and "focused" in states for _, name, states, _ in _controls(program)):
            hands.key(SPACE)
            break
    hands.stop()


def gnome_stop():
    """Clicks the sign in the top bar that says the screen is shared."""
    from gi.repository import Atspi

    time.sleep(1)  # The bar slides in once nothing is fullscreen any more.
    signs = [node for role, name, states, node in _controls("gnome-shell") if "haring" in name or "hared" in name]
    box = signs[0].get_extents(Atspi.CoordType.SCREEN)
    hands = Mutter()
    hands.click(box.x + box.width / 2, box.y + box.height / 2)
    time.sleep(0.5)
    hands.stop()


TRAY = """<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
</interface></node>"""
icons = []
trays = []


def kde_tray():
    """A place for tray icons, which Plasma's panel would be. The portal's has the way out."""
    from gi.repository import Gio, GLib

    def call(_, sender, path, interface, method, args, invocation):
        if method == "RegisterStatusNotifierItem":
            # Newer ones give the name of a connection made for it, older ones a path.
            name = args.unpack()[0]
            icons.append(sender if name.startswith("/") else name)
        invocation.return_value(None)

    def read(_, sender, path, interface, name):
        values = {"IsStatusNotifierHostRegistered": ("b", True), "ProtocolVersion": ("i", 0),
                  "RegisteredStatusNotifierItems": ("as", [])}
        return GLib.Variant(*values[name])

    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    node = Gio.DBusNodeInfo.new_for_xml(TRAY).interfaces[0]
    bus.register_object("/StatusNotifierWatcher", node, call, read, None)
    Gio.bus_own_name_on_connection(bus, "org.kde.StatusNotifierWatcher", Gio.BusNameOwnerFlags.NONE, None, None)
    threading.Thread(target=GLib.MainLoop().run, daemon=True).start()
    time.sleep(0.3)


def kde_stop():
    """Chooses the entry that ends the session in the menu of the portal's tray icon."""
    from gi.repository import Gio, GLib

    bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def call(icon, path, interface, method, args):
        return bus.call_sync(icon, path, interface, method, args, None, 0, 3000, None).unpack()

    # Sessions that are over leave their icons in the list.
    for icon in reversed(icons):
        try:
            menu = call(icon, "/StatusNotifierItem", "org.freedesktop.DBus.Properties", "Get",
                        GLib.Variant("(ss)", ("org.kde.StatusNotifierItem", "Menu")))[0]
        except GLib.Error:
            continue
        interface = "com.canonical.dbusmenu"
        _, (_, _, entries) = call(icon, menu, interface, "GetLayout", GLib.Variant("(iias)", (0, -1, [])))
        chosen = next(entry[0] for entry in entries if entry[1].get("label"))
        call(icon, menu, interface, "Event", GLib.Variant("(isvu)", (chosen, "clicked", GLib.Variant("s", ""), 0)))
        return
    raise AssertionError("no session has an icon")


def _dialog():
    """The portal's dialog as a list of (role, name, states), in keyboard order."""
    return ((role, name, states) for role, name, states, _ in _controls("portal-gnome"))


def _controls(program):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    def walk(node, depth=0):
        if node is None or depth > 25:
            return
        states = {state.value_nick for state in node.get_state_set().get_states()}
        yield node.get_role_name(), node.get_name() or "", states, node
        for index in range(min(node.get_child_count(), 200)):
            yield from walk(node.get_child_at_index(index), depth + 1)

    desktop = Atspi.get_desktop(0)
    for index in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(index)
        if app and program in (app.get_name() or ""):
            for child in range(app.get_child_count()):
                yield from walk(app.get_child_at_index(child))


def share(title):
    """Chooses the window with this title in the desktop's question which one to share, in the background. Gives
    a list that grows with every question."""
    # Without this Plasma's question says nothing about itself.
    subprocess.run(["busctl", "--user", "set-property", "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status", "IsEnabled",
                    "b", "true"], check=False, stderr=subprocess.DEVNULL)
    asked = []
    threading.Thread(target=_choose, args=(title, asked), daemon=True).start()
    return asked


def _choose(title, asked):
    end = time.monotonic() + 60
    while time.monotonic() < end:
        time.sleep(0.2)
        found = [node for role, name, states, node in _controls("portal-") if name == title and "showing" in states
                 and role in ("list item", "button")]
        if not found:
            continue
        asked.append(title)
        if found[0].get_role_name() == "button":  # Plasma
            found[0].get_action_iface().do_action(0)
        else:
            time.sleep(0.5)
            hands = Mutter()
            _tab_to(hands, lambda name, states: name == title)
            hands.key(SPACE)
            _tab_to(hands, lambda name, states: name == "Share")
            hands.key(SPACE)
            hands.stop()
        time.sleep(1.5)


def _tab_to(hands, is_it):
    for _ in range(20):
        if any(is_it(name, states) and "focused" in states for _, name, states, _ in _controls("portal-gnome")):
            return
        hands.key(TAB)
        time.sleep(0.08)


def gnome():
    """Answers the dialog in the background, with the keyboard, as a person would."""
    thread = threading.Thread(target=_answer, daemon=True)
    thread.start()
    return thread


def _answer():
    end = time.monotonic() + 20
    while not any(name == "Share" for _, name, _ in _dialog()):
        if time.monotonic() > end:
            return
        time.sleep(0.1)
    hands = Mutter()
    time.sleep(0.5)
    seen = set()
    for _ in range(40):
        hands.key(TAB)
        time.sleep(0.06)
        controls = [(role, name, states) for role, name, states in _dialog() if "focusable" in states]
        focused = next(((index, *control) for index, control in enumerate(controls) if "focused" in control[2]), None)
        if not focused:
            continue
        index, role, name, states = focused
        off = not states & {"checked", "pressed"}
        # Every display, and permission to control them.
        if index not in seen and off and (role == "toggle button" or name == "Allow Remote Interaction"):
            hands.key(SPACE)
            time.sleep(0.06)
        seen.add(index)
        allowed = any(n == "Allow Remote Interaction" and "checked" in s for _, n, s in controls)
        shown = all("pressed" in s for r, _, s in controls if r == "toggle button")
        if name == "Share" and allowed and shown:
            hands.key(SPACE)
            break
    hands.stop()
