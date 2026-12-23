import Foundation
import RexcCore
#if REXC_NODE
import RexcNodeAPI
#endif
import Synchronization

/// Rexc buffers from Swift's side (`tests/buffers.rs`, `benches/buffers.rs`): the frame buffer Swift owns
/// and hands to Rust once, the per-frame exchange through generated views or a snapshot, and the members
/// the call-scoped, lifetime and drift scenarios call. The Apple twin of Android's `BufferModule`.
@RexcModule
public final class RexcBuffers: RexcBuffersSpec, @unchecked Sendable {
  private let state = Mutex(State())

  nonisolated private struct State: @unchecked Sendable {
    var frame: RexcBuffer? = RexcBuffer(count: FrameView.bytes)
    var checked = 0
    var errors = 0
    var firstError = ""
    var lastAddress = 0
    weak var weak: RexcBuffer?
  }

  // The frame and its view, read without the lock on the frame path (set only by freshFrame/forgetFrame,
  // which the scenarios call between frames).
  nonisolated(unsafe) private var view: FrameView? { didSet { snap = view?.snapshot() } }
  // The frame's snapshot, made once per frame buffer (made per call, it would allocate per call).
  nonisolated(unsafe) private var snap: FrameView.Snapshot?

  public init() {
    let frame = state.withLock { $0.frame }!
    view = try! FrameView(frame)
    snap = view?.snapshot()
  }

  /// The frame buffer: handed to Rust once (Rust takes a reference to it).
  public func frame() throws -> RexcBuffer {
    guard let frame = state.withLock({ $0.frame }) else {
      throw RexcBufferError(code: RexcBuffer.errClosed, message: "the frame buffer was forgotten")
    }
    return frame
  }

  /// One frame from Swift's side: checks the commands Rust wrote for `tick - 1`, then writes the input for
  /// `tick`, through generated views.
  public func exchange(tick: Int32) {
    guard let view else { return }
    if tick > 1 && view.seq == UInt32(tick - 1) { check(view, tick - 1) }
    FrameInput.write(view, Int(tick))
    view.seq = UInt32(tick)
  }

  public func resetChecks() { state.withLock { $0.checked = 0; $0.errors = 0; $0.firstError = "" } }
  public func checked() -> Int { state.withLock { $0.checked } }
  public func errors() -> Int { state.withLock { $0.errors } }
  public func firstError() -> String { state.withLock { $0.firstError } }

  private func check(_ view: FrameView, _ tick: Int32) {
    if let problem = FrameInput.problem(view, Int(tick)) {
      state.withLock {
        if $0.errors == 0 { $0.firstError = "frame \(tick): \(problem)" }
        $0.errors += 1
      }
    } else {
      state.withLock { $0.checked += 1 }
    }
  }

  /// The Swift-driven loop: `frames` frames, each Swift writing the input (views, or a snapshot), one plain C
  /// call into Rust (`step(context)`), then Swift checking Rust's outputs. Returns the errors.
  public func swiftDriven(frames: Int, start: Int, step: UInt64, context: UInt64, snapshot: Bool) -> Int {
    guard let view else { return -1 }
    let step = unsafeBitCast(UInt(step), to: (@convention(c) (UnsafeMutableRawPointer?) -> Void).self)
    let context = UnsafeMutableRawPointer(bitPattern: UInt(context))
    var errors = 0
    if snapshot {
      guard let snap else { return -1 }
      try! snap.load()
      for tick in start..<start + frames {
        FrameInput.write(snap, tick)
        try! snap.commit()
        view.seq = UInt32(tick)
        step(context)
        try! snap.load()
        if FrameInput.problem(snap, tick) != nil { errors += 1 }
      }
    } else {
      for tick in start..<start + frames {
        FrameInput.write(view, tick)
        view.seq = UInt32(tick)
        step(context)
        if FrameInput.problem(view, tick) != nil { errors += 1 }
      }
    }
    return errors
  }

