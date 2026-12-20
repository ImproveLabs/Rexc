package sun.misc;

/**
 * Compile-only stub for Android's {@code android.jar}, which omits {@code sun.misc.Unsafe} even though
 * ART provides these 2-arg intrinsic methods at runtime. Never packaged into the AAR or downstream apps.
 */
public final class Unsafe {
  public int getInt(Object o, long offset) { throw new AssertionError(); }
  public void putInt(Object o, long offset, int x) { throw new AssertionError(); }
  public float getFloat(Object o, long offset) { throw new AssertionError(); }
  public void putFloat(Object o, long offset, float x) { throw new AssertionError(); }
  public long getLong(Object o, long offset) { throw new AssertionError(); }
  public void putLong(Object o, long offset, long x) { throw new AssertionError(); }
  public double getDouble(Object o, long offset) { throw new AssertionError(); }
  public void putDouble(Object o, long offset, double x) { throw new AssertionError(); }
  public short getShort(Object o, long offset) { throw new AssertionError(); }
  public void putShort(Object o, long offset, short x) { throw new AssertionError(); }
  public byte getByte(Object o, long offset) { throw new AssertionError(); }
  public void putByte(Object o, long offset, byte x) { throw new AssertionError(); }
  public int getIntVolatile(Object o, long offset) { throw new AssertionError(); }
  public void putOrderedInt(Object o, long offset, int x) { throw new AssertionError(); }
  public long getLongVolatile(Object o, long offset) { throw new AssertionError(); }
  public void putOrderedLong(Object o, long offset, long x) { throw new AssertionError(); }
}
