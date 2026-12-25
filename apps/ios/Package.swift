// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CCCCCompanion",
    defaultLocalization: "en",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(
            name: "CCCCCompanionCore",
            targets: ["CCCCCompanionCore"]
        ),
        .library(
            name: "CCCCCompanionUI",
            targets: ["CCCCCompanionUI"]
        ),
    ],
    targets: [
        .target(
            name: "CCCCCompanionCore",
            path: "Sources/CCCCCompanionCore",
            swiftSettings: [
                .enableUpcomingFeature("ExistentialAny"),
            ]
        ),
        .target(
            name: "CCCCCompanionUI",
            dependencies: ["CCCCCompanionCore"],
            path: "Sources/CCCCCompanionUI",
            swiftSettings: [
                .enableUpcomingFeature("ExistentialAny"),
            ]
        ),
        .testTarget(
            name: "CCCCCompanionCoreTests",
            dependencies: ["CCCCCompanionCore"],
            path: "Tests/CCCCCompanionCoreTests"
        ),
    ]
)