  /// The no-call mode: Swift publishes each frame with a Release store of `seq` and waits for Rust's `ack`.
  public func noCall(buffer: RexcBuffer, frames: Int, start: Int) throws -> Int {
    let view = try FrameView(buffer)
    var errors = 0
    for tick in start..<start + frames {
      FrameInput.write(view, tick)
      view.setSeqRelease(UInt32(tick))
      while view.ackAcquire() != UInt32(tick) {}
      if FrameInput.problem(view, tick) != nil { errors += 1 }
    }
    return errors
  }

  // MARK: Call-scoped

  /// Writes `value` at `offset` and returns the same buffer; records the address Swift sees.
  public func touch(buffer: RexcBuffer, offset: Int, value: UInt8) throws -> RexcBuffer {
    state.withLock { $0.lastAddress = Int(bitPattern: buffer.baseAddress) }
    buffer.baseAddress.storeBytes(of: value, toByteOffset: offset, as: UInt8.self)
    return buffer
  }

  /// The sum of the bytes at every `stride`th offset: proves Swift reads what Rust wrote.
  public func sum(buffer: RexcBuffer, stride: Int) throws -> Int {
    var sum = 0
    var offset = 0
    while offset < buffer.count {
      sum += Int(buffer.baseAddress.load(fromByteOffset: offset, as: UInt8.self))
      offset += stride
    }
    return sum
  }

  public func lastAddress() -> Int { state.withLock { $0.lastAddress } }
  /// Takes a buffer and hands it straight back.
  public func echo(buffer: RexcBuffer) throws -> RexcBuffer { buffer }
  /// The copying path beside `echo`: Data in, the same Data out (one copy each way).
  public func echoBytes(data: Data) -> Data { data }
  /// Optional Data both ways, nil for None.
  public func maybeBytes(data: Data?) -> Data? { data }
  public func maybeBytesLater(data: Data?) async -> Data? { data }
  public var attachment: Data?
  /// Takes a buffer and does nothing: the cost of handing one over.
  public func take(buffer: RexcBuffer) throws {}
  /// The floor beside `take`: a call with one Int.
  public func nop(value: Int32) {}

  /// An async member taking a buffer: the async path, which refuses a closed buffer too.
  public func sumLater(buffer: RexcBuffer) async throws -> Int {
    await Task.yield()
    var sum = 0
    for i in 0..<Swift.min(buffer.count, 64) { sum += Int(buffer.baseAddress.load(fromByteOffset: i, as: UInt8.self)) }
    return sum
  }

  /// The copying frame: Rust's commands arrive as bytes, the input goes back as bytes.
  public func exchangeBytes(commands: Data, tick: Int32) -> Data {
    guard let view else { return commands }
    commands.withUnsafeBytes { bytes in
      let count = Swift.min(64, Swift.max(0, bytes.count - 576))
      if count > 0 { (view.base + 576).copyMemory(from: bytes.baseAddress! + 576, byteCount: count) }
    }
    FrameInput.write(view, Int(tick))
    return Data(bytes: view.base, count: FrameView.bytes)
  }

  // MARK: Lifetime

  /// Retires the frame buffer (Rust may still hold it).
  public func closeFrame() { state.withLock { $0.frame?.close() } }

  /// A new frame buffer, replacing the old one.
  public func freshFrame() -> RexcBuffer {
    let buffer = RexcBuffer(count: FrameView.bytes)
    view = try! FrameView(buffer)
    state.withLock { $0.frame = buffer; $0.weak = buffer }
    return buffer
  }

  /// `freshFrame` as an async member's result, after a suspension: Rust adopts the reference it carries when the call
  /// completes, so Rust holds it as it holds a synchronous result.
  public func frameLater() async -> RexcBuffer {
    await Task.yield()
    return freshFrame()
  }

  /// A closed buffer as an async result: it arrives closed, as from a synchronous member.
  public func closedLater() async -> RexcBuffer {
    await Task.yield()
    let buffer = RexcBuffer(count: 8)
    buffer.close()
    return buffer
  }

  /// Swift lets go of every reference to the frame buffer.
  public func forgetFrame() {
    view = nil
    state.withLock { $0.frame = nil }
  }

  /// Whether the last frame buffer's Swift object is gone (ARC: at once, when its last reference goes).
  public func frameReleased() -> Bool { state.withLock { $0.weak == nil } }

