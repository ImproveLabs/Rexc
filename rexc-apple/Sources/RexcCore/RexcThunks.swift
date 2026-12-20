import Foundation

// Helpers that the `@RexcModule` thunks call, kept here so the generated code stays small.

@inlinable
public func _rexcDecode<T: RexcDecodable>(_ reader: inout RexcReader) throws(RexcDecodeError) -> T {
  try T(rexcFrom: &reader)
}

/// Completes an async call whose arguments could not be decoded, without starting a task.
public func _rexcFailDecoding(
  _ error: any Error,
  context: UnsafeMutableRawPointer?,
  complete: rexc_complete_fn
) -> UnsafeMutableRawPointer? {
  withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
    var writer = RexcWriter(stackScratch: scratch)
    _rexcEncodeError(error, into: &writer)
    writer.withBorrowedBytes { ptr, len in
      complete(context, Int32(REXC_DECODE_ERROR), ptr, len)
    }
  }
  return nil
}
