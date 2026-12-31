package example

import dev.improve.rexc.testing.RexcTest

/** The number on a ticket, whose id has the same 32 bits. */
@RexcTest
internal fun ticketNumber(id: Int): Long = id.toLong() and 0xFFFFFFFFL

@RexcTest
internal fun ticketId(number: Long): Int = number.toInt()
