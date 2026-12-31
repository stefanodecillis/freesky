#!/bin/sh
# The part of install.sh that runs in the container: dash and busybox try everything that can happen, macos does
# with stand-ins for Apple's commands, start installs it with the packages that it asks for, and starts it. The container is thrown away afterwards.
set -eu
mode=$1
export HOME=/home/ada SHELL=/bin/bash NO_COLOR=1 FREESKY_PUBLIC_KEY="$PUBLIC"
if command -v apk >/dev/null; then
  apk add -q runuser && adduser -D ada
else
  id ada >/dev/null 2>&1 || useradd -M -d /home/ada ada
fi
# To be Ada. A bare Fedora has no such tool.
command -v runuser >/dev/null || dnf install -y -q util-linux >/dev/null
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
# As people do it: through a pipe, and as themselves.
install() { # PAGE [ARGUMENTS]
  page=$1
  shift
  chown -hR ada "$HOME"
  # shellcheck disable=SC2086
  FREESKY_DOWNLOADS=${address:-http://page}/$page runuser -u ada -- $shell -s -- "$@" </scripts/install.sh >$out 2>&1
}
# If something ends unexpectedly, this says why.
explain() { [ "$1" -eq 0 ] || { echo "The script said last:" && cat $out; }; }
trap 'explain $?' EXIT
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
  [ "$(ls -A "$data/freesky")" = "$(printf 'current\nupdate.lock\nversions')" ]
}

