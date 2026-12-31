// swift-tools-version: 6.3

// A library whose internal Swift `swift-tests.test.ts` calls. Only its test target knows of Rexc.
import PackageDescription

let package = Package(
  name: "swift-tests-fixture",
  platforms: [.macOS(.v15), .macCatalyst(.v18)],
  products: [.library(name: "Depot", type: .dynamic, targets: ["Depot"])],
  dependencies: [.package(path: "../../../../rexc-apple")],
  targets: [
    .target(name: "Depot"),
    // Nothing of it is left on macOS.
    .target(name: "Counter"),
    .testTarget(name: "DepotTests", dependencies: ["Depot", .product(name: "RexcTesting", package: "rexc-apple")]),
    .testTarget(name: "CounterTests", dependencies: ["Counter", .product(name: "RexcTesting", package: "rexc-apple")]),
  ],
  swiftLanguageModes: [.v6]
)
