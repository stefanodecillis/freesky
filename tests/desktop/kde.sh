#!/usr/bin/env bash
# Starts a virtual KWin session with the KDE portals, runs the given command inside
# it, then quits. Run it with: scripts/dev.sh --image kde tests/desktop/kde.sh ...
set -euo pipefail
export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_TYPE=wayland QT_QPA_PLATFORM=wayland
# Without its menu KDE knows no applications, and KWin then trusts not even its portal.
export XDG_MENU_PREFIX=plasma-
size=${FREESKY_TEST_SIZE:-1280x800}
export width=${size%x*} height=${size#*x}
exec dbus-run-session -- bash -c '
  exec 3>&1 4>&2 >/tmp/session.log 2>&1
  pipewire &
  for _ in $(seq 100); do [[ -S $XDG_RUNTIME_DIR/pipewire-0 ]] && break; sleep 0.05; done
  wireplumber &
  kwin_wayland --virtual --width "$width" --height "$height" --output-count "${FREESKY_TEST_OUTPUTS:-1}" --no-lockscreen --socket wayland-0 >/tmp/shell.log 2>&1 &
  export WAYLAND_DISPLAY=wayland-0
  for _ in $(seq 100); do [[ -S $XDG_RUNTIME_DIR/wayland-0 ]] && break; sleep 0.1; done
  dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE QT_QPA_PLATFORM
  /usr/lib/*/libexec/xdg-desktop-portal-kde & sleep 0.5; /usr/libexec/xdg-desktop-portal &
  for _ in $(seq 50); do busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.RemoteDesktop version && break; sleep 0.1; done
  # KWin takes --scale for the window it would have, not for the display.
  for ((n = 0; n < ${FREESKY_TEST_OUTPUTS:-1}; n++)); do
    x=$(awk "BEGIN { print int($n * $width / ${FREESKY_TEST_SCALE:-1}) }")
    [[ -z ${FREESKY_TEST_SCALE:-} ]] ||
      kscreen-doctor "output.Virtual-$n.scale.$FREESKY_TEST_SCALE" "output.Virtual-$n.position.$x,0"
  done
  [[ -z ${FREESKY_TEST_TRANSFORM:-} ]] || kscreen-doctor output.Virtual-0.rotation.right
  exec >&3 2>&4
  "$@"' -- "$@"
