#!/bin/sh
# The part of install.sh that runs in the container: dash and busybox try everything that can happen, macos does
# with stand-ins for Apple's commands, start installs it with the packages that it asks for, and starts it. The container is thrown away afterwards.
set -eu
mode=$1
export HOME=/home/ada SHELL=/bin/bash NO_COLOR=1 FREESKY_PUBLIC_KEY="$PUBLIC"
mkdir -p "$HOME"
data=$HOME/.local/share
out=/tmp/out

prepare() { # Only what the script itself says that it needs.
  if command -v apt-get >/dev/null; then
    apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends "$@" >/dev/null 2>&1
  elif command -v dnf >/dev/null; then
    dnf install -y -q "$@" >/dev/null
  elif command -v pacman >/dev/null; then
    pacman -Sy --noconfirm --needed "$@" >/dev/null 2>&1
  elif command -v zypper >/dev/null; then
    zypper -q --non-interactive install --no-recommends "$@" >/dev/null
  fi
}
install() { # PAGE [ARGUMENTS], as people do it: through a pipe.
  page=$1
  shift
  FREESKY_DOWNLOADS=http://page/$page $shell -s -- "$@" </scripts/install.sh >$out 2>&1
}
says() { grep -qF -- "$1" $out || { echo "It does not say: $1"; cat $out; exit 1; }; }
refuses() { # PAGE SENTENCE: and nothing has changed.
  before=$(find "$HOME" | sort)
  if install "$1"; then echo "It was installed from $1"; exit 1; fi
  says "$2"
  [ "$(find "$HOME" | grep -v '/versions$\|/freesky$\|/share$\|/.local$' | sort)" = "$(echo "$before" | grep -v '/versions$\|/freesky$\|/share$\|/.local$' | sort)" ] ||
    { echo "$1 has left something behind:"; find "$HOME"; exit 1; }
}
is_whole() {
  [ "$(readlink "$data/freesky/current")" = "versions/$VERSION" ]
  [ "$(readlink "$HOME/.local/bin/freesky")" = "$data/freesky/current/bin/freesky" ]
  [ -x "$HOME/.local/bin/freesky" ]
  grep -qx "Exec=\"$data/freesky/current/bin/freesky\" toggle" "$data/applications/dev.freesky.FreeSky.desktop"
  [ -s "$data/icons/hicolor/scalable/apps/dev.freesky.FreeSky.svg" ]
  [ "$(ls -A "$data/freesky")" = "$(printf 'current\nversions')" ]
}

everything() {
  refuses cut "The download was interrupted, so nothing was installed."
  refuses damaged "The download arrived damaged, so nothing was installed."
  refuses stranger "This version is not signed by FreeSky's makers, so nothing was installed."
  refuses sign-in "This version is not signed by FreeSky's makers"
  refuses nowhere "There is no stable version of FreeSky at the moment."
  if FREESKY_DOWNLOADS=http://page:9 $shell /scripts/install.sh >$out 2>&1; then exit 1; fi
  says "FreeSky's page could not be reached. Check your connection, then try again."
  echo "PASS: what is cut, damaged, signed by somebody else, or not there changes nothing"

  # Half of the script does nothing at all.
  size=$(wc -c </scripts/install.sh)
  for part in 3 2; do
    head -c $((size * (part - 1) / part)) /scripts/install.sh | $shell >$out 2>&1 || true
    [ ! -e "$data/freesky/current" ]
  done
  echo "PASS: half of the script does nothing"

  mkdir -p "$HOME/.local/bin"
  echo mine >"$HOME/.local/bin/freesky"
  if install good; then exit 1; fi
  says "There is another freesky at $HOME/.local/bin/freesky"
  [ "$(cat "$HOME/.local/bin/freesky")" = mine ]
  rm "$HOME/.local/bin/freesky"
  if SUDO_USER=ada install good; then exit 1; fi
  says "Run this without sudo."
  if XDG_SESSION_TYPE=x11 install good; then exit 1; fi
  says "FreeSky needs Wayland, and this desktop has only X11."
  echo "PASS: it refuses with a sentence"

  install good
  says "FreeSky $VERSION is installed."
  says "sudo apt install"
  says ".bashrc"
  is_whole
  # As it is after some weeks: another version beside it, one that waits, and one that failed.
  cp -R "$data/freesky/versions/$VERSION" "$data/freesky/versions/0.0.1"
  cp -R "$data/freesky/versions/$VERSION" "$data/freesky/versions/0.0.2"
  ln -sfn versions/0.0.2 "$data/freesky/current"
  ln -s versions/0.0.1 "$data/freesky/next"
  echo 9.9.9 >"$data/freesky/refused"
  echo broken >"$data/freesky/versions/$VERSION/bin/freesky"
  install good
  is_whole
  [ "$(ls "$data/freesky/versions")" = "$(printf '0.0.2\n%s' "$VERSION")" ]
  [ "$(wc -c <"$data/freesky/versions/$VERSION/bin/freesky")" -gt 1000000 ]
  FREESKY_VERSION=$VERSION install good
  is_whole
  if FREESKY_VERSION=7.7.7 install good; then exit 1; fi
  says "There is no version 7.7.7 of FreeSky."
  echo "PASS: again and again, it updates and repairs"

  mkdir -p "$HOME/.config/freesky" "$HOME/.config/autostart" "$data/freesky/speech"
  echo keep >"$HOME/.config/freesky/config.toml"
  echo keep >"$data/freesky/speech/ear"
  touch "$HOME/.config/autostart/dev.freesky.FreeSky.desktop" "$data/applications/other.desktop"
  install good --uninstall
  says "FreeSky is removed."
  says "Your settings are still in $HOME/.config/freesky"
  says "is still in $data/freesky/speech"
  left=$(find "$HOME" -type f | sort)
  [ "$left" = "$(printf '%s\n' "$HOME/.config/freesky/config.toml" "$data/applications/other.desktop" "$data/freesky/speech/ear" | sort)" ] ||
    { echo "Left behind: $left"; exit 1; }
  [ ! -L "$HOME/.local/bin/freesky" ]
  install good --uninstall
  says "FreeSky is not installed here"
  echo "PASS: it takes away what it has brought, and nothing else"
}

