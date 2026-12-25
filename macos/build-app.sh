#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

CONFIGURATION="release"
OUTPUT_APP="${SCRIPT_DIR}/.build/FreeSky.app"
SKIP_RUST="${FREESKY_NO_RUST_CORE:-0}"
IDENTITY="${CODESIGN_IDENTITY:--}"
BUNDLE_ID="io.github.freesky.FreeSky"
APP_VERSION="${FREESKY_VERSION:-0.1.0}"
BUILD_NUMBER="${FREESKY_BUILD_NUMBER:-1}"

usage() {
    cat <<EOF
Usage: $(basename "$0") [--debug|--release] [--output PATH] [--no-rust]

Environment variables:
  CODESIGN_IDENTITY   Signing identity for codesign (default: "-" for ad-hoc signing). With any
                      certificate, macOS keeps the permissions from one build to the next.
  FREESKY_NO_RUST_CORE Set to 1 to skip building/linking libfreesky_ffi.a (demo core only)
  FREESKY_TESTING     Set to 1 to add the command pipe for live tests. Never ship such a build.
  FREESKY_VERSION     CFBundleShortVersionString (default: 0.1.0)
  FREESKY_BUILD_NUMBER CFBundleVersion (default: 1)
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
        (cd "${REPO_ROOT}" && cargo build --release -p freesky-ffi)
    elif [[ -f "${REPO_ROOT}/target/release/libfreesky_ffi.a" ]]; then
        echo "cargo not found; using existing target/release/libfreesky_ffi.a."
    else
        echo "cargo is not installed and target/release/libfreesky_ffi.a is missing." >&2
        echo "Install Rust or re-run with --no-rust to build the demo-only app." >&2
        exit 1
    fi
else
    export FREESKY_NO_RUST_CORE=1
fi

echo "Building FreeSkyApp (${CONFIGURATION})..."
(cd "${SCRIPT_DIR}" && swift build -c "${CONFIGURATION}" --product FreeSkyApp -Xswiftc -warnings-as-errors)

BIN_DIR="$(cd "${SCRIPT_DIR}" && swift build -c "${CONFIGURATION}" --show-bin-path)"
EXECUTABLE="${BIN_DIR}/FreeSkyApp"
if [[ ! -x "${EXECUTABLE}" ]]; then
    echo "Expected executable not found at ${EXECUTABLE}" >&2
    exit 1
fi

echo "Assembling ${OUTPUT_APP}..."
rm -rf "${OUTPUT_APP}"
mkdir -p "${OUTPUT_APP}/Contents/MacOS" "${OUTPUT_APP}/Contents/Resources"

cp "${EXECUTABLE}" "${OUTPUT_APP}/Contents/MacOS/FreeSky"
chmod 755 "${OUTPUT_APP}/Contents/MacOS/FreeSky"

cat > "${OUTPUT_APP}/Contents/Info.plist" <<EOF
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
    <string>FreeSky uses Accessibility to read control names, perform actions you ask for, and stop when you take over.</string>
</dict>
</plist>
EOF

plutil -lint "${OUTPUT_APP}/Contents/Info.plist" >/dev/null

# Build AppIcon.icns from assets/icon-1024.png, scaling the artwork to 824x824 on a
# 1024x1024 transparent canvas so it matches the macOS icon grid margin.
if [[ -f "${REPO_ROOT}/assets/icon-1024.png" ]]; then
    ICON_TMP="$(mktemp -d)"
    trap 'rm -rf "${ICON_TMP}"' EXIT
    ICONSET_DIR="${ICON_TMP}/AppIcon.iconset"
    mkdir -p "${ICONSET_DIR}"

    sips -z 824 824 "${REPO_ROOT}/assets/icon-1024.png" --out "${ICON_TMP}/scaled.png" >/dev/null
    sips -p 1024 1024 "${ICON_TMP}/scaled.png" --out "${ICON_TMP}/canvas-1024.png" >/dev/null

    sips -z 16 16     "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_16x16.png" >/dev/null
    sips -z 32 32     "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_16x16@2x.png" >/dev/null
    sips -z 32 32     "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_32x32.png" >/dev/null
    sips -z 64 64     "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_32x32@2x.png" >/dev/null
    sips -z 128 128   "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_128x128.png" >/dev/null
    sips -z 256 256   "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_128x128@2x.png" >/dev/null
    sips -z 256 256   "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_256x256.png" >/dev/null
    sips -z 512 512   "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_256x256@2x.png" >/dev/null
    sips -z 512 512   "${ICON_TMP}/canvas-1024.png" --out "${ICONSET_DIR}/icon_512x512.png" >/dev/null
    cp "${ICON_TMP}/canvas-1024.png" "${ICONSET_DIR}/icon_512x512@2x.png"

    iconutil -c icns "${ICONSET_DIR}" -o "${OUTPUT_APP}/Contents/Resources/AppIcon.icns"
fi

# Copy the vector mark as a reference resource.
if [[ -f "${REPO_ROOT}/assets/icon.svg" ]]; then
    cp "${REPO_ROOT}/assets/icon.svg" "${OUTPUT_APP}/Contents/Resources/icon.svg"
fi

echo "Signing ${OUTPUT_APP} with identity '${IDENTITY}'..."
if [[ "${IDENTITY}" == "-" ]]; then
    codesign --force --deep --sign - "${OUTPUT_APP}"
elif [[ "${IDENTITY}" == "Developer ID"* ]]; then
    codesign --force --deep --options runtime --timestamp --entitlements "${SCRIPT_DIR}/FreeSky.entitlements" \
        --sign "${IDENTITY}" "${OUTPUT_APP}"
else
    codesign --force --deep --sign "${IDENTITY}" "${OUTPUT_APP}"
fi

codesign --verify --strict --verbose=2 "${OUTPUT_APP}"
echo "Built ${OUTPUT_APP}"
