#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

CONFIGURATION="release"
OUTPUT_APP="${SCRIPT_DIR}/.build/FreeSky.app"
SKIP_RUST="${FREESKY_NO_RUST_CORE:-0}"
IDENTITY="${CODESIGN_IDENTITY:--}"
UNIVERSAL=0
BUNDLE_ID="dev.freesky.FreeSky"
# The other half signs new versions, and only the makers have it. See docs/releasing.md.
UPDATE_KEY="j/lpUW55krIwlbJiwIHfB6kSaGt+F92DKomL6wzBiqs="
CARGO_VERSION="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' "${REPO_ROOT}/Cargo.toml")"
APP_VERSION="${FREESKY_VERSION:-${CARGO_VERSION}}"
BUILD_NUMBER="${FREESKY_BUILD_NUMBER:-1}"
if [[ -z "${APP_VERSION}" || ! "${BUILD_NUMBER}" =~ ^[0-9]+$ ]]; then
    echo "The version is missing in Cargo.toml, or FREESKY_BUILD_NUMBER is not a number." >&2
    exit 1
fi

# A build for trying a real update has a name, a key and a place for its settings of its own. No other build takes them.
TRIAL_KEYS=""
if [[ "${FREESKY_TEST_UPDATES:-0}" == "1" ]]; then
    BUNDLE_ID="${FREESKY_TRIAL_BUNDLE_ID:?}"
    UPDATE_KEY="${FREESKY_TRIAL_KEY:?}"
    TRIAL_KEYS="<key>FreeSkyTrialFeed</key><string>${FREESKY_TRIAL_FEED:?}</string>
    <key>FreeSkyTrialFolder</key><string>${FREESKY_TRIAL_FOLDER:?}</string>
    <key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>"
fi

usage() {
    cat <<EOF
Usage: $(basename "$0") [--debug|--release] [--universal] [--output PATH] [--no-rust]

  --universal         For Apple silicon and Intel. Needs the Rust targets of both.

Environment variables:
  CODESIGN_IDENTITY   Signing identity for codesign (default: "-" for ad-hoc signing). With any
                      certificate, macOS keeps the permissions from one build to the next.
  FREESKY_NO_RUST_CORE Set to 1 to skip building/linking libfreesky_ffi.a (demo core only)
  CODESIGN_KEYCHAIN   Where that certificate is, if not in the keychains of the user.
  FREESKY_TESTING     Set to 1 to add the command pipe for live tests. Never ship such a build.
  FREESKY_TEST_UPDATES Set to 1 for trying a real update, see scripts/try-macos-update.sh. Never ship such a build.
  FREESKY_VERSION     CFBundleShortVersionString (default: the version in Cargo.toml)
  FREESKY_BUILD_NUMBER CFBundleVersion, which decides what is newer (default: 1)
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --debug)
            CONFIGURATION="debug"
            shift
            ;;
        --release)
            CONFIGURATION="release"
            shift
            ;;
        --universal)
            UNIVERSAL=1
            shift
            ;;
        --output)
            OUTPUT_APP="$2"
            shift 2
            ;;
        --no-rust)
            SKIP_RUST=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"

if [[ "${SKIP_RUST}" != "1" ]]; then
    if command -v cargo >/dev/null 2>&1; then
        echo "Building Rust core static library (freesky-ffi)..."
        if [[ "${UNIVERSAL}" == "1" ]]; then
            (cd "${REPO_ROOT}" && cargo build --release -p freesky-ffi \
                --target aarch64-apple-darwin --target x86_64-apple-darwin)
        else
            (cd "${REPO_ROOT}" && cargo build --release -p freesky-ffi)
        fi
    elif [[ "${UNIVERSAL}" == "0" && -f "${REPO_ROOT}/target/release/libfreesky_ffi.a" ]]; then
        echo "cargo not found; using existing target/release/libfreesky_ffi.a."
    else
        echo "cargo is not installed and target/release/libfreesky_ffi.a is missing." >&2
        echo "Install Rust or re-run with --no-rust to build the demo-only app." >&2
        exit 1
    fi
else
    export FREESKY_NO_RUST_CORE=1
fi

BUILD_TMP="$(mktemp -d)"
trap 'rm -rf "${BUILD_TMP}"' EXIT

build_app() {
    # Sparkle can be fetched by everybody. SwiftPM would look for a login in the keychain first, and macOS would ask.
    local options=(--disable-keychain -c "${CONFIGURATION}" "$@")
    cd "${SCRIPT_DIR}"
    swift build "${options[@]}" --product FreeSkyApp -Xswiftc -warnings-as-errors
    BIN_DIR="$(swift build "${options[@]}" --show-bin-path)"
    # The one for the next processor may take its place.
    local program="${BUILD_TMP}/FreeSky-${2:-}" folder
    cp "${BIN_DIR}/FreeSkyApp" "${program}"
    [[ "${CONFIGURATION}" == "release" ]] || return 0
    # Nobody else has the folders of this computer: those where its parts were made, and those of Xcode, where it would
    # look for libraries.
    strip -S "${program}"
    otool -l "${program}" | sed -n 's|^ *path \(/.*\) (offset .*|\1|p' | grep -vx /usr/lib/swift | while read -r folder; do
        install_name_tool -delete_rpath "${folder}" "${program}" 2>/dev/null
    done
}

echo "Building FreeSkyApp (${CONFIGURATION})..."
if [[ "${UNIVERSAL}" == "1" ]]; then
    for arch in arm64 x86_64; do
        export FREESKY_RUST_TARGET="${arch/arm64/aarch64}-apple-darwin"
        build_app --arch "${arch}"
    done
else
    build_app
fi

