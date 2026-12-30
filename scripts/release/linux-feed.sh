#!/usr/bin/env bash
# Writes DIR/latest-linux.json for the archives in DIR, and its signature: linux-feed.sh DIR
#   FREESKY_VERSION     0.1.1
#   FREESKY_CHANNEL     stable or nightly
#   FREESKY_DOWNLOADS   where the archives will lie: https://github.com/…/releases/download/v0.1.1
#   FREESKY_NOTES_URL   the page that says what is new
#   UPDATE_SIGNING_KEY  32 bytes in base64, which only FreeSky's makers have
#   FREESKY_PUBLIC_KEY  for the tests: another public half than the one FreeSky looks for
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "${1:?"Where are the archives?"}"
: "${FREESKY_VERSION:?}" "${FREESKY_CHANNEL:?}" "${FREESKY_DOWNLOADS:?}" "${FREESKY_NOTES_URL:?}" "${UPDATE_SIGNING_KEY:?}"
public=${FREESKY_PUBLIC_KEY:-$(sed -n 's/^const PUBLIC_KEY: &str = "\(.*\)";$/\1/p' "$root/crates/freesky-update/src/feed.rs")}
case $FREESKY_CHANNEL:$FREESKY_VERSION in
  stable:*-*) echo "$FREESKY_VERSION is no stable version." >&2; exit 1 ;;
  stable:* | nightly:*-nightly.*) ;;
  *) echo "$FREESKY_VERSION does not belong to the channel $FREESKY_CHANNEL." >&2; exit 1 ;;
esac
# Nothing has to be escaped in the text below.
for word in "$FREESKY_VERSION" "$FREESKY_DOWNLOADS" "$FREESKY_NOTES_URL"; do
  [[ $word =~ ^[A-Za-z0-9.:/_+-]+$ ]] || { echo "\"$word\" does not belong in a feed." >&2; exit 1; }
done

rm -f latest-linux.json latest-linux.json.sig
files=()
for arch in x86_64 aarch64; do
  archive=freesky-linux-$arch.tar.gz
  [[ -s $archive ]] || { echo "$archive is missing." >&2; exit 1; }
  hash=$(sha256sum "$archive")
  files+=("\"$arch\":{\"url\":\"$FREESKY_DOWNLOADS/$archive\",\"sha256\":\"${hash%% *}\",\"size\":$(stat -c %s "$archive")}")
done
# scripts/install.sh reads this with sed: the order and the missing spaces matter.
printf '{"version":"%s","channel":"%s","notes":"%s","files":{%s,%s}}\n' \
  "$FREESKY_VERSION" "$FREESKY_CHANNEL" "$FREESKY_NOTES_URL" "${files[@]}" > latest-linux.json

umask 077
keys=$(mktemp -d)
trap 'rm -rf "$keys"' EXIT
# OpenSSL wants the bare keys in an envelope, which is always the same.
{ printf '\x30\x2e\x02\x01\x00\x30\x05\x06\x03\x2b\x65\x70\x04\x22\x04\x20'; base64 -d <<< "$UPDATE_SIGNING_KEY"; } > "$keys/private"
{ printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; base64 -d <<< "$public"; } > "$keys/public"
[[ $(stat -c %s "$keys/private") == 48 ]] || { echo "UPDATE_SIGNING_KEY has to be 32 bytes in base64." >&2; exit 1; }
openssl pkeyutl -sign -rawin -inkey "$keys/private" -keyform DER -in latest-linux.json -out "$keys/signature"
if ! openssl pkeyutl -verify -rawin -pubin -inkey "$keys/public" -keyform DER -in latest-linux.json -sigfile "$keys/signature" > /dev/null; then
  rm -f latest-linux.json
  echo "FreeSky would refuse this signature: UPDATE_SIGNING_KEY is not the other half of the key in feed.rs." >&2
  exit 1
fi
(umask 022; base64 -w0 "$keys/signature" > latest-linux.json.sig)
chmod 644 latest-linux.json
echo "latest-linux.json: FreeSky $FREESKY_VERSION, signed"
