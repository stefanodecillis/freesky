#!/bin/sh
# Installs FreeSky for the user who runs this, on macOS and Linux. No root, no questions.
#
#   curl -fsSL https://freesky.dev/install.sh | sh
#   curl -fsSL https://freesky.dev/install.sh | sh -s -- --uninstall
#
# Run it again to update or repair. Variables:
#   FREESKY_CHANNEL     stable (default) or nightly
#   FREESKY_VERSION     exactly this version, such as 0.1.1
#   FREESKY_NO_OPEN     if set, FreeSky is not opened afterwards (macOS)
#   FREESKY_DOWNLOADS   another place that looks like https://github.com/stefanodecillis/freesky/releases
#   FREESKY_PUBLIC_KEY  the key that signs the versions there
set -eu

fail() {
  clear_line
  printf '\n  %s\n\n' "$1" >&2
  exit 1
}

say() {
  clear_line
  printf '  %s\n' "$1" >&2
}

# Something that the next line replaces, where somebody looks.
step() {
  if [ -n "$terminal" ]; then printf '\r\033[2K  %s%s%s' "$dim" "$1" "$plain" >&2; else printf '  %s\n' "$1" >&2; fi
}

clear_line() {
  if [ -n "$terminal" ]; then printf '\r\033[2K' >&2; fi
}

has() {
  command -v "$1" >/dev/null 2>&1
}

megabytes() {
  echo "$((($1 + 500000) / 1000000))"
}

# get ADDRESS FILE. 44 if there is nothing at the address.
get() {
  if has curl; then
    code=$(curl -sSL --connect-timeout 15 -w '%{http_code}' -o "$2" "$1" 2>"$work/trouble") || return 1
    case $code in 2??) return 0 ;; 404) return 44 ;; *) return 1 ;; esac
  elif has wget; then
    code=0
    wget -q -O "$2" "$1" 2>"$work/trouble" || code=$?
    if [ "$code" -eq 0 ]; then return 0; fi
    # GNU's says it with a number, the one of BusyBox in words.
    if [ "$code" -eq 8 ] || grep -q 404 "$work/trouble"; then return 44; fi
    return 1
  fi
  fail "FreeSky needs curl or wget to be downloaded. Install one of them, then try again."
}

# Three times, because a connection that breaks is often back at once.
fetch() {
  for pause in 1 3 0; do
    result=0
    get "$1" "$2" || result=$?
    if [ "$result" -eq 0 ] || [ "$result" -eq 44 ]; then return "$result"; fi
    sleep "$pause"
  done
  return 1
}

# download ADDRESS FILE BYTES NAME, and says how far it is.
download() {
  if [ -z "$terminal" ]; then
    say "Downloading $4, $(megabytes "$3") MB"
    fetch "$1" "$2"
    return
  fi
  fetch "$1" "$2" &
  pid=$!
  while kill -0 "$pid" 2>/dev/null; do
    done=0
    if [ -f "$2" ]; then done=$(wc -c <"$2"); fi
    step "Downloading $4: $(megabytes "$done") of $(megabytes "$3") MB"
    sleep 0.2 2>/dev/null || sleep 1
  done
  result=0
  wait "$pid" || result=$?
  pid=
  return "$result"
}

hash_of() {
  if has sha256sum; then
    sha256sum <"$1" | cut -d' ' -f1
  elif has shasum; then
    shasum -a 256 <"$1" | cut -d' ' -f1
  else
    fail "The download cannot be checked, because sha256sum and shasum are missing. Install one of them, then try again."
  fi
}

right_or_fail() {
  if [ "$(hash_of "$1")" != "$2" ]; then
    fail "The download arrived damaged, so nothing was installed. Try again."
  fi
}

# ---------------------------------------------------------------------------------------------- Which version

