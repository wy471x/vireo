// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "VireoApple",
    platforms: [
        .macOS(.v14),
        .iOS(.v17),
    ],
    products: [
        .library(
            name: "VireoFFI",
            targets: ["VireoFFI"]
        ),
        .library(
            name: "VireoKit",
            targets: ["VireoKit"]
        ),
        .executable(
            name: "VireoApp",
            targets: ["VireoApp"]
        ),
        .executable(
            name: "VireoSmokeTest",
            targets: ["VireoSmokeTest"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "VireoFFIBinary",
            path: "Frameworks/VireoFFI.xcframework"
        ),
        .target(
            name: "VireoFFI",
            dependencies: ["VireoFFIBinary"],
            path: "Sources/VireoFFI",
            linkerSettings: [
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CoreFoundation"),
                .linkedLibrary("resolv"),
            ]
        ),
        .target(
            name: "VireoKit",
            dependencies: ["VireoFFI"],
            path: "Sources/VireoKit",
            linkerSettings: [
                .linkedFramework("VideoToolbox"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("CoreMedia"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("ScreenCaptureKit", .when(platforms: [.macOS])),
                .linkedFramework("ApplicationServices", .when(platforms: [.macOS])),
            ]
        ),
        .executableTarget(
            name: "VireoApp",
            dependencies: ["VireoKit"],
            path: "Sources/VireoApp"
        ),
        .executableTarget(
            name: "VireoSmokeTest",
            dependencies: ["VireoKit", "VireoFFI"],
            path: "Sources/VireoSmokeTest"
        ),
        .testTarget(
            name: "VireoKitTests",
            dependencies: ["VireoKit", "VireoFFI"],
            path: "Tests/VireoKitTests"
        ),
    ]
)
