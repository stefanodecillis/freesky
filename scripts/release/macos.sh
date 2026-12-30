#!/usr/bin/env bash
# Makes what people get for macOS: macos.sh OUTDIR. What it takes from the environment is in docs/releasing.md.
#
#   FreeSky.dmg         to download by hand
#   FreeSky-macos.zip   for the updater and the install script
#   appcast.xml         tells every FreeSky that is installed about it
#
# Without the variables for signing it makes a build for trying it out, and says so.
#
# The logs of a release are public, and so is all of OUTDIR. What GitHub hides in a log is the exact value of a secret,
# not what is made from it. So no secret is in a command line, programs get them through a pipe or from the folder that
# is gone at the end, and those that may repeat them have no say. tests/release/test_macos_secrets.py looks after that.
set -euo pipefail
# Also when somebody starts it with "bash -x".
set +xv
# Everybody on a Mac may start what is in here. The secrets are only in a folder that nobody else can open.
umask 022

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${HERE}/../.." && pwd)"
[[ $# -eq 1 ]] || { echo "Usage: $(basename "$0") OUTDIR" >&2; exit 2; }
mkdir -p "$1"
OUT="$(cd "$1" && pwd)"
RESULTS=(FreeSky.dmg FreeSky-macos.zip appcast.xml)

say() { printf '\n== %s\n' "$*"; }
fail() { echo "$*" >&2; exit 1; }
# For what may work a moment later.
again() {
    local attempt
    for attempt in 1 2 3 4 5; do
        "$@" && return
        sleep $((attempt * 3))
    done
    return 1
}

# The programs of others that take part in the build must not find the secrets around them.
SECRETS=(MACOS_CERTIFICATE MACOS_CERTIFICATE_PASSWORD APPLE_API_KEY APPLE_API_KEY_ID APPLE_API_ISSUER UPDATE_SIGNING_KEY)
missing=()
for name in "${SECRETS[@]}"; do
    [[ -n "${!name:-}" ]] || missing+=("${name}")
    export -n "${name?}"
done
case ${#missing[@]} in
    0) SIGNED=1 ;;
    "${#SECRETS[@]}") SIGNED=0 ;;
    *) fail "These are missing for signing: ${missing[*]}. Set all of them, or none for a build to try out." ;;
esac

# Of an earlier run nothing stays, or an old list would come with a new build. Anything else would be published, too.
for name in "${RESULTS[@]}"; do rm -f "${OUT:?}/${name:?}"; done
held="$(ls -A "${OUT}")"
[[ -z "${held}" ]] || fail "There is something else in ${OUT}: ${held//$'\n'/, }"

CHANNEL="${FREESKY_CHANNEL:-stable}"
[[ "${CHANNEL}" =~ ^(stable|nightly|preview)$ ]] || fail "FREESKY_CHANNEL has to be stable, nightly or preview."
if [[ ${SIGNED} == 1 ]]; then
    : "${FREESKY_DOWNLOADS:?where the files will be}" "${FREESKY_NOTES_URL:?the page that says what is new}"
    PUBLIC_KEY="$(printf '%s\n' "${UPDATE_SIGNING_KEY}" | swift "${HERE}/public-key.swift")"
    grep -qxF "UPDATE_KEY=\"${PUBLIC_KEY}\"" "${ROOT}/macos/build-app.sh" \
        || fail "UPDATE_SIGNING_KEY does not belong to the key in macos/build-app.sh. Nobody could install this version."
fi
export FREESKY_BUILD_NUMBER="${FREESKY_BUILD_NUMBER:-$(date +%s)}"
# Nothing that is only for tests gets into it.
unset FREESKY_TESTING FREESKY_TEST_UPDATES FREESKY_NO_RUST_CORE CODESIGN_IDENTITY CODESIGN_KEYCHAIN

# Nobody else can open it.
TMP="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/freesky.XXXXXXXX")"
APP="${TMP}/FreeSky.app"
VOLUME="${TMP}/volume/FreeSky"
KEYCHAIN="${TMP}/release.keychain-db"
KEYCHAINS=()
clean_up() {
    # The secrets first: whoever stops a run does not wait for long.
    rm -f "${TMP:?}/certificate.p12" "${TMP:?}/api-key.p8"
    if [[ -f "${KEYCHAIN}" ]]; then
        # Those of whoever runs this by hand, as they were.
        security list-keychains -d user -s ${KEYCHAINS[@]+"${KEYCHAINS[@]}"} || true
        security delete-keychain "${KEYCHAIN}" || true
    fi
    [[ ! -d "${VOLUME}" ]] || hdiutil detach -quiet -force "${VOLUME}" 2>/dev/null || true
    rm -rf "${TMP:?}"
}
trap clean_up EXIT

# A command for `security` with a password in it: it reads this one from a pipe.
secretly() {
    local word line="$1"
    shift
    for word in "$@"; do
        word="${word//\\/\\\\}"
        line+=" \"${word//\"/\\\"}\""
    done
    printf '%s\n' "${line}" | security -i >/dev/null 2>&1
}

