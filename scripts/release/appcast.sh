#!/usr/bin/env bash
# Writes the signed list of versions that FreeSky for macOS looks into: appcast.sh APP ZIP OUT
# ZIP has APP in it and will be at FREESKY_DOWNLOADS. The private key comes on the standard input. FREESKY_SIGN_UPDATE is
# Sparkle's program for it, if not the one that came with the build.
set -euo pipefail
set +xv

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP="$1" ZIP="$2" OUT="$3"
: "${FREESKY_DOWNLOADS:?where the files will be}" "${FREESKY_NOTES_URL:?the page that says what is new}"
: "${FREESKY_CHANNEL:?stable, or for whom else it is}"
SIGN="${FREESKY_SIGN_UPDATE:-${HERE}/../../macos/.build/artifacts/sparkle/Sparkle/bin/sign_update}"
KEY="$(cat)"

# What is said about the application comes from the application.
about() { plutil -extract "$1" raw -o - "${APP}/Contents/Info.plist"; }
text() { sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' <<<"$1"; }

# What it says is not passed on when it fails: it would name a key that it cannot read.
sign() { printf '%s\n' "${KEY}" | "${SIGN}" --ed-key-file - "$@" 2>/dev/null; }

# Both the signature and the length.
SIGNATURE="$(sign "${ZIP}")" || { echo "$(basename "${ZIP}") cannot be signed for the updater." >&2; exit 1; }
VERSION="$(text "$(about CFBundleShortVersionString)")"
NOTES="$(text "${FREESKY_NOTES_URL}")"
# Signed with the rest: a list that somebody puts in the place of another reaches nobody who has not asked for that kind
# of version. Without a channel it is for everybody.
CHANNEL=""
[[ "${FREESKY_CHANNEL}" == stable ]] || CHANNEL="
            <sparkle:channel>$(text "${FREESKY_CHANNEL}")</sparkle:channel>"
cat > "${OUT}" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
    <channel>
        <title>FreeSky</title>
        <sparkle:bundleIdentifier>$(about CFBundleIdentifier)</sparkle:bundleIdentifier>
        <item>
            <title>${VERSION}</title>
            <pubDate>$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')</pubDate>
            <sparkle:version>$(about CFBundleVersion)</sparkle:version>
            <sparkle:shortVersionString>${VERSION}</sparkle:shortVersionString>${CHANNEL}
            <sparkle:minimumSystemVersion>$(about LSMinimumSystemVersion)</sparkle:minimumSystemVersion>
            <sparkle:fullReleaseNotesLink>${NOTES}</sparkle:fullReleaseNotesLink>
            <enclosure url="$(text "${FREESKY_DOWNLOADS%/}/$(basename "${ZIP}")")" type="application/octet-stream" ${SIGNATURE} />
        </item>
    </channel>
</rss>
EOF
xmllint --noout "${OUT}"
sign "${OUT}" >/dev/null && sign --verify "${OUT}" >/dev/null || { echo "The list of versions cannot be signed." >&2; exit 1; }
