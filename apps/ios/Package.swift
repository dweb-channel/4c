// swift-tools-version: 6.0
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let xcframeworkPath = packageDir
    .appendingPathComponent("Frameworks/CcccClientCoreFFI.xcframework")
    .path
let bindingsFilePath = packageDir
    .appendingPathComponent("Sources/CcccClientCoreBindings/CcccClientCore.swift")
    .path

/// 当本地已运行 `scripts/build-rust-xcframework.sh` 产出 XCFramework 与 UniFFI Swift 绑定时，
/// 自动挂载 `CcccClientCoreFFI` + `CcccClientCoreBindings` 并启用 `RustClientCoreAdapter`；
/// 在未预编二进制的干净检出环境中自动跳过，保证 `swift test` 与 `xcodebuild` 零报错。
let hasRustClientCoreXCFramework =
    FileManager.default.fileExists(atPath: xcframeworkPath)
    && FileManager.default.fileExists(atPath: bindingsFilePath)

var coreDependencies: [Target.Dependency] = []
var targets: [Target] = []

if hasRustClientCoreXCFramework {
    coreDependencies.append(
        .target(
            name: "CcccClientCoreBindings",
            condition: .when(platforms: [.iOS])
        )
    )
    targets.append(
        .binaryTarget(
            name: "CcccClientCoreFFI",
            path: "Frameworks/CcccClientCoreFFI.xcframework"
        )
    )
    targets.append(
        .target(
            name: "CcccClientCoreBindings",
            dependencies: [
                .target(
                    name: "CcccClientCoreFFI",
                    condition: .when(platforms: [.iOS])
                ),
            ],
            path: "Sources/CcccClientCoreBindings",
            // UniFFI 生成代码为 Swift 5 语法风格，独立以 .v5 编译以零修改复用上游绑定。
            swiftSettings: [
                .swiftLanguageMode(.v5),
            ],
            linkerSettings: [
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("Security"),
                .linkedFramework("CFNetwork"),
            ]
        )
    )
}

targets.append(contentsOf: [
    .target(
        name: "CCCCCompanionCore",
        dependencies: coreDependencies,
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
])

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
    targets: targets
)
