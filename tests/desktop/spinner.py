#!/usr/bin/env python3
"""A small window that changes on every frame, to have something to capture."""
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402


def activate(app):
    window = Gtk.ApplicationWindow(application=app, default_width=300, default_height=200)
    area = Gtk.DrawingArea()

    def draw(_, cr, width, height):
        phase = (area.get_frame_clock().get_frame_time() // 10000) % 100 / 100
        cr.set_source_rgb(phase, 1 - phase, 0.5)
        cr.rectangle(width * phase, 0, width, height)
        cr.fill()

    area.set_draw_func(draw)
    area.add_tick_callback(lambda widget, _: widget.queue_draw() or True)
    window.set_child(area)
    window.present()


app = Gtk.Application(application_id="org.freesky.Spinner")
app.connect("activate", activate)
app.run([])