# What the updater reads, too. Sets version, and url, hash and size for this processor.
read_feed() {
  if [ -n "$wanted" ]; then
    from=$releases/download/v$wanted
  elif [ "$channel" = nightly ]; then
    from=$releases/download/nightly
  else
    from=$releases/latest/download
  fi
  result=0
  fetch "$from/latest-linux.json" "$work/feed" || result=$?
  if [ "$result" -eq 44 ]; then
    if [ -n "$wanted" ]; then fail "There is no version $wanted of FreeSky. See $releases"; fi
    fail "There is no $channel version of FreeSky at the moment. See $releases"
  fi
  if [ "$result" -ne 0 ]; then
    fail "FreeSky's page could not be reached. Check your connection, then try again."
  fi
  if can_verify; then
    fetch "$from/latest-linux.json.sig" "$work/signature.txt" ||
      fail "The signature of this version could not be downloaded, so nothing was installed. Try again."
    printf -- '-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA%s\n-----END PUBLIC KEY-----\n' "$public_key" >"$work/key"
    if ! openssl base64 -d -A -in "$work/signature.txt" -out "$work/signature" 2>/dev/null ||
      ! openssl pkeyutl -verify -rawin -pubin -inkey "$work/key" -in "$work/feed" -sigfile "$work/signature" >/dev/null 2>&1; then
      fail "This version is not signed by FreeSky's makers, so nothing was installed."
    fi
  fi
  version=$(sed -n 's/^{"version":"\([0-9A-Za-z.+-]*\)",.*/\1/p' "$work/feed")
  about=$(sed -n "s/.*\"$arch\":{\([^}]*\)}.*/\1/p" "$work/feed")
  url=$(printf '%s\n' "$about" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')
  hash=$(printf '%s\n' "$about" | sed -n 's/.*"sha256":"\([0-9a-f]*\)".*/\1/p')
  size=$(printf '%s\n' "$about" | sed -n 's/.*"size":\([0-9]*\).*/\1/p')
  if [ -z "$version" ]; then
    fail "FreeSky's page has answered with something else. Is there a page to sign in to this network? Then try again."
  fi
}

# Ed25519 needs OpenSSL 3. Without it the hash and the encrypted connection have to do.
can_verify() {
  if ! has openssl; then return 1; fi
  case $(openssl version 2>/dev/null) in "OpenSSL "[3-9]*) return 0 ;; *) return 1 ;; esac
}

# ---------------------------------------------------------------------------------------------- Linux

set_places() {
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  config=${XDG_CONFIG_HOME:-$HOME/.config}
  root=$data/freesky
  bin=$HOME/.local/bin
  entry=$data/applications/$id.desktop
  icon=$data/icons/hicolor/scalable/apps/$id.svg
  small_icon=$data/icons/hicolor/symbolic/apps/$id-symbolic.svg
  ready_icon=$data/icons/hicolor/symbolic/apps/$id-update-symbolic.svg
}

# The name for people, and how this system installs packages.
read_system() {
  system="this system" manager='' is_too_old=
  if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    system=$(. /etc/os-release && echo "${PRETTY_NAME:-this system}")
    # shellcheck disable=SC1091
    kind=$(. /etc/os-release && echo " ${ID:-} ${ID_LIKE:-} ")
    case $kind in
      *" debian "* | *" ubuntu "*) manager=apt ;;
      *" fedora "* | *" rhel "*) manager=dnf ;;
      *" arch "*) manager=pacman ;;
      *suse*) manager=zypper ;;
    esac
    # The last ones with the right glibc and yet too old a GTK. Older ones have neither.
    # shellcheck disable=SC1091
    case $(. /etc/os-release && echo "${UBUNTU_CODENAME:-} ${ID:-}:${VERSION_ID:-}") in
      noble\ * | oracular\ * | *\ fedora:40 | *\ fedora:41) is_too_old=yes ;;
    esac
  fi
}

