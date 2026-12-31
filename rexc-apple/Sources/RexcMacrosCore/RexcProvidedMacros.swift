@_spi(PluginMessage) import SwiftCompilerPluginMessageHandling
import SwiftSyntaxMacros

/// The macros of the Rexc plugin, by implementation type name. The declarations in RexcCore name them
/// with `#externalMacro(module: "RexcMacros", type: ...)`.
public let rexcProvidedMacros: [String: Macro.Type] = [
  "RexcExpoModuleMacro": RexcExpoModuleMacro.self,
  "RexcModuleMacro": RexcModuleMacro.self,
  "RexcMemberMacro": RexcMemberMacro.self,
  "RexcExpoRecordMacro": RexcExpoRecordMacro.self,
  "RexcRecordMacro": RexcRecordMacro.self,
  "RexcExpoUnionMacro": RexcExpoUnionMacro.self,
  "RexcUnionMacro": RexcUnionMacro.self,
  "RexcSpecMacro": RexcSpecMacro.self,
  "RexcExpoSpecMacro": RexcExpoSpecMacro.self,
  "RexcNodeRecordMacro": RexcNodeRecordMacro.self,
  "RexcTestMacro": RexcTestMacro.self,
]

/// Runs the compiler plugin server of the Rexc macros on stdin and stdout.
public func runRexcPluginServer() throws {
  let connection = try StandardIOMessageConnection()
  let listener = CompilerPluginMessageListener(connection: connection, provider: RexcMacroProvider())
  try listener.main()
}

private struct RexcMacroProvider: PluginProvider {
  func resolveMacro(moduleName: String, typeName: String) throws -> Macro.Type {
    guard moduleName == "RexcMacros", let type = rexcProvidedMacros[typeName] else {
      throw RexcUnknownMacro(description: "macro implementation type '\(moduleName).\(typeName)' is not a Rexc macro")
    }
    return type
  }
}

private struct RexcUnknownMacro: Error, CustomStringConvertible {
  let description: String
}
