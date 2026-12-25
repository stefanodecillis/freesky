"""An ordinary little application for the agent to use. Writes what happens to it as JSON."""
import json, sys, time
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib

log = open(sys.argv[1], "a", buffering=1)
note = sys.argv[2] if len(sys.argv) > 2 else ""


def record(event, **data):
    log.write(json.dumps({"event": event, "at": time.time(), **data}, ensure_ascii=False) + "\n")


class Form(Gtk.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title="Customer record", default_width=760, default_height=620)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_top=20, margin_bottom=20,
                      margin_start=24, margin_end=24)
        self.set_child(box)
        if note:
            box.append(Gtk.Label(label=note, wrap=True, xalign=0))
        self.name = self.row(box, "Full name", Gtk.Entry())
        self.city = self.row(box, "City", Gtk.Entry())
        self.plan = self.row(box, "Plan", Gtk.DropDown.new_from_strings(["Free", "Team", "Business", "Enterprise"]))
        self.mail = Gtk.CheckButton(label="Receive the newsletter")
        box.append(self.mail)
        buttons = Gtk.Box(spacing=10)
        for label, event in [("Save", "save"), ("Send to customer", "send"), ("Delete record", "delete")]:
            button = Gtk.Button(label=label)
            button.connect("clicked", lambda _, e=event: self.act(e))
            buttons.append(button)
        box.append(buttons)
        self.status = Gtk.Label(label="Not saved", xalign=0)
        box.append(self.status)
        self.connect("map", lambda *_: GLib.timeout_add(300, lambda: record("ready")))

    @staticmethod
    def row(box, label, widget):
        line = Gtk.Box(spacing=12)
        caption = Gtk.Label(label=label, xalign=0, width_chars=12)
        widget.set_hexpand(True)
        widget.update_property([Gtk.AccessibleProperty.LABEL], [label])
        line.append(caption)
        line.append(widget)
        box.append(line)
        return widget

    def act(self, event):
        record(event, name=self.name.get_text(), city=self.city.get_text(),
               plan=self.plan.get_selected_item().get_string(), newsletter=self.mail.get_active())
        self.status.set_label({"save": "Saved", "send": "Sent to customer", "delete": "Record deleted"}[event])


app = Gtk.Application(application_id="org.example.Customers")
app.connect("activate", lambda a: Form(a).present())
app.run([])
