#!/usr/bin/env bash
# The page about the memory, with the real core: what is on it is what is on disk.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_memory.sh
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
bin=/src/target/debug/freesky
atspi="python3 /src/tests/desktop/atspi_helper.py"
XDG_CONFIG_HOME=$(mktemp -d); export XDG_CONFIG_HOME
dir=$XDG_CONFIG_HOME/freesky; mkdir -p "$dir"
# As an earlier version has left it: on, and with a note that nobody could see.
printf '[general]\nonboarded = true\n[privacy]\nremember = true\n' > "$dir/config.toml"
printf -- '- Prefers metric units\n' > "$dir/memory.md"
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 90000 "" >/dev/null 2>&1 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT

window="FreeSky Settings"
sees() { $atspi wait-text --window "$window" --text "$1" --timeout 8 "${@:2}"; }
press() { $atspi click-widget --window "$window" --name "$1"; }
fail() { echo "FAIL: $1"; cat "$dir"/*.toml; exit 1; }
# It slides in, which takes up to a second without a graphics card, and out again.
undo() { sees "Undo"; press "Undo"; sees "Undo" --gone; }
holds() { for _ in $(seq 40); do grep -qF -- "$2" "$dir/$1" 2>/dev/null && return; sleep 0.05; done; fail "$1 lacks $2"; }
page() { python3 /src/tests/desktop/wl_click.py 112 247; sees "What FreeSky knows"; sleep 0.4; }

click_row() { read -r x y < <($atspi widget-extents --in-window --window "$window" --name "$1" |
  python3 -c 'import json, sys; e = json.load(sys.stdin); print(e["x"] + 20, e["y"] + e["h"] // 2 + 25)'); python3 /src/tests/desktop/wl_click.py "$x" "$y"; sleep 0.5; }

"$bin" settings >/tmp/freesky.log 2>&1 &
$atspi wait-window --name "$window" --timeout 15; sleep 0.5
page
sees "Prefers metric units"; sees "Learned by FreeSky"
holds memory.toml 'text = "Prefers metric units"'
[[ ! -e $dir/memory.md ]] || fail "the old file is still there"
press "Remember what helps in later tasks"
holds config.toml $'[memory]'; holds config.toml "enabled = true"
grep -q remember "$dir/config.toml" && fail "the old setting is still there"
echo "PASS: an old note can be seen, and the memory is off until it is switched on"

click_row "New entry"
wtype "Uses the browser profile Work for clients"; wtype -k Return
sees "Written by you"
holds memory.toml 'text = "Uses the browser profile Work for clients"'
wtype "Name for forms: Ada Lovelace"; wtype -k Return
holds memory.toml 'text = "Name for forms: Ada Lovelace"'
echo "PASS: entries can be added one after the other"
wtype "Name for forms: Ada Lovelace"; wtype -k Return; sees "The memory holds that already."
wtype -k Return; sleep 0.3; sees "The memory holds that already."
wtype " King"; wtype -k Return; sees "The memory holds that already." --gone
holds memory.toml 'text = "Name for forms: Ada Lovelace King"'
echo "PASS: the page says why something is refused, and what was written stays"

press "Change: Prefers metric units"; sees "Change this entry"; sleep 0.4
wtype -M ctrl -k End -m ctrl; wtype " and 24 hours"; wtype -k Return
sees "Change this entry" --gone; sees "Prefers metric units and 24 hours"
holds memory.toml 'text = "Prefers metric units and 24 hours"'
echo "PASS: an entry can be changed"

press "Remove: Uses the browser profile Work for clients"
sees "Remove: Uses the browser profile Work for clients" --gone
sees "Remove: Name for forms: Ada Lovelace"
grep -q "profile Work" "$dir/memory.toml" && fail "it is still on disk"
undo; sees "Remove: Uses the browser profile Work for clients"
holds memory.toml 'text = "Uses the browser profile Work for clients"'
press "Remove: Prefers metric units and 24 hours"; undo; sees "Remove: Prefers metric units and 24 hours"
echo "PASS: what was taken away by mistake comes back"
press "Forget…"; sees "This cannot be undone."
$atspi click-widget --window "$window" --name "Cancel"; sees "This cannot be undone." --gone
sees "Prefers metric units and 24 hours"
echo "PASS: one entry goes, and all of them only after a question"

# Typing anywhere searches all pages.
$atspi click-widget --window "$window" --name "Search the settings"; sleep 0.3
wtype "login"; sees "Open FreeSky at login"; sees "Open or close FreeSky"
echo "PASS: the settings can be searched"
click_row "Open or close FreeSky"
sees "Press the new keys."
wtype k; sees "Add Super, Ctrl or Alt to it."
wtype -M ctrl -M alt -k k -m alt -m ctrl
sees "Press the new keys." --gone; sees "Ctrl+Alt+K"
click_row "Stop at once"; wtype -M ctrl -M alt -k k -m alt -m ctrl
sees "FreeSky uses these keys already."; wtype -k Escape; sees "FreeSky uses these keys already." --gone
holds config.toml 'shortcut = "ctrl+alt+k"'
echo "PASS: a shortcut is set by pressing it, and a letter alone is none"