  /// Blocks alive in the process (RexcCoreC's count).
  public func liveBlocks() -> Int { Int(rexc_buffer_live_blocks()) }

  /// Whether Swift can make a view of `buffer` after closing it, or the error code it gets.
  public func viewStatus(buffer: RexcBuffer) throws -> String {
    buffer.close()
    do { _ = try FrameView(buffer); return "ok" } catch { return (error as? RexcBufferError)?.code ?? "\(error)" }
  }

  // MARK: Drift

  /// A view from a stale generated layout: "ok", or the error it raised.
  public func staleView(buffer: RexcBuffer) throws -> String {
    do { _ = try WristV0View(buffer); return "ok" } catch { return Self.describe(error) }
  }

  /// A view from the current generated layout.
  public func wristView(buffer: RexcBuffer) throws -> String {
    do { _ = try WristView(buffer); return "ok" } catch { return Self.describe(error) }
  }

  private static func describe(_ error: any Error) -> String {
    if let error = error as? RexcBufferError { return "\(error.code): \(error.message)" }
    return "\(error)"
  }

  // MARK: Snapshot phase checks

  /// Every phase error of a snapshot, as `key=value` lines; `step` and `context` run Rust's half of a frame.
  public func phaseChecks(step: UInt64, context: UInt64) -> String {
    let step = unsafeBitCast(UInt(step), to: (@convention(c) (UnsafeMutableRawPointer?) -> Void).self)
    let context = UnsafeMutableRawPointer(bitPattern: UInt(context))
    guard let view else { return "no frame" }
    var out = ""
    func code(_ body: () throws -> Void) -> String {
      do { try body(); return "ok" } catch { return Self.describe(error) }
    }
    func line(_ key: String, _ value: String) { out += "\(key)=\(value)\n" }
    let snap = view.snapshot(check: true)
    line("commit_without_load", code { try snap.commit() })
    _ = code { try snap.load() }
    snap.wrist.limit = 4.5
    snap.gesture.input = 77
    line("commit", code { try snap.commit() })
    line("view_after_commit", "\(view.wrist.limit),\(view.gesture.input)")
    _ = code { try snap.load() }
    view.seq = 1
    step(context)
    line("rust_wrote_during", code { try snap.commit() })
    let a = view.snapshot(check: true)
    let b = view.snapshot(check: true)
    _ = code { try a.load(); try b.load() }
    b.wrist.limit = 1
    _ = code { try b.commit() }
    a.wrist.limit = 2
    line("lost_update", code { try a.commit() })
    let c = view.snapshot(check: true)
    _ = code { try c.load() }
    c.wrist.result.tx = 9
    line("swift_wrote_out", code { try c.commit() })
    let d = view.snapshot(check: false)
    _ = code { try d.load() }
    view.seq = 2
    step(context)
    d.wrist.limit = 3
    d.wrist.result.tx = -1
    line("unchecked", code { try d.commit() })
    line("unchecked_values", "\(view.wrist.limit),\(view.wrist.result.tx != -1)")
    let e = view.snapshot(check: true)
    _ = code { try e.load() }
    let closing = view.buffer
    closing.close()
    line("closed_commit", code { try e.commit() })
    line("closed_load", code { try e.load() })
    return out
  }

  // MARK: Benchmark (Swift's side)

