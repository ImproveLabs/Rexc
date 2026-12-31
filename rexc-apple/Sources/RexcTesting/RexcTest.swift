/// Opens Swift to tests in TypeScript (REXC.md, "Tests in TypeScript"). It goes on a declaration of a test target that has
/// `@testable import` of the module under test, and `rexc swift-tests` writes both ends of the calls.
///
/// - On a function, it opens the function.
/// - On a type, or an extension with members, it opens the members that are not private.
/// - On an empty extension (`@RexcTest extension Cart {}`), it opens what the module under test declares in that type.
///
/// - Parameters:
///   - name: What TypeScript calls a function or a member, if not by its own name.
///   - only: The members to open, by name. `init` is the initializer.
@attached(peer)
public macro RexcTest(name: String? = nil, only: String...) = #externalMacro(module: "RexcMacros", type: "RexcTestMacro")
