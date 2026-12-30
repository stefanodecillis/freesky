#!/usr/bin/env bash
# New versions, from the page to the one that runs: installed by scripts/install.sh, found, fetched and started without
# a click while nobody uses FreeSky, and only then. One that does not run brings the old one back.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_update.sh
# All versions are the same build. In a rehearsal it takes the name of its folder for its version.
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
cd "$(dirname "$0")/../.."
built=$PWD/target/debug/freesky atspi="python3 $PWD/tests/desktop/atspi_helper.py"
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
publish() { # VERSION [PROGRAM]
  install -m755 "${2:-$work/program}" "$new/bin/freesky"
  tar -C "$work/new" -cf - freesky | gzip -1 > "$page/freesky-linux-$(uname -m).tar.gz"
  touch "$page"/freesky-linux-{x86_64,aarch64}.tar.gz
  for other in x86_64 aarch64; do [[ -s $page/freesky-linux-$other.tar.gz ]] || echo none > "$page/freesky-linux-$other.tar.gz"; done
  FREESKY_VERSION=$1 FREESKY_DOWNLOADS=$address FREESKY_NOTES_URL=$address UPDATE_SIGNING_KEY=$seed \
    FREESKY_PUBLIC_KEY=$public scripts/release/linux-feed.sh "$page" >/dev/null
}
rehearse() {
  env FREESKY_UPDATE_TEST_PAGE="$address" FREESKY_UPDATE_TEST_KEY="$public" FREESKY_UPDATE_TEST_QUIET=3 "$@"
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
sees() { $atspi wait-text --window "FreeSky Settings" --text "$1" --timeout 15 "${@:2}" >/dev/null || fail "no \"$1\""; }

publish 0.1.0
FREESKY_DOWNLOADS=http://127.0.0.1:8123/page FREESKY_PUBLIC_KEY=$public sh scripts/install.sh 2>"$log" || fail "not installed"
[[ $("$freesky" --version) == "FreeSky 0.1.0" ]] || fail "0.1.0 does not start"
publish 0.1.1
rehearse "$freesky" --background >"$log" 2>&1 &
becomes 0.1.1
is_quiet
[[ $(ls "$data/versions") == $'0.1.0\n0.1.1' ]] || fail "the old one is gone too early"
echo "PASS: it updates itself without a click, and is just there afterwards"

rehearse "$freesky" ask "Think about it"
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 10 >/dev/null
[[ $(windows) -gt 0 ]] || fail "this test would not see a window"
publish 0.1.2
answer=$(rehearse "$freesky" update)
grep -q "0.1.2 is ready. It is put in place when you are not using FreeSky." <<< "$answer" || fail "it says: $answer"
sleep 7
[[ $(who) == 0.1.1 && $(readlink "$data/next") == versions/0.1.2 ]] || fail "it did not wait for the task"
$atspi wait-text --window "FreeSky command bar" --text "Working" --timeout 1 >/dev/null || fail "the task is gone"
rehearse "$freesky" stop
sleep 5
[[ $(who) == 0.1.1 ]] || fail "it did not wait until the bar was closed"
rehearse "$freesky" toggle
becomes 0.1.2
is_quiet
echo "PASS: it waits for the task to end and the bar to close"

printf '#!/bin/sh\n[ "$1" != --version ] || { echo "FreeSky 0.1.3"; exit; }\necho "$@" >> %s\nexit 1\n' "$work/tried" > "$work/broken"
publish 0.1.3 "$work/broken"
for _ in $(seq 200); do [[ -s $data/refused ]] && break; sleep 0.1; done
[[ $(cat "$data/refused") == 0.1.3 ]] || fail "0.1.3 is not refused"
becomes 0.1.2
is_quiet
sleep 6
[[ $(cat "$work/tried") == --background && $(who) == 0.1.2 ]] || fail "it tries again and again"
[[ $(ls "$data/versions") == 0.1.2 ]] || fail "the broken one is still there"
echo "PASS: one that does not start brings the old one back, once"

rehearse "$freesky" settings
$atspi wait-window --name "FreeSky Settings" --timeout 15 >/dev/null
sleep 0.5
python3 tests/desktop/wl_click.py 112 133
sees "FreeSky 0.1.2"; sees "0.1.3 does not start on this computer, so FreeSky stays at 0.1.2."
publish 0.1.4
sees "0.1.4 is ready. It is put in place when you are not using FreeSky."
sleep 5
[[ $(who) == 0.1.2 ]] || fail "it restarted while its settings were open"
$atspi click-widget --window "FreeSky Settings" --name "Restart now" >/dev/null
becomes 0.1.4
is_quiet
echo "PASS: the settings say what has happened, and restart it at once"

pkill -f "$data/versions"
for _ in $(seq 50); do [[ -z $(who) ]] && break; sleep 0.1; done
publish 0.1.5
answer=$(rehearse "$freesky" update)
grep -q "0.1.5 is ready. FreeSky begins with it the next time it starts." <<< "$answer" || fail "it says: $answer"
[[ $(readlink "$data/current") == versions/0.1.4 && -z $(who) ]] || fail "it has started something"
rehearse "$freesky" >"$log" 2>&1 &
$atspi wait-text --window "FreeSky command bar" --text "Ask FreeSky" --timeout 15 >/dev/null
becomes 0.1.5
[[ $(rehearse "$freesky" update) == "FreeSky 0.1.5 is up to date." ]] || fail "it is not up to date"
echo "PASS: the next start is the new version, with the window that was asked for"

sh scripts/install.sh --uninstall 2>"$log"
for _ in $(seq 50); do [[ -z $(who) ]] && break; sleep 0.1; done
[[ -z $(who) && ! -e $data && ! -L $freesky && -s $HOME/.config/freesky/config.toml ]] || fail "it is not gone"
if answer=$("$built" update 2>&1); then fail "a build of one's own was updated"; fi
[[ $answer == "This is a build of your own. It does not update itself." ]] || fail "it says: $answer"
echo "PASS: what was installed goes, and a build of one's own stays as it is"
