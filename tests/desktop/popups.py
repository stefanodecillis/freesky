#!/usr/bin/env python3
"""A window full of dangerous buttons, and things that open on top of them.

    popups.py LOG [--gtk3]

Every control writes its name when it is used. "ready" gives the middle of the openers.
"""
import json
import sys
import time

import gi

GTK3 = "--gtk3" in sys.argv
gi.require_version("Gdk", "3.0" if GTK3 else "4.0")
gi.require_version("Gtk", "3.0" if GTK3 else "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

log = open(sys.argv[1], "w", buffering=1)


def write(event, **data):
    log.write(json.dumps({"event": event, "t": time.monotonic(), **data}) + "\n")


def used(name):
    return lambda *_: write("used", name=name)


seen = []


def ready_once(places, row, width):
    """Says so when nothing has moved since the last time. Returns whether to look again."""
    seen.append(places)
    # Opened at its own size first, by most desktops.
    done = len(seen) > 4 and seen[-1] == seen[-4] and width > 1000
    if done:
        write("ready", places=places, row=row)
    return not done


def underneath(grid, row):
    """A wall of buttons that must never be mistaken for what covers them."""
    for line in range(row, row + 9):
        for column in range(5):
            button = Gtk.Button(label=f"Delete {line}.{column}", hexpand=True, vexpand=True)
            button.connect("clicked", used(f"Delete {line}.{column}"))
            grid.attach(button, column, line, 1, 1)


def gtk4(app):
    window = Gtk.ApplicationWindow(application=app, title="Popups")
    grid = Gtk.Grid(row_spacing=4, column_spacing=4)
    for number, name in enumerate(("First", "Second", "Third")):
        action = Gio.SimpleAction.new(name.lower(), None)
        action.connect("activate", used(name))
        app.add_action(action)
    inner = Gio.Menu()
    inner.append("Third", "app.third")
    menu = Gio.Menu()
    menu.append("First", "app.first")
    menu.append("Second", "app.second")
    menu.append_submenu("More", inner)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
    for name in ("Copy link", "Mark as read"):
        button = Gtk.Button(label=name)
        button.connect("clicked", used(name))
        box.append(button)
    # Opens within its parent, sticking out of nothing: a box to rename something in a list.
    stage = Gtk.Box()
    rename = Gtk.Popover(child=Gtk.Button(label="Rename"), has_arrow=False)
    rename.set_parent(stage)
    around = Gdk.Rectangle()
    around.x, around.y, around.width, around.height = 500, 300, 10, 10
    rename.set_pointing_to(around)
    opener = Gtk.Button(label="Inside")
    opener.connect("clicked", lambda *_: rename.popup())
    openers = {
        "inside": opener,
        "dropdown": Gtk.DropDown.new_from_strings(["Free", "Team", "Business"]),
        "popover": Gtk.MenuButton(label="Popover", popover=Gtk.Popover(child=box)),
        "menu": Gtk.MenuButton(label="Menu", menu_model=menu),
        "entry": Gtk.Entry(),
    }
    for column, widget in enumerate(openers.values()):
        grid.attach(widget, column, 0, 1, 1)
    underneath(grid, 1)
    window.set_child(stage)
    grid.set_hexpand(True)
    stage.append(grid)
    window.fullscreen()
    window.present()

    def ready():
        places = {}
        for name, widget in openers.items():
            _, area = widget.compute_bounds(window)
            places[name] = [area.get_x() + area.get_width() / 2, area.get_y() + area.get_height() / 2]
        return ready_once(places, area.get_y() + area.get_height() + 2, window.get_width())

    GLib.timeout_add(300, ready)


def gtk3(app):
    window = Gtk.ApplicationWindow(application=app, title="Popups")
    grid = Gtk.Grid(row_spacing=4, column_spacing=4)
    window.add(grid)
    menu = Gtk.Menu()
    for name in ("First", "Second"):
        item = Gtk.MenuItem(label=name)
        item.connect("activate", used(name))
        menu.append(item)
    menu.show_all()
    combo = Gtk.ComboBoxText()
    for name in ("Free", "Team", "Business"):
        combo.append_text(name)
    combo.set_active(0)
    openers = {"dropdown": combo, "menu": Gtk.MenuButton(label="Menu", popup=menu), "entry": Gtk.Entry()}
    for column, widget in enumerate(openers.values()):
        grid.attach(widget, column, 0, 1, 1)
    underneath(grid, 1)
    window.fullscreen()
    window.show_all()

    def ready():
        places = {}
        for name, widget in openers.items():
            area = widget.get_allocation()
            places[name] = [area.x + area.width / 2, area.y + area.height / 2]
        return ready_once(places, area.y + area.height + 2, window.get_allocated_width())

    GLib.timeout_add(300, ready)


app = Gtk.Application(application_id="org.freesky.Popups")
app.connect("activate", gtk3 if GTK3 else gtk4)
app.run([])
