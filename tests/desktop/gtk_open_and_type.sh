#!/usr/bin/env bash
# Opening the bar with its shortcut must put the keyboard into it. Otherwise the instruction
# and its Enter land in whatever application is in front, which may be a chat.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_open_and_type.sh
set -uo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
atspi="python3 /src/tests/desktop/atspi_helper.py"
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 60000 "" >/dev/null 2>&1 &
sleep 1
python3 /src/tests/desktop/gtk_target_app.py --log /tmp/target.log >/dev/null 2>&1 &
for _ in $(seq 100); do grep -q "FOCUS:True" /tmp/target.log 2>/dev/null && break; sleep 0.1; done
/src/target/debug/freesky --demo >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "FreeSky command bar" --timeout 20 >/dev/null 2>&1
/src/target/debug/freesky toggle; $atspi wait-window --name "FreeSky command bar" --gone --timeout 5 >/dev/null 2>&1
/src/target/debug/freesky toggle; $atspi wait-window --name "FreeSky command bar" --timeout 5 >/dev/null 2>&1
sleep 1
wtype "for freesky"; sleep 1
pkill -f debug/freesky
if grep "^TEXT:for freesky" /tmp/target.log; then echo "FAIL: the other application got the instruction"; exit 1; fi
echo "PASS"

# A click anywhere else gives the keyboard back, as with a menu.
: > /tmp/target.log
/src/target/debug/freesky --demo >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "FreeSky command bar" --timeout 20 >/dev/null 2>&1
/src/target/debug/freesky toggle; sleep 0.8; /src/target/debug/freesky toggle; sleep 1
python3 /src/tests/desktop/wl_click.py 200 500; sleep 0.5
python3 /src/tests/desktop/wl_click.py 200 500; sleep 0.5
wtype "for the target"; sleep 1
pkill -f debug/freesky
grep -q "for freesky" /tmp/target.log && { echo "FAIL: the bar let go too early"; exit 1; }
if grep "^TEXT:.*for the target" /tmp/target.log; then echo "PASS"; else echo "FAIL: the bar kept the keyboard"; tail -3 /tmp/target.log; exit 1; fi
