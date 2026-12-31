// swift-tools-version: 6.0

import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let repoRoot = packageDir.deletingLastPathComponent()
// Another processor than the one of this computer, as Rust calls it. `build-app.sh --universal` builds for both.
let rustTarget = ProcessInfo.processInfo.environment["FREESKY_RUST_TARGET"].map { "\($0)/" } ?? ""
let rustProfile = ProcessInfo.processInfo.environment["FREESKY_RUST_PROFILE"] == "debug" ? "debug" : "release"
let rustLibDir = repoRoot.appendingPathComponent("target/\(rustTarget)\(rustProfile)").path
let rustLibPath = rustLibDir + "/libfreesky_ffi.a"
let skipRustLink = ProcessInfo.processInfo.environment["FREESKY_NO_RUST_CORE"] == "1"
let linkRustCore = !skipRustLink && FileManager.default.fileExists(atPath: rustLibPath)

// For trying a real update without the makers' certificate, see `scripts/try-macos-update.sh`.
let forTestingUpdates = ProcessInfo.processInfo.environment["FREESKY_TEST_UPDATES"] == "1"
let forTesting = forTestingUpdates || ProcessInfo.processInfo.environment["FREESKY_TESTING"] == "1"
let coreSwiftSettings: [SwiftSetting] = (linkRustCore ? [.define("FREESKY_LINK_CORE")] : [])
    + (forTesting ? [.define("FREESKY_TESTING")] : [])
    + (forTestingUpdates ? [.define("FREESKY_TEST_UPDATES")] : [])
let coreLinkerSettings: [LinkerSetting] = linkRustCore
    ? [
        .unsafeFlags(["-L", rustLibDir, "-lfreesky_ffi"]),
        .linkedFramework("Security"),
        .linkedFramework("SystemConfiguration"),
        .linkedFramework("CoreFoundation"),
        .linkedLibrary("iconv"),
        // For the speech recognition, which is C++ and counts with vDSP.
        .linkedLibrary("c++"),
        .linkedFramework("Accelerate"),
    ]
    : []

let package = Package(
    name: "FreeSky",
    platforms: [
        .macOS(.v14),
    ],
    products: [
        .library(name: "FreeSkyKit", targets: ["FreeSkyKit"]),
        .executable(name: "FreeSkyApp", targets: ["FreeSkyApp"]),
    ],
    dependencies: [
        // It replaces the application, so never a version that nobody has looked at.
        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.11.2"),
    ],
    targets: [
        .target(
            name: "CFreeSky",
            path: "Sources/CFreeSky",
            publicHeadersPath: "include"
        ),
        .target(
            name: "FreeSkyKit",
            dependencies: ["CFreeSky"],
            path: "Sources/FreeSkyKit",
            swiftSettings: coreSwiftSettings,
            linkerSettings: coreLinkerSettings
        ),
        .executableTarget(
            name: "FreeSkyApp",
            dependencies: ["FreeSkyKit", .product(name: "Sparkle", package: "Sparkle")],
            path: "Sources/FreeSkyApp",
            swiftSettings: coreSwiftSettings,
            // In the application, Sparkle is where frameworks belong.
            linkerSettings: coreLinkerSettings
                + [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks"])]
        ),
        // Tries working inside an application on a real Mac. `build-app.sh` builds FreeSkyApp only.
        .executableTarget(
            name: "FreeSkyDesktopProbe",
            dependencies: ["FreeSkyKit"],
            path: "Sources/FreeSkyDesktopProbe",
            swiftSettings: coreSwiftSettings,
            linkerSettings: coreLinkerSettings
        ),
        .testTarget(
            name: "FreeSkyKitTests",
            dependencies: ["FreeSkyKit", "CFreeSky"],
            path: "Tests/FreeSkyKitTests",
            swiftSettings: coreSwiftSettings,
            linkerSettings: coreLinkerSettings
        ),
        .testTarget(
            name: "FreeSkyAppTests",
            dependencies: ["FreeSkyApp", "FreeSkyKit"],
            path: "Tests/FreeSkyAppTests",
            swiftSettings: coreSwiftSettings,
            linkerSettings: coreLinkerSettings
        ),
    ]
)
