// swift-tools-version: 6.3

// A library whose internal Swift `swift-tests.test.ts` calls. Only its test target knows of Rexc.
import PackageDescription

let package = Package(
  name: "swift-tests-fixture",
  platforms: [.macOS(.v15)],
  products: [.library(name: "Depot", type: .dynamic, targets: ["Depot"])],
  dependencies: [.package(path: "../../../../rexc-apple")],
  targets: [
    .target(name: "Depot"),
    .testTarget(name: "DepotTests", dependencies: ["Depot", .product(name: "RexcTesting", package: "rexc-apple")]),
  ],
  swiftLanguageModes: [.v6]
)