  /// Swift-side costs over `n` operations each, as `key=value` lines of ns per operation.
  public func benchSwift(n: Int) -> String {
    let view = FrameView.allocate()
    let snap = view.snapshot(check: false)
    try! snap.load()
    let bare = UnsafeMutableRawPointer.allocate(byteCount: FrameView.bytes, alignment: 64)
    bare.initializeMemory(as: UInt8.self, repeating: 0, count: FrameView.bytes)
    defer { bare.deallocate() }
    var array = [Float](repeating: 0, count: 160)
    var out = ""
    func time(_ key: String, _ body: () -> Void) {
      body() // warm
      let start = DispatchTime.now().uptimeNanoseconds
      body()
      let ns = Double(DispatchTime.now().uptimeNanoseconds - start) / Double(n)
      out += "\(key)=\(String(format: "%.2f", ns))\n"
    }
    let limit = view.wrist
    var sink: Float = 0
    time("swift_view_field_set_get_ns") {
      for i in 0..<n { limit.limit = Float(i); sink += limit.limit }
    }
    time("swift_bare_pointer_set_get_ns") {
      for i in 0..<n {
        bare.storeBytes(of: Float(i), toByteOffset: 132, as: Float.self)
        sink += bare.load(fromByteOffset: 132, as: Float.self)
      }
    }
    time("swift_array_set_get_ns") {
      array.withUnsafeMutableBufferPointer { a in
        for i in 0..<n { a[33] = Float(i); sink += a[33] }
      }
    }
    let frames = Swift.max(n / 100, 1)
    func perFrame(_ key: String, _ body: () -> Void) {
      body()
      let start = DispatchTime.now().uptimeNanoseconds
      for _ in 0..<frames { body() }
      out += "\(key)=\(String(format: "%.2f", Double(DispatchTime.now().uptimeNanoseconds - start) / Double(frames)))\n"
    }
    perFrame("frame_196_reads_views_ns") { for _ in 0..<7 { sink += FrameInput.wristFloats(view.wrist) } }
    perFrame("frame_196_reads_snapshot_ns") { try! snap.load(); for _ in 0..<7 { sink += FrameInput.wristFloats(snap.wrist) } }
    perFrame("record_28_reads_views_ns") { sink += FrameInput.wristFloats(view.wrist) }
    perFrame("record_28_reads_snapshot_ns") { try! snap.load(); sink += FrameInput.wristFloats(snap.wrist) }
    out += "sink=\(sink.isNaN ? 0 : 1)\n"
    return out
  }
}

