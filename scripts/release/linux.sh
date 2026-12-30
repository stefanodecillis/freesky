#!/usr/bin/env bash
# Builds FreeSky for the processor of this computer, and packs it as OUTDIR/freesky-linux-<processor>.tar.gz.
#   scripts/dev.sh scripts/release/linux.sh OUTDIR
# The version is the one in Cargo.toml. Everything in the archive carries the time of the commit, or of
# SOURCE_DATE_EPOCH, so that the same commit gives the same archive.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${1:?"Where to? For example: scripts/release/linux.sh out"}
arch=$(uname -m) id=dev.freesky.FreeSky data=crates/freesky-gtk/data
[[ $arch == x86_64 || $arch == aarch64 ]] || { echo "There is no FreeSky for $arch." >&2; exit 1; }
time=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)} ||
  { echo "The time of the commit is not known here. Set SOURCE_DATE_EPOCH=\$(git log -1 --format=%ct)." >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
desktop-file-validate "$data/$id.desktop"
appstreamcli validate --no-net "$data/$id.metainfo.xml"

# What the archive brings along in lib is found from wherever it lies.
# shellcheck disable=SC2016
cargo rustc --locked --release -p freesky-gtk --bin freesky -- -C 'link-arg=-Wl,-rpath,$ORIGIN/../lib'

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
new=$work/freesky
install -Dm755 target/release/freesky "$new/bin/freesky"
install -Dm644 "$data/$id.desktop" -t "$new/share/applications"
install -Dm644 "$data/$id.metainfo.xml" -t "$new/share/metainfo"
(cd "$data" && find icons -type f -exec install -Dm644 {} "$new/share/{}" \;)
install -Dm644 LICENSE -t "$new"
# GTK comes with every desktop, this does not. It is only 100 kB.
shell=$(ldd target/release/freesky | awk '$1 == "libgtk4-layer-shell.so.0" { print $3 }')
install -Dm644 "$(readlink -f "$shell")" "$new/lib/libgtk4-layer-shell.so.0"
title() { printf '\n%s\n%s\n%s\n\n' "$(printf '=%.0s' {1..100})" "$1" "$(printf '=%.0s' {1..100})"; }
{
  scripts/release/licences.py freesky-gtk
  title "libgtk4-layer-shell, in lib"
  cat /usr/share/doc/libgtk4-layer-shell0/copyright
  title "The marks of the AI services, from Lobe Icons"
  cat assets/icons/LICENSE-lobe-icons.txt
  title "The standard library of Rust"
  cat "$(rustc --print sysroot)"/share/doc/rust*/{README.md,licenses/{MIT,Apache-2.0}.txt}
} > "$new/THIRD-PARTY-LICENCES"

mkdir -p "$out"
archive=$out/freesky-linux-$arch.tar.gz
find "$new" -type d -exec chmod 755 {} +
tar -C "$work" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$time" --format=ustar -cf - freesky | gzip -9n > "$archive"

# What was packed, and not what was built.
check=$work/check
mkdir "$check"
tar -xzf "$archive" -C "$check"
[[ $("$check/freesky/bin/freesky" --version) == "FreeSky $version" ]] || { echo "It does not say that it is $version." >&2; exit 1; }
grep -qF "$check/freesky/bin/../lib/libgtk4-layer-shell.so.0" <<< "$(ldd "$check/freesky/bin/freesky")" ||
  { echo "It does not find the library that it brings along." >&2; exit 1; }
if ldd "$check/freesky/bin/freesky" | grep -F "$PWD"; then echo "It needs something from where it was built." >&2; exit 1; fi
echo "$archive: FreeSky $version, $(stat -c %s "$archive") bytes"