refuse_what_cannot_work() {
  case $(uname -m) in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) fail "There is no FreeSky for this kind of processor ($(uname -m)), only for x86_64 and aarch64." ;;
  esac
  libc=$(getconf GNU_LIBC_VERSION 2>/dev/null | cut -d' ' -f2) || libc=
  if [ -z "$libc" ] && ls /lib/ld-musl-* >/dev/null 2>&1; then
    fail "FreeSky does not run on systems with musl, such as Alpine. It needs one with glibc."
  fi
  case $libc in
    2.[0-9] | 2.[0-9].* | 2.[12][0-9] | 2.[12][0-9].* | 2.3[0-8] | 2.3[0-8].*) fail "$too_old" ;;
  esac
  # Whoever installs this over SSH has neither. That is no reason to refuse.
  if [ "${XDG_SESSION_TYPE:-}" = x11 ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
    if ls "$sessions"/*.desktop >/dev/null 2>&1; then
      hint="You are using X11 now. FreeSky needs Wayland: log out, and choose a session with Wayland when you log in."
    else
      fail "FreeSky needs Wayland, and this desktop has only X11. It works on GNOME, KDE Plasma, Sway and Hyprland."
    fi
  fi
}

package_of() {
  case $manager:$1 in
    apt:libgtk-4.*) echo libgtk-4-1 ;;
    apt:libadwaita-1.*) echo libadwaita-1-0 ;;
    apt:libpipewire-0.3.*) echo libpipewire-0.3-0t64 ;;
    apt:libxkbcommon.*) echo libxkbcommon0 ;;
    apt:libstdc++.*) echo libstdc++6 ;;
    dnf:libgtk-4.* | pacman:libgtk-4.*) echo gtk4 ;;
    dnf:libadwaita-1.* | pacman:libadwaita-1.*) echo libadwaita ;;
    dnf:libpipewire-0.3.*) echo pipewire-libs ;;
    pacman:libpipewire-0.3.*) echo libpipewire ;;
    dnf:libxkbcommon.* | pacman:libxkbcommon.*) echo libxkbcommon ;;
    zypper:libgtk-4.*) echo libgtk-4-1 ;;
    zypper:libadwaita-1.*) echo libadwaita-1-0 ;;
    zypper:libpipewire-0.3.*) echo libpipewire-0_3-0 ;;
    zypper:libxkbcommon.*) echo libxkbcommon0 ;;
  esac
}

# Sets missing: the packages that this system lacks, and unknown: libraries whose package nobody here knows.
find_missing() {
  missing='' unknown=
  for library in $(ldd "$1" 2>/dev/null | sed -n 's/^[[:space:]]*\([^[:space:]]*\) => not found.*/\1/p' | sort -u); do
    package=$(package_of "$library")
    if [ -n "$package" ]; then missing="$missing $package"; else unknown="$unknown $library"; fi
  done
}

# Without these FreeSky runs, but without its icons. On other systems they come with GTK.
find_missing_icons() {
  if [ "$manager" != apt ]; then return 0; fi
  if [ ! -e /usr/share/icons/Adwaita/index.theme ]; then missing="$missing adwaita-icon-theme"; fi
  for loader in /usr/lib/*/gdk-pixbuf-2.0/*/loaders/*svg* /usr/libexec/glycin-loaders/*/glycin-svg; do
    if [ -e "$loader" ]; then return 0; fi
  done
  missing="$missing librsvg2-common"
}

how_to_get() {
  case $manager in
    apt) echo "sudo apt install$1" ;;
    dnf) echo "sudo dnf install$1" ;;
    pacman) echo "sudo pacman -S$1" ;;
    zypper) echo "sudo zypper install$1" ;;
  esac
}

# A desktop wants a path in quotes, and four characters and % in them marked.
as_command() {
  printf '%s' "$1" | sed 's/[\\"`$]/\\\\&/g; s/%/%%/g; s/^/"/; s/$/"/'
}

# point NAME VERSION: nobody ever finds nothing there.
point() {
  link=${root:?}/${1:?}
  ln -sfn "versions/${2:?}" "$link.new"
  if ! mv -fT "$link.new" "$link" 2>/dev/null; then
    # A mv that does not know -T would put it into the folder behind the old link.
    ln -sfn "versions/$2" "$link"
    rm -f "${root:?}/${1:?}.new"
  fi
}

