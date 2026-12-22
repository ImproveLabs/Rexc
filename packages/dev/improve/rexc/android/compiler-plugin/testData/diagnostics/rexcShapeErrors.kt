// RUN_PIPELINE_TILL: FRONTEND

package io.github.expo.modules.v2.testdata

import io.github.expo.modules.v2.ExpoModule
import io.github.expo.modules.v2.Event
import io.github.expo.modules.v2.ExpoSharedObject
import io.github.expo.modules.v2.JS
import io.github.expo.modules.v2.Module
import io.github.expo.modules.v2.SharedObject
import io.github.expo.modules.v2.SharedRef
import io.github.expo.modules.v2.TypedArray
import io.github.expo.modules.v2.jsi.JavaScriptObject
import io.github.expo.modules.v2.jsi.JavaScriptValue
import io.github.expo.modules.v2.async.Promise
import dev.improve.rexc.Rexc
import dev.improve.rexc.RexcBuffer
import dev.improve.rexc.RexcModule
import dev.improve.rexc.RexcPin
import dev.improve.rexc.RexcSpec

@ExpoSharedObject
class RexcHandle : SharedObject()

class Canvas

@ExpoSharedObject
class CanvasRef(canvas: Canvas) : SharedRef<Canvas>(canvas)

@RexcSpec(name = "RexcChecked")
abstract class RexcChecked : Module() {
    // Accepted: plain values cross to Rust.
    @Rexc
    fun fine(values: List<Int>, name: String?): Map<String, Double> = emptyMap()

    // JavaScript-only types: each points at @JS.
    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>takesValue<!>(value: JavaScriptValue): Int = 0

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>returnsObject<!>(): JavaScriptObject? = null

    // A lambda parameter: Rust passes a closure.
    @Rexc
    fun takesCallback(callback: (Int) -> Unit) = callback(1)

    @Rexc
    fun takesSuspendCallback(callback: suspend (String) -> Boolean) = Unit

    @Rexc
    fun <!JS_UNSUPPORTED_FUNCTION_SHAPE, REXC_MEMBER_WITH_JS_ONLY_TYPE!>returnsCallback<!>(): (Int) -> Unit = {}

    @Rexc
    fun <!JS_UNSUPPORTED_FUNCTION_SHAPE, REXC_MEMBER_WITH_JS_ONLY_TYPE!>callbackOfCallback<!>(callback: ((Int) -> Unit) -> Unit) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>callbackTakingValue<!>(callback: (JavaScriptValue) -> Unit) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>takesTypedArray<!>(bytes: TypedArray) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>nested<!>(values: List<JavaScriptValue>) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>dynamic<!>(value: Any) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>handle<!>(): RexcHandle = RexcHandle()

    @Rexc
    var <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>held<!>: JavaScriptValue? = null

    // Platform objects: a SharedRef on its own, in either direction.
    @Rexc
    fun takesRef(target: SharedRef<Canvas>?, other: SharedRef<Canvas>) = Unit

    @Rexc
    fun returnsRef(): SharedRef<Canvas> = TODO()

    @Rexc
    fun refCallback(callback: (SharedRef<Canvas>?) -> SharedRef<Canvas>) = Unit

    @Rexc
    var refProperty: SharedRef<Canvas>? = null

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>refInList<!>(targets: List<SharedRef<Canvas>>) = Unit

    // An async result: Kotlin lends the handle until Rust has decoded the result.
    @Rexc
    suspend fun refLater(): SharedRef<Canvas> = TODO()

    @Rexc
    suspend fun bufferLater(): RexcBuffer = TODO()

    @Rexc
    suspend fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>buffersLater<!>(): List<RexcBuffer> = TODO()

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>bufferPromise<!>(): Promise<RexcBuffer> = TODO()

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>makesBuffer<!>(make: () -> RexcBuffer): Int = make().size

    @Rexc
    suspend fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>makesBufferLater<!>(make: suspend () -> RexcBuffer): Int = make().size

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>refInSuspendCallback<!>(callback: suspend (SharedRef<Canvas>) -> Unit) = Unit

    @Rexc
    fun <!REXC_MEMBER_WITH_JS_ONLY_TYPE!>refSubclass<!>(target: CanvasRef) = Unit

    // The same members are fine as @JS.
    @JS
    fun jsValue(value: JavaScriptValue): Int = 0

    @JS
    fun jsCallback(callback: (Int) -> Unit) = callback(1)
}

// What Rust calls is declared only in a generated Spec.
@ExpoModule
class PlainExpo : Module() {
    @Rexc
    fun <!REXC_MEMBER_OUTSIDE_SPEC!>misplaced<!>(): Int = 0

    @RexcPin(fingerprint = "0000000000000000", shape = "()I")
    fun <!REXC_MEMBER_OUTSIDE_SPEC!>pinned<!>(): Int = 0
}

// A Rexc module implements its Spec: what it adds is JavaScript-only.
@RexcModule
class RexcImplementation : RexcChecked() {
    @Rexc
    fun <!REXC_MEMBER_OUTSIDE_SPEC!>added<!>(): Int = 0

    @Event
    val <!REXC_MEMBER_OUTSIDE_SPEC!>onExtra<!> = event<Int>()

    @JS
    fun scripted(): Int = 0
}

@RexcModule
<!REXC_MODULE_WITHOUT_SPEC!>class Unspecified<!> : Module()
