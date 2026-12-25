#!/usr/bin/env bash
# Starts a headless Hyprland session (0.55 or newer, which is configured in Lua), runs the given command inside it, then quits.
# Needs a GPU, and a headless labwc around it because it cannot start without a screen.
# Run it with: scripts/dev.sh --image hyprland tests/desktop/hyprland.sh ...
set -euo pipefail
export XDG_CURRENT_DESKTOP=Hyprland XDG_SESSION_TYPE=wayland
size=${FREESKY_TEST_SIZE:-1280x800} scale=${FREESKY_TEST_SCALE:-1} outputs=${FREESKY_TEST_OUTPUTS:-1}
conf=$(mktemp --suffix .lua)
for ((n = 0; n < outputs; n++)); do
  x=$(awk "BEGIN { print int($n * ${size%x*} / $scale) }") turn=0
  ((n > 0)) || turn=$((${FREESKY_TEST_TRANSFORM:-0} / 90))
  echo "hl.monitor({ output = 'TEST-$((n + 1))', mode = '$size@60', position = '${x}x0', scale = $scale, transform = $turn })"
done > "$conf"
cat >> "$conf" <<'X'
hl.config({
    general = { gaps_in = 0, gaps_out = 0, border_size = 0 },
    decoration = { rounding = 0, shadow = { enabled = false }, blur = { enabled = false } },
    animations = { enabled = false },
    misc = { force_default_wallpaper = 0, disable_hyprland_logo = true, disable_splash_rendering = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
X
export conf outputs
exec dbus-run-session -- bash -c '
  WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=gles2 labwc >/tmp/labwc.log 2>&1 & outer=$!
  for _ in $(seq 100); do [[ -S $XDG_RUNTIME_DIR/wayland-0 ]] && break; sleep 0.05; done
  WAYLAND_DISPLAY=wayland-0 Hyprland -c "$conf" >/tmp/hyprland.log 2>&1 & hyprland=$!
  for _ in $(seq 100); do
    HYPRLAND_INSTANCE_SIGNATURE=$(ls "$XDG_RUNTIME_DIR/hypr" 2>/dev/null | head -1 || true)
    WAYLAND_DISPLAY=$(ls "$XDG_RUNTIME_DIR" | grep -E "^wayland-[0-9]+$" | grep -v "^wayland-0$" | head -1 || true)
    [[ -n $WAYLAND_DISPLAY && -S $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock ]] && break; sleep 0.1
  done
  export WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE
  [[ -n $WAYLAND_DISPLAY ]] || { tail -20 /tmp/hyprland.log >&2; exit 1; }
  for ((n = 1; n <= outputs; n++)); do hyprctl output create headless "TEST-$n" >/dev/null; done
  for extra in $(hyprctl monitors -j | jq -r ".[].name" | grep -v "^TEST-"); do hyprctl output remove "$extra" >/dev/null; done
  sleep 0.5
  "$@"; code=$?
  kill $hyprland $outer 2>/dev/null; exit $code' -- "$@"
