#!/usr/bin/env bash
# Connecting with the real core, from the first setup to the settings. A mock stands in for Ollama.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_connect.sh
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
bin=/src/target/debug/freesky
atspi="python3 /src/tests/desktop/atspi_helper.py"
XDG_CONFIG_HOME=$(mktemp -d); export XDG_CONFIG_HOME
config=$XDG_CONFIG_HOME/freesky/config.toml
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 90000 "" >/dev/null 2>&1 &
python3 /src/tests/desktop/mock_models.py /tmp/mock.log &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT
sleep 1

window="Set up FreeSky"
sees() { $atspi wait-text --window "$window" --text "$1" --timeout 8 "${@:2}"; }
press() { $atspi click-widget --window "$window" --name "$1"; }
fail() { echo "FAIL: $1"; exit 1; }

"$bin" >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "$window" --timeout 15
sees "Connect: Ollama"
press "Continue"; sleep 0.6; sees "Connect an AI"
echo "PASS: there is no going on without a model"

press "Skip for Now"; sees "Let FreeSky see and work"; press "Continue"
sees "Almost set up"; sees "No AI is connected"
press "Connect: No AI is connected"; sees "Connect an AI"
echo "PASS: the end of the setup says what is missing, and leads there"

press "Continue with ChatGPT: ChatGPT"
window="Connect ChatGPT"; sees "Does the page show an error"
doors() { grep -c ' 0A ' /proc/net/tcp; }
before=$(doors); press "Try Again"; sleep 1; sees "Does the page show an error"
[[ $(doors) == "$before" ]] || fail "the attempt before is still waiting"
press "Cancel"; window="Set up FreeSky"; $atspi wait-window --name "Connect ChatGPT" --gone --timeout 5
echo "PASS: whoever sees an error in the browser can try again"

press "Connect: LM Studio"
# This window cannot change its size, so its dialogs are windows of their own.
window="Connect LM Studio"; sees "LM Studio is not running on this computer."; press "Cancel"
window="Set up FreeSky"; $atspi wait-window --name "Connect LM Studio" --gone --timeout 5
press "Connect: Ollama"
sees "Disconnect: Ollama"; sees "Qwen3 Vl"; sees "Whisper 1"
sees "Connect: Ollama" --gone
$atspi wait-window --name "Connect Ollama" --gone --timeout 5
grep -q 'model = "qwen3-vl"' "$config" || fail "the model is not in the settings"
echo "PASS: what runs on this computer is connected with one click"

press "Test: Tasks"; sees "Testing…"; sees "<b>out of memory</b> & more"
echo "PASS: a failed test says why, in the row"
sees "Your AI is connected"
press "Continue"; sees "Let FreeSky see and work"
echo "PASS: with a model it goes on"
[[ $(grep -c "11434 GET" /tmp/mock.log) == 1 ]] || fail "the list has been asked for more than once"
press "Continue"; sees "Everything is set up"; sees "Show me what is on my screen"
grep -q "onboarded = true" "$config" && fail "nobody has finished the setup yet"
pkill -f "$bin"; while pgrep -f "$bin" >/dev/null || busctl --user status dev.freesky.FreeSky >/dev/null 2>&1; do sleep 0.05; done
"$bin" >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "$window" --timeout 15; sees "Your AI is connected"; sleep 0.4
swaymsg '[title="Set up FreeSky"] kill' >/dev/null
$atspi wait-window --name "$window" --gone --timeout 5; sleep 0.5
grep -q "onboarded = true" "$config" && fail "whoever closes the first page has not seen the choice about usage data"
echo "PASS: a setup that was closed before its end is not over"
"$bin" settings; $atspi wait-window --name "FreeSky Settings" --timeout 8
pkill -f "$bin"; while pgrep -f "$bin" >/dev/null || busctl --user status dev.freesky.FreeSky >/dev/null 2>&1; do sleep 0.05; done
"$bin" >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "$window" --timeout 15; sees "Your AI is connected"; sleep 0.4
press "Continue"; sees "Let FreeSky see and work"; press "Continue"; sees "Everything is set up"
press "Start"
$atspi wait-window --name "$window" --gone --timeout 5
$atspi wait-window --name "FreeSky command bar" --timeout 5
for _ in $(seq 40); do grep -q "onboarded = true" "$config" && break; sleep 0.05; done
grep -q "onboarded = true" "$config" || fail "the setup would come back"
echo "PASS: Start closes the setup and opens the bar"

pkill -f "$bin"; while pgrep -f "$bin" >/dev/null || busctl --user status dev.freesky.FreeSky >/dev/null 2>&1; do sleep 0.05; done
: >/tmp/mock.log
window="FreeSky Settings"
# The window is there before the settings have been read.
"$bin" settings >/tmp/freesky.log 2>&1 &
sees "Disconnect: Ollama"; sees "Qwen3 Vl"; sleep 1
[[ $(cat /tmp/mock.log) == "11434 GET /v1/models" ]] || fail "asked for: $(cat /tmp/mock.log)"
echo "PASS: the settings ask for each list once"

press "Connect: Your own server"; sees "Connect a server"; sleep 0.4
wtype "localhost:8080"; wtype -k Return
sees "The server wants a key."; sees "Enter the key it was set up with."
press "Cancel"; sees "The server wants a key." --gone
echo "PASS: a server that wants a key says so"

press "Disconnect: Ollama"; sees "Disconnect Ollama?"; press "Disconnect"
sees "Disconnect: Ollama" --gone; sees "Connect: Ollama"
sleep 0.3; grep -q "qwen3-vl\|11434" "$config" && fail "something of it is left in the settings"
echo "PASS: disconnecting leaves nothing behind"