# Puts the certificate into a keychain of its own, and finds out whom it belongs to.
open_keychain() {
    local password line
    while IFS= read -r line; do
        line="${line#*\"}"
        KEYCHAINS+=("${line%\"*}")
    done < <(security list-keychains -d user)
    password="$(openssl rand -hex 24)"
    secretly create-keychain -p "${password}" "${KEYCHAIN}" || fail "There is no room for a keychain."
    security set-keychain-settings -lut 21600 "${KEYCHAIN}"
    secretly unlock-keychain -p "${password}" "${KEYCHAIN}" || fail "The new keychain does not open."
    printf '%s\n' "${MACOS_CERTIFICATE}" | base64 --decode > "${TMP}/certificate.p12" 2>/dev/null \
        || fail "MACOS_CERTIFICATE is not base64."
    secretly import "${TMP}/certificate.p12" -f pkcs12 -k "${KEYCHAIN}" -P "${MACOS_CERTIFICATE_PASSWORD}" -T /usr/bin/codesign \
        || fail "The certificate in MACOS_CERTIFICATE cannot be opened. Is MACOS_CERTIFICATE_PASSWORD right?"
    rm "${TMP}/certificate.p12"
    # Else macOS would ask at the screen whether codesign may use it.
    secretly set-key-partition-list -S apple-tool:,apple: -s -k "${password}" "${KEYCHAIN}" \
        || fail "codesign cannot be allowed to use the certificate."
    # codesign looks for the certificate of Apple between ours and the root only in these.
    security list-keychains -d user -s "${KEYCHAIN}" ${KEYCHAINS[@]+"${KEYCHAINS[@]}"}
    if ! grep -q '"Developer ID Application: ' <<<"$(security find-identity -v -p codesigning "${KEYCHAIN}")"; then
        # A certificate that was exported alone comes without it.
        local authority
        for authority in DeveloperIDG2CA DeveloperIDCA; do
            curl -fsS --proto '=https' "https://www.apple.com/certificateauthority/${authority}.cer" -o "${TMP}/${authority}.cer"
            security import "${TMP}/${authority}.cer" -k "${KEYCHAIN}" >/dev/null || true
        done
    fi
    IDENTITY="$(security find-identity -v -p codesigning "${KEYCHAIN}" \
        | sed -n 's/.*"\(Developer ID Application: .*\)".*/\1/p' | sort -u)"
    [[ -n "${IDENTITY}" ]] || fail "There is no valid \"Developer ID Application\" certificate in MACOS_CERTIFICATE. Has it run out?"
    [[ "${IDENTITY}" != *$'\n'* ]] || fail "There is more than one certificate in MACOS_CERTIFICATE. Export only one."
}

notarize() {
    local answer="${TMP}/notary.json" key=(--key "${TMP}/api-key.p8" --key-id "${APPLE_API_KEY_ID}" --issuer "${APPLE_API_ISSUER}")
    say "Apple looks at $(basename "$1")"
    xcrun notarytool submit "$1" "${key[@]}" --wait --timeout 45m --output-format json > "${answer}" || true
    [[ -s "${answer}" ]] || fail "Apple's notary service has not answered. Are the key, its id and the issuer right?"
    if [[ "$(plutil -extract status raw -o - "${answer}" 2>/dev/null)" != Accepted ]]; then
        cat "${answer}" >&2
        xcrun notarytool log "$(plutil -extract id raw -o - "${answer}")" "${key[@]}" >&2 || true
        fail "Apple has not notarized $(basename "$1"). The reasons are above."
    fi
}

staple() { again xcrun stapler staple -q "$1" || fail "The ticket for $(basename "$1") cannot be fetched from Apple."; }

team() { codesign -dv "$1" 2>&1 | sed -n 's/^TeamIdentifier=//p'; }

check_app() {
    codesign --verify --strict --deep "$1"
    [[ "$(lipo -archs "$1/Contents/MacOS/FreeSky" | tr ' ' '\n' | sort | xargs)" == "arm64 x86_64" ]] \
        || fail "FreeSky is not for both processors."
    if otool -L "$1/Contents/MacOS/FreeSky" | grep @rpath | grep -v '@rpath/Sparkle\.framework/'; then
        fail "FreeSky needs a library that is not in it."
    fi
    [[ ${SIGNED} == 1 ]] || return 0
    local part parts="$1/Contents/Frameworks/Sparkle.framework/Versions/Current"
    # The parts of the updater trust each other by the team, and FreeSky itself looks at it before it updates.
    for part in "${parts}" "${parts}"/{Autoupdate,Updater.app,XPCServices/Installer.xpc,XPCServices/Downloader.xpc}; do
        [[ "$(team "${part}")" == "$(team "$1")" ]] || fail "$(basename "${part}") is not signed by the same team."
    done
    xcrun stapler validate -q "$1"
    spctl --assess --type execute --verbose=2 "$1"
}

