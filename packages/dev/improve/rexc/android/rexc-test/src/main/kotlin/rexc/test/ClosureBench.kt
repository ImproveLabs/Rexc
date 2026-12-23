package rexc.test

import dev.improve.rexc.RexcHost

/**
 * Kotlin calling a Rust closure through the generated closure `fun interface`s a module holds: `onInt`'s and
 * `onPrimitive`'s `(Int) -> Int` (two handlers of one type), `onAction`'s `() -> Unit` and `onReady`'s
 * `() -> Boolean`, the slot path with nothing boxed; a record in with a Boolean out, `onKey`'s `(KeyEvent) -> Boolean`,
 * and a record out as well, `onRekey`'s `(KeyEvent) -> KeyEvent`, the buffer path; next to the floor, a static native method `(I)I` into the same Rust library. Arguments start at
 * 4096, outside the JVM's cache of small `Integer`s, so a boxing path allocates on every call.
 */
object ClosureBench {
  class Handlers(
    val key: RexcCallback_KeyEvent_To_Boolean_dc5676acc4f90900,
    val int: RexcCallback_Int_To_Int_8480b96b47989035,
    val primitive: RexcCallback_Int_To_Int_8480b96b47989035,
    val action: RexcCallback_Unit_To_Unit_95b193c000f0c6df,
    val ready: RexcCallback_Unit_To_Boolean_42fe5526356638d7,
    val installedInt: RexcCallback_Int_To_Int_8480b96b47989035,
    val module: RexcTestModule,
    val rekey: RexcCallback_KeyEvent_To_KeyEvent_e275591670734b31,
  )

  fun install(host: RexcHost): Handlers {
    RustKit.installBenchClosures(host)
    val module = host.instance("RexcTest") as RexcTestModule
    return Handlers(
      checkNotNull(module.keyHandler),
      checkNotNull(module.intHandler),
      checkNotNull(module.primitiveHandler),
      checkNotNull(module.actionHandler),
      checkNotNull(module.readyHandler),
      module.installedInt,
      module,
      checkNotNull(module.rekeyHandler),
    )
  }

  /**
   * Runs [iterations] calls of kind 0 (`onInt`), 1 (`onKey`), 2 (raw native floor), 3 (`onPrimitive`), 4
   * (`onAction`), 5 (`onReady`), 6 (`installedInt` cached), 7 (`module.installedInt` via property getter) or 8
   * (`onRekey`).
   */
  fun loop(handlers: Handlers, kind: Int, iterations: Int): Long {
    var sink = 0L
    val event = KeyEvent(1, "k")
    when (kind) {
      0 -> for (i in 0 until iterations) sink += handlers.int(4096 + i)
      1 -> for (i in 0 until iterations) if (handlers.key(event)) sink++
      3 -> for (i in 0 until iterations) sink += handlers.primitive(4096 + i)
      4 -> for (i in 0 until iterations) handlers.action()
      5 -> for (i in 0 until iterations) if (handlers.ready()) sink++
      6 -> for (i in 0 until iterations) sink += handlers.installedInt(4096 + i)
      7 -> for (i in 0 until iterations) sink += handlers.module.installedInt(4096 + i)
      8 -> for (i in 0 until iterations) sink += handlers.rekey(event).code
      else -> for (i in 0 until iterations) sink += RustKit.rawEcho(4096 + i)
    }
    return sink
  }

  fun run(handlers: Handlers, iterations: Int): String {
    val names = listOf(
      "int (Int)->Int", "key (KeyEvent)->Boolean", "floor static native (I)I", "primitive (Int)->Int",
      "primitive ()->Unit", "primitive ()->Boolean", "installed cached (Int)->Int", "installed getter (Int)->Int",
      "rekey (KeyEvent)->KeyEvent",
    )
    return names.indices.joinToString(" ") { kind ->
      loop(handlers, kind, iterations / 10) // warm up
      val start = System.nanoTime()
      loop(handlers, kind, iterations)
      val ns = (System.nanoTime() - start).toDouble() / iterations
      "${names[kind]}=${"%.1f".format(ns)}ns"
    }
  }
}
