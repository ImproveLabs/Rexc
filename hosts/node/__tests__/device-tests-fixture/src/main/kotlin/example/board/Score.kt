package example.board

import dev.improve.rexc.testing.RexcTest

internal data class Score(val name: String, val points: Int)

/** The mark is in the app's own code, and the unit tests open it too. */
@RexcTest
internal fun best(scores: List<Score>): Score? = scores.maxByOrNull(Score::points)
