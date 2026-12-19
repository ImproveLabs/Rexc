package sun.misc;

// Compile-only stub for android.jar (ART provides sun.misc.Unsafe on the bootclasspath at runtime).
public final class Unsafe {
    public native int getInt(long address);
    public native void putInt(long address, int x);
}
