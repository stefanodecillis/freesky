#!/usr/bin/env bash
# Starts a headless Sway session, runs the given command inside it, then quits.
# FREESKY_TEST_SIZE=WxH, FREESKY_TEST_SCALE and FREESKY_TEST_OUTPUTS change the displays,
# FREESKY_TEST_TRANSFORM=90 turns the first one. The other session scripts do the same.
set -euo pipefail
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
conf=$(mktemp)
size=${FREESKY_TEST_SIZE:-1280x800} scale=${FREESKY_TEST_SCALE:-1}
export WLR_HEADLESS_OUTPUTS=${FREESKY_TEST_OUTPUTS:-1}
for ((n = 0; n < WLR_HEADLESS_OUTPUTS; n++)); do
  x=$(awk "BEGIN { print int($n * ${size%x*} / $scale) }")
  echo "output HEADLESS-$((n + 1)) resolution $size scale $scale position $x,0 bg #2b3a4a solid_color"
done > "$conf"
[[ -z ${FREESKY_TEST_TRANSFORM:-} ]] || echo "output HEADLESS-1 transform $FREESKY_TEST_TRANSFORM" >> "$conf"
export conf
exec dbus-run-session -- bash -c '
  sway -c "$conf" >/tmp/sway.log 2>&1 & sway=$!
  for _ in $(seq 100); do
    WAYLAND_DISPLAY=$(ls "$XDG_RUNTIME_DIR" | grep -E "^wayland-[0-9]+$" | head -1 || true)
    SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2>/dev/null | head -1 || true)
    [[ -n $WAYLAND_DISPLAY && -n $SWAYSOCK ]] && break; sleep 0.05
  done
  export WAYLAND_DISPLAY SWAYSOCK
  [[ -n $WAYLAND_DISPLAY ]] || { cat /tmp/sway.log >&2; exit 1; }
  "$@"; code=$?
  kill $sway 2>/dev/null; exit $code' -- "$@"
