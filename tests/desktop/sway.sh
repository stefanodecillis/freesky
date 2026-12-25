#!/usr/bin/env bash
# Starts a headless Sway session, runs the given command inside it, then quits.
set -euo pipefail
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
conf=$(mktemp)
echo "output HEADLESS-1 resolution ${FREESKY_TEST_SIZE:-1280x800} position 0,0 bg #2b3a4a solid_color" > "$conf"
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
