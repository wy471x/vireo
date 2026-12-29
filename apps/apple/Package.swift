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
    ],
    targets: [
        .binaryTarget(
            name: "VireoFFIBinary",
            path: "Frameworks/VireoFFI.xcframework"
        ),
        .target(
            name: "VireoFFI",
            dependencies: ["VireoFFIBinary"],
            path: "Sources/VireoFFI"
        ),
    ]
)
