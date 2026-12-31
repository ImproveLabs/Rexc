package example.app

import dev.improve.rexc.testing.RexcTest

/** In which source set a type is declared is up to the variant. */
@RexcTest
internal fun same(price: Price): Price = price