/// Swift's half of a frame: the input it writes for a tick, and the check of what Rust computed (the same
/// numbers as Android's `FrameInput`).
nonisolated enum FrameInput {
  static func write(_ view: FrameView, _ tick: Int) {
    let wrist = view.wrist
    let t = Float(tick)
    wrist.op = Int32(tick % 3)
    wrist.time = UInt64(tick) * 16_666_667
    wrist.window.tx = t * 0.5; wrist.window.ty = 1.25; wrist.window.tz = -t
    wrist.point.x = 0.25; wrist.point.y = t * 0.125; wrist.point.z = 2
    wrist.aim.qx = 0.1; wrist.aim.qy = 0.2; wrist.aim.qz = t * 0.01; wrist.aim.qw = 0.97
    wrist.hand.tx = t; wrist.hand.ty = 2; wrist.hand.tz = 0.5
    wrist.head.x = 1; wrist.head.y = t * 0.5; wrist.head.z = -0.5
    wrist.limit = 1.5 + Float(tick % 5)
    view.gesture.op = Int32(tick % 4)
    view.gesture.input = Int32(tick)
    view.gesture.time = UInt64(tick)
  }

  static func write(_ view: FrameView.Snapshot, _ tick: Int) {
    let wrist = view.wrist
    let t = Float(tick)
    wrist.op = Int32(tick % 3)
    wrist.time = UInt64(tick) * 16_666_667
    wrist.window.tx = t * 0.5; wrist.window.ty = 1.25; wrist.window.tz = -t
    wrist.point.x = 0.25; wrist.point.y = t * 0.125; wrist.point.z = 2
    wrist.aim.qx = 0.1; wrist.aim.qy = 0.2; wrist.aim.qz = t * 0.01; wrist.aim.qw = 0.97
    wrist.hand.tx = t; wrist.hand.ty = 2; wrist.hand.tz = 0.5
    wrist.head.x = 1; wrist.head.y = t * 0.5; wrist.head.z = -0.5
    wrist.limit = 1.5 + Float(tick % 5)
    view.gesture.op = Int32(tick % 4)
    view.gesture.input = Int32(tick)
    view.gesture.time = UInt64(tick)
  }

  /// nil when Rust's outputs for `tick` are what Rust's computation gives; else what differs.
  static func problem(_ view: FrameView, _ tick: Int) -> String? {
    check(tick, step: view.wrist.step, result: (view.wrist.result.tx, view.wrist.result.ty, view.wrist.result.tz, view.wrist.result.qz, view.wrist.result.qw),
          radius: view.wrist.radius, gesture: view.gesture.result,
          first: (view.commands(at: 0).kind, view.commands(at: 0).window, view.commands(at: 0).x, view.commands(at: 0).scale, view.commands(at: 0).frame),
          second: (view.commands(at: 1).kind, view.commands(at: 1).window, view.commands(at: 1).x, view.commands(at: 1).z, view.commands(at: 1).frame))
  }

  static func problem(_ view: FrameView.Snapshot, _ tick: Int) -> String? {
    check(tick, step: view.wrist.step, result: (view.wrist.result.tx, view.wrist.result.ty, view.wrist.result.tz, view.wrist.result.qz, view.wrist.result.qw),
          radius: view.wrist.radius, gesture: view.gesture.result,
          first: (view.commands(at: 0).kind, view.commands(at: 0).window, view.commands(at: 0).x, view.commands(at: 0).scale, view.commands(at: 0).frame),
          second: (view.commands(at: 1).kind, view.commands(at: 1).window, view.commands(at: 1).x, view.commands(at: 1).z, view.commands(at: 1).frame))
  }

  // swiftlint:disable:next function_parameter_count
  private static func check(
    _ tick: Int, step: Int32, result: (Float, Float, Float, Float, Float), radius: Float, gesture: Int32,
    first: (Int32, Int32, Float, Float, UInt32), second: (Int32, Int32, Float, Float, UInt32)
  ) -> String? {
    let t = Float(tick)
    let op = Int32(tick % 3)
    let time = UInt64(tick) * 16_666_667
    let limit = 1.5 + Float(tick % 5)
    if step != op + Int32(time % 7) { return "step \(step)" }
    let x = t * 0.5 + 0.25 * limit
    let y = 1.25 + t * 0.125 * limit
    let z = -t + 2 * limit
    if result.0 != x || result.1 != y || result.2 != z { return "result \(result.0),\(result.1),\(result.2)" }
    if result.3 != t * 0.01 || result.4 != 0.97 { return "rotation" }
    let dx = t - 1
    let dy = 2 - t * 0.5
    let dz: Float = 0.5 + 0.5
    let expected = (dx * dx + dy * dy + dz * dz).squareRoot()
    if radius != expected { return "radius \(radius) != \(expected)" }
    if gesture != Int32(tick * 2 + tick % 4) { return "gesture \(gesture)" }
    if first.0 != 1 || first.1 != op || first.2 != x || first.3 != expected || first.4 != UInt32(tick) { return "command 0" }
    if second.0 != 2 || second.1 != Int32(tick) || second.2 != limit || second.3 != Float(time) || second.4 != UInt32(tick) { return "command 1" }
    return nil
  }

  static func wristFloats(_ w: WristView) -> Float {
    let a = w.window.tx + w.window.ty + w.window.tz + w.window.qx + w.window.qy + w.window.qz + w.window.qw
    let b = w.point.x + w.point.y + w.point.z + w.aim.tx + w.aim.ty + w.aim.tz + w.aim.qx + w.aim.qy + w.aim.qz + w.aim.qw
    let c = w.hand.tx + w.hand.ty + w.hand.tz + w.hand.qx + w.hand.qy + w.hand.qz + w.hand.qw
    return a + b + c + w.head.x + w.head.y + w.head.z + w.limit
  }

  static func wristFloats(_ w: WristView.Snapshot) -> Float {
    let a = w.window.tx + w.window.ty + w.window.tz + w.window.qx + w.window.qy + w.window.qz + w.window.qw
    let b = w.point.x + w.point.y + w.point.z + w.aim.tx + w.aim.ty + w.aim.tz + w.aim.qx + w.aim.qy + w.aim.qz + w.aim.qw
    let c = w.hand.tx + w.hand.ty + w.hand.tz + w.hand.qx + w.hand.qy + w.hand.qz + w.hand.qw
    return a + b + c + w.head.x + w.head.y + w.head.z + w.limit
  }
}
