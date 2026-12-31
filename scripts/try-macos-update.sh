#!/usr/bin/env bash
# A real update on this Mac, without a click: FreeSky finds the next version of itself, gets it, puts it in place and
# starts again. The list of versions is on this very computer. The builds have a name, keys, settings and a folder of
# their own, all of it gone afterwards. Nobody has to do anything, and nobody should see anything. Before that, it is
# offered what it must not take, and let down in the middle.
#   scripts/try-macos-update.sh
# FREESKY_WHEN_UNTOUCHED=240 waits, once it is built, until nobody has touched mouse or keyboard for so many seconds.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ID="dev.freesky.UpdateTrial"
TMP="$(cd "$(mktemp -d)" && pwd -P)"
APP="${TMP}/place/FreeSky.app"
PROGRAM="${APP}/Contents/MacOS/FreeSky"
CACHE="${HOME}/Library/Caches/${ID}"
SETTINGS="${TMP}/settings"
FEED="${TMP}/feed"
server="" watcher="" listener=""

fail() { echo "FAILED: $*" >&2; exit 1; }
running() { pgrep -f "^${PROGRAM}" || true; }
quit() {
    local pid
    for pid in $(running); do kill "${pid}"; done
    while [[ -n "$(running)" ]]; do sleep 0.1; done
}
clean_up() {
    quit
    local helper
    for helper in ${watcher} ${listener} ${server}; do
        kill "${helper}" 2>/dev/null || true
        # Else bash tells about it.
        wait "${helper}" 2>/dev/null || true
    done
    defaults delete "${ID}" >/dev/null 2>&1 || true
    # The updater in it has started, too, and macOS remembers both.
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "${APP}" \
        "${APP}/Contents/Frameworks/Sparkle.framework/Versions/B/Updater.app" >/dev/null 2>&1 || true
    rm -rf "${TMP:?}" "${CACHE:?}" "${HOME:?}/Library/HTTPStorages/${ID:?}" "${HOME:?}/Library/Preferences/${ID:?}.plist"
}
trap clean_up EXIT

mkdir -p "${TMP}/place" "${SETTINGS}" "${FEED}"
KEY="$(openssl rand -base64 32)"
PORT="$(/usr/bin/python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
export FREESKY_DOWNLOADS="http://127.0.0.1:${PORT}" FREESKY_NOTES_URL="https://example.org/new"

echo "== Building"
swiftc -O "${ROOT}/scripts/try-macos-update.swift" -o "${TMP}/watch"
FREESKY_TEST_UPDATES=1 FREESKY_TRIAL_BUNDLE_ID="${ID}" FREESKY_TRIAL_FEED="${FREESKY_DOWNLOADS}/appcast.xml" \
    FREESKY_TRIAL_FOLDER="${SETTINGS}" FREESKY_TRIAL_KEY="$(swift "${ROOT}/scripts/release/public-key.swift" <<<"${KEY}")" \
    FREESKY_VERSION=0.0.1 FREESKY_BUILD_NUMBER=1 \
    "${ROOT}/macos/build-app.sh" --output "${TMP}/old/FreeSky.app" >"${TMP}/build.log" 2>&1 || { cat "${TMP}/build.log"; exit 1; }
ditto "${TMP}/old/FreeSky.app" "${TMP}/new/FreeSky.app"
plutil -replace CFBundleShortVersionString -string 0.0.2 "${TMP}/new/FreeSky.app/Contents/Info.plist"
plutil -replace CFBundleVersion -string 2 "${TMP}/new/FreeSky.app/Contents/Info.plist"
codesign --force --sign - "${TMP}/new/FreeSky.app" 2>/dev/null
ditto -c -k --keepParent "${TMP}/new/FreeSky.app" "${TMP}/FreeSky-macos.zip"
for channel in stable nightly; do
    FREESKY_CHANNEL="${channel}" "${ROOT}/scripts/release/appcast.sh" "${TMP}/new/FreeSky.app" "${TMP}/FreeSky-macos.zip" \
        "${TMP}/${channel}.xml" <<<"${KEY}"
done
# Sparkle would ask before it installs this one.
sed -e '/^<!-- sparkle-signatures/,$d' -e 's|<enclosure |<sparkle:minimumAutoupdateVersion>2</sparkle:minimumAutoupdateVersion>&|' \
    "${TMP}/stable.xml" > "${TMP}/asking.xml"
"${ROOT}/macos/.build/artifacts/sparkle/Sparkle/bin/sign_update" --ed-key-file - "${TMP}/asking.xml" <<<"${KEY}" >/dev/null