is_ours() {
  case $(readlink "$1" 2>/dev/null) in "$root"/*) return 0 ;; *) return 1 ;; esac
}

# The numbers of the processes that run from our folder.
running() {
  if [ ! -d "$root/versions" ]; then return 0; fi
  real=$(cd "$root/versions" && pwd -P)
  for process in /proc/[0-9]*; do
    case $(readlink "$process/exe" 2>/dev/null) in "$real"/*) echo "${process#/proc/}" ;; esac
  done
}

install_on_linux() {
  set_places
  read_system
  too_old="$system is too old for FreeSky. It needs GTK 4.18, libadwaita 1.7 and glibc 2.39, as in Debian 13, Ubuntu 25.04, Fedora 42 or newer."
  hint=
  if [ -n "$is_too_old" ]; then fail "$too_old"; fi
  refuse_what_cannot_work
  if [ -e "$bin/freesky" ] || [ -L "$bin/freesky" ]; then
    is_ours "$bin/freesky" ||
      fail "There is another freesky at $bin/freesky, perhaps a build of your own. Remove it, then try again."
  fi
  for tool in tar gzip; do has "$tool" || fail "FreeSky needs $tool to be unpacked. Install it, then try again."; done
  step "Looking for the newest version"
  read_feed
  [ -n "$url" ] || fail "FreeSky $version has no build for this kind of processor ($arch)."
  mkdir -p "$root/versions"
  staging=$(mktemp -d "$root/.install-XXXXXX")
  download "$url" "$staging/archive" "$size" "FreeSky $version" ||
    fail "The download was interrupted, so nothing was installed. Try again."
  step "Checking the download"
  right_or_fail "$staging/archive" "$hash"
  tar -xzf "$staging/archive" -C "$staging" || fail "FreeSky could not be unpacked in $root. Is the disk full?"
  new=$staging/freesky
  find_missing "$new/bin/freesky"
  if [ -z "$missing$unknown" ] && [ "$("$new/bin/freesky" --version 2>"$work/trouble")" != "FreeSky $version" ]; then
    if grep -q 'undefined symbol\|version .* not found' "$work/trouble"; then fail "$too_old"; fi
    fail "FreeSky $version does not start here: $(head -n 1 "$work/trouble")"
  fi
  find_missing_icons

  was_running=$(running)
  old=$(readlink "$root/current" 2>/dev/null | sed 's|^versions/||') || old=
  if [ -e "$root/versions/$version" ]; then mv "$root/versions/$version" "$staging/replaced"; fi
  mv "$new" "$root/versions/$version"
  point current "$version"
  # Whatever the updater has had in mind, this is newer, or what the user wants instead.
  rm -f "${root:?}/next" "${root:?}/refused"
  rm -rf "${root:?}/download"
  for other in "${root:?}"/versions/*; do
    case ${other##*/} in "$version" | "$old") ;; *) rm -rf "${other:?}" ;; esac
  done
  mkdir -p "$bin" "${entry%/*}" "${icon%/*}" "${small_icon%/*}"
  ln -sfn "$root/current/bin/freesky" "$bin/freesky"
  share=$root/current/share
  program=$(as_command "$root/current/bin/freesky")
  while IFS= read -r line || [ -n "$line" ]; do
    case $line in
      Exec=freesky*) printf 'Exec=%s%s\n' "$program" "${line#Exec=freesky}" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"$share/applications/$id.desktop" >"$staging/entry"
  chmod 644 "$staging/entry"
  mv "$staging/entry" "$entry"
  cp "$share/icons/hicolor/scalable/apps/$id.svg" "$icon"
  cp "$share/icons/hicolor/symbolic/apps/$id-symbolic.svg" "$small_icon"
  cp "$share/icons/hicolor/symbolic/apps/$id-update-symbolic.svg" "$ready_icon"
  if has update-desktop-database; then update-desktop-database "$data/applications" >/dev/null 2>&1 || true; fi

  say "${good}FreeSky $version is installed.$plain"
  echo >&2
  if [ -n "$missing" ]; then
    say "It still needs something from $system: $strong$(how_to_get "$missing")$plain"
  fi
  if [ -n "$unknown" ]; then say "These libraries are missing. Install the packages that contain them:$unknown"; fi
  if [ -n "$hint" ]; then say "$hint"; fi
  if [ -n "$was_running" ]; then
    say "FreeSky is running. This version begins when you quit it and open it again."
  else
    say "Open FreeSky from your applications, or run ${strong}freesky$plain."
  fi
  case ":$PATH:" in *":$bin:"*) ;; *) tell_about_path ;; esac
  echo >&2
}

