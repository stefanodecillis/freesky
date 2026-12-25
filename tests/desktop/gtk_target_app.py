#!/usr/bin/env python3
"""Minimal GTK4 target window used by desktop tests to verify click-through and focus."""

import argparse
import sys
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True, help="Path to write click/focus/text events")
    args = parser.parse_args()

    log_file = open(args.log, "a", buffering=1)

    def emit(line: str) -> None:
        log_file.write(line + "\n")
        log_file.flush()

    app = Gtk.Application(application_id="io.github.freesky.TestTarget")

    def on_activate(application: Gtk.Application) -> None:
        win = Gtk.ApplicationWindow(
            application=application,
            title="FreeSky Test Target",
            default_width=860,
            default_height=680,
        )

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        box.set_margin_top(24)
        box.set_margin_bottom(24)
        box.set_margin_start(24)
        box.set_margin_end(24)

        heading = Gtk.Label(label="FreeSky desktop test target")
        heading.set_xalign(0.0)
        box.append(heading)

        entry = Gtk.Entry()
        entry.set_placeholder_text("Target application text field")
        entry.connect("changed", lambda e: emit(f"TEXT:{e.get_text()}"))
        box.append(entry)

        spacer = Gtk.Box()
        spacer.set_vexpand(True)
        spacer.set_hexpand(True)
        box.append(spacer)

        click = Gtk.GestureClick.new()
        click.connect("pressed", lambda _g, _n, x, y: emit(f"CLICK:{int(x)}:{int(y)}"))
        win.add_controller(click)

        win.connect("notify::is-active", lambda w, _p: emit(f"FOCUS:{w.is_active()}"))
        win.connect("map", lambda w: (entry.grab_focus(), emit("MAPPED"), emit(f"FOCUS:{w.is_active()}")))

        win.set_child(box)
        win.present()

    app.connect("activate", on_activate)
    return app.run(None)


if __name__ == "__main__":
    sys.exit(main())