# Says what it was asked for, and by whom.
/usr/bin/python3 - "${PORT}" "${FEED}" 2>"${TMP}/asked.log" <<'EOF' &
import functools, http.server, sys, time
class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        # Whoever wants to connect to this one is busy with it for a while.
        if self.path.startswith("/slow"):
            time.sleep(60)
        super().do_GET()
    def log_request(self, code="-", size="-"):
        sys.stderr.write(f"{int(code)} {self.command} {self.path} {dict(self.headers)}\n")
        sys.stderr.flush()
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), functools.partial(Handler, directory=sys.argv[2])).serve_forever()
EOF
server=$!

# It would listen at once if somebody opened it. The shortcuts are none that a FreeSky in use would have.
cat > "${SETTINGS}/config.toml" <<'EOF'
[general]
onboarded = true
shortcut = "ctrl+alt+shift+f12"
stop_shortcut = "ctrl+alt+shift+f11"
mute_shortcut = "ctrl+alt+shift+f10"

[voice]
listen_on_open = true
EOF

hash_of() { codesign -d -vvv "$1" 2>&1 | sed -n 's/^CDHash=//p'; }
# What the old version has said about updates.
log_of() { grep -F "FreeSky[$1:" "${TMP}/said.log" || true; }
# Waits until it says this, after what it was heard to say before.
says() {
    local line="" end=$((SECONDS + 60))
    until [[ -n "${line}" ]]; do
        [[ ${SECONDS} -lt ${end} ]] || { log_of "${old}"; fail "It has not said: $1"; }
        sleep 0.2
        line="$(grep -nF -m1 "$1" < <(log_of "${old}" | tail -n "+$((heard + 1))") || true)"
    done
    heard=$((heard + ${line%%:*}))
    echo "It says: ${line#*\] }"
}
installer() { pgrep -f "/Autoupdate .* ${ID} " || true; }
is_old() { [[ "$(hash_of "${APP}")" == "$(hash_of "${TMP}/old/FreeSky.app")" ]]; }
is_new() { [[ "$(hash_of "${APP}")" == "$(hash_of "${TMP}/new/FreeSky.app")" ]]; }
tell() { printf '%s\n' "$1" > "${SETTINGS}/test-pipe"; }
# As the user does it in the settings: want AUTOMATIC CHANNEL
want() {
    tell "$(/usr/bin/python3 - "${SETTINGS}/test-events.jsonl" "$1" "$2" <<'EOF'
import json, sys
events = [json.loads(line)["event"] for line in open(sys.argv[1])]
config = [event["config"] for event in events if event["type"] == "config_changed"][-1]
config["updates"] = {"automatic": sys.argv[2] == "true", "channel": sys.argv[3]}
print(json.dumps({"type": "set_config", "config": config}))
EOF
)"
}
# Somebody comes at the last moment, once FreeSky has decided to restart and before it is told to quit.
come_late() {
    # It is what tells FreeSky to quit.
    kill -STOP "$(installer)"
    says "Restarting to update"
    tell "{\"type\": \"connect\", \"to\": {\"type\": \"server\", \"address\": \"${FREESKY_DOWNLOADS}/slow\", \"key\": null}}"
    until grep -q '"type":"checking"' "${SETTINGS}/test-events.jsonl"; do sleep 0.1; done
    kill -CONT "$(installer)"
}
# As after an update, so that it does not open the bar.
start_old() {
    quit
    heard=0
    rm -rf "${APP:?}" "${CACHE:?}"
    ditto "${TMP}/old/FreeSky.app" "${APP}"
    defaults delete "${ID}" >/dev/null 2>&1 || true
    defaults write "${ID}" updatesRestart -date "$(date -u '+%Y-%m-%d %H:%M:%S +0000')"
    open -g "${APP}"
    for _ in $(seq 50); do old="$(running)"; [[ -z "${old}" ]] || return 0; sleep 0.1; done
    fail "The old version does not start."
}

untouched() { echo $(($(ioreg -c IOHIDSystem | awk '/HIDIdleTime/ {print $NF; exit}') / 1000000000)); }
until [[ "$(untouched)" -ge "${FREESKY_WHEN_UNTOUCHED:-0}" ]]; do sleep 10; done

"${TMP}/watch" "${TMP}" "${CACHE}" > "${TMP}/seen.log" &
watcher=$!
/usr/bin/log stream --style compact --predicate "category == \"updates\" AND processImagePath BEGINSWITH \"${TMP}\"" > "${TMP}/said.log" &
listener=$!
until [[ -s "${TMP}/said.log" ]]; do sleep 0.1; done

refuses() {
    echo "-- $1"
    start_old
    says "The update failed ($2)"
    [[ "$(running)" == "${old}" ]] && is_old || fail "It was installed."
}

