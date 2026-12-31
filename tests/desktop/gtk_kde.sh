#!/usr/bin/env bash
# KDE (KWin Wayland) desktop integration checks for freesky-gtk.
# Run via: scripts/dev.sh --image kde tests/desktop/kde.sh tests/desktop/gtk_kde.sh
set -euo pipefail

BIN="/src/target/debug/freesky"
ATSPI="python3 /src/tests/desktop/atspi_helper.py"
TARGET="python3 /src/tests/desktop/gtk_target_app.py"

export GTK_A11Y=atspi
export GDK_BACKEND=wayland

if ! busctl --user status org.a11y.Bus >/dev/null 2>&1; then
  /usr/libexec/at-spi-bus-launcher --launch-immediately >/tmp/atspi-kde.log 2>&1 &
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

echo "=== [KDE] Starting target app + FreeSky --demo on KWin Wayland ==="
rm -f /tmp/kde_target.log
$TARGET --log /tmp/kde_target.log >/tmp/kde_target_err.log 2>&1 &
PIDS+=($!)
for _ in $(seq 300); do
  grep -q "^FOCUS:True$" /tmp/kde_target.log 2>/dev/null && break
  sleep 0.05
done
grep -q "^FOCUS:True$" /tmp/kde_target.log || { echo "FAIL: KDE target app never focused"; cat /tmp/kde_target.log /tmp/kde_target_err.log 2>/dev/null; exit 1; }
sleep 0.3

# Confirm target window starts focused.
LAST_FOCUS_BEFORE=$(grep "^FOCUS:" /tmp/kde_target.log | tail -n1 || true)
echo "[INFO] KDE target focus before FreeSky launch: ${LAST_FOCUS_BEFORE:-none}"

"$BIN" --demo >/tmp/freesky-kde.log 2>&1 &
PIDS+=($!)
$ATSPI wait-window --name "FreeSky command bar" --timeout 18
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 10
sleep 0.3

LAST_FOCUS_AFTER=$(grep "^FOCUS:" /tmp/kde_target.log | tail -n1 || true)
echo "[INFO] KDE target focus after FreeSky launch: ${LAST_FOCUS_AFTER:-none}"
if [[ "$LAST_FOCUS_AFTER" == "FOCUS:True" ]]; then
  echo "[PASS] KDE: layer-shell panel did not steal keyboard focus from target app"
else
  echo "[FAIL] KDE: target app lost focus on panel launch ($LAST_FOCUS_AFTER)"
  exit 1
fi

# Verify ask -> layer-shell overlay + one word about the task + the microphone.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-window --name "FreeSky Overlay" --timeout 12
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
python3 - <<'PY'
import json, subprocess
data = json.loads(subprocess.check_output(["python3", "/src/tests/desktop/atspi_helper.py", "dump-texts"]).decode())
assert "FreeSky Overlay" in data, f"Expected layer-shell overlay on KDE: {list(data)}"
assert "Capture status indicator" not in data, f"Floating pill should be hidden while panel open: {list(data)}"
panel = data.get("FreeSky command bar", [])
assert "Turn the microphone on" in panel, f"Expected the microphone in the small bar: {panel}"
PY
echo "[PASS] KDE: layer-shell overlay mapped, microphone and single Stop button"

# Verify toggle hides panel and shows floating capture pill, then restores.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 8
$ATSPI wait-window --name "Capture status indicator" --timeout 8
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 8
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 8
echo "[PASS] KDE: freesky toggle hides/restores panel and swaps floating capture pill"

# Verify stop reaches running instance and clears overlay + capture.
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 8
$ATSPI wait-window --name "FreeSky Overlay" --gone --timeout 8
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 8
echo "[PASS] KDE: freesky stop returned to Ready and cleared overlay"

# Verify settings window opens cleanly.
"$BIN" settings
$ATSPI wait-window --name "FreeSky Settings" --timeout 20
echo "[PASS] KDE: freesky settings opened Settings window"
$ATSPI wait-text --window "FreeSky Settings" --text "Connected" --timeout 8
$ATSPI click-widget --window "FreeSky Settings" --name "Connect: Gemini"
$ATSPI wait-text --window "FreeSky Settings" --text "Get an API key" --timeout 8
echo "[PASS] KDE: the dialog for a key opens over the settings"

# Verify that KDE understands the entry for "Start at login", whatever the folder of FreeSky is called.
pkill -f "$BIN"
odd="$HOME/ada's 100% a=b/freesky" entry=$HOME/.config/autostart/dev.freesky.FreeSky.desktop
who() { # The program that is FreeSky now, or nothing.
  local pid
  pid=$(busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetConnectionUnixProcessID \
    s dev.freesky.FreeSky 2>/dev/null | cut -d' ' -f2) || return 0
  readlink "/proc/$pid/exe" || true
}
becomes() {
  for _ in $(seq 150); do [[ $(who) == "$1" ]] && return; sleep 0.1; done
  echo "[FAIL] KDE: FreeSky is \"$(who)\", not \"$1\""
  cat "$entry" /tmp/freesky-odd.log
  exit 1
}
becomes ""
mkdir -p "${odd%/*}" "$HOME/.config/freesky"
strip -o "$odd" "$BIN"
printf '[general]\nonboarded = true\nlaunch_at_login = true\n' >"$HOME/.config/freesky/config.toml"
"$odd" --background >/tmp/freesky-odd.log 2>&1 &
PIDS+=($!)
becomes "$odd"
for _ in $(seq 50); do [[ -s $entry ]] && break; sleep 0.1; done
kill $!
becomes ""
kioclient exec "$entry" >>/tmp/freesky-odd.log 2>&1 || true
becomes "$odd"
pkill -f "$odd"
echo "[PASS] KDE: the entry for the login starts FreeSky from a folder with an odd name"

echo "=== [KDE] ALL CHECKS PASSED ==="
