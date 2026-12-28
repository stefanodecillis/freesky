#!/usr/bin/env bash
# Answers written on the whole screen: what they take from the user, and what they leave them.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_canvas.sh
# With FREESKY_SHOTS=directory it keeps a picture of each kind of answer.
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
bin=/src/target/debug/freesky
atspi="python3 /src/tests/desktop/atspi_helper.py"
click="python3 /src/tests/desktop/wl_click.py"
log=$(mktemp)
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 90000 "" >/dev/null 2>&1 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT

canvas="FreeSky canvas" bar="FreeSky command bar"
fail() { echo "FAIL: $1"; tail -5 "$log" /tmp/freesky.log; exit 1; }
clicks() { grep -c "^CLICK:" "$log" || true; }
sees() { $atspi wait-text --window "$canvas" --text "$1" --timeout 8; }
gone() { $atspi wait-window --name "$canvas" --gone --timeout "${1:-5}" >/dev/null 2>&1; }
# It has to be there for a moment before a click beside it counts.
ask() { "$bin" stop >/dev/null; sleep 0.3; "$bin" ask "$1"; $atspi wait-window --name "$canvas" --timeout 8; sleep 0.8; }

python3 /src/tests/desktop/gtk_target_app.py --log "$log" >/dev/null 2>&1 &
for _ in $(seq 100); do grep -q "^FOCUS:True" "$log" && break; sleep 0.05; done
"$bin" --demo >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "$bar" --timeout 15

ask "How is the weather?"; sees "21 °C, and dry until Sunday"
wtype "still mine"
for _ in $(seq 40); do grep -q "^TEXT:still mine$" "$log" && break; sleep 0.05; done
grep -q "^TEXT:still mine$" "$log" || fail "the answer has taken the keyboard"
echo "PASS: whoever types goes on typing while an answer comes"

before=$(clicks)
$click 200 400; sleep 0.4
gone 1 && fail "a click on the text has closed it"
$click 1100 700
gone || fail "a click beside the text has not closed it"
[[ $(clicks) == "$before" ]] || fail "a click for the answer has gone through it"
$click 1100 700
for _ in $(seq 40); do [[ $(clicks) != "$before" ]] && break; sleep 0.05; done
[[ $(clicks) != "$before" ]] || fail "something is left of it that takes clicks"
echo "PASS: a click beside the text takes the answer away and does nothing else"

ask "How is the weather?"
$atspi wait-text --window "$bar" --text "Turn the microphone on" --timeout 5
$click 768 30
$atspi wait-text --window "$bar" --text "Mute the microphone" --timeout 5 || fail "the bar is out of reach"
gone 1 && fail "a click on the bar has closed the answer"
$click 768 30
echo "PASS: the bar stays in reach"

ask "Where is the export?"; sees "Export is in the menu File, below Print."
before=$(clicks)
$click 980 620
for _ in $(seq 40); do [[ $(clicks) != "$before" ]] && break; sleep 0.05; done
[[ $(clicks) != "$before" ]] || fail "what is pointed out cannot be clicked"
echo "PASS: an answer that points something out leaves it bright and in reach"
[[ -z ${FREESKY_SHOTS:-} ]] || grim "$FREESKY_SHOTS/where.png"

for one in "weather:fact:21 °C" "why is the train late:reason:The railway expects" "this week:list:dentist" \
  "two plans:table:As many as you like" "which command:code:max-depth"; do
  IFS=: read -r question name words <<<"$one"
  ask "$question"; sees "$words"
  [[ -z ${FREESKY_SHOTS:-} ]] || grim "$FREESKY_SHOTS/$name.png"
done
echo "PASS: facts, reasons, lists, tables and code are written in full"
! grep -E "CRITICAL|WARNING.*(Gtk|Pango)|Theme parser" /tmp/freesky.log || fail "GTK has complained"
