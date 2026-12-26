"""An archive that shows one customer at a time, for a task that takes long. Writes down which were looked at."""
import json, os, random, sys, time

RECORDS = int(os.environ.get("FREESKY_TEST_RECORDS", 150))
# Seconds each record takes to appear, as on a slow website.
LOADING = float(os.environ.get("FREESKY_TEST_LOADING", 3))
FIRST = ["Anna", "Bruno", "Carla", "Dario", "Elena", "Fabio", "Greta", "Hugo", "Irene", "Jonas", "Karin", "Luca", "Marta",
         "Nico", "Olga", "Paolo", "Rosa", "Sergio", "Tina", "Ugo"]
LAST = ["Abate", "Berger", "Conti", "Dupont", "Esposito", "Fischer", "Greco", "Hansen", "Ivanov", "Jansen", "Keller",
        "Lombardi", "Moreau", "Novak", "Orlando", "Peeters", "Ricci", "Santos", "Tanaka", "Urban"]
OWES = ["Called twice about the invoice of March. Still owes us {} euro.", "Has paid the deposit, {} euro remain open.",
        "Promised to transfer the missing {} euro next week.", "Invoice of {} euro is overdue."]
FINE = ["Paid the invoice of {} euro in full.", "Prefers to be called in the morning.", "Has received a refund of {} euro.",
        "Asked for an offer of about {} euro, then decided against it.", "Moved to a new office. All invoices are settled.",
        "We owed {} euro and have transferred it."]


def records():
    """(name, note, what they owe or None). The first debtors come early, so that they have to be written down."""
    dice = random.Random(7)
    names = dice.sample([f"{first} {last}" for first in FIRST for last in LAST], RECORDS)
    debtors = {3, 11} | set(dice.sample(range(20, RECORDS), RECORDS // 24))
    for number, name in enumerate(names):
        amount = dice.randrange(110, 990)
        owes = number in debtors
        yield name, dice.choice(OWES if owes else FINE).format(amount), amount if owes else None


def show(path):
    import gi
    gi.require_version("Gtk", "4.0")
    from gi.repository import Gtk, GLib

    everyone, log = list(records()), open(path, "a", buffering=1)
    record = lambda event, **data: log.write(json.dumps({"event": event, "at": time.time(), **data}) + "\n")

    def build(app):
        window = Gtk.ApplicationWindow(application=app, title="Customer archive", default_width=700, default_height=360)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16, margin_top=24, margin_bottom=24, margin_start=24,
                      margin_end=24)
        place, name, note = (Gtk.Label(xalign=0, wrap=True) for _ in range(3))
        buttons = Gtk.Box(spacing=10)
        at, timer = [0], [0]

        def seen():
            timer[0] = 0
            record("shown", record=at[0])

        def go(step):
            at[0] = min(max(at[0] + step, 0), RECORDS - 1)
            place.set_label(f"Customer {at[0] + 1} of {RECORDS}")
            name.set_label("Loading…")
            note.set_label("")
            if timer[0]:
                GLib.source_remove(timer[0])
            timer[0] = GLib.timeout_add(int(1000 * LOADING), loaded)

        def loaded():
            name.set_label(everyone[at[0]][0])
            note.set_label(everyone[at[0]][1])
            back.set_sensitive(at[0] > 0)
            on.set_sensitive(at[0] < RECORDS - 1)
            # Who only rushes past has not looked.
            timer[0] = GLib.timeout_add(500, seen)

        back, on = Gtk.Button(label="Previous"), Gtk.Button(label="Next")
        for button, step in ((back, -1), (on, 1)):
            button.connect("clicked", lambda _, step=step: go(step))
            buttons.append(button)
        for widget in (place, name, note, buttons):
            box.append(widget)
        window.set_child(box)
        go(0)
        window.present()

    app = Gtk.Application(application_id="org.example.Archive")
    app.connect("activate", build)
    app.run([])


if __name__ == "__main__":
    show(sys.argv[1])