everything() {
  refuses cut "The download was interrupted, so nothing was installed."
  refuses damaged "The download arrived damaged, so nothing was installed."
  refuses stranger "This version could not be verified, so nothing was installed."
  refuses sign-in "Is there a page to sign in to this network?"
  FREESKY_CHANNEL=stable refuses nights "There is no stable version of FreeSky at the moment."
  refuses nowhere "There is no $FREESKY_CHANNEL version of FreeSky at the moment."
  refuses busy "FreeSky's page could not be reached."
  if address=http://page:9 install good; then exit 1; fi
  says "FreeSky's page could not be reached. Check your connection, then try again."
  if XDG_DATA_HOME=/small install good; then exit 1; fi
  says "There is not enough room on this disk for FreeSky"
  [ -z "$(ls -A /small)" ]
  if [ "$mode" = dash ]; then
    # An encrypted page whose feed leads to an open address.
    if CURL_CA_BUNDLE=/tmp/page.pem address=https://page install good; then exit 1; fi
    says "This version could not be verified, so nothing was installed."
  fi
  # What an interrupted download has left is no installation, and the entry is somebody else's.
  mkdir -p "$data/applications" "$data/freesky"
  echo other >"$data/applications/dev.freesky.FreeSky.desktop"
  install good --uninstall
  says "FreeSky is not installed here"
  [ "$(cat "$data/applications/dev.freesky.FreeSky.desktop")" = other ]
  rm -r "$data/applications" "$data/freesky"
  echo "PASS: what is cut, damaged, signed by somebody else, or not there changes nothing"

  # Half of the script does nothing at all.
  size=$(wc -c </scripts/install.sh)
  for part in 3 2; do
    head -c $((size * (part - 1) / part)) /scripts/install.sh | runuser -u ada -- $shell >$out 2>&1 || true
    [ ! -e "$data/freesky/current" ]
  done
  # Nor does one that ends anywhere in its last line. With an option it must not do the opposite.
  tail -n 1 /scripts/install.sh | grep -qxF '{ main "$@"; }'
  for end in 2 3 4 5 8 9 10 14; do
    head -c $((size - end)) /scripts/install.sh |
      FREESKY_DOWNLOADS=http://page/good runuser -u ada -- $shell -s -- --uninstall >$out 2>&1 || true
    [ ! -e "$data/freesky" ] || { echo "It installs without its last $end characters."; exit 1; }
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
  if $shell /scripts/install.sh >$out 2>&1; then exit 1; fi
  says "Run this as yourself, and not as root."
  if install good --uninstall --all; then exit 1; fi
  says "The only option is --uninstall."
  if XDG_SESSION_TYPE=x11 install good; then exit 1; fi
  says "FreeSky needs Wayland, and this desktop has only X11."
  echo "PASS: it refuses with a sentence"

  install good
  says "FreeSky $VERSION is installed."
  says "sudo apt install"
  says ".bashrc"
  is_whole
  # Nothing is pulled away from under a FreeSky that runs, and it is renewed only where it has to be.
  number=$(ls -i "$data/freesky/versions/$VERSION/bin/freesky")
  rm "$data/freesky/versions/$VERSION/share/icons/hicolor/scalable/apps/dev.freesky.FreeSky.svg"
  mkdir -p "$data/freesky/versions/0.0.3/bin" "$data/freesky/versions/my notes"
  cp "$(PATH=/usr/bin:/bin command -v sleep)" "$data/freesky/versions/0.0.3/bin/freesky"
  mkdir "$data/freesky/.install-killed"
  chown -hR ada "$HOME"
  runuser -u ada -- "$data/freesky/versions/0.0.3/bin/freesky" 60 &
  sleep 0.5
  # Somebody else is changing something meanwhile.
  flock "$data/freesky/update.lock" sleep 3 &
  sleep 0.2
  begun=$(date +%s)
  PATH=$HOME/.local/bin:$PATH install good
  [ $(($(date +%s) - begun)) -ge 2 ]
  says "Waiting for FreeSky, which is just updating itself"
  says "FreeSky is running."
  [ "$(ls -i "$data/freesky/versions/$VERSION/bin/freesky")" = "$number" ]
  [ -s "$data/freesky/versions/$VERSION/share/icons/hicolor/scalable/apps/dev.freesky.FreeSky.svg" ]
  [ -e "$data/freesky/versions/0.0.3/bin/freesky" ] && [ -d "$data/freesky/versions/my notes" ]
  is_whole
  pkill -f versions/0.0.3
  rmdir "$data/freesky/versions/my notes"
  # Another one in the way.
  mkdir -p /opt/other && printf '#!/bin/sh\n' >/opt/other/freesky && chmod +x /opt/other/freesky
  PATH=/opt/other:$HOME/.local/bin:$PATH install good
  says "In a terminal, another FreeSky comes first: /opt/other/freesky"
  [ ! -e "$data/freesky/versions/0.0.3" ]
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
  [ ! -e "$data/freesky/left" ]
  is_whole
  # Back to an older one: the updater must know.
  cp -R "$data/freesky/versions/$VERSION" "$data/freesky/versions/9.9.9"
  ln -sfn versions/9.9.9 "$data/freesky/current"
  FREESKY_VERSION=$VERSION install good
  [ "$(cat "$data/freesky/left")" = 9.9.9 ]
  install good
  is_whole
  if FREESKY_VERSION=7.7.7 install good; then exit 1; fi
  says "There is no version 7.7.7 of FreeSky."
  echo "PASS: again and again, it updates and repairs"

  mkdir -p "$HOME/.config/freesky" "$HOME/.config/autostart" "$data/freesky/speech"
  echo keep >"$HOME/.config/freesky/config.toml"
  echo keep >"$data/freesky/speech/ear"
  touch "$HOME/.config/autostart/dev.freesky.FreeSky.desktop" "$data/applications/other.desktop"
  cp "$(PATH=/usr/bin:/bin command -v sleep)" "$data/freesky/versions/$VERSION/bin/freesky"
  chown -hR ada "$HOME"
  runuser -u ada -- "$data/freesky/versions/$VERSION/bin/freesky" 60 &
  sleep 0.5
  install good --uninstall
  says "FreeSky is removed."
  says "Your settings are still in $HOME/.config/freesky"
  says "is still in $data/freesky/speech"
  if pgrep -f "versions/$VERSION" >/dev/null 2>&1; then echo "It still runs."; exit 1; fi
  # The cache is of the tool that knows what all applications can open.
  left=$(find "$HOME" -type f ! -name mimeinfo.cache | sort)
  [ "$left" = "$(printf '%s\n' "$HOME/.config/freesky/config.toml" "$data/applications/other.desktop" "$data/freesky/speech/ear" | sort)" ] ||
    { echo "Left behind: $left"; exit 1; }
  [ ! -L "$HOME/.local/bin/freesky" ]
  install good --uninstall
  says "FreeSky is not installed here"
  echo "PASS: it takes away what it has brought, and nothing else"

  # shellcheck disable=SC2016
  odd='/home/ada/my $da\ta "100%" a=b'
  XDG_DATA_HOME=$odd/ install good
  # As a desktop starts it. The validator alone lets some pass that GLib does not.
  if [ "$mode" = dash ]; then desktop-file-validate "$odd/applications/dev.freesky.FreeSky.desktop"; fi
  printf '#!/bin/sh\necho started >/tmp/started\n' >"$odd/freesky/current/bin/freesky"
  gio launch "$odd/applications/dev.freesky.FreeSky.desktop"
  sleep 1
  [ -e /tmp/started ] || { echo "GLib does not start it."; exit 1; }
  grep -qF 'Exec=nice -n 0 "/home/ada/my \\$da\\\\ta \\"100%%\\" a=b/freesky/current/bin/freesky" toggle' "$odd/applications/dev.freesky.FreeSky.desktop"
  XDG_DATA_HOME=$odd install good
  XDG_DATA_HOME=$odd install good --uninstall
  [ -z "$(find "$odd" -type f ! -name mimeinfo.cache)" ] && [ ! -L "$HOME/.local/bin/freesky" ]
  echo "PASS: a folder may have any name"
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
  stand_in ditto 'if [ "$1" = -x ]; then mkdir -p "$4" && tar -xf "$3" -C "$4"; else if [ -e /tmp/slow ]; then : >/tmp/copies; sleep 3; fi; [ ! -e /tmp/full ] && cp -R "$1" "$2"; fi'
  stand_in open ''
  # shellcheck disable=SC2016
  stand_in pgrep '[ "$1 $2" = "-u $(id -u)" ] && [ -e /tmp/open ]'
  stand_in osascript 'rm -f /tmp/open'
  stand_in plutil 'cat /tmp/version'
  # As macOS does it where the terminal may not manage applications.
  # shellcheck disable=SC2016
  stand_in mv '[ ! -e /tmp/denied ] || { case $1 in /Applications/FreeSky.app) exit 1 ;; esac; }; exec /bin/mv "$@"'
  echo "$VERSION" >/tmp/version
  chmod 777 /Applications /tmp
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
  echo 0.0.9 >/tmp/version
  if install good; then exit 1; fi
  says "This is not FreeSky $VERSION, so it was not installed."
  echo "$VERSION" >/tmp/version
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
  chmod 666 /tmp/asked
  for trouble in full denied; do
    touch /tmp/$trouble
    if install good; then exit 1; fi
    if [ "$trouble" = full ]; then says "FreeSky could not be put into /Applications."; else says "App Management"; fi
    [ "$(cat "$app/Contents/program")" = old ]
    [ "$(ls -A /Applications)" = FreeSky.app ]
    rm /tmp/$trouble
  done
  echo "PASS: it replaces the application, asks an open one to quit, and brings the old one back if that fails"

  # Stopped in the middle of the copy: the old one is still there, and nothing else.
  touch /tmp/slow
  chown -R ada /Applications
  FREESKY_DOWNLOADS=http://page/good runuser -u ada -- dash -c 'dash /scripts/install.sh & echo $! >/tmp/pid; wait $!' >$out 2>&1 &
  for _ in $(seq 100); do [ -e /tmp/copies ] && break; sleep 0.1; done
  kill -TERM "$(cat /tmp/pid)"
  wait $! || true
  rm /tmp/slow
  [ "$(cat "$app/Contents/program")" = old ] && [ "$(ls -A /Applications)" = FreeSky.app ]
  echo "PASS: stopped in the middle, it leaves the old application"

  # One that belongs to somebody else does not keep ours from going.
  mkdir -p "$HOME/Library/Application Support/FreeSky" "$HOME/Applications"
  cp -R "$app" "$HOME/Applications/"
  chown -R root "$app"
  chmod 755 /Applications
  if install good --uninstall; then exit 1; fi
  says "Move it to the Trash yourself: /Applications/FreeSky.app"
  [ -e "$app" ] && [ ! -e "$HOME/Applications/FreeSky.app" ]
  chmod 777 /Applications
  chown -R ada "$app"
  install good --uninstall
  says "Your settings are still in $HOME/Library/Application Support/FreeSky"
  [ ! -e "$app" ] && [ -d "$HOME/Library/Application Support/FreeSky" ]
  echo "PASS: it takes the application away and keeps the settings"
}

