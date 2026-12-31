package example

import android.content.Context
import android.graphics.Rect
import android.view.View
import android.view.ViewGroup

internal fun part(of: Rect, share: Float): Rect =
  Rect(of).apply { inset((width() * (1 - share) / 2).toInt(), (height() * (1 - share) / 2).toInt()) }

/** Keeps `child` in the middle, with a share of the width and height. */
internal class Placed(context: Context, private val child: View, private val share: Float) : ViewGroup(context) {
  init {
    addView(child)
  }

  override fun onMeasure(width: Int, height: Int) {
    setMeasuredDimension(MeasureSpec.getSize(width), MeasureSpec.getSize(height))
  }

  override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
    val place = part(Rect(0, 0, right - left, bottom - top), share)
    child.layout(place.left, place.top, place.right, place.bottom)
  }
}
