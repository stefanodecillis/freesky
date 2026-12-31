#!/usr/bin/env bash
# End-to-end Sway desktop integration tests + light/dark/150%-scale screenshot capture for freesky-gtk.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_sway.sh
set -euo pipefail

BIN="/src/target/debug/freesky"
ATSPI="python3 /src/tests/desktop/atspi_helper.py"
TARGET="python3 /src/tests/desktop/gtk_target_app.py"
SHOTS="/src/docs/screenshots"

mkdir -p "$SHOTS"
export GTK_A11Y=atspi
export GDK_BACKEND=wayland

# Without a browser, signing in shows only that there is none. This one writes down what it was asked to show.
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$apps"
printf '#!/bin/sh\necho "$1" >>/tmp/opened\n' >/tmp/browser
chmod +x /tmp/browser
printf '[Desktop Entry]\nType=Application\nName=Browser\nExec=/tmp/browser %%u\nMimeType=x-scheme-handler/https;\n' >"$apps/browser.desktop"
printf '[Default Applications]\nx-scheme-handler/https=browser.desktop\n' >"$apps/mimeapps.list"

# Ensure AT-SPI bus is running in the session.
if ! busctl --user status org.a11y.Bus >/dev/null 2>&1; then
  /usr/libexec/at-spi-bus-launcher --launch-immediately >/tmp/atspi.log 2>&1 &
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

kill_freesky() {
  pkill -f "$BIN" 2>/dev/null || true
  for _ in $(seq 200); do
    # The bus may still hold its name for a moment, and the next one would talk to nobody.
    pgrep -f "$BIN" >/dev/null 2>&1 || busctl --user status dev.freesky.FreeSky >/dev/null 2>&1 || break
    sleep 0.05
  done
}

# Goes to something with the keyboard only: WINDOW NAME
tab_to() {
  for _ in $(seq 50); do
    $ATSPI check-focus --window "$1" --expect "$2" >/dev/null && return
    wtype -k Tab
    sleep 0.05
  done
  echo "FAIL: the keyboard does not get to \"$2\""
  exit 1
}

# Return opens a page in the browser: ADDRESS
opens() {
  rm -f /tmp/opened
  wtype -k Return
  for _ in $(seq 60); do grep -qx "$1" /tmp/opened 2>/dev/null && return; sleep 0.05; done
  echo "FAIL: $1 did not open: $(cat /tmp/opened 2>/dev/null)"
  exit 1
}

start_freesky() {
  local extra_env=("$@")
  env "${extra_env[@]}" "$BIN" --demo >/tmp/freesky-sway.log 2>&1 &
  PIDS+=($!)
  $ATSPI wait-window --name "FreeSky command bar" --timeout 15
  $ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 10
}

# Keep a virtual keyboard attached on seat0 (headless Sway starts with WLR_LIBINPUT_NO_DEVICES=1)
# so Wayland clients hold a real wl_keyboard, just like a desktop with a physical keyboard.
wtype -s 180000 "" >/dev/null 2>&1 &
VKB_PID=$!
PIDS+=("$VKB_PID")
for _ in $(seq 40); do
  [[ "$(swaymsg -t get_seats | jq '.[0].capabilities // 0')" -ge 2 ]] && break
  sleep 0.05
done

echo "=== [Sway] Part 1: Focus, click-through, CLI, takeover, confirmation guard ==="
rm -f /tmp/target.log
$TARGET --log /tmp/target.log >/tmp/target-err.log 2>&1 &
TARGET_PID=$!
PIDS+=("$TARGET_PID")
for _ in $(seq 200); do
  if swaymsg -t get_tree | jq -e '.. | objects | select(.app_id? == "dev.freesky.TestTarget" and .focused? == true)' >/dev/null 2>&1; then
    break
  fi
  sleep 0.05
done
swaymsg -t get_tree | jq -e '.. | objects | select(.app_id? == "dev.freesky.TestTarget" and .focused? == true)' >/dev/null || { echo "FAIL: target app not focused in Sway"; exit 1; }

# Start FreeSky --demo while target app is focused.
start_freesky

# 1. Keyboard focus must remain in the target app.
wtype "focus-ok"
for _ in $(seq 40); do
  grep -q "^TEXT:focus-ok$" /tmp/target.log 2>/dev/null && break
  sleep 0.05
done
grep -q "^TEXT:focus-ok$" /tmp/target.log
echo "[PASS] Sway: keyboard focus remained in target app when FreeSky opened"
# GTK only mentions a mistake in the style sheet and goes on without that rule.
! grep "Theme parser" /tmp/freesky-sway.log || { echo "FAIL: the style sheet has a mistake"; exit 1; }

