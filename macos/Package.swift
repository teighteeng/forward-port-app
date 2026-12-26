// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ForwardPort",
    platforms: [.macOS(.v15)],
    // For ForwardPort.xcodeproj, which can only link a product.
    products: [.library(name: "ForwardPortCore", targets: ["ForwardPortCore"])],
    targets: [
        .target(name: "ForwardPortCore", swiftSettings: [.swiftLanguageMode(.v6)]),
        .testTarget(
            name: "ForwardPortCoreTests", dependencies: ["ForwardPortCore"],
            swiftSettings: [.swiftLanguageMode(.v6)]),
    ]
)

// The app needs Apple's frameworks, so Linux builds and tests only ForwardPortCore.
// Language mode 5: nobody can compile this target on Linux, and the strict concurrency
// errors of mode 6 are the most likely first-build failures.
#if os(macOS)
    package.targets.append(
        .executableTarget(
            name: "ForwardPort", dependencies: ["ForwardPortCore"],
            swiftSettings: [.swiftLanguageMode(.v5)]))
#endif
