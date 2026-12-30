// swift-tools-version: 6.0

import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let repoRoot = packageDir.deletingLastPathComponent()
let rustReleaseDir = repoRoot.appendingPathComponent("target/release").path
let rustLibPath = repoRoot.appendingPathComponent("target/release/libfreesky_ffi.a").path
let skipRustLink = ProcessInfo.processInfo.environment["FREESKY_NO_RUST_CORE"] == "1"
let linkRustCore = !skipRustLink && FileManager.default.fileExists(atPath: rustLibPath)

let forTesting = ProcessInfo.processInfo.environment["FREESKY_TESTING"] == "1"
let coreSwiftSettings: [SwiftSetting] = (linkRustCore ? [.define("FREESKY_LINK_CORE")] : [])
    + (forTesting ? [.define("FREESKY_TESTING")] : [])
let coreLinkerSettings: [LinkerSetting] = linkRustCore
    ? [
        .unsafeFlags(["-L", rustReleaseDir, "-lfreesky_ffi"]),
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
            dependencies: ["FreeSkyKit"],
            path: "Sources/FreeSkyApp",
            swiftSettings: coreSwiftSettings,
            linkerSettings: coreLinkerSettings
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
