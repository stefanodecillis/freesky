#!/usr/bin/env python3
"""A window with a context menu that writes down what was chosen from it.

    context.py LOG [--gtk3]

"ready" gives the place to click. "menu" says that the menu opened or closed, "used" what was chosen.
"""
import json
import sys
import time

import gi

GTK3 = "--gtk3" in sys.argv
gi.require_version("Gdk", "3.0" if GTK3 else "4.0")
gi.require_version("Gtk", "3.0" if GTK3 else "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

NAMES = ("Alpha", "Beta", "Gamma")
log = open(sys.argv[1], "w", buffering=1)


def write(event, **data):
    log.write(json.dumps({"event": event, "t": time.monotonic(), **data}) + "\n")


def ready_when_still(window):
    seen = []

    def look():
        seen.append((window.get_width(), window.get_height()) if not GTK3 else tuple(window.get_size()))
        if len(seen) > 5 and seen[-1] == seen[-5] and seen[-1][0] > 1000:
            write("ready", at=[500, 300])
            return False
        return True

    GLib.timeout_add(100, look)


def gtk4(app):
    window = Gtk.ApplicationWindow(application=app, title="Context")
    menu = Gio.Menu()
    for name in NAMES:
        action = Gio.SimpleAction.new(name.lower(), None)
        action.connect("activate", lambda *_, name=name: write("used", name=name))
        app.add_action(action)
        menu.append(name, f"app.{name.lower()}")
    area = Gtk.Box()
    window.set_child(area)
    popover = Gtk.PopoverMenu.new_from_model(menu)
    popover.set_parent(area)
    popover.set_has_arrow(False)
    popover.connect("closed", lambda *_: write("menu", open=False))

    def pressed(gesture, _count, x, y):
        place = Gdk.Rectangle()
        place.x, place.y, place.width, place.height = int(x), int(y), 1, 1
        popover.set_pointing_to(place)
        popover.popup()
        write("menu", open=True)

    click = Gtk.GestureClick(button=3)
    click.connect("pressed", pressed)
    area.add_controller(click)
    window.fullscreen()
    window.present()
    ready_when_still(window)


def gtk3(app):
    window = Gtk.ApplicationWindow(application=app, title="Context")
    menu = Gtk.Menu()
    for name in NAMES:
        item = Gtk.MenuItem(label=name)
        item.connect("activate", lambda *_, name=name: write("used", name=name))
        menu.append(item)
    menu.show_all()
    menu.connect("show", lambda *_: write("menu", open=True))
    menu.connect("hide", lambda *_: write("menu", open=False))
    area = Gtk.EventBox()
    menu.attach_to_widget(area)

    def pressed(_, event):
        if event.button == 3:
            menu.popup_at_pointer(event)
        return True

    area.connect("button-press-event", pressed)
    window.add(area)
    window.fullscreen()
    window.show_all()
    ready_when_still(window)


application = Gtk.Application(application_id="org.freesky.Context")
application.connect("activate", gtk3 if GTK3 else gtk4)
sys.exit(application.run([]))
