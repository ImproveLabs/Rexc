package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.modules.v2.ExpoContext
import io.github.expo.modules.v2.Module

/**
 * The Rexc registry: it creates and owns every module instance, before any JavaScript runtime exists
 * and whether or not one ever does.
 *
 * It reuses Expo's registry as is. The instances live in [context]'s `ModuleRegistry`, which is what
 * a JavaScript runtime serves: attach one with `context = host.context` (its `ownsContext` is then
 * false), and it is handed these instances instead of creating its own. Closing that runtime and
 * attaching a new one, which is what a reload does, re-binds the same instances; only [close]
 * destroys them.
 *
 * The module list comes from Expo's own discovery - `discoveredExpoModules()`, expanded by the
 * compiler plugin from the hint classes on the compile classpath - so nothing is registered by hand.
 */
@CalledFromNative(by = "rexc/RexcCore.cpp")
class RexcHost private constructor(
  /** The app the modules belong to. A JavaScript runtime attaches to this same context. */
  val context: ExpoContext,
) : AutoCloseable {
  private val bindings = LinkedHashMap<String, RexcModuleBinding>()

  /** Delivers emits to Rust subscribers; one per host, a member of every event's observer set. */
  internal val events = RexcEvents(this)

  /** The native host the C ABI's `module_bind` takes. */
  val nativePointer: Long

  init {
    nativePointer = RexcNatives.nativeCreateHost(this)
  }

  /**
   * Creates one discovered module the way Expo SDK 59 does - an `object` module's `INSTANCE`, otherwise
   * the no-argument constructor - and registers it with Expo's `register(module)`, which binds it to
   * [context] and names it from its generated definition.
   */
  private fun create(type: Class<out Module>) {
    val instance = runCatching { type.getDeclaredField("INSTANCE").apply { isAccessible = true }.get(null) as Module }
      .getOrElse { type.getDeclaredConstructor().apply { isAccessible = true }.newInstance() }
    val name = context.moduleRegistry.register(instance)
    bindings[name] = RexcModuleBinding(this, name, instance)
  }

  /** The names of every module, in registration order. */
  val moduleNames: List<String>
    get() = synchronized(bindings) { bindings.keys.toList() }

  /** The instance registered as [name]: the one JavaScript and Rust both call. */
  fun instance(name: String): Module? = synchronized(bindings) { bindings[name]?.instance }

  /** The instance of [type], for a React host that serves the same module instead of creating one. */
  fun instance(type: Class<*>): Module? = synchronized(bindings) { bindings.values.firstOrNull { it.instance.javaClass == type }?.instance }

  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun unsubscribe(subscription: Long) = events.unsubscribe(subscription)

  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun bind(name: String): RexcModuleBinding? = synchronized(bindings) { bindings[name] }

  /** Whatever a module's hook throws on the way, the native host lets go of this one: its global reference roots it. */
  override fun close() {
    try {
      try {
        events.close()
      } finally {
        context.close()
      }
    } finally {
      RexcNatives.nativeDestroyHost(nativePointer)
    }
  }

  companion object {
    /**
     * Loads `librexc-core` (and nothing with JavaScript in it), then creates every module in [modules]. Records
     * and unions register themselves when first used, as everywhere on v0.3.2.
     *
     * Pass `discoveredExpoModules()`: it is expanded at compile time from what the compiler plugin found, so a new module class needs no list edited anywhere.
     */
    fun start(
      modules: List<Class<out Module>>,
      context: () -> ExpoContext = ::ExpoContext,
    ): RexcHost {
      // Before any Expo class: ModuleRegistry's initializer would otherwise load the JSI bridge.
      RexcNatives.ensureLoaded()
      val host = RexcHost(context())
      try {
        modules.forEach(host::create)
      } catch (failure: Throwable) {
        // Nobody else has this host: close it, with the modules already made.
        runCatching(host::close).exceptionOrNull()?.let(failure::addSuppressed)
        throw failure
      }
      return host
    }

    /** The address of the `rexc_api` table to hand a Rust library. */
    val apiPointer: Long
      get() = RexcNatives.nativeApi()

    /** Loads Expo's JSI bridge on top of `librexc-core`, for a process that will attach JavaScript. */
    fun loadJavaScriptBridge() {
      RexcNatives.ensureLoaded()
      RexcNatives.loadJavaScriptBridge()
    }

    /** Whether a library whose file name contains [name] is mapped into this process. */
    fun isLibraryLoaded(name: String): Boolean = RexcNatives.nativeIsLoaded(name)
  }
}
