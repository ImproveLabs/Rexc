// Compile-time stand-ins for Android's dalvik.annotation.optimization annotations on the desktop JVM (:api).
// Android (:react, compileSdk 36) uses the real classes from android.jar.
package dalvik.annotation.optimization

@Retention(AnnotationRetention.BINARY)
@Target(AnnotationTarget.FUNCTION)
annotation class FastNative

@Retention(AnnotationRetention.BINARY)
@Target(AnnotationTarget.FUNCTION)
annotation class CriticalNative
