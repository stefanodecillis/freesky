#!/usr/bin/env bash
# Starts a headless GNOME session with its portals, runs the given command inside
# it, then quits. Run it with: scripts/dev.sh --image gnome tests/desktop/gnome.sh ...
set -euo pipefail
export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland
# GNOME Shell will not finish starting without a system bus. A private one is enough.
mkdir -p /tmp/sys
cat > /tmp/sys/bus.conf <<'X'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>system</type><listen>unix:path=/tmp/sys/bus</listen>
<policy context="default"><allow user="*"/><allow own="*"/><allow send_type="method_call"/><allow send_type="signal"/><allow send_type="method_return"/><allow send_type="error"/><allow receive_type="method_call"/><allow receive_type="signal"/><allow receive_type="method_return"/><allow receive_type="error"/></policy></busconfig>
X
dbus-daemon --config-file=/tmp/sys/bus.conf --fork --nopidfile
export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/tmp/sys/bus
exec dbus-run-session -- bash -c '
  exec 3>&1 4>&2 >/tmp/session.log 2>&1
  pipewire &
  for _ in $(seq 100); do [[ -S $XDG_RUNTIME_DIR/pipewire-0 ]] && break; sleep 0.05; done
  wireplumber &
  monitors=() layout=(--primary)
  for ((n = 0; n < ${FREESKY_TEST_OUTPUTS:-1}; n++)); do
    monitors+=(--virtual-monitor "${FREESKY_TEST_SIZE:-1280x800}")
    layout=("${layout[@]}" --monitor "Meta-$n" --scale "${FREESKY_TEST_SCALE:-1}" --transform "${FREESKY_TEST_TRANSFORM:-normal}")
    ((n + 1 == ${FREESKY_TEST_OUTPUTS:-1})) || layout+=(--logical-monitor --right-of "Meta-$n")
  done
  gsettings set org.gnome.mutter experimental-features "[\"scale-monitor-framebuffer\"]"
  gnome-shell --headless --wayland --no-x11 "${monitors[@]}" >/tmp/shell.log 2>&1 &
  export WAYLAND_DISPLAY=wayland-0
  for _ in $(seq 100); do [[ -S $XDG_RUNTIME_DIR/wayland-0 ]] && busctl --user status org.gnome.Shell && break; sleep 0.1; done
  dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE
  [[ ${FREESKY_TEST_SCALE:-1}${FREESKY_TEST_TRANSFORM:-} == 1 ]] || gdctl set --logical-monitor "${layout[@]}"
  # Something asks for the portals while the shell is still starting, and a portal that
  # finds no usable display then stays useless. Start over until it is complete.
  gnome_portal() { busctl --user introspect org.freedesktop.impl.portal.desktop.gnome /org/freedesktop/portal/desktop; }
  for _ in $(seq 20); do
    gnome_portal | grep -q impl.portal.RemoteDesktop && break
    pkill "^xdg-desktop-por"; /usr/libexec/xdg-desktop-portal-gnome & sleep 0.5
  done
  /usr/libexec/xdg-desktop-portal --replace & sleep 0.3
  for _ in $(seq 50); do busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.RemoteDesktop version && break; sleep 0.1; done
  # It starts with the overview, where no window has the keyboard.
  busctl --user set-property org.gnome.Shell /org/gnome/Shell org.gnome.Shell OverviewActive b false; sleep 0.5
  exec >&3 2>&4
  "$@"' -- "$@"
