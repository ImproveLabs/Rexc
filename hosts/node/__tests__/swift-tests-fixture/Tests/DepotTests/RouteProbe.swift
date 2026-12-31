import RexcTesting
@testable import Depot

/// Another file with the same types, which get their JSON once.
@RexcTest func stops(_ route: Route) -> [Route.Stop] { route.stops }