if [[ ${SIGNED} == 1 ]]; then
    open_keychain
    export CODESIGN_IDENTITY="${IDENTITY}" CODESIGN_KEYCHAIN="${KEYCHAIN}"
    printf '%s\n' "${APPLE_API_KEY}" > "${TMP}/api-key.p8"
fi

say "Building"
if command -v rustup >/dev/null; then rustup target add aarch64-apple-darwin x86_64-apple-darwin; fi
# What FreeSky says when it breaks down names files, and else would name the home folder of whoever builds it.
CARGO="${CARGO_HOME:-${HOME}/.cargo}"
export RUSTFLAGS="--remap-path-prefix=${CARGO}=cargo --remap-path-prefix=${ROOT}=freesky"
export CFLAGS="-ffile-prefix-map=${CARGO}=cargo -ffile-prefix-map=${ROOT}=freesky"
export CXXFLAGS="${CFLAGS}"
"${ROOT}/macos/build-app.sh" --universal --output "${APP}"
ZIP="${TMP}/FreeSky-macos.zip"
# No marks of this computer on the files.
pack() { rm -f "${ZIP}"; ditto -c -k --norsrc --noextattr --noacl --keepParent "${APP}" "${ZIP}"; }
pack
if [[ ${SIGNED} == 1 ]]; then
    notarize "${ZIP}"
    staple "${APP}"
    pack
fi
say "Checking the application as it comes out of the archive"
mkdir "${TMP}/unpacked"
ditto -x -k "${ZIP}" "${TMP}/unpacked"
check_app "${TMP}/unpacked/FreeSky.app"

say "Making the disk image"
DMG="${TMP}/FreeSky.dmg"
mkdir -p "${TMP}/image/.background" "${VOLUME}"
ditto --norsrc --noextattr --noacl "${APP}" "${TMP}/image/FreeSky.app"
ln -s /Applications "${TMP}/image/Applications"
for scale in 1 2; do swift "${HERE}/dmg-background.swift" "${TMP}/${scale}.png" "${scale}"; done
tiffutil -cathidpicheck "${TMP}/1.png" "${TMP}/2.png" -out "${TMP}/image/.background/window.tiff" >/dev/null 2>&1
again hdiutil create -quiet -ov -volname FreeSky -fs HFS+ -format UDRW -srcfolder "${TMP}/image" "${TMP}/writable.dmg" \
    || fail "The disk image cannot be made."
hdiutil attach -quiet -nobrowse -noautoopen -mountpoint "${VOLUME}" "${TMP}/writable.dmg"
/usr/bin/python3 "${HERE}/dmg_window.py" "${VOLUME}" .background/window.tiff
rm -rf "${VOLUME:?}/.fseventsd" "${VOLUME:?}/.Trashes"
# Something of the system may still be looking at it.
again hdiutil detach -quiet "${VOLUME}" || fail "The disk image cannot be closed."
hdiutil convert -quiet "${TMP}/writable.dmg" -format ULMO -o "${DMG}"
hdiutil verify -quiet "${DMG}"
if [[ ${SIGNED} == 1 ]]; then
    codesign --sign "${IDENTITY}" --keychain "${KEYCHAIN}" --timestamp "${DMG}"
    notarize "${DMG}"
    staple "${DMG}"
    codesign --verify --strict "${DMG}"
    xcrun stapler validate -q "${DMG}"
    spctl --assess --type open --context context:primary-signature --verbose=2 "${DMG}"
    say "Writing the list of versions"
    "${HERE}/appcast.sh" "${APP}" "${ZIP}" "${TMP}/appcast.xml" < <(printf '%s\n' "${UPDATE_SIGNING_KEY}")
fi

[[ ${SIGNED} == 1 ]] || RESULTS=(FreeSky.dmg FreeSky-macos.zip)
for name in "${RESULTS[@]}"; do install -m 644 "${TMP}/${name}" "${OUT}/"; done
held="$(ls -A "${OUT}" | sort)"
[[ "${held}" == "$(printf '%s\n' "${RESULTS[@]}" | sort)" ]] || fail "Not what people should get is in ${OUT}: ${held//$'\n'/, }"
VERSION="$(plutil -extract CFBundleShortVersionString raw -o - "${APP}/Contents/Info.plist")"
say "FreeSky ${VERSION} (${FREESKY_BUILD_NUMBER}, ${CHANNEL}) is in ${OUT}"
if [[ ${SIGNED} == 0 ]]; then
    cat >&2 <<'EOF'

    ****************************************************************
    *  NOT SIGNED. This build is only for trying it out: macOS     *
    *  warns whoever opens it elsewhere, and it never updates      *
    *  itself. Do not publish it.                                  *
    ****************************************************************
EOF
    [[ "${FREESKY_ALLOW_UNSIGNED:-0}" == 1 ]] || fail "Set FREESKY_ALLOW_UNSIGNED=1 if that is what you want."
fi
