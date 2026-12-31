#if DEBUG
  import RexcTesting
  @testable import Depot

  @RexcTest extension Catalogue {}
  @RexcTest extension Notice {}
  @RexcTest(only: "reversed", "bounds", "ends") extension Route {}
#endif
