#!/usr/bin/env bash
# Listening on this computer: the offer, the download as the demo plays it, and what the bar says. Takes the pictures.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_listening.sh [light|dark]
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
mode=${1:-light}
[[ $mode == dark ]] && export ADW_DEBUG_COLOR_SCHEME=prefer-dark
bin=/src/target/debug/freesky
shots=${SHOTS:-/src/docs/screenshots}; mkdir -p "$shots"
atspi="python3 /src/tests/desktop/atspi_helper.py"
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 170000 "" >/dev/null 2>&1 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT

window="FreeSky Settings"
sees() { $atspi wait-text --window "$window" --text "$1" --timeout 8 "${@:2}"; }
press() { sees "$1"; $atspi click-widget --window "$window" --name "$1"; }
picture() { [[ ${FREESKY_SKIP_SCREENSHOTS:-0} == 1 ]] && return; sleep 0.5; grim "$shots/sway_${mode}_$1.png"; }
# How the download goes, then what to open.
start() {
  pkill -f "$bin" || true
  while pgrep -f "$bin" >/dev/null || busctl --user status dev.freesky.FreeSky >/dev/null 2>&1; do sleep 0.05; done
  env FREESKY_DEMO_DOWNLOAD="$1" "${@:3}" "$bin" --demo ${2:+"$2"} >/tmp/freesky.log 2>&1 &
}

start stays settings
sees "To speak them, let this computer listen. It is free, needs one download of 279 MB"
picture listening_offer
press "Set Up: Listening"
sees "Getting ready to listen: 112 of 279 MB. You can go on meanwhile."; sees "Cancel: Listening"
picture listening_download
press "Cancel: Listening"
sees "Getting ready to listen" --gone; sees "Set Up: Listening"
echo "PASS: one click begins the download, and one gives it up"

start breaks settings
press "Set Up: Listening"
sees "The download is interrupted at 112 of 279 MB. It continues when the connection is back."
echo "PASS: a lost connection is said, and needs nobody"

start full settings
press "Set Up: Listening"
sees "There is not enough room on this computer. Free 379 MB, then try again."
picture listening_failed
press "Try Again: Listening"; sees "Writes down what you say, on this computer."
echo "PASS: what the user can do about a failure stands in the row"

start works settings
press "Set Up: Listening"
sees "Writes down what you say, on this computer. The recording does not leave it."
sees "Listens to you, 279 MB"; sees "Test: Listening"
picture listening_ready
press "Remove: This computer"; sees "Remove the download?"; press "Remove"
sees "Listens to you, 279 MB" --gone; sees "Set Up: Listening"
echo "PASS: it can be removed again"

window="FreeSky command bar"
start stays toggle
sees "Ask FreeSky"; sleep 0.5
sees "Nothing is set up" --gone
press "Turn the microphone on"
sees "Nothing is set up to listen to you."; sees "This computer can do it, with one download of 279 MB."
picture bar_nobody_listens
press "Set Up"
sees "Getting ready to listen: 40 %."; sees "You can type meanwhile."
picture bar_getting_ready
"$bin" toggle; $atspi wait-window --name "$window" --gone --timeout 5
"$bin" toggle; sees "Ask FreeSky"; sees "Getting ready to listen" --gone
echo "PASS: the bar speaks of it only to whoever wants to speak"

window="Set up FreeSky"
start stays "" FREESKY_DEMO_FIRST=1
sees "To speak them, let this computer listen."
picture onboarding_listening
press "Set Up: Listening"; sees "Getting ready to listen: 112 of 279 MB."
press "Continue"; sees "Let FreeSky see and work"
echo "PASS: the first setup goes on while it is downloaded"