# Apple's commands, as far as the script uses them. What they were asked goes into /tmp/asked.
pretend_to_be_a_mac() {
  mkdir -p /tmp/mac /Applications
  stand_in() { printf '#!/bin/sh\necho "%s $*" >>/tmp/asked\n%s\n' "$1" "$2" >"/tmp/mac/$1" && chmod +x "/tmp/mac/$1"; }
  stand_in uname 'echo Darwin'
  stand_in sw_vers 'cat /tmp/macos'
  # shellcheck disable=SC2016
  stand_in codesign '[ ! -e /tmp/unsigned ] || { case $* in *anchor*) exit 3 ;; esac; }'
  # shellcheck disable=SC2016
  stand_in ditto 'if [ "$1" = -x ]; then mkdir -p "$4" && tar -xf "$3" -C "$4"; else [ ! -e /tmp/full ] && cp -R "$1" "$2"; fi'
  stand_in open ''
  stand_in pgrep '[ -e /tmp/open ]'
  stand_in osascript 'rm -f /tmp/open'
  PATH=/tmp/mac:$PATH
  echo 15.2 >/tmp/macos
}

on_a_mac() {
  app=/Applications/FreeSky.app
  echo 13.6 >/tmp/macos
  if install good; then exit 1; fi
  says "FreeSky needs macOS 14 or newer. This is macOS 13.6."
  echo 15.2 >/tmp/macos
  if install damaged; then exit 1; fi
  says "The download arrived damaged, so nothing was installed."
  touch /tmp/unsigned
  if install good; then exit 1; fi
  says "The application is not signed by FreeSky's makers, so it was not installed."
  rm /tmp/unsigned
  [ ! -e "$app" ]
  echo "PASS: a Mac that is too old, a damaged download and another signature change nothing"

  install good
  says "FreeSky $VERSION is installed in /Applications."
  [ "$(cat "$app/Contents/program")" = "FreeSky $VERSION" ]
  grep -qF 'codesign --verify --strict --deep -R =anchor apple generic and certificate leaf[subject.OU] = "6A4RF2CCCX" and identifier "dev.freesky.FreeSky" ' /tmp/asked
  grep -qx "open $app" /tmp/asked
  echo old >"$app/Contents/program"
  echo old >"$app/Contents/gone in the new one"
  touch /tmp/open
  : >/tmp/asked
  FREESKY_NO_OPEN=1 install good
  [ "$(cat "$app/Contents/program")" = "FreeSky $VERSION" ] && [ ! -e "$app/Contents/gone in the new one" ]
  grep -qx 'osascript -e quit app id "dev.freesky.FreeSky"' /tmp/asked
  if grep -q '^open ' /tmp/asked; then exit 1; fi
  echo old >"$app/Contents/program"
  touch /tmp/full
  if install good; then exit 1; fi
  says "FreeSky could not be put into /Applications."
  [ "$(cat "$app/Contents/program")" = old ]
  rm /tmp/full
  echo "PASS: it replaces the application, asks an open one to quit, and brings the old one back if that fails"

  mkdir -p "$HOME/Library/Application Support/FreeSky"
  install good --uninstall
  says "Your settings are still in $HOME/Library/Application Support/FreeSky"
  [ ! -e "$app" ] && [ -d "$HOME/Library/Application Support/FreeSky" ]
  echo "PASS: it takes the application away and keeps the settings"
}

case $mode in
  macos)
    prepare curl openssl
    shell=dash
    pretend_to_be_a_mac
    on_a_mac
    ;;
  dash)
    prepare curl openssl
    shell=dash
    everything
    ;;
  busybox)
    prepare wget openssl busybox
    # Its own tools instead of those of the system, as far as it has them.
    mkdir /tmp/busybox
    busybox --install -s /tmp/busybox
    PATH=/tmp/busybox:$PATH
    rm -f /tmp/busybox/openssl /tmp/busybox/dpkg
    shell="busybox sh"
    everything
    ;;
  start)
    command -v curl >/dev/null || prepare curl
    command -v tar >/dev/null && command -v gzip >/dev/null || prepare tar gzip
    shell="sh"
    if ! install good; then
      sed -n 's/^  \(.*\)$/PASS: refused: \1/p' $out | grep FreeSky | tail -1
      exit 0
    fi
    packages=$(sed -n 's/.*It still needs something from .*: sudo [a-z-]* [a-zS-]* //p' $out)
    echo "It asks for: $packages"
    # shellcheck disable=SC2086
    [ -z "$packages" ] || prepare $packages
    install good
    if grep "needs something\|are missing" $out; then exit 1; fi
    [ "$("$HOME/.local/bin/freesky" --version)" = "FreeSky $VERSION" ]
    echo "PASS: starts, with: ${packages:-nothing else}"
    ;;
esac
