#!/usr/bin/env bash
# Writes the signed list of versions that FreeSky for macOS looks into: appcast.sh APP ZIP OUT
# ZIP has APP in it and will be at FREESKY_DOWNLOADS. The private key comes on the standard input.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP="$1" ZIP="$2" OUT="$3"
: "${FREESKY_DOWNLOADS:?where the files will be}" "${FREESKY_NOTES_URL:?the page that says what is new}"
SIGN="${HERE}/../../macos/.build/artifacts/sparkle/Sparkle/bin/sign_update"
KEY="$(cat)"

# What is said about the application comes from the application.
about() { plutil -extract "$1" raw -o - "${APP}/Contents/Info.plist"; }
text() { sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' <<<"$1"; }

# Both the signature and the length.
SIGNATURE="$("${SIGN}" --ed-key-file - "${ZIP}" <<<"${KEY}")"
VERSION="$(text "$(about CFBundleShortVersionString)")"
NOTES="$(text "${FREESKY_NOTES_URL}")"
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
            <sparkle:shortVersionString>${VERSION}</sparkle:shortVersionString>
            <sparkle:minimumSystemVersion>$(about LSMinimumSystemVersion)</sparkle:minimumSystemVersion>
            <sparkle:fullReleaseNotesLink>${NOTES}</sparkle:fullReleaseNotesLink>
            <enclosure url="$(text "${FREESKY_DOWNLOADS%/}/$(basename "${ZIP}")")" type="application/octet-stream" ${SIGNATURE} />
        </item>
    </channel>
</rss>
EOF
xmllint --noout "${OUT}"
"${SIGN}" --ed-key-file - "${OUT}" <<<"${KEY}" >/dev/null
"${SIGN}" --verify --ed-key-file - "${OUT}" <<<"${KEY}" >/dev/null
