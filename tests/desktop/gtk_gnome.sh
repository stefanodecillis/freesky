#!/usr/bin/env bash
# GNOME Shell (headless) desktop integration checks for freesky-gtk.
# Run via: scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/gtk_gnome.sh
set -euo pipefail

BIN="/src/target/debug/freesky"
ATSPI="python3 /src/tests/desktop/atspi_helper.py"
TARGET="python3 /src/tests/desktop/gtk_target_app.py"
SHOTS="/src/docs/screenshots"

mkdir -p "$SHOTS"
export GTK_A11Y=atspi
export GDK_BACKEND=wayland

if ! busctl --user status org.a11y.Bus >/dev/null 2>&1; then
  /usr/libexec/at-spi-bus-launcher --launch-immediately >/tmp/atspi-gnome.log 2>&1 &
  for _ in $(seq 50); do
    busctl --user status org.a11y.Bus >/dev/null 2>&1 && break
    sleep 0.05
  done
fi

PIDS=()
cleanup() {
  for p in "${PIDS[@]:-}"; do
    kill "$p" 2>/dev/null || true
  done
  pkill -f "$BIN" 2>/dev/null || true
  pkill -f "gtk_target_app.py" 2>/dev/null || true
}
trap cleanup EXIT

echo "=== [GNOME] Starting target app + FreeSky --demo on headless GNOME Shell ==="
rm -f /tmp/gnome_target.log
$TARGET --log /tmp/gnome_target.log >/tmp/gnome_target_err.log 2>&1 &
PIDS+=($!)
for _ in $(seq 300); do
  grep -q "^MAPPED$" /tmp/gnome_target.log 2>/dev/null && break
  sleep 0.05
done
grep -q "^MAPPED$" /tmp/gnome_target.log || { echo "FAIL: GNOME target app never mapped"; cat /tmp/gnome_target.log /tmp/gnome_target_err.log 2>/dev/null; exit 1; }
sleep 0.3

LAST_FOCUS_BEFORE=$(grep "^FOCUS:" /tmp/gnome_target.log | tail -n1 || true)
echo "[INFO] GNOME target focus before FreeSky launch: ${LAST_FOCUS_BEFORE:-none}"

"$BIN" --demo >/tmp/freesky-gnome.log 2>&1 &
PIDS+=($!)
$ATSPI wait-window --name "FreeSky command bar" --timeout 18
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 10
sleep 0.3

LAST_FOCUS_AFTER=$(grep "^FOCUS:" /tmp/gnome_target.log | tail -n1 || true)
echo "[INFO] GNOME target focus after FreeSky launch: ${LAST_FOCUS_AFTER:-none}"

# The pointer rests on the bar here, so it is there in full and does not say "Working".
# On GNOME (no wlr-layer-shell): ask triggers one-time notice + inline note inside panel, NO overlay window.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Stop the running task" --timeout 10
$ATSPI wait-text --window "FreeSky command bar" --text "On GNOME, on-screen overlays are unavailable." --timeout 10
$ATSPI wait-text --window "FreeSky command bar" --text "Reviewing recent items before organising." --timeout 10

python3 - <<'PY'
import json, subprocess
data = json.loads(subprocess.check_output(["python3", "/src/tests/desktop/atspi_helper.py", "dump-texts"]).decode())
assert "FreeSky Overlay" not in data, f"GNOME must not create layer-shell overlay: {list(data)}"
assert "Capture status indicator" not in data, f"Floating pill should be hidden while panel open: {list(data)}"
panel = data.get("FreeSky command bar", [])
assert any("Screen shared" in t for t in panel), f"Expected inline capture badge: {panel}"
assert any("Close note" == t for t in panel), f"Expected inline Close note button: {panel}"
PY
echo "[PASS] GNOME: no layer-shell overlay; one-time GNOME notice and inline note rendered in panel"

# Dismiss inline note via AT-SPI action immediately while the task note is active.
$ATSPI click-widget --window "FreeSky command bar" --name "Close note"
$ATSPI wait-text --window "FreeSky command bar" --text "Reviewing recent items before organising." --gone --timeout 5
echo "[PASS] GNOME: inline note dismissed inside panel"