# 2. Ask command -> running state, one word about it, a microphone and one Stop.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-window --name "FreeSky Overlay" --timeout 10
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10

python3 - <<'PY'
import json, subprocess, sys
out = subprocess.check_output(["python3", "/src/tests/desktop/atspi_helper.py", "dump-texts"]).decode()
data = json.loads(out)
assert "Capture status indicator" not in data, f"Floating pill should be hidden while panel is open: {list(data)}"
panel = data.get("FreeSky command bar", [])
assert panel.count("Working") == 1, f"Expected one word about the task in {panel}"
steps = [t for t in panel if "pening Files" in t or "electing quarterly report" in t]
assert not steps, f"No step has a label: {steps}"
assert "Turn the microphone on" in panel, f"Expected the microphone in the small bar: {panel}"
stop_hits = [t for t in panel if t == "Stop the running task"]
assert len(stop_hits) == 1, f"Expected single Stop button on screen, got {stop_hits}"
PY
echo "[PASS] Sway: one word about the task, the microphone, single Stop button"

# 3. Click-through check on empty overlay area (500, 450) lands in target app underneath.
BEFORE_CLICKS=$(grep -c "^CLICK:" /tmp/target.log || true)
python3 /src/tests/desktop/wl_click.py 500 450
for _ in $(seq 30); do
  AFTER_CLICKS=$(grep -c "^CLICK:" /tmp/target.log || true)
  [[ $AFTER_CLICKS -gt $BEFORE_CLICKS ]] && break
  sleep 0.05
done
AFTER_CLICKS=$(grep -c "^CLICK:" /tmp/target.log || true)
[[ $AFTER_CLICKS -gt $BEFORE_CLICKS ]] || { echo "FAIL: click through empty overlay did not reach target app"; exit 1; }
echo "[PASS] Sway: click on empty overlay area passed through to target app ($BEFORE_CLICKS -> $AFTER_CLICKS)"

# 4. Interactive Note close button intercepts click (does NOT pass through) and dismisses the note.
# Note at (96, 370) width 248 -> 24x24 close button sits at (312, 378), center (324, 390).
BEFORE_NOTE_CLICKS=$AFTER_CLICKS
python3 /src/tests/desktop/wl_click.py 324 390
$ATSPI wait-text --window "FreeSky Overlay" --text "Close note" --gone --timeout 5
AFTER_NOTE_CLICKS=$(grep -c "^CLICK:" /tmp/target.log || true)
[[ $AFTER_NOTE_CLICKS -eq $BEFORE_NOTE_CLICKS ]] || { echo "FAIL: note close button leaked click to target app"; exit 1; }
echo "[PASS] Sway: overlay Note close button dismissed note without leaking click"

# The microphone goes off and on in the small bar, too, and the task goes on.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
$ATSPI click-widget --window "FreeSky command bar" --name "Turn the microphone on"
$ATSPI wait-text --window "FreeSky command bar" --text "Mute the microphone" --timeout 5
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 1
$ATSPI click-widget --window "FreeSky command bar" --name "Mute the microphone"
$ATSPI wait-text --window "FreeSky command bar" --text "Turn the microphone on" --timeout 5
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 1
echo "[PASS] Sway: the small bar mutes and unmutes while the task goes on"

# With half a sentence in it, the bar offers to send it before a task, and only to stop during one.
"$BIN" stop >/dev/null
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 5
sleep 0.15
wtype "No, the other"
$ATSPI wait-text --window "FreeSky command bar" --text "Send instruction" --timeout 5
"$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Stop the running task" --timeout 5
$ATSPI wait-text --window "FreeSky command bar" --text "Turn the microphone on" --timeout 1
$ATSPI wait-text --window "FreeSky command bar" --text "Return sends the correction" --timeout 1
$ATSPI wait-text --window "FreeSky command bar" --text "Send instruction" --gone --timeout 1
"$BIN" stop >/dev/null
$ATSPI wait-text --window "FreeSky command bar" --text "Send instruction" --timeout 5
# The task has taken the keyboard from the bar. Opening it gives it back.
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 5
sleep 0.15
wtype -M ctrl -k a -m ctrl -k BackSpace
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
echo "[PASS] Sway: the arrow is there only while nothing works, and Stop only while something does"

# A space that got into it by accident cannot be seen, so the bar has to look as if it were empty.
wtype " "
sleep 0.3
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 1
"$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 5
"$BIN" stop >/dev/null
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 5
sleep 0.15
wtype -M ctrl -k a -m ctrl -k BackSpace
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
echo "[PASS] Sway: a stray space neither hides the hint nor keeps the bar large during a task"

