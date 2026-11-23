// swift-tools-version: 6.0
// The macOS menubar app (TCK-s5yr). Builds with the Command Line Tools alone:
// no SwiftUI macros (@State, @Observable, #Preview), no XCTest or Swift
// Testing, no package resources (docs/build.md, "The macOS menubar app").
import PackageDescription

let package = Package(
    name: "TicketMenubar",
    platforms: [.macOS(.v13)],
    targets: [
        .target(name: "Core"),
        .target(name: "MenubarUI", dependencies: ["Core"]),
        .executableTarget(name: "TicketMenubar", dependencies: ["Core", "MenubarUI"]),
        .executableTarget(name: "menubar-tests", dependencies: ["Core"]),
        .executableTarget(name: "menubar-render", dependencies: ["Core", "MenubarUI"]),
    ]
)