# Start a fresh task for optional headless GNOME screenshot via Mutter ScreenCast + PipeWire/GStreamer.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Stop the running task" --timeout 10
$ATSPI wait-text --window "FreeSky command bar" --text "Reviewing recent items before organising." --timeout 10
timeout 12 python3 - <<'PY' || echo "[INFO] GNOME screenshot capture skipped/unavailable in headless Mutter"
import os, sys
import gi
gi.require_version("Gio", "2.0")
gi.require_version("GLib", "2.0")
gi.require_version("Gst", "1.0")
from gi.repository import Gio, GLib, Gst

Gst.init(None)
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
sc = Gio.DBusProxy.new_sync(
    bus, Gio.DBusProxyFlags.NONE, None,
    "org.gnome.Mutter.ScreenCast",
    "/org/gnome/Mutter/ScreenCast",
    "org.gnome.Mutter.ScreenCast",
    None,
)
session_path = sc.call_sync("CreateSession", GLib.Variant("(a{sv})", ({},)), Gio.DBusCallFlags.NONE, 5000, None).unpack()[0]
session = Gio.DBusProxy.new_sync(
    bus, Gio.DBusProxyFlags.NONE, None,
    "org.gnome.Mutter.ScreenCast", session_path, "org.gnome.Mutter.ScreenCast.Session", None,
)
dc = Gio.DBusProxy.new_sync(
    bus, Gio.DBusProxyFlags.NONE, None,
    "org.gnome.Mutter.DisplayConfig",
    "/org/gnome/Mutter/DisplayConfig",
    "org.gnome.Mutter.DisplayConfig",
    None,
)
state = dc.call_sync("GetCurrentState", None, Gio.DBusCallFlags.NONE, 5000, None).unpack()
connector = state[1][0][0][0]
stream_path = session.call_sync(
    "RecordMonitor",
    GLib.Variant("(sa{sv})", (connector, {})),
    Gio.DBusCallFlags.NONE, 5000, None,
).unpack()[0]
node_id = [None]
loop = GLib.MainLoop()

def on_sig(_conn, _sender, _obj, _iface, _sig, params):
    node_id[0] = params.unpack()[0]
    loop.quit()

sub = bus.signal_subscribe(
    "org.gnome.Mutter.ScreenCast",
    "org.gnome.Mutter.ScreenCast.Stream",
    "PipeWireStreamAdded",
    stream_path, None, Gio.DBusSignalFlags.NONE, on_sig,
)
session.call_sync("Start", None, Gio.DBusCallFlags.NONE, 5000, None)
GLib.timeout_add(3000, loop.quit)
loop.run()
bus.signal_unsubscribe(sub)
if node_id[0] is None:
    sys.exit(1)

tmp_png = "/src/docs/screenshots/.gnome_light_working.png.tmp"
dst_png = "/src/docs/screenshots/gnome_light_working.png"
pipe = Gst.parse_launch(
    f"pipewiresrc path={node_id[0]} num-buffers=2 ! videoconvert ! pngenc ! filesink location={tmp_png}"
)
pipe.set_state(Gst.State.PLAYING)
msg = pipe.get_bus().timed_pop_filtered(5 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
pipe.set_state(Gst.State.NULL)
session.call_sync("Stop", None, Gio.DBusCallFlags.NONE, 3000, None)
if msg and msg.type == Gst.MessageType.EOS and os.path.exists(tmp_png) and os.path.getsize(tmp_png) > 1000:
    os.replace(tmp_png, dst_png)
    print("[PASS] GNOME: captured gnome_light_working.png via Mutter ScreenCast")
else:
    if os.path.exists(tmp_png):
        os.remove(tmp_png)
    sys.exit(1)
PY

# Toggle hides panel + shows floating capture pill; second toggle restores panel.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Stop the running task" --timeout 10
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 8
$ATSPI wait-window --name "Capture status indicator" --timeout 8
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 8
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 8
echo "[PASS] GNOME: freesky toggle hides/restores panel and swaps floating capture pill"

# Stop reaches running instance.
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 8
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 8
echo "[PASS] GNOME: freesky stop returned to Ready"

# Settings opens cleanly.
"$BIN" settings
$ATSPI wait-window --name "FreeSky Settings" --timeout 20
echo "[PASS] GNOME: freesky settings opened Settings window"
$ATSPI wait-text --window "FreeSky Settings" --text "Connected" --timeout 8
$ATSPI click-widget --window "FreeSky Settings" --name "Connect: Gemini"
$ATSPI wait-text --window "FreeSky Settings" --text "Get an API key" --timeout 8
echo "[PASS] GNOME: the dialog for a key opens over the settings"

echo "=== [GNOME] ALL CHECKS PASSED ==="
