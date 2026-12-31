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
python3 /src/tests/desktop/telemetry_receiver.py 4318 "$got" abc123 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -f "$bin" || true' EXIT

window="FreeSky Settings"
sees() { $atspi wait-text --window "$window" --text "$1" --timeout 8 "${@:2}"; }
press() { $atspi click-widget --window "$window" --name "$1"; }
fail() { echo "FAIL: $1"; cat "$dir"/*.toml "$got" /tmp/freesky.log; exit 1; }
within() { for _ in $(seq $(($1 * 10))); do "${@:2}" 2>/dev/null && return; sleep 0.1; done; return 1; }
# So that the longest page can be seen without scrolling.
swaymsg -q output HEADLESS-1 resolution 1280x1720
click() { python3 /src/tests/desktop/wl_click.py "$1" "$2" --width 1280 --height 1720; }
open_page() {
  "$bin" settings >/tmp/freesky.log 2>&1 & app=$!
  $atspi wait-window --name "$window" --timeout 15; sleep 0.5
  click 112 "$1"; sees "$2"; sleep 0.4
}
close() { kill $app; wait $app 2>/dev/null || true; }

open_page 323 "Share usage data"
sees "How tasks end, with which model, and how fast it answers"
sleep 11 # Usage data waits for ten seconds, so that several events go together.
close
[[ ! -s $got && ! -e $dir/usage-id ]] || fail "a debug build has sent something"
echo "PASS: the page shows the level, and a build for trying things out sends nothing"

export FREESKY_TELEMETRY=minimal FREESKY_USAGE_HOST=http://127.0.0.1:4318
open_page 323 "Share usage data"
sees "Set by the environment FreeSky was started in"
within 20 grep -q app_active "$got" || fail "nothing has arrived"
[[ ! -e $dir/usage-id ]] || fail "Minimal keeps a number on this computer"
python3 - "$got" <<'PY'
import json, sys
lines = [json.loads(line) for line in open(sys.argv[1])]
assert [line["path"] for line in lines] == ["/i/v1/analytics/events"], lines
[event] = lines[0]["body"]["batch"]
says = event["properties"]
assert event["event"] == "app_active" and len(event["distinct_id"]) == 36
assert says["$ip"] == "0.0.0.0" and says["$geoip_disable"] is True and says["desktop"] == "sway"
assert set(says) == {"os_type", "arch", "desktop", "usage_level", "$ip", "$geoip_disable"}, says
PY
echo "PASS: one event says that FreeSky is used, and no more"
close; unset FREESKY_TELEMETRY FREESKY_USAGE_HOST; : > "$got"

open_page 399 "Where the time goes"
sees "Nothing since FreeSky was started"; sees "Window server"
# In the field of a signal, left of its button. The title Sway gives the window is 25 high.
into() {
  read -r x y < <($atspi widget-extents --in-window --window "$window" --name "Test: $1" |
    python3 -c 'import json, sys; e = json.load(sys.stdin); print(e["x"] - 260, e["y"] + e["h"] // 2 + 25)')
  click "$x" "$y"; sleep 0.3; wtype -M ctrl -k a -m ctrl "$2"; sleep 0.2
}
into Traces nonsense; press "Test: Traces"; sees "Failed"; sees "Traces: This is not an address."
into Traces http://localhost:4318; press "Test: Traces"; sees "Traces: The receiver wants an access token. Enter it below."
sees "Traces: This is not an address." --gone
[[ ! -s $got ]] || fail "the receiver has taken something"
# The row for it is the one below the last address.
read -r x y < <($atspi widget-extents --in-window --window "$window" --name "Test: Logs" |
  python3 -c 'import json, sys; e = json.load(sys.stdin); print(e["x"] - 260, e["y"] + e["h"] // 2 + 25 + 55)')
click "$x" "$y"; sleep 0.3; wtype abc123; sleep 0.2; wtype -k Return; sleep 0.5
press "Test: Traces"; sees "Connected"; sees "Traces: The receiver wants" --gone
grep -q abc123 "$dir/config.toml" && fail "the token is in the settings"
echo "PASS: a receiver that wants a token gets it, and the settings do not"
into Metrics http://localhost:4318/v1/metrics; wtype -k Return
within 5 grep -qF 'metrics = "http://localhost:4318/v1/metrics"' "$dir/config.toml" || fail "the address is not in the settings"
within 70 grep -q resourceMetrics "$dir/measurements.jsonl" || fail "nothing is kept"
within 5 grep -q '"window_server"' "$got" || fail "the receiver knows nothing of the window server"
sees "Last hour: "
[[ ${FREESKY_SKIP_SCREENSHOTS:-0} == 1 ]] || grim /src/target/telemetry.png 2>/dev/null || true
python3 - "$got" "$dir/measurements.jsonl" <<'PY'
import json, sys
paths = {json.loads(line)["path"] for line in open(sys.argv[1])}
assert paths == {"/v1/traces", "/v1/metrics"}, paths
[resource] = json.loads(open(sys.argv[2]).readline())["resourceMetrics"]
metrics = {m["name"]: m for m in resource["scopeMetrics"][0]["metrics"]}
idle = [p for p in metrics["process.cpu.time"]["sum"]["dataPoints"] if p["attributes"][0]["value"]["stringValue"] == "idle"]
time = [p for p in metrics["freesky.state.time"]["sum"]["dataPoints"] if p["attributes"][0]["value"]["stringValue"] == "idle"]
share = idle[0]["asDouble"] / time[0]["asDouble"]
print(f"idle, with the page open: {share:.1%} of a processor over {time[0]['asDouble']:.0f} s,",
      f"{int(metrics['process.memory.usage']['gauge']['dataPoints'][0]['asInt']) >> 20} MB")
PY
echo "PASS: the page shows what FreeSky costs, and each signal goes to the receiver it was given"