echo "Assembling ${OUTPUT_APP}..."
rm -rf "${OUTPUT_APP}"
CONTENTS="${OUTPUT_APP}/Contents"
mkdir -p "${CONTENTS}/MacOS" "${CONTENTS}/Resources" "${CONTENTS}/Frameworks"

# A single one stays as it is.
lipo -create "${BUILD_TMP}"/FreeSky-* -output "${CONTENTS}/MacOS/FreeSky"
chmod 755 "${CONTENTS}/MacOS/FreeSky"

# For both processors already. What only a compiler reads stays out.
SPARKLE="${CONTENTS}/Frameworks/Sparkle.framework"
ditto "${BIN_DIR}/Sparkle.framework" "${SPARKLE}"
for part in Headers PrivateHeaders Modules; do
    rm -rf "${SPARKLE:?}/${part}" "${SPARKLE}/Versions/Current/${part}"
done

cat > "${CONTENTS}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>FreeSky</string>
    <key>CFBundleExecutable</key>
    <string>FreeSky</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>FreeSky</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${BUILD_NUMBER}</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>FreeSky captures your screen during an active session so the agent can see what you are working on.</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>FreeSky uses the microphone when you choose to speak instructions.</string>
    <key>NSAccessibilityUsageDescription</key>
    <string>FreeSky uses Accessibility to read control names, perform actions you ask for, and stop when you press Escape twice.</string>
    <!-- Sparkle never asks the user anything and never looks by itself: the settings of FreeSky decide. What it is
         told to look for, it gets at once. -->
    <key>SUEnableAutomaticChecks</key>
    <false/>
    <key>SUAllowsAutomaticUpdates</key>
    <true/>
    <key>SUAutomaticallyUpdate</key>
    <true/>
    <key>SUEnableSystemProfiling</key>
    <false/>
    <!-- Nothing counts that is not signed with this key: neither the list of versions, which has to be the one of this
         very application, nor what it leads to. 0: there is no time after which it would do without. -->
    <key>SUPublicEDKey</key>
    <string>${UPDATE_KEY}</string>
    <key>SURequireSignedFeed</key>
    <true/>
    <key>SUSignedFeedFailureExpirationInterval</key>
    <integer>0</integer>
    <key>SURequireFeedBundleIdentifier</key>
    <true/>
    <key>SUVerifyUpdateBeforeExtraction</key>
    <true/>
    <key>SUAllowsPackageUpdates</key>
    <false/>
    ${TRIAL_KEYS}
</dict>
</plist>
EOF

plutil -lint "${CONTENTS}/Info.plist" >/dev/null

# The margin that macOS wants around an icon is in the drawing already. The smallest sizes have a simpler one.
if [[ -f "${REPO_ROOT}/assets/icon-1024.png" ]]; then
    ICONSET_DIR="${BUILD_TMP}/AppIcon.iconset"
    mkdir -p "${ICONSET_DIR}"

    cp "${REPO_ROOT}/assets/icon-1024.png" "${BUILD_TMP}/canvas-1024.png"

    sips -z 16 16     "${REPO_ROOT}/assets/icon-small-64.png" --out "${ICONSET_DIR}/icon_16x16.png" >/dev/null
    sips -z 32 32     "${REPO_ROOT}/assets/icon-small-64.png" --out "${ICONSET_DIR}/icon_16x16@2x.png" >/dev/null
    sips -z 32 32     "${REPO_ROOT}/assets/icon-small-64.png" --out "${ICONSET_DIR}/icon_32x32.png" >/dev/null
    sips -z 64 64     "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_32x32@2x.png" >/dev/null
    sips -z 128 128   "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_128x128.png" >/dev/null
    sips -z 256 256   "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_128x128@2x.png" >/dev/null
    sips -z 256 256   "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_256x256.png" >/dev/null
    sips -z 512 512   "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_256x256@2x.png" >/dev/null
    sips -z 512 512   "${BUILD_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_512x512.png" >/dev/null
    cp "${BUILD_TMP}/canvas-1024.png" "${ICONSET_DIR}/icon_512x512@2x.png"

    iconutil -c icns "${ICONSET_DIR}" -o "${CONTENTS}/Resources/AppIcon.icns"
fi

# Copy the vector mark as a reference resource.
if [[ -f "${REPO_ROOT}/assets/icon.svg" ]]; then
    cp "${REPO_ROOT}/assets/icon.svg" "${CONTENTS}/Resources/icon.svg"
fi

echo "Signing ${OUTPUT_APP} with identity '${IDENTITY}'..."
SIGN=(codesign --force --sign "${IDENTITY}")
[[ -n "${CODESIGN_KEYCHAIN:-}" ]] && SIGN+=(--keychain "${CODESIGN_KEYCHAIN}")
APP_ENTITLEMENTS=()
if [[ "${IDENTITY}" == "Developer ID"* ]]; then
    # What Apple wants to see before it notarizes it.
    SIGN+=(--options runtime --timestamp)
    APP_ENTITLEMENTS=(--entitlements "${SCRIPT_DIR}/FreeSky.entitlements")
fi
# From the inside out, as each signature covers those within. The parts of Sparkle trust each other by the signature,
# so all of them get ours.
for part in XPCServices/Installer.xpc XPCServices/Downloader.xpc Autoupdate Updater.app; do
    "${SIGN[@]}" "${SPARKLE}/Versions/Current/${part}"
done
"${SIGN[@]}" "${SPARKLE}"
"${SIGN[@]}" ${APP_ENTITLEMENTS[@]+"${APP_ENTITLEMENTS[@]}"} "${OUTPUT_APP}"

codesign --verify --strict --deep --verbose=2 "${OUTPUT_APP}"
echo "Built ${OUTPUT_APP}"
