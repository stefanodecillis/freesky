#!/usr/bin/env bash
# Runs scripts/install.sh in fresh containers, against a page of our own with a real archive.
#   tests/release/install.sh ARCHIVE [SYSTEM...]
# ARCHIVE is what scripts/release/linux.sh has made for this computer's processor. SYSTEM is the name of an image, by
# default debian:13, where everything is tried with dash and with BusyBox, and the part for macOS with stand-ins for
# Apple's commands. On the others it is installed with the packages that the script names, and started.
set -euo pipefail
cd "$(dirname "$0")/../.."
archive=$(realpath "${1:?"Which archive? scripts/release/linux.sh makes one."}")
shift
[[ $# -gt 0 ]] || set -- debian:13
arch=$(uname -m) work=$(mktemp -d "${XDG_CACHE_HOME:-$HOME/.cache}/freesky-install-test-XXXXXX")
net=freesky-test-$$
# shellcheck disable=SC2329
clean_up() {
  docker rm -f "$net-page" >/dev/null 2>&1 || true
  docker network rm "$net" >/dev/null 2>&1 || true
  rm -rf "${work:?}"
}
trap clean_up EXIT

tar -xzf "$archive" -C "$work" freesky/bin freesky/lib
version=$(docker run --rm -v "$work/freesky:/freesky:ro" freesky-dev:base /freesky/bin/freesky --version)
version=${version#FreeSky }
# A nightly is only for those who ask for one, so everybody here does.
case $version in *-nightly.*) channel=nightly ;; *) channel=stable ;; esac
pair() { # Makes a pair of keys: PRIVATE PUBLIC
  local seed
  seed=$(head -c 32 /dev/urandom | base64)
  echo "$seed" "$({ printf '\x30\x2e\x02\x01\x00\x30\x05\x06\x03\x2b\x65\x70\x04\x22\x04\x20'; base64 -d <<< "$seed"; } |
    openssl pkey -inform DER -pubout -outform DER | tail -c 32 | base64)"
}
read -r private public < <(pair)
read -r stranger strangers_public < <(pair)
page() { # Lays out one page as GitHub does: NAME PRIVATE PUBLIC [VERSION CHANNEL]
  local release=$work/www/$1/download/v$version
  mkdir -p "$release" "$work/www/$1/latest"
  for name in x86_64 aarch64; do ln -f "$archive" "$release/freesky-linux-$name.tar.gz" 2>/dev/null || cp "$archive" "$release/freesky-linux-$name.tar.gz"; done
  FREESKY_VERSION=${4:-$version} FREESKY_CHANNEL=${5:-$channel} FREESKY_DOWNLOADS=http://page/$1/download/v$version FREESKY_NOTES_URL=http://page/notes \
    UPDATE_SIGNING_KEY=$2 FREESKY_PUBLIC_KEY=$3 scripts/release/linux-feed.sh "$release" >/dev/null
  # What a Mac gets is only looked at by stand-ins, see install_inside.sh.
  mkdir -p "$work/mac/FreeSky.app/Contents"
  echo "FreeSky $version" > "$work/mac/FreeSky.app/Contents/program"
  tar -C "$work/mac" -cf "$release/FreeSky-macos.zip" FreeSky.app
  (cd "$release" && sha256sum -- * > SHA256SUMS)
  ln -s "../download/v$version" "$work/www/$1/latest/download"
  ln -s "v$version" "$work/www/$1/download/nightly"
}
page good "$private" "$public"
page cut "$private" "$public"
page stranger "$stranger" "$strangers_public"
page damaged "$private" "$public"
page nights "$private" "$public" "${version%%-*}-nightly.20261231.1" nightly
damaged=$work/www/damaged/download/v$version/freesky-linux-$arch.tar.gz
cp "$damaged" "$damaged.new"
printf 'X' | dd of="$damaged.new" bs=1 seek=100000 conv=notrunc status=none
mv "$damaged.new" "$damaged"
echo more >> "$work/www/damaged/download/v$version/FreeSky-macos.zip"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=page -addext subjectAltName=DNS:page \
  -keyout "$work/key.pem" -out "$work/www/page.pem" 2>/dev/null
cat "$work/www/page.pem" >> "$work/key.pem"
chmod -R a+rX "$work"

docker network create "$net" >/dev/null
docker run -d --name "$net-page" --network "$net" --network-alias page -v "$work/www:/www:ro" -v "$PWD/tests/release:/test:ro" \
  -v "$work/key.pem:/key.pem:ro" freesky-dev:base python3 /test/server.py /www 80 443 /key.pem >/dev/null

run() { # SYSTEM MODE, prints everything only if it fails
  local log
  log=$work/$(tr -c '[:alnum:]\n' _ <<< "$1-$2").log
  if docker run --rm --tmpfs /small:size=8m,mode=777 --network "$net" --cpus 1 -e PUBLIC="$public" -e VERSION="$version" \
    -e FREESKY_CHANNEL="$channel" -v "$PWD/scripts:/scripts:ro" \
    -v "$PWD/tests/release:/test:ro" "$1" sh /test/install_inside.sh "$2" > "$log" 2>&1 && grep -q '^PASS' "$log"; then
    grep '^PASS' "$log" | sed "s|^PASS|PASS $1, $2|"
  else
    cat "$log"
    echo "FAIL $1, $2"
    return 1
  fi
}
jobs=()
for system in "$@"; do
  if [[ $system == debian:13 ]]; then modes=(dash busybox wget macos start); else modes=(start); fi
  for mode in "${modes[@]}"; do run "$system" "$mode" & jobs+=($!); done
done
bad=0
for job in "${jobs[@]}"; do wait "$job" || bad=1; done
exit "$bad"
