package example

import dev.improve.rexc.testing.RexcTest

@RexcTest
internal fun pixels(size: Float, density: Float): Int = Math.round(size * density)

/** Its type is that of a generated file. */
@RexcTest
internal fun level() = Edition.LEVEL