tell_about_path() {
  # shellcheck disable=SC2016
  line='export PATH="$HOME/.local/bin:$PATH"'
  case ${SHELL:-} in
    */fish) say "Your terminal does not find it yet. Run: ${strong}fish_add_path ~/.local/bin$plain" ;;
    */zsh) say "Your terminal does not find it yet. Run: ${strong}echo '$line' >> ~/.zshrc$plain and open a new one." ;;
    *) say "Your terminal does not find it yet. Run: ${strong}echo '$line' >> ~/.bashrc$plain and open a new one." ;;
  esac
}

uninstall_on_linux() {
  set_places
  if [ ! -d "$root/versions" ]; then
    say "FreeSky is not installed here, at least not by this script."
    return
  fi
  for process in $(running); do kill "$process" 2>/dev/null || true; done
  if is_ours "$bin/freesky"; then rm -f "${bin:?}/freesky"; fi
  rm -rf "${root:?}/versions" "${root:?}/download"
  rm -f "${root:?}/current" "${root:?}/next" "${root:?}/refused" "${root:?}/update.lock"
  rm -f "${entry:?}" "${icon:?}" "${small_icon:?}" "${ready_icon:?}" "${config:?}/autostart/$id.desktop"
  if has update-desktop-database; then update-desktop-database "$data/applications" >/dev/null 2>&1 || true; fi
  # Only if nothing else is in there.
  rmdir "$root" 2>/dev/null || true
  say "FreeSky is removed."
  if [ -d "$config/freesky" ]; then say "Your settings are still in $config/freesky, and your keys in the keyring."; fi
  if [ -d "$root/speech" ]; then say "What it had downloaded to listen on this computer is still in $root/speech."; fi
  echo >&2
}

# ---------------------------------------------------------------------------------------------- macOS

find_app() {
  app=/Applications/FreeSky.app
  if [ ! -w /Applications ] || { [ -e "$app" ] && [ ! -w "$app" ]; }; then app=$HOME/Applications/FreeSky.app; fi
}

quit_on_macos() {
  if ! pgrep -x FreeSky >/dev/null 2>&1; then return 0; fi
  step "Closing FreeSky"
  osascript -e "quit app id \"$id\"" >/dev/null 2>&1 || true
  waited=0
  while pgrep -x FreeSky >/dev/null 2>&1; do
    if [ "$waited" -eq 10 ]; then fail "FreeSky is still open. Quit it, then try again."; fi
    waited=$((waited + 1))
    sleep 1
  done
}

signed_or_fail() {
  codesign --verify --strict --deep "$1" >/dev/null 2>&1 ||
    fail "The application is damaged, so it was not installed. Try again."
  codesign --verify --strict --deep -R \
    "=anchor apple generic and certificate leaf[subject.OU] = \"$TEAM_ID\" and identifier \"$id\"" "$1" >/dev/null 2>&1 ||
    fail "The application is not signed by FreeSky's makers, so it was not installed."
}

