"""Stands in for a browser that asks for a profile first. Several are installed under different names."""
import json, sys
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk

name, log = sys.argv[1], open(sys.argv[2], "a", buffering=1)


def record(event, **data):
    log.write(json.dumps({"event": event, "browser": name, **data}) + "\n")


def open_window(app):
    window = Gtk.ApplicationWindow(application=app, title=f"Who is using {name}?", default_width=700, default_height=420)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16, margin_top=40, margin_start=40, margin_end=40)
    box.append(Gtk.Label(label=f"Who is using {name}?"))
    profiles = Gtk.Box(spacing=16, halign=Gtk.Align.CENTER)
    for profile in ("Personal", "Studio", "Guest"):
        button = Gtk.Button(label=profile, width_request=160, height_request=120)
        button.connect("clicked", lambda _, p=profile: (record("profile", profile=p), show_page(window, p)))
        profiles.append(button)
    box.append(profiles)
    window.set_child(box)
    window.present()
    record("opened")


def show_page(window, profile):
    window.set_title(f"New tab - {name}")
    window.set_child(Gtk.Label(label=f"New tab. You are signed in as {profile}."))


app = Gtk.Application(application_id=f"org.example.{name.replace(' ', '')}")
app.connect("activate", open_window)
app.run([])
