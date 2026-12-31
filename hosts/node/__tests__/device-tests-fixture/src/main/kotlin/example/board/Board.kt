package example.board

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.view.ViewGroup

/** Two halves, side by side: the left one red, the right one blue. */
internal class Halves(context: Context) : ViewGroup(context) {
  init {
    for (color in listOf(Color.RED, Color.BLUE)) addView(View(context).apply { setBackgroundColor(color) })
  }

  override fun onMeasure(width: Int, height: Int) = setMeasuredDimension(MeasureSpec.getSize(width), MeasureSpec.getSize(height))

  override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
    val middle = (right - left) / 2
    getChildAt(0).layout(0, 0, middle, bottom - top)
    getChildAt(1).layout(middle, 0, right - left, bottom - top)
  }
}

class BoardActivity : Activity() {
  internal lateinit var halves: Halves
    private set
  internal var taps = 0
    private set
  /** Hears each tap, on the main thread. */
  internal var onTap: (Int) -> Unit = {}

  override fun onCreate(state: Bundle?) {
    super.onCreate(state)
    halves = Halves(this)
    halves.setOnClickListener { onTap(++taps) }
    setContentView(halves, ViewGroup.LayoutParams(WIDTH, HEIGHT))
  }

  internal companion object {
    const val WIDTH = 200
    const val HEIGHT = 100
  }
}
