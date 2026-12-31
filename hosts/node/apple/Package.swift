// swift-tools-version: 6.3

import PackageDescription

// Rexc for Swift Package Manager, as installed from npm (`node_modules/@improvelabs/rexc/apple`). It has the runtime
// (RexcCore) and the Node half (RexcNodeAPI) but not the macros' sources: the macros are the prebuilt plugin
// `bin/RexcMacros`, so a package that depends on this one builds with
//
//   swift build -Xswiftc -load-plugin-executable -Xswiftc <this directory>/bin/RexcMacros#RexcMacros
//
// A dependency by path: `.package(path: "node_modules/@improvelabs/rexc/apple")`, whose products are
// `.product(name: "RexcCore", package: "apple")` and `.product(name: "RexcNodeAPI", package: "apple")`.
let package = Package(
  name: "rexc-apple",
  platforms: [.macOS(.v15), .iOS(.v18)],
  products: [
    .library(name: "RexcCore", targets: ["RexcCore"]),
    // For test targets only: what a test in TypeScript calls Swift through.
    .library(name: "RexcTesting", targets: ["RexcTesting"]),
    // The Node half. A module library that depends on it is a Node-API add-on.
    .library(name: "RexcNodeAPI", targets: ["RexcNodeAPI"]),
  ],
  targets: [
    .target(
      name: "RexcCoreC",
      path: "RexcCoreC",
      cSettings: [.unsafeFlags(["-O3"], .when(configuration: .release))]
    ),
    .target(name: "RexcCore", dependencies: ["RexcCoreC"], path: "RexcCore"),
    .target(name: "RexcTesting", path: "RexcTesting"),
    // Node-API's C headers, vendored from Node 26.15.0 (MIT). Node-API's functions are found in the process that
    // loads the add-on.
    .systemLibrary(name: "RexcCNodeAPI", path: "RexcCNodeAPI"),
    .target(
      name: "RexcNodeAPI",
      dependencies: ["RexcCNodeAPI", "RexcCore"],
      path: "RexcNodeAPI",
      linkerSettings: [.unsafeFlags(["-Xlinker", "-undefined", "-Xlinker", "dynamic_lookup"])]
    ),
  ],
  swiftLanguageModes: [.v6]
)
