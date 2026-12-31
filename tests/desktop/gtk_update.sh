#!/usr/bin/env bash
# New versions, from the page to the one that runs: installed by scripts/install.sh, found, fetched and started without
# a click while nobody uses FreeSky, and only then. One that does not run brings the old one back.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_update.sh
# All versions are the same build. In a rehearsal it takes the name of its folder for its version. The first is the one the
# build really has, because install.sh asks it, and the others count on from there.
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
cd "$(dirname "$0")/../.."
built=$PWD/target/debug/freesky atspi="python3 $PWD/tests/desktop/atspi_helper.py"
first=$("$built" --version)
first=${first#FreeSky }
v=(); for step in $(seq 0 7); do v+=("${first%.*}.$((${first##*.} + step))"); done
work=$(mktemp -d)
export HOME=$work/home
data=$HOME/.local/share/freesky freesky=$HOME/.local/bin/freesky log=$work/freesky.log
mkdir -p "$HOME/.config/freesky"
cat > "$HOME/.config/freesky/config.toml" <<'TOML'
[general]
onboarded = true
[agent]
provider = "ollama"
model = "qwen3-vl"
[[providers]]
id = "ollama"
style = "openai_chat"
base_url = "http://127.0.0.1:11434/v1"
keyless = true
TOML
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 300000 "" >/dev/null 2>&1 &
python3 tests/desktop/mock_models.py "$work/models.log" thinking &
python3 tests/release/server.py "$work" 8123 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$data/versions" || true; rm -rf "${work:?}"' EXIT

fail() { echo "FAIL: $1"; ls -l "$data" "$data/versions"; cat "$log"; exit 1; }

# The page, signed with a pair that is made up here.
seed=$(head -c 32 /dev/urandom | base64)
public=$({ printf '\x30\x2e\x02\x01\x00\x30\x05\x06\x03\x2b\x65\x70\x04\x22\x04\x20'; base64 -d <<< "$seed"; } |
  openssl pkey -inform DER -pubout -outform DER | tail -c 32 | base64)
page=$work/page/latest/download address=http://127.0.0.1:8123/page/latest/download
new=$work/new/freesky
mkdir -p "$page" "$new/bin" "$new/share/applications"
cp -R crates/freesky-gtk/data/icons "$new/share/"
cp crates/freesky-gtk/data/dev.freesky.FreeSky.desktop "$new/share/applications/"
strip -o "$work/program" "$built"
install -m755 "$work/program" "$new/bin/freesky"
tar -C "$work/new" -cf - freesky | gzip -1 > "$work/default.tar.gz"
publish() { # VERSION [PROGRAM]
  local archive
  archive="$page/freesky-linux-$(uname -m).tar.gz"
  if [[ $# -ge 2 ]]; then
    install -m755 "$2" "$new/bin/freesky"
    tar -C "$work/new" -cf - freesky | gzip -1 > "$archive"
  else
    cp "$work/default.tar.gz" "$archive"
  fi
  touch "$page"/freesky-linux-{x86_64,aarch64}.tar.gz
  for other in x86_64 aarch64; do [[ -s $page/freesky-linux-$other.tar.gz ]] || echo none > "$page/freesky-linux-$other.tar.gz"; done
  FREESKY_VERSION=$1 FREESKY_CHANNEL=stable FREESKY_DOWNLOADS=$address FREESKY_NOTES_URL=$address UPDATE_SIGNING_KEY=$seed \
    FREESKY_PUBLIC_KEY=$public scripts/release/linux-feed.sh "$page" >/dev/null
}
rehearse() {
  env FREESKY_UPDATE_TEST_PAGE="$address" FREESKY_UPDATE_TEST_KEY="$public" FREESKY_UPDATE_TEST_QUIET=2 "$@"
}
# The version that is FreeSky now, or nothing.
who() {
  local pid
  pid=$(busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetConnectionUnixProcessID \
    s dev.freesky.FreeSky 2>/dev/null | cut -d' ' -f2) || return 0
  readlink "/proc/$pid/exe" | sed 's|.*/versions/||; s|/bin/freesky$||'
}
becomes() { # VERSION, as the one that runs and that starts the next time
  for _ in $(seq 300); do
    [[ $(who) == "$1" && $(readlink "$data/current") == "versions/$1" && ! -e $data/next ]] && return
    sleep 0.1
  done
  fail "it is $(who), not $1"
}
windows() { $atspi list-windows --app freesky | grep -c FreeSky || true; }
is_quiet() { # In the background: no bar, no window, and no sign that anything is recorded.
  [[ $(windows) == 0 ]] || fail "there is something to see: $($atspi list-windows --app freesky)"
}
# The icon in the tray. No panel is there, but FreeSky offers it on the bus all the same.
tray() { # PROPERTY
  busctl --user --json=short get-property "$(tray_name)" /StatusNotifierItem org.kde.StatusNotifierItem "$1" | jq -c .data
}
tray_name() { busctl --user list --no-legend | grep -o '^org.kde.StatusNotifierItem-[^ ]*' | head -1; }
tray_menu() {
  busctl --user --json=short -- call "$(tray_name)" /MenuBar com.canonical.dbusmenu GetLayout iias 0 -1 0 |
    jq -c '.data[1][2][].data'
}
tray_click() { # LABEL
  local id
  id=$(tray_menu | jq --arg label "$1" 'select(.[1].label.data == $label) | .[0]')
  [[ -n $id ]] || fail "\"$1\" is not in the menu: $(tray_menu)"
  busctl --user call "$(tray_name)" /MenuBar com.canonical.dbusmenu Event isvu "$id" clicked s "" 0
}
plain_icon() {
  [[ $(tray IconName) == '"dev.freesky.FreeSky-symbolic"' ]] || fail "the icon has a dot: $(tray IconName)"
  [[ $(tray_menu) == *Quit* && $(tray_menu) != *"Restart to update"* ]] || fail "a restart is offered too early: $(tray_menu)"
}
dotted_icon() { # VERSION
  # It has to be found, fetched and unpacked first.
  for _ in $(seq 300); do [[ $(tray IconName) == *-update-symbolic* ]] && break; sleep 0.1; done
  [[ $(tray IconName) == '"dev.freesky.FreeSky-update-symbolic"' ]] || fail "the icon has no dot: $(tray IconName)"
  [[ $(tray ToolTip) == *"\"FreeSky, $1 is ready\""* ]] || fail "the tooltip says $(tray ToolTip)"
  [[ $(tray_menu | head -1) == *"Restart to update"* && $(tray_menu | sed -n 2p) == *separator* ]] || fail "it is not at the top: $(tray_menu)"
}
sees() { $atspi wait-text --window "FreeSky Settings" --text "$1" --timeout 15 "${@:2}" >/dev/null || fail "no \"$1\""; }

publish "${v[0]}"
FREESKY_DOWNLOADS=http://127.0.0.1:8123/page FREESKY_PUBLIC_KEY=$public sh scripts/install.sh 2>"$log" || fail "not installed"
[[ $("$freesky" --version) == "FreeSky ${v[0]}" ]] || fail "${v[0]} does not start"
rehearse "$freesky" --background >"$log" 2>&1 &
for _ in $(seq 100); do [[ $(who) == "${v[0]}" ]] && break; sleep 0.1; done
# Installed again while it runs, once as it is and once after somebody has damaged it, so that the file that runs is gone.
again() {
  FREESKY_DOWNLOADS=http://127.0.0.1:8123/page FREESKY_PUBLIC_KEY=$public sh scripts/install.sh 2>"$work/again" || fail "not installed again: $(cat "$work/again")"
  grep -q "FreeSky is running" "$work/again" || fail "it does not know that FreeSky runs"
}
again
[[ $(who) == "${v[0]}" ]] || fail "the running one was pulled away"
cp "$data/versions/${v[0]}/bin/freesky" "$work/damaged"
echo damage >> "$work/damaged"
mv "$work/damaged" "$data/versions/${v[0]}/bin/freesky"
again
[[ $(who) == "${v[0]}/bin/freesky (deleted)" ]] || fail "this test does not test what it should: $(who)"
publish "${v[1]}"
becomes "${v[1]}"
is_quiet
plain_icon
# As the line for its configuration does it. This Sway has begun with another home.
swaymsg "exec env HOME=$HOME sh -c '~/.local/bin/freesky settings'" >/dev/null || fail "Sway does not take the line"
$atspi wait-window --name "FreeSky Settings" --timeout 15 >/dev/null || fail "a compositor cannot start it"
python3 tests/desktop/wl_click.py 112 133
sees 'exec ~/.local/bin/freesky toggle'
swaymsg '[title="FreeSky Settings"] kill' >/dev/null
$atspi wait-window --name "FreeSky Settings" --gone --timeout 5 >/dev/null
[[ $(ls -v "$data/versions") == "${v[0]}"$'\n'"${v[1]}" ]] || fail "the old one is gone too early"
echo "PASS: it updates itself without a click, also after it was installed again, and is just there afterwards"

rehearse "$freesky" ask "Think about it"
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 10 >/dev/null
[[ $(windows) -gt 0 ]] || fail "this test would not see a window"
publish "${v[2]}"
answer=$(rehearse "$freesky" update)
grep -q "${v[2]} is ready. It is put in place when you are not using FreeSky." <<< "$answer" || fail "it says: $answer"
sleep 4
[[ $(who) == "${v[1]}" && $(readlink "$data/next") == "versions/${v[2]}" ]] || fail "it did not wait for the task"
dotted_icon "${v[2]}"
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 1 >/dev/null || fail "the task is gone"
rehearse "$freesky" stop
sleep 3
[[ $(who) == "${v[1]}" ]] || fail "it did not wait until the bar was closed"
rehearse "$freesky" toggle
becomes "${v[2]}"
is_quiet
echo "PASS: it waits for the task to end and the bar to close"

printf '#!/bin/sh\n[ "$1" != --version ] || { echo "FreeSky %s"; exit; }\necho "$@" >> %s\nexit 1\n' "${v[3]}" "$work/tried" > "$work/broken"
publish "${v[3]}" "$work/broken"
for _ in $(seq 200); do [[ -s $data/refused ]] && break; sleep 0.1; done
[[ $(cat "$data/refused") == "${v[3]}" ]] || fail "${v[3]} is not refused"
becomes "${v[2]}"
is_quiet
sleep 4
[[ $(cat "$work/tried") == --background && $(who) == "${v[2]}" ]] || fail "it tries again and again"
[[ $(ls "$data/versions") == "${v[2]}" ]] || fail "the broken one is still there"
echo "PASS: one that does not start brings the old one back, once"

rehearse "$freesky" settings
$atspi wait-window --name "FreeSky Settings" --timeout 15 >/dev/null
sleep 0.5
python3 tests/desktop/wl_click.py 112 133
sees "FreeSky ${v[2]}"; sees "${v[3]} does not start on this computer, so FreeSky stays at ${v[2]}."
publish "${v[4]}"
sees "${v[4]} is ready. It is put in place when you are not using FreeSky."
sleep 3
[[ $(who) == "${v[2]}" ]] || fail "it restarted while its settings were open"
$atspi click-widget --window "FreeSky Settings" --name "Restart Now" >/dev/null
becomes "${v[4]}"
is_quiet
echo "PASS: the settings say what has happened, and restart it at once"

question="FreeSky is working. Restart now?"
plain_icon
rehearse "$freesky" ask "Think about it"
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 10 >/dev/null
publish "${v[5]}"
dotted_icon "${v[5]}"
tray_click "Restart to update"
$atspi wait-text --text "$question" --timeout 5 >/dev/null || fail "it does not ask"
$atspi click-widget --name "Later" >/dev/null
$atspi wait-text --text "$question" --gone --timeout 5 >/dev/null
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 1 >/dev/null || fail "the task is gone"
tray_click "Restart to update"
$atspi wait-text --text "$question" --timeout 5 >/dev/null || fail "it does not ask again"
[[ $(who) == "${v[4]}" ]] || fail "it did not wait for the answer"
$atspi click-widget --name "Restart" >/dev/null
becomes "${v[5]}"
is_quiet
plain_icon
echo "PASS: the icon in the tray gets a dot, and its menu restarts, during a task only after a question"

rehearse "$freesky" settings
$atspi wait-window --name "FreeSky Settings" --timeout 15 >/dev/null
publish "${v[6]}"
dotted_icon "${v[6]}"
python3 tests/desktop/wl_click.py 112 133
sees "Open FreeSky at login"
$atspi click-widget --window "FreeSky Settings" --name "Copy" >/dev/null
sees "Copied"
swaymsg '[title="FreeSky Settings"] kill' >/dev/null
$atspi wait-window --name "FreeSky Settings" --gone --timeout 5 >/dev/null
# Nobody uses it now, but what was copied would go with it.
sleep 5
[[ $(who) == "${v[5]}" ]] || fail "it took away what was copied"
tray_click "Restart to update"
$atspi wait-text --text "$question" --timeout 0.5 >/dev/null 2>&1 && fail "it asks although nothing runs"
becomes "${v[6]}"
is_quiet
echo "PASS: what was copied from it keeps it from restarting, and without a task one click is enough"

pkill -f "$data/versions"
for _ in $(seq 50); do [[ -z $(who) ]] && break; sleep 0.1; done
publish "${v[7]}"
answer=$(rehearse "$freesky" update)
grep -q "${v[7]} is ready. FreeSky begins with it the next time it starts." <<< "$answer" || fail "it says: $answer"
[[ $(readlink "$data/current") == "versions/${v[6]}" && -z $(who) ]] || fail "it has started something"
rehearse "$freesky" >"$log" 2>&1 &
$atspi wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 15 >/dev/null
becomes "${v[7]}"
[[ $(rehearse "$freesky" update) == "FreeSky ${v[7]} is up to date." ]] || fail "it is not up to date"
echo "PASS: the next start is the new version, with the window that was asked for"

sh scripts/install.sh --uninstall 2>"$log"
for _ in $(seq 50); do [[ -z $(who) ]] && break; sleep 0.1; done
[[ -z $(who) && ! -e $data && ! -L $freesky && -s $HOME/.config/freesky/config.toml ]] || fail "it is not gone"
if answer=$("$built" update 2>&1); then fail "a build of one's own was updated"; fi
[[ $answer == "This is a build of your own. It does not update itself." ]] || fail "it says: $answer"
echo "PASS: what was installed goes, and a build of one's own stays as it is"