# 5. `toggle` hides panel + shows floating capture pill; second `toggle` restores panel + hides pill.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
T0=$(date +%s%3N)
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
$ATSPI wait-window --name "Capture status indicator" --timeout 5
T1=$(date +%s%3N)
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 5
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 5
T2=$(date +%s%3N)
echo "[PASS] Sway: toggle hides/restores panel and swaps floating capture pill (hide+detect $((T1-T0))ms, show+detect $((T2-T1))ms)"

# 6. `stop` reaches running instance and clears overlays + capture.
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
$ATSPI wait-window --name "FreeSky Overlay" --gone --timeout 5
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 5
echo "[PASS] Sway: stop reached running instance, returned to Ready, cleared overlays"

# `mute` turns the microphone on and off while the bar is open, and says so when it is closed.
"$BIN" mute
$ATSPI wait-text --window "FreeSky command bar" --text "Mute the microphone" --timeout 5
# It says that it hears somebody, and that it has heard them out.
$ATSPI wait-text --window "FreeSky command bar" --text "Listening" --timeout 5
$ATSPI wait-text --window "FreeSky command bar" --text "One moment" --timeout 6
$ATSPI wait-text --window "FreeSky command bar" --text "Talk or type" --timeout 4
echo "[PASS] Sway: the bar tells whether it still listens"
"$BIN" mute
$ATSPI wait-text --window "FreeSky command bar" --text "Turn the microphone on" --timeout 5
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
[[ $("$BIN" mute) == *"The bar is closed"* ]] || { echo "FAIL: mute did not say that the bar is closed"; exit 1; }
$ATSPI wait-window --name "Capture status indicator" --gone --timeout 1
"$BIN" toggle
$ATSPI wait-window --name "FreeSky command bar" --timeout 5
echo "[PASS] Sway: mute turns the microphone on and off, and only while the bar is open"

# 7. Takeover state: Resume, no Stop because nothing works now, and no countdown.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "pause for takeover demo"
$ATSPI wait-text --window "FreeSky command bar" --text "Resume the paused task" --timeout 5
python3 - <<'PY'
import json, subprocess
data = json.loads(subprocess.check_output(["python3", "/src/tests/desktop/atspi_helper.py", "dump-texts", "--window", "FreeSky command bar"]).decode())
panel = data.get("FreeSky command bar", [])
for text in ["Resume the paused task", "Turn the microphone on", "Paused"]:
    assert text in panel, f"Expected {text}: {panel}"
assert "Stop the running task" not in panel, f"Nothing works that could be stopped: {panel}"
assert not any("Paused" in t and t != "Paused" for t in panel), f"Nobody needs a countdown: {panel}"
PY
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
echo "[PASS] Sway: takeover shows the microphone and Resume"

# 8. Confirmation card: neutral category line, 400ms guard, default Don't Allow.
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Delete old screenshots"
$ATSPI wait-window --name "Action approval request" --timeout 5
# Immediately press Return inside 400ms guard window -> must be ignored.
wtype -k Return
sleep 0.12
$ATSPI wait-window --name "Action approval request" --timeout 1
echo "[PASS] Sway: confirmation 400 ms guard ignored immediate Return"

python3 - <<'PY'
import json, subprocess
data = json.loads(subprocess.check_output(["python3", "/src/tests/desktop/atspi_helper.py", "dump-texts"]).decode())
panel = data.get("FreeSky command bar", [])
card = data.get("Action approval request", [])
assert not any("Waiting" in t for t in panel), f"The card says it already: {panel}"
assert any("delete 14 screenshots" in t for t in card), f"Missing core message: {card}"
assert any("Counts as deleting. You decide this in Settings, Safety." in t for t in card), f"Missing neutral category line: {card}"
assert not any("Permanently removes" in t for t in card), f"Contradictory text must be gone: {card}"
PY

sleep 0.45
$ATSPI check-focus --window "Action approval request" --expect "Don't Allow"
wtype -k Return
$ATSPI wait-window --name "Action approval request" --gone --timeout 5
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
echo "[PASS] Sway: confirmation card neutral copy, default focus Don't Allow"

# Close target app before Part 2 (settings, connect dialogs, onboarding, 150% scale, and optional screenshots).
kill "$TARGET_PID" 2>/dev/null || true
wait "$TARGET_PID" 2>/dev/null || true
kill_freesky

