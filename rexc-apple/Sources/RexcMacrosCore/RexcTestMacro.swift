import SwiftSyntax
import SwiftSyntaxMacros

/// `@RexcTest`: a mark for the generator of the tests' clients (`RexcTestGenerator`), which reads it from the source. It adds nothing.
public struct RexcTestMacro: PeerMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingPeersOf declaration: some DeclSyntaxProtocol,
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    []
  }
}
