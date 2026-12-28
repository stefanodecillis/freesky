#!/usr/bin/env bash
# What the real application measures and sends, to a receiver on this computer.
# Run via: scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_telemetry.sh
set -euo pipefail
export GTK_A11Y=atspi GDK_BACKEND=wayland
bin=/src/target/debug/freesky
atspi="python3 /src/tests/desktop/atspi_helper.py"
XDG_CONFIG_HOME=$(mktemp -d); export XDG_CONFIG_HOME
dir=$XDG_CONFIG_HOME/freesky; mkdir -p "$dir"
got=$(mktemp)
printf '[general]\nonboarded = true\n' > "$dir/config.toml"
/usr/libexec/at-spi-bus-launcher --launch-immediately >/dev/null 2>&1 &
wtype -s 90000 "" >/dev/null 2>&1 &
python3 /src/tests/desktop/telemetry_receiver.py 4318 "$got" &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT

window="FreeSky Settings"
sees() { $atspi wait-text --window "$window" --text "$1" --timeout 8 "${@:2}"; }
press() { $atspi click-widget --window "$window" --name "$1"; }
fail() { echo "FAIL: $1"; cat "$dir"/*.toml "$got" /tmp/freesky.log; exit 1; }
within() { for _ in $(seq $(($1 * 10))); do "${@:2}" 2>/dev/null && return; sleep 0.1; done; return 1; }
open_page() {
  "$bin" settings >/tmp/freesky.log 2>&1 &
  $atspi wait-window --name "$window" --timeout 15; sleep 0.5
  python3 /src/tests/desktop/wl_click.py 112 285; sees "Share usage data"; sleep 0.4
}
close() { pkill -f "$bin"; within 5 bash -c "! pgrep -f '$bin' >/dev/null" || fail "it does not end"; }

open_page
sees "That FreeSky is used, and how tasks end"
within 5 test -s "$dir/measurements.jsonl" || true
close
[[ ! -s $got && ! -e $dir/usage-id ]] || fail "a debug build has sent something"
echo "PASS: the page shows the level, and a build for trying things out sends nothing"

export FREESKY_TELEMETRY=minimal FREESKY_USAGE_HOST=http://127.0.0.1:4318
open_page
sees "Set by the environment FreeSky was started in"
within 20 grep -q app_active "$got" || fail "nothing has arrived"
python3 - "$got" "$dir/usage-id" <<'PY'
import json, sys
lines = [json.loads(line) for line in open(sys.argv[1])]
assert [line["path"] for line in lines] == ["/i/v1/analytics/events"], lines
[event] = lines[0]["body"]["batch"]
says = event["properties"]
assert event["event"] == "app_active" and event["distinct_id"] == open(sys.argv[2]).read()
assert says["$ip"] == "0.0.0.0" and says["$geoip_disable"] is True and says["freesky.desktop"] == "sway"
assert set(says) == {"os.type", "host.arch", "freesky.desktop", "usage_level", "$ip", "$geoip_disable"}, says
PY
echo "PASS: one event says that FreeSky is used, and no more"
close; unset FREESKY_TELEMETRY FREESKY_USAGE_HOST; : > "$got"

open_page
$atspi click-widget --window "$window" --name "OpenTelemetry receiver (for example http://localhost:4318)" || true
python3 /src/tests/desktop/wl_click.py 600 "${ENTRY_Y:-400}"; sleep 0.3
wtype "nonsense"; sleep 0.2; press "Test"; sees "This is not an address."
wtype -M ctrl -k a -m ctrl "http://localhost:4318"; sleep 0.2; press "Test"
sees "The receiver takes traces, metrics and logs."
wtype -k Return
within 5 grep -qF 'endpoint = "http://localhost:4318"' "$dir/config.toml" || fail "the address is not in the settings"
within 70 grep -q resourceMetrics "$dir/measurements.jsonl" || fail "nothing is kept"
within 5 grep -q '"window_server"' "$got" || fail "the receiver knows nothing of the window server"
python3 - "$got" "$dir/measurements.jsonl" <<'PY'
import json, sys
paths = {json.loads(line)["path"] for line in open(sys.argv[1])}
assert paths == {"/v1/traces", "/v1/metrics", "/v1/logs"}, paths
[resource] = json.loads(open(sys.argv[2]).readline())["resourceMetrics"]
metrics = {m["name"]: m for m in resource["scopeMetrics"][0]["metrics"]}
idle = [p for p in metrics["process.cpu.time"]["sum"]["dataPoints"] if p["attributes"][0]["value"]["stringValue"] == "idle"]
time = [p for p in metrics["freesky.state.time"]["sum"]["dataPoints"] if p["attributes"][0]["value"]["stringValue"] == "idle"]
share = idle[0]["asDouble"] / time[0]["asDouble"]
print(f"idle: {share:.1%} of a processor over {time[0]['asDouble']:.0f} s,",
      f"{int(metrics['process.memory.usage']['gauge']['dataPoints'][0]['asInt']) >> 20} MB")
PY
echo "PASS: the user's own receiver and file get what FreeSky costs, and the window server"
