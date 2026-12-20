package dev.improve.rexc

import android.app.Activity
import android.app.Application
import android.os.Bundle
import io.github.expo.modules.v2.JavaScriptThrowable
import io.github.expo.modules.v2.Module
import io.github.expo.modules.v2.Record
import io.github.expo.modules.v2.ExpoObject
import io.github.expo.modules.v2.react.currentActivity
import java.lang.ref.WeakReference
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList

/**
 * The id Rexc gives an activity, from its creation until it is destroyed. Rust receives it as the typed
 * handle `rexc_android::ActivityId`, not a bare integer.
 */
@Record
data class ActivityId(val value: Int)

/**
 * A member needs an activity and the process has none in front: a process that only runs services (a
 * `Service` in its own `android:process`), or one whose activities are all stopped or not yet started. Rust sees
 * the code `ERR_NO_ACTIVITY`. Thrown by [requireCurrentActivity].
 */
class NoActivityException(owner: String) : JavaScriptThrowable(
  "$owner needs an activity, and this process has none in front (a process with only services, or no activity " +
    "started yet): call it while an activity is resumed, or take an ActivityId and use perActivity state",
) {
  override val code: String get() = "ERR_NO_ACTIVITY"
}

/**
 * The activity in front, for a member that cannot work without one. Throws [NoActivityException], which reaches Rust
 * and JavaScript as `ERR_NO_ACTIVITY`, instead of leaving the member to dereference null.
 */
fun ExpoObject.requireCurrentActivity(): Activity = currentActivity ?: throw NoActivityException(javaClass.simpleName)

/** A call named an activity that has been destroyed. Rust sees `ErrorKind::ActivityGone`. */
class ActivityGoneException(val activity: ActivityId) : JavaScriptThrowable("activity ${activity.value} is gone") {
  override val code: String get() = "ERR_ACTIVITY_GONE"
}

/**
 * State a module keeps for each live activity while it stays one app-wide instance, which Rust and
 * every React host call. Made with [perActivity]:
 *
 * ```
 * @RexcModule
 * class WindowsModule : WindowsSpec() {
 *   private val windows = perActivity { _, activity -> WindowState(activity) }
 *
 *   override fun title(activity: ActivityId): String = windows[activity].title
 * }
 * ```
 *
 * [create] runs on the main thread when an activity is created, and for every activity already
 * alive when the state is made (Rexc tracks them from `Application.onCreate`). [get] throws
 * [ActivityGoneException] once the activity is destroyed, so a call racing `onDestroy` sees either
 * the live state or that error.
 */
class PerActivity<T : Any> internal constructor(
  private val create: (ActivityId, Activity) -> T,
  private val onDestroyed: (ActivityId, T) -> Unit,
) : RexcActivities.Listener {
  private val states = ConcurrentHashMap<Int, T>()

  // Lock-free 1-slot fast cache for single-activity steady-state lookups (0 boxing, 0 CHM probes).
  @Volatile private var cachedId: Int = 0
  @Volatile private var cachedState: T? = null

  operator fun get(activity: ActivityId): T {
    val id = activity.value
    val s = cachedState
    if (s != null && cachedId == id) return s
    return states[id] ?: throw ActivityGoneException(activity)
  }

  /** The state of [activity] itself, with no id in between: `windows[this]` inside the activity. */
  operator fun get(activity: Activity): T =
    getOrNull(activity) ?: error(
      "${activity.javaClass.name} is not a live activity Rexc tracks: it was destroyed, or created before Rexc started " +
        "(call RexcActivities.adopt for it)",
    )

  /** The state of [activity], or null once it is destroyed. */
  fun getOrNull(activity: ActivityId): T? {
    val id = activity.value
    val s = cachedState
    if (s != null && cachedId == id) return s
    return states[id]
  }

  /** The state of [activity] itself, or null when it is not a live activity Rexc tracks. */
  fun getOrNull(activity: Activity): T? {
    val id = RexcActivities.id(activity) ?: return null
    val s = cachedState
    if (s != null && cachedId == id) return s
    return states[id]
  }

  /** The live activities, oldest first. */
  val ids: List<ActivityId> get() = states.keys.sorted().map(::ActivityId)

  override fun created(id: Int, activity: Activity) {
    val state = create(ActivityId(id), activity)
    states[id] = state
    cachedId = id
    cachedState = state
  }

  override fun destroyed(id: Int) {
    if (cachedId == id) {
      cachedState = null
      cachedId = 0
    }
    states.remove(id)?.let { onDestroyed(ActivityId(id), it) }
  }
}

/** Per-activity state for this module; see [PerActivity]. [onDestroyed] runs after the state is dropped. */
@Suppress("UnusedReceiverParameter")
fun <T : Any> Module.perActivity(
  onDestroyed: (ActivityId, T) -> Unit = { _, _ -> },
  create: (ActivityId, Activity) -> T,
): PerActivity<T> = PerActivity(create, onDestroyed).also(RexcActivities::listen)

