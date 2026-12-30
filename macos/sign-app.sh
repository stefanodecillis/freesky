#!/usr/bin/env bash
# Signs a FreeSky.app that is built already: sign-app.sh APP. CODESIGN_IDENTITY and CODESIGN_KEYCHAIN are the ones of
# build-app.sh. Apart from it, so that a release can sign where nothing was ever built.
set -euo pipefail

APP="$1"
IDENTITY="${CODESIGN_IDENTITY:--}"
echo "Signing ${APP} with identity '${IDENTITY}'..."
SIGN=(codesign --force --sign "${IDENTITY}")
[[ -n "${CODESIGN_KEYCHAIN:-}" ]] && SIGN+=(--keychain "${CODESIGN_KEYCHAIN}")
APP_ENTITLEMENTS=()
if [[ "${IDENTITY}" == "Developer ID"* ]]; then
    # What Apple wants to see before it notarizes it.
    SIGN+=(--options runtime --timestamp)
    APP_ENTITLEMENTS=(--entitlements "$(dirname "${BASH_SOURCE[0]}")/FreeSky.entitlements")
fi
# From the inside out, as each signature covers those within. The parts of Sparkle trust each other by the signature,
# so all of them get ours.
SPARKLE="${APP}/Contents/Frameworks/Sparkle.framework"
for part in XPCServices/Installer.xpc XPCServices/Downloader.xpc Autoupdate Updater.app; do
    "${SIGN[@]}" "${SPARKLE}/Versions/Current/${part}"
done
"${SIGN[@]}" "${SPARKLE}"
"${SIGN[@]}" ${APP_ENTITLEMENTS[@]+"${APP_ENTITLEMENTS[@]}"} "${APP}"

codesign --verify --strict --deep --verbose=2 "${APP}"
