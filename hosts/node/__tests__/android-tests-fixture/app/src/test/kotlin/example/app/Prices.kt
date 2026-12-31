package example.app

import dev.improve.rexc.testing.RexcTest

/** Whether the variant has this class. */
@RexcTest internal fun hasClass(name: String): Boolean = runCatching { Class.forName("example.app.$name") }.isSuccess