/**
 * The process's activities as Rexc sees them: lifecycle callbacks registered once, at Application start
 * ([install], which `RexcAndroidContext` calls), ids handed out in creation order (from the start of an
 * activity's `onCreate` on Android 10 and later, from `super.onCreate` before that), the activity in front,
 * and [PerActivity] listeners, each first replayed the activities already alive.
 */
object RexcActivities : Application.ActivityLifecycleCallbacks {
  interface Listener {
    fun created(id: Int, activity: Activity)

    fun destroyed(id: Int)
  }

  private var nextId = 1
  private val live = LinkedHashMap<Int, WeakReference<Activity>>()
  private val listeners = CopyOnWriteArrayList<WeakReference<Listener>>()

  @Volatile
  private var application: Application? = null

  @Volatile
  private var front: WeakReference<Activity>? = null

  // Lock-free 1-slot fast cache for id(activity) in single-activity apps (0 synchronized(live) locks).
  @Volatile
  private var lastActivityRef: WeakReference<Activity>? = null
  @Volatile
  private var lastActivityId: Int = 0

  /** Registers the callbacks, once per process. */
  @Synchronized
  fun install(application: Application) {
    if (this.application != null) return
    this.application = application
    application.registerActivityLifecycleCallbacks(this)
  }

  /**
   * An activity created before [install] (Rexc started from inside an activity): tracked from now on,
   * as if Rexc had seen it created.
   */
  fun adopt(activity: Activity) = track(activity)

  val currentActivity: Activity? get() = front?.get()

  /** The ids of the live activities, oldest first. */
  val ids: List<Int> get() = synchronized(live) { live.keys.toList() }

  fun activity(id: Int): Activity? = synchronized(live) { live[id]?.get() }

  fun id(activity: Activity): Int? {
    val ref = lastActivityRef
    val cached = lastActivityId
    if (cached != 0 && ref != null && ref.get() === activity) return cached
    return synchronized(live) { live.entries.firstOrNull { it.value.get() === activity }?.key }
  }

  /** The [ActivityId] of [activity], as Rust receives it, or null when it is not a live activity Rexc tracks. */
  fun activityId(activity: Activity): ActivityId? = id(activity)?.let(::ActivityId)

  /** Adds [listener] (held weakly: it goes with its module) after replaying the live activities to it. */
  internal fun listen(listener: Listener) {
    synchronized(live) {
      for ((id, activity) in live) activity.get()?.let { listener.created(id, it) }
      listeners.add(WeakReference(listener))
    }
  }

  /**
   * Android 10 and later call this before the activity's own `onCreate`, so the activity has its id for
   * everything `onCreate` does, including what runs ahead of `super.onCreate`.
   */
  override fun onActivityPreCreated(activity: Activity, savedInstanceState: Bundle?) = track(activity)

  /** Before Android 10 the first Rexc hears of an activity is here, from inside `super.onCreate`. */
  override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = track(activity)

  /** Gives [activity] its id and tells the listeners, once: a second call for a tracked activity does nothing. */
  private fun track(activity: Activity) {
    synchronized(live) {
      if (live.values.any { it.get() === activity }) return
      val id = nextId++
      val ref = WeakReference(activity)
      live[id] = ref
      lastActivityRef = ref
      lastActivityId = id
      // The activity in front until another resumes: with none in front (the app's first activity), it is this one
      // from the start of its onCreate, so a member that needs the current activity works there too.
      if (front?.get() == null) front = ref
      each { it.created(id, activity) }
      RexcNatives.nativeActivity(id, true)
    }
  }

  override fun onActivityResumed(activity: Activity) {
    front = WeakReference(activity)
  }

  override fun onActivityDestroyed(activity: Activity) {
    synchronized(live) {
      val id = live.entries.firstOrNull { it.value.get() === activity }?.key ?: return
      live.remove(id)
      if (lastActivityId == id) {
        lastActivityId = 0
        lastActivityRef = null
      }
      if (front?.get() === activity) front = null
      each { it.destroyed(id) }
      RexcNatives.nativeActivity(id, false)
    }
  }

  override fun onActivityStarted(activity: Activity) = Unit

  override fun onActivityPaused(activity: Activity) = Unit

  override fun onActivityStopped(activity: Activity) = Unit

  override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

  private fun each(block: (Listener) -> Unit) {
    listeners.removeAll { it.get() == null }
    for (reference in listeners) {
      val listener = reference.get() ?: continue
      try {
        block(listener)
      } catch (throwable: Throwable) {
        android.util.Log.e("Rexc", "per-activity state of ${listener.javaClass.name} failed", throwable)
      }
    }
  }
}
