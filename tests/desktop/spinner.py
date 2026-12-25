#!/usr/bin/env python3
"""A small window that changes on every frame, to have something to capture."""
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Graphene, Gtk  # noqa: E402


class Area(Gtk.Widget):
    def __init__(self):
        super().__init__(hexpand=True, vexpand=True)
        self.step = 0
        self.add_tick_callback(self.tick)

    def tick(self, *_):
        self.step = (self.step + 1) % 100
        self.queue_draw()
        return True

    def do_snapshot(self, snapshot):
        color = Gdk.RGBA(red=self.step / 100, green=1 - self.step / 100, blue=0.5, alpha=1)
        snapshot.append_color(color, Graphene.Rect().init(self.step, 0, 200, 200))


def activate(app):
    window = Gtk.ApplicationWindow(application=app, default_width=300, default_height=200)
    window.set_child(Area())
    window.present()


app = Gtk.Application(application_id="org.freesky.Spinner")
app.connect("activate", activate)
app.run([])
