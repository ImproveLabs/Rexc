package dev.improve.rexc.testing

/**
 * Opens an internal or public declaration to tests in TypeScript (REXC.md, "Tests in TypeScript"). It is not in the compiled
 * class, and what it opens is reached from the test compilation only.
 *
 * - On a function or a property, of a file or of an `object`: the test calls it.
 * - On an `object`: all that it declares and that isn't private.
 * - On another class: its objects stay in Kotlin, and the test holds a handle. All that it declares and that isn't private is
 *   opened, with its primary constructor; if members or a constructor have the mark too, those alone are.
 *
 * With `robolectric` on one declaration, all of its file is called on the main thread of Robolectric, which starts slower.
 */
@Target(AnnotationTarget.CLASS, AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY, AnnotationTarget.CONSTRUCTOR)
@Retention(AnnotationRetention.SOURCE)
public annotation class RexcTest(val robolectric: Boolean = false)