case $mode in
  wget)
    # GNU's, which says other things than the one of BusyBox.
    prepare wget
    if command -v curl; then exit 1; fi
    shell="sh"
    refuses nowhere "There is no $FREESKY_CHANNEL version of FreeSky at the moment."
    refuses busy "FreeSky's page could not be reached."
    refuses cut "The download was interrupted, so nothing was installed."
    if XDG_DATA_HOME=/small install good; then exit 1; fi
    says "There is not enough room on this disk for FreeSky"
    install good
    is_whole
    echo "PASS: wget alone is enough, and it says what is wrong"
    ;;
  macos)
    prepare curl openssl
    shell=dash
    pretend_to_be_a_mac
    on_a_mac
    ;;
  dash)
    prepare curl openssl desktop-file-utils procps libglib2.0-bin
    curl -fsS http://page/page.pem -o /tmp/page.pem
    shell=dash
    everything
    ;;
  busybox)
    prepare wget openssl busybox procps libglib2.0-bin
    # Its own tools instead of those of the system, as far as it has them.
    mkdir /tmp/busybox
    busybox --install -s /tmp/busybox
    PATH=/tmp/busybox:$PATH
    rm -f /tmp/busybox/openssl /tmp/busybox/dpkg /tmp/busybox/runuser /tmp/busybox/pkill /tmp/busybox/pgrep
    shell="busybox sh"
    everything
    ;;
  start)
    command -v curl >/dev/null || prepare curl
    command -v tar >/dev/null && command -v gzip >/dev/null || prepare tar gzip
    shell="sh"
    if ! install good; then
      # It may only be a system on which FreeSky cannot run.
      sed -n 's/^  \(.* is too old for FreeSky\. .*\|FreeSky does not run on .*\)$/PASS: refused: \1/p' $out | grep .
      exit
    fi
    packages=$(sed -n 's/.*FreeSky needs some more packages: sudo [a-z-]* [a-zS-]* //p' $out)
    if [ -n "$packages" ] && grep "are missing" $out; then exit 1; fi
    echo "It asks for: $packages"
    # shellcheck disable=SC2086
    [ -z "$packages" ] || prepare $packages
    install good
    if grep "some more packages\|are missing" $out; then exit 1; fi
    [ "$(runuser -u ada -- "$HOME/.local/bin/freesky" --version)" = "FreeSky $VERSION" ]
    echo "PASS: starts, with: ${packages:-nothing else}"
    ;;
esac
