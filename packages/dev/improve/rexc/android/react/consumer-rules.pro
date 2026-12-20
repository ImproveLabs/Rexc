# Rexc's consumer rules for the expo-modules-v2-react AAR, added to upstream's own (`react/consumer-rules.pro`) by the
# codemod on `react/build.gradle.kts`.
#
# Surgical keep rules: only the exact classes, fields, and methods looked up by name from librexc-core
# (RexcCore.cpp and RexcBuffers.cpp). Everything else in dev.improve.rexc.** is free to be shrunk,
# inlined, and obfuscated by R8.

# Rexc: a @RexcModule is created like an @ExpoModule. Generated trampolines are already kept by
# @CalledFromNative (upstream's consumer-rules.pro), so only the constructor and INSTANCE are needed here.
-keepclassmembers @dev.improve.rexc.RexcModule class * {
  <init>();
  static ** INSTANCE;
}

# RexcCore.cpp: JNI_OnLoad ABI version check
-keep class dev.improve.rexc.RexcAbi {
  static int VERSION;
}

# RexcCore.cpp: host & module binding
-keep class dev.improve.rexc.RexcHost {
  dev.improve.rexc.RexcModuleBinding bind(java.lang.String);
  void unsubscribe(long);
}

-keep class dev.improve.rexc.RexcModuleBinding {
  dev.improve.rexc.RexcMember function(java.lang.String, java.lang.String);
  dev.improve.rexc.RexcMember getter(java.lang.String, java.lang.String);
  dev.improve.rexc.RexcMember setter(java.lang.String, java.lang.String);
  boolean subscribe(java.lang.String, java.lang.String, long);
  io.github.expo.modules.v2.Module instance;
  java.nio.ByteBuffer overflowBuffer(int);
  void overflowArguments(java.lang.String, java.lang.String, java.nio.ByteBuffer);
  java.nio.ByteBuffer overflowResult(java.lang.String);
}

-keep class dev.improve.rexc.RexcMember {
  java.lang.String methodName;
  java.lang.String descriptor;
  java.lang.String shape;
}

# RexcCore.cpp: async calls & error fields
-keep class dev.improve.rexc.RexcCalls {
  public static io.github.expo.modules.v2.async.PromiseHandle handle(long);
  public static void cancel(long);
  public static void forget(long);
  public static byte[] errorFields(java.lang.Throwable);
}

# RexcCore.cpp: Rust closures & exceptions
-keep class dev.improve.rexc.RustFunction {
  <init>(long);
}

-keep class dev.improve.rexc.RexcCallException {
  <init>(java.lang.String, java.lang.String);
}

-keep class dev.improve.rexc.RexcClosureCalls {
  public static java.nio.ByteBuffer buffer(int);
  public static void settle(long, java.nio.ByteBuffer, java.lang.String, java.lang.String);
}

# RexcCore.cpp: RegisterNatives targets
-keep class dev.improve.rexc.RexcNatives {
  native <methods>;
}

-keep class dev.improve.rexc.RexcRefs {
  native <methods>;
}

# RexcCore.cpp: platform objects (SharedRef<T>, shape code `P`)
-keep class dev.improve.rexc.RexcSharedRef {
  <init>(java.lang.Object);
}

-keep class io.github.expo.modules.v2.SharedRef {
  public ** getRef();
}

# RexcBuffers.cpp: RexcBuffer (shape code `X`)
-keep class dev.improve.rexc.RexcBuffer {
  public static dev.improve.rexc.RexcBuffer allocate(int);
  public void close();
  public java.lang.String recordLayout(java.lang.String);
  java.nio.ByteBuffer io;
  boolean closed;
  long rustLayoutKey;
  long address;
  long headerPtr;
  int size;
  native <methods>;
}

# RexcCore.cpp & RexcBuffers.cpp: exception description
-keep class io.github.expo.modules.v2.errors.ThrowableHelper {
  public static java.lang.String[] describe(java.lang.Throwable);
}

# RexcView: ART provides sun.misc.Unsafe at runtime; android.jar omits it at compile time.
-dontwarn sun.misc.Unsafe
