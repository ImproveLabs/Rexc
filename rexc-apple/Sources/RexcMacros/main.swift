import RexcMacrosCore
import RexcTestGenerator

// The compiler plugin that serves the Rexc macros (see `rexcProvidedMacros`), which the compiler starts without arguments, and
// the generator behind `rexc swift-tests`. They are one program, so that the npm package ships both.
if CommandLine.arguments.dropFirst().first == "swift-tests" {
  runRexcTestGenerator(Array(CommandLine.arguments.dropFirst(2)))
} else {
  try runRexcPluginServer()
}
