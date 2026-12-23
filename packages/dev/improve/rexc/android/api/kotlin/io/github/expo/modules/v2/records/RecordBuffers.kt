package io.github.expo.modules.v2.records

import io.github.expo.kolibri.binary.BinaryBuffer
import io.github.expo.modules.v2.records.readers.BufferRecordReader
import io.github.expo.modules.v2.records.readers.RecordReader
import io.github.expo.modules.v2.records.writers.BufferRecordWriter
import io.github.expo.modules.v2.records.writers.RecordWriter

/**
 * One thread's record reader and writer over a buffer, kept: a new one for each record would allocate on every record
 * that crosses, and ART removes no such allocation. They point at a buffer only while a record is read or written, so a
 * large buffer made for one call is not kept.
 */
internal class RecordBuffers private constructor(private val thread: Thread) {
  val reader = BufferRecordReader(null)
  val writer = BufferRecordWriter(null)

  companion object {
    private val threads = ThreadLocal<RecordBuffers>()

    /** Those of the thread that asked last: this check is much cheaper than a `ThreadLocal` lookup on ART. */
    @Volatile
    private var last: RecordBuffers? = null

    fun ofThread(): RecordBuffers {
      val thread = Thread.currentThread()
      val cached = last
      if (cached != null && cached.thread === thread) {
        return cached
      }
      val buffers = threads.get() ?: RecordBuffers(thread).also(threads::set)
      last = buffers
      return buffers
    }
  }
}

/**
 * Runs [decode] with this thread's reader over this buffer, which is only valid inside it. A record inside a record, or
 * one that is read while another call is being written, puts the outer buffer back.
 */
internal inline fun <T> BinaryBuffer.readRecord(decode: (RecordReader) -> T): T {
  val reader = RecordBuffers.ofThread().reader
  val outer = reader.current
  reader.current = this
  try {
    return decode(reader)
  } finally {
    reader.current = outer
  }
}

/** As [readRecord], with this thread's writer. */
internal inline fun BinaryBuffer.writeRecord(encode: (RecordWriter) -> Unit) {
  val writer = RecordBuffers.ofThread().writer
  val outer = writer.current
  writer.current = this
  try {
    encode(writer)
  } finally {
    writer.current = outer
  }
}