echo "== What nobody of the makers has signed"
cp "${TMP}/FreeSky-macos.zip" "${FEED}/"
echo '<!DOCTYPE html><html><body><p>Which room are you in?</p></body></html>' > "${FEED}/appcast.xml"
refuses "The login page of a hotel, in the place of the list" unreachable
sed 's|<title>0.0.2</title>|<title>0.0.3</title>|' "${TMP}/stable.xml" > "${FEED}/appcast.xml"
refuses "A list that somebody has changed" notGenuine
cp "${TMP}/stable.xml" "${FEED}/appcast.xml"
/usr/bin/python3 - "${FEED}/FreeSky-macos.zip" <<'EOF'
import sys
with open(sys.argv[1], "r+b") as file:
    file.seek(5000)
    byte = file.read(1)[0]
    file.seek(5000)
    file.write(bytes([byte ^ 1]))
EOF
refuses "An archive that somebody has changed" notGenuine
cp "${TMP}/FreeSky-macos.zip" "${FEED}/"

echo "== The list of the nightly versions, in the place of the other"
cp "${TMP}/nightly.xml" "${FEED}/appcast.xml"
start_old
says "There is nothing new"
echo "-- The user wants them, and then does not want them any more"
want true nightly
says "0.0.2 is ready"
[[ -n "$(installer)" ]] || fail "Nobody waits to install it."
want true stable
says "Let go of 0.0.2"
says "There is nothing new"
[[ -z "$(installer)" ]] || fail "Somebody still waits to install it."
quit
sleep 4
[[ -z "$(running)" ]] && is_old || fail "The nightly version was installed all the same."

echo "== A version that Sparkle would ask about, and then one that it takes"
cp "${TMP}/asking.xml" "${FEED}/appcast.xml"
start_old
says "Not installed: Sparkle wants to ask about 0.0.2"
cp "${TMP}/stable.xml" "${FEED}/appcast.xml"
want false stable
want true stable
says "0.0.2 is ready"
echo "-- Somebody comes at the last moment"
come_late
says "Let go of 0.0.2"
says "0.0.2 is ready"
[[ "$(running)" == "${old}" ]] || fail "They were thrown out."
echo "-- And quits it later"
quit
for _ in $(seq 100); do if is_new; then break; fi; sleep 0.1; done
is_new || fail "It was not installed at the end."
sleep 4
[[ -z "$(running)" ]] || fail "It has started again although the user has quit it."

echo "== Somebody who comes at the last moment, and quits it right after that"
# Before the installer hears that it is not wanted any more, and about when it does.
for moment in 0.3 1.1; do
    echo "-- After ${moment} seconds"
    start_old
    says "0.0.2 is ready"
    come_late
    sleep "${moment}"
    "${TMP}/watch" quit "${old}" || fail "It could not be told to quit."
    for _ in $(seq 100); do if ! kill -0 "${old}" 2>/dev/null; then break; fi; sleep 0.1; done
    if kill -0 "${old}" 2>/dev/null; then fail "It has not quit."; fi
    says "Letting go of what is ready"
    sleep 4
    [[ -z "$(running)" ]] || fail "It has started again although the user has quit it."
    [[ -z "$(installer)" ]] || fail "Somebody still waits to install it."
done

echo "== The new version, with nobody there"
start_old
began=${SECONDS}
new=""
while [[ -z "${new}" || "${new}" == "${old}" ]]; do
    [[ $((SECONDS - began)) -lt 90 ]] || { log_of "${old}"; fail "There was no update within 90 seconds."; }
    sleep 0.2
    new="$(running)"
done
took=$((SECONDS - began))
# Long enough for a bar or a microphone that should not come.
sleep 6
[[ "$(running)" == "${new}" ]] || fail "The new version did not stay."
[[ "$(hash_of "${new}")" == "$(hash_of "${TMP}/new/FreeSky.app")" ]] || fail "What runs is not the new version."
[[ "$(hash_of "${new}")" != "$(hash_of "${TMP}/old/FreeSky.app")" ]] || fail "The two versions cannot be told apart."
grep -q '"listen_on_open":true' "${SETTINGS}/test-events.jsonl" || fail "The new version has not read its settings."
if grep -q '"microphone":true' "${SETTINGS}/test-events.jsonl"; then fail "The microphone was on."; fi
codesign --verify --strict --deep "${APP}"
kill "${watcher}"
wait "${watcher}" || true
watcher=""
log_of "${old}"
echo "After ${took} seconds 0.0.2 runs (process ${old}, then ${new}, code $(hash_of "${new}"))."
echo "== What was asked for"
sort "${TMP}/asked.log" | uniq -c
echo "== What there was to see and to hear"
cat "${TMP}/seen.log"
if grep -qE '^(window|keyboard|microphone|password)' "${TMP}/seen.log"; then fail "Somebody would have noticed."; fi
echo "Nothing."