skip_shots=${FREESKY_SKIP_SCREENSHOTS:-0}
shot() {
  [[ $skip_shots == 1 ]] && return
  sleep "$1"
  grim "$SHOTS/$2"
}

if [[ $skip_shots == 1 ]]; then
  echo "=== [Sway] Part 2: Settings, Connect dialogs, Onboarding, and 150%-scale checks (screenshots skipped) ==="
else
  echo "=== [Sway] Part 2: Capturing Light, Dark, and 150%-scale screenshots ==="
  rm -f "$SHOTS"/sway_*.png
fi

capture_theme() {
  local mode="$1" # light or dark
  local env_args=()
  if [[ "$mode" == "dark" ]]; then
    env_args=(ADW_DEBUG_COLOR_SCHEME=prefer-dark)
  fi

  start_freesky "${env_args[@]}"

  if [[ $skip_shots != 1 ]]; then
    shot 0.25 "sway_${mode}_idle.png"

    "$BIN" mute
    for moment in "Listening listening" "One_moment understanding"; do
      read -r words name <<<"$moment"
      $ATSPI wait-text --window "FreeSky command bar" --text "${words/_/ }" --timeout 8
      shot 0.35 "sway_${mode}_${name}.png"
    done
    "$BIN" mute
    $ATSPI wait-text --window "FreeSky command bar" --text "Turn the microphone on" --timeout 5

    if [[ "$mode" == "light" ]]; then
      # Toggle hide+show so show(true) focuses the composer directly, then type text
      # to verify vertical alignment of typed text vs mic/send.
      "$BIN" toggle
      $ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
      "$BIN" toggle
      $ATSPI wait-window --name "FreeSky command bar" --timeout 5
      sleep 0.15
      wtype "Check quarterly budget"
      shot 0.2 "sway_${mode}_typed.png"
      wtype -M ctrl -k a -m ctrl -k BackSpace
      sleep 0.1
    fi

    "$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files and check budget"
    $ATSPI wait-window --name "FreeSky Overlay" --timeout 10
    $ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
    # Until the animation is drawn and the bar has moved down for it.
    shot 1.2 "sway_${mode}_working.png"

    if [[ "$mode" == "light" ]]; then
      "$BIN" mute
      $ATSPI wait-text --window "FreeSky command bar" --text "Mute the microphone" --timeout 5
      shot 0.3 "sway_light_working_listening.png"
      "$BIN" mute
      $ATSPI wait-text --window "FreeSky command bar" --text "Turn the microphone on" --timeout 5
      "$BIN" toggle
      $ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
      $ATSPI wait-window --name "Capture status indicator" --timeout 5
      shot 0.2 "sway_light_minimised_capturing.png"
      "$BIN" toggle
      $ATSPI wait-window --name "FreeSky command bar" --timeout 5
    fi

    "$BIN" stop
    $ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5

    if [[ "$mode" == "light" ]]; then
      "$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "pause for takeover demo"
      $ATSPI wait-text --window "FreeSky command bar" --text "Resume the paused task" --timeout 5
      shot 0.15 "sway_light_takeover.png"
      "$BIN" stop
      $ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5
    fi

    "$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Delete old screenshots"
    $ATSPI wait-window --name "Action approval request" --timeout 5
    shot 0.55 "sway_${mode}_confirm.png"
    "$BIN" stop
    $ATSPI wait-window --name "Action approval request" --gone --timeout 5
  fi

  "$BIN" toggle
  $ATSPI wait-window --name "FreeSky command bar" --gone --timeout 5
  "$BIN" settings
  $ATSPI wait-window --name "FreeSky Settings" --timeout 18
  $ATSPI wait-text --window "FreeSky Settings" --text "There is no API key for OpenAI." --timeout 5
  shot 0.45 "sway_${mode}_settings.png"
  # The rows at the side can only be clicked with a pointer.
  python3 /src/tests/desktop/wl_click.py 112 133
  $ATSPI wait-text --window "FreeSky Settings" --text "Eye" --timeout 5
  shot 2 "sway_${mode}_general.png"
  tab_to "FreeSky Settings" "Terms of use"
  opens https://freesky.dev/terms/
  wtype -k Down; opens https://freesky.dev/privacy/
  wtype -k Down; opens https://github.com/stefanodecillis/freesky
  shot 0.5 "sway_${mode}_about.png"
  echo "[PASS] Sway: the terms, the privacy policy and the source open with the keyboard"
  python3 /src/tests/desktop/wl_click.py 112 247
  $ATSPI wait-text --window "FreeSky Settings" --text "Learned by FreeSky" --timeout 5
  shot 0.5 "sway_${mode}_memory.png"
  python3 /src/tests/desktop/wl_click.py 112 323
  $ATSPI wait-text --window "FreeSky Settings" --text "Share usage data" --timeout 5
  shot 0.5 "sway_${mode}_privacy.png"
  python3 /src/tests/desktop/wl_click.py 112 285
  $ATSPI wait-text --window "FreeSky Settings" --text "Ask before unknown buttons" --timeout 5
  shot 0.5 "sway_${mode}_safety.png"
  python3 /src/tests/desktop/wl_click.py 112 399
  $ATSPI wait-text --window "FreeSky Settings" --text "Where the time goes" --timeout 5
  shot 0.5 "sway_${mode}_diagnostics.png"
  python3 /src/tests/desktop/wl_click.py 112 437
  $ATSPI wait-text --window "FreeSky Settings" --text "Work inside apps" --timeout 5
  shot 0.5 "sway_${mode}_lab.png"
  python3 /src/tests/desktop/wl_click.py 112 95
  $ATSPI wait-text --window "FreeSky Settings" --text "There is no API key for OpenAI." --timeout 5

  $ATSPI click-widget --window "FreeSky Settings" --name "Connect: Gemini"
  $ATSPI wait-text --window "FreeSky Settings" --text "Get an API key" --timeout 5
  shot 0.45 "sway_${mode}_connect_key.png"
  $ATSPI click-widget --window "FreeSky Settings" --name "Cancel"
  $ATSPI wait-text --window "FreeSky Settings" --text "Get an API key" --gone --timeout 5
  $ATSPI click-widget --window "FreeSky Settings" --name "Continue with ChatGPT: ChatGPT"
  $ATSPI wait-text --window "FreeSky Settings" --text "Does the page show an error" --timeout 5
  shot 0.45 "sway_${mode}_connect_browser.png"
  $ATSPI click-widget --window "FreeSky Settings" --name "Cancel"
  $ATSPI wait-text --window "FreeSky Settings" --text "Does the page show an error" --gone --timeout 5
  # Not on the screen, but there.
  $ATSPI click-widget --window "FreeSky Settings" --name "Connect: Your own server"
  $ATSPI wait-text --window "FreeSky Settings" --text "Connect a server" --timeout 5
  sleep 0.3
  wtype "nowhere:8080"
  wtype -k Return
  $ATSPI wait-text --window "FreeSky Settings" --text "Nothing answers at this address." --timeout 8
  shot 0.45 "sway_${mode}_connect_server.png"
  kill_freesky

  # First-run onboarding (fresh empty XDG_CONFIG_HOME, non-demo)
  local tmpcfg
  tmpcfg=$(mktemp -d)
  env "${env_args[@]}" XDG_CONFIG_HOME="$tmpcfg" "$BIN" >/tmp/freesky-onboard.log 2>&1 &
  PIDS+=($!)
  $ATSPI wait-window --name "Set up FreeSky" --timeout 18
  shot 0.35 "sway_${mode}_onboarding.png"
  # A link in a text, and the next one in the same text.
  tab_to "Set up FreeSky" "By using FreeSky you accept the terms of use."
  opens https://freesky.dev/terms/
  wtype -k Tab; opens https://freesky.dev/privacy/
  echo "[PASS] Sway: the first setup leads to the terms and the privacy policy"
  kill_freesky
  rm -rf "$tmpcfg"
}

capture_theme light
if [[ $skip_shots != 1 ]]; then
  capture_theme dark
fi

# 150% text scale check via gsettings (GTK4 Wayland honours text-scaling-factor -> 147456 xft-dpi).
gsettings set org.gnome.desktop.interface text-scaling-factor 1.5
start_freesky
"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Open Files"
$ATSPI wait-text --window "FreeSky command bar" --text "Working" --timeout 10
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5

"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "pause for takeover demo"
$ATSPI wait-text --window "FreeSky command bar" --text "Resume the paused task" --timeout 5
shot 0.15 "sway_light_scale150_takeover.png"
"$BIN" stop
$ATSPI wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 5

"$BIN" stop >/dev/null; sleep 0.3; "$BIN" ask "Delete old screenshots"
$ATSPI wait-window --name "Action approval request" --timeout 5
shot 0.55 "sway_light_scale150_confirm.png"
kill_freesky
gsettings set org.gnome.desktop.interface text-scaling-factor 1.0

echo "=== [Sway] ALL CHECKS PASSED ==="
[[ $skip_shots == 1 ]] || ls -lh "$SHOTS"/sway_*.png