install_on_macos() {
  macos=$(sw_vers -productVersion)
  if [ "${macos%%.*}" -lt 14 ]; then fail "FreeSky needs macOS 14 or newer. This is macOS $macos."; fi
  # Only its version is wanted from the feed.
  arch=aarch64
  step "Looking for the newest version"
  read_feed
  from=$releases/download/v$version
  fetch "$from/SHA256SUMS" "$work/sums" ||
    fail "FreeSky's page could not be reached. Check your connection, then try again."
  hash=$(sed -n 's/^\([0-9a-f]*\) [ *]FreeSky-macos\.zip$/\1/p' "$work/sums")
  [ -n "$hash" ] || fail "FreeSky $version has no build for macOS."
  step "Downloading FreeSky $version"
  fetch "$from/FreeSky-macos.zip" "$work/app.zip" ||
    fail "The download was interrupted, so nothing was installed. Try again."
  step "Checking the download"
  right_or_fail "$work/app.zip" "$hash"
  ditto -x -k "$work/app.zip" "$work/app" || fail "FreeSky could not be unpacked. Is the disk full?"
  signed_or_fail "$work/app/FreeSky.app"
  find_app
  quit_on_macos
  mkdir -p "${app%/*}"
  if [ -e "$app" ]; then mv "$app" "$work/replaced.app"; fi
  if ! ditto "$work/app/FreeSky.app" "$app"; then
    rm -rf "${app:?}"
    if [ -e "$work/replaced.app" ]; then mv "$work/replaced.app" "$app"; fi
    fail "FreeSky could not be put into ${app%/*}. Is the disk full?"
  fi
  say "${good}FreeSky $version is installed$plain in ${app%/*}."
  echo >&2
  if [ -z "${FREESKY_NO_OPEN:-}" ]; then open "$app"; fi
}

uninstall_on_macos() {
  removed=
  for app in /Applications/FreeSky.app "$HOME/Applications/FreeSky.app"; do
    if [ -d "$app" ]; then
      quit_on_macos
      rm -rf "${app:?}" || fail "$app could not be removed. Move it to the Trash yourself."
      removed=yes
    fi
  done
  if [ -z "$removed" ]; then
    say "FreeSky is not installed here."
    return
  fi
  say "FreeSky is removed."
  settings="$HOME/Library/Application Support/FreeSky"
  if [ -d "$settings" ]; then say "Your settings are still in $settings, and your keys in the keychain."; fi
  echo >&2
}

# ----------------------------------------------------------------------------------------------

clean_up() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; fi
  rm -rf "${work:?}"
  if [ -n "$staging" ]; then rm -rf "${staging:?}"; fi
}

main() {
  id=dev.freesky.FreeSky
  # Whoever signs the application for macOS. It stands in every signature.
  TEAM_ID=6A4RF2CCCX
  public_key=${FREESKY_PUBLIC_KEY:-j/lpUW55krIwlbJiwIHfB6kSaGt+F92DKomL6wzBiqs=}
  releases=${FREESKY_DOWNLOADS:-https://github.com/stefanodecillis/freesky/releases}
  releases=${releases%/}
  channel=${FREESKY_CHANNEL:-stable}
  wanted=${FREESKY_VERSION:-}
  wanted=${wanted#v}
  sessions=/usr/share/wayland-sessions
  terminal='' plain='' strong='' dim='' good='' staging='' pid=
  if [ -t 2 ] && [ "${TERM:-dumb}" != dumb ]; then
    terminal=yes
    if [ -z "${NO_COLOR:-}" ]; then
      plain=$(printf '\033[0m') strong=$(printf '\033[1m') dim=$(printf '\033[2m') good=$(printf '\033[32m')
    fi
  fi
  case $channel in stable | nightly) ;; *) fail "FREESKY_CHANNEL is either stable or nightly, not $channel." ;; esac
  case $wanted in *[!0-9A-Za-z.+-]*) fail "FREESKY_VERSION looks like 0.1.1, not $wanted." ;; esac
  if [ -n "${SUDO_USER:-}" ]; then
    fail "Run this without sudo. FreeSky is installed for you alone, and needs no administrator."
  fi
  [ -n "${HOME:-}" ] || fail "HOME is not set, so there is no place to install FreeSky in."
  kernel=$(uname -s)
  case $kernel in Darwin | Linux) ;; *) fail "There is no FreeSky for $kernel, only for macOS and Linux." ;; esac

  work=$(mktemp -d)
  trap clean_up EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM HUP
  printf '\n  %sFreeSky%s\n\n' "$strong" "$plain" >&2
  case ${1:-}:$kernel in
    --uninstall:Linux) uninstall_on_linux ;;
    --uninstall:Darwin) uninstall_on_macos ;;
    :Linux) install_on_linux ;;
    :Darwin) install_on_macos ;;
    *) fail "Unknown option $1. The only one is --uninstall." ;;
  esac
}

# Last, so that nothing happens if only half of this has arrived.
main "$@"
