#!/usr/bin/env python3
"""A window that writes down everything that happens to it, one JSON object a line.

    target.py LOG [--app-id ID] [--title TITLE] [--monitor N] [--windowed WxH] [--color RRGGBB]

Fills its monitor unless --windowed. The first event, "ready", gives the middle of
every control relative to the window.
"""
import argparse
import json
import sys
import time

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

parser = argparse.ArgumentParser()
parser.add_argument("log")
parser.add_argument("--app-id", default="org.freesky.Target")
parser.add_argument("--title", default="FreeSky target")
parser.add_argument("--monitor", type=int)
parser.add_argument("--windowed")
parser.add_argument("--color", default="1e6fd9")
args = parser.parse_args()

log = open(args.log, "w", buffering=1)


def write(event, **data):
    log.write(json.dumps({"event": event, "t": time.monotonic(), **data}) + "\n")


def gesture(widget, make, **signals):
    controller = make()
    for name, handler in signals.items():
        controller.connect(name.replace("_", "-"), handler)
    widget.add_controller(controller)
    return controller


def activate(app):
    css = Gtk.CssProvider()
    css.load_from_string(
        f"window {{ background: #{args.color}; }}"
        ".swatch { background: #ff0000; } .pad { background: #00aa44; } .roll { background: #ffaa00; }"
        ".on { background: #ffff00; } .off { background: #400040; }"
    )
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css, 900)
    window = Gtk.ApplicationWindow(application=app, title=args.title)
    fixed = Gtk.Fixed()
    window.set_child(fixed)

    def put(widget, x, y, w, h, style=None):
        widget.set_size_request(w, h)
        if style:
            widget.add_css_class(style)
        fixed.put(widget, x, y)
        return widget

    swatch = put(Gtk.Box(), 20, 20, 100, 60, "swatch")
    button = put(Gtk.Button(label="Press me"), 20, 100, 160, 40)
    button.connect("clicked", lambda *_: write("clicked"))
    entry = put(Gtk.Entry(), 20, 160, 400, 40)
    entry.connect("changed", lambda e: write("text", text=e.get_text()))
    secret = put(Gtk.PasswordEntry(), 20, 220, 400, 40)
    pad = put(Gtk.Box(), 20, 280, 300, 100, "pad")
    roll = put(Gtk.Box(), 340, 280, 80, 100, "roll")
    # GTK marks a label's own text insensitive to nothing; a greyed-out button is clearer.
    tick = put(Gtk.CheckButton(label="Tick me"), 440, 20, 160, 40)
    lamp = put(Gtk.Box(), 660, 20, 60, 40, "off")

    def ticked(button):
        on = button.get_active()
        lamp.set_css_classes(["on" if on else "off"])
        write("ticked", on=on)

    tick.connect("toggled", ticked)
    choice = put(Gtk.DropDown.new_from_strings(["Free", "Team", "Business", "Enterprise"]), 440, 80, 200, 40)
    choice.connect("notify::selected", lambda c, _: write("chosen", index=c.get_selected()))
    dead = put(Gtk.Button(label="Unavailable"), 200, 100, 160, 40)
    dead.set_sensitive(False)

    start = {}

    def begin(_, x, y):
        start.update(x=x, y=y)

    def end(_, dx, dy):
        write("drag", x=start["x"], y=start["y"], dx=dx, dy=dy)

    drag = gesture(pad, Gtk.GestureDrag, drag_begin=begin, drag_end=end)
    drag.set_button(1)
    click = gesture(
        pad,
        Gtk.GestureClick,
        pressed=lambda g, n, x, y: write("press", n=n, x=x, y=y, button=g.get_current_button()),
        released=lambda g, n, x, y: write("release", n=n, button=g.get_current_button()),
    )
    click.set_button(0)

    def scrolled(_, dx, dy):
        write("scroll", dx=dx, dy=dy)
        return True

    wheel = gesture(roll, Gtk.EventControllerScroll, scroll=scrolled)
    wheel.set_flags(Gtk.EventControllerScrollFlags.BOTH_AXES)

    def key(kind):
        def handler(_, keyval, code, state):
            write(kind, key=Gdk.keyval_name(keyval), code=code, state=int(state) & 0x1C000005)
            return False

        return handler

    keys = gesture(window, Gtk.EventControllerKey, key_pressed=key("key"), key_released=key("key-up"))
    keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
    gesture(window, Gtk.EventControllerMotion, motion=lambda _, x, y: write("motion", x=x, y=y))
    window.connect("notify::is-active", lambda w, _: write("active", active=w.is_active()))

    if args.windowed:
        width, height = map(int, args.windowed.split("x"))
        window.set_decorated(False)
        window.set_default_size(width, height)
    elif args.monitor is not None:
        window.fullscreen_on_monitor(Gdk.Display.get_default().get_monitors().get_item(args.monitor))
    else:
        window.fullscreen()
    window.present()
    entry.grab_focus()

    widgets = dict(swatch=swatch, button=button, entry=entry, secret=secret, pad=pad, roll=roll, dead=dead,
                   tick=tick, choice=choice, lamp=lamp)
    last = {}

    def report():
        size = (window.get_width(), window.get_height())
        if size == (0, 0) or size != last.get("size"):
            last["size"] = size
            last["ready"] = False
        elif not last["ready"]:
            last["ready"] = True
            places = {}
            for name, widget in widgets.items():
                ok, box = widget.compute_bounds(window)
                places[name] = [box.get_x() + box.get_width() / 2, box.get_y() + box.get_height() / 2]
            surface = window.get_surface()
            area = surface.get_display().get_monitor_at_surface(surface).get_geometry()
            write("ready", size=size, places=places, origin=[area.x, area.y], scale=surface.get_scale())
        return True

    GLib.timeout_add(150, report)

    # Stops while the program is busy, also while it is busy drawing.
    beat = open(args.log + ".beat", "w")

    def alive():
        beat.seek(0)
        beat.write(f"{time.monotonic():20.6f}")
        beat.flush()
        return True

    GLib.timeout_add(40, alive)


app = Gtk.Application(application_id=args.app_id)
app.connect("activate", activate)
sys.exit(app.run([]))
