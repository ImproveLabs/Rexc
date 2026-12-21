//! Views over a Rust-only region: accessors, nesting, arrays, drift, closing, bulk bytes and two
//! threads handing a frame over through a `sync` field. Runs under Miri (`cargo +nightly miri test`).

use std::sync::Arc;
use std::thread;

use rexc_buffer::{
    codegen, layout, Bool32, Error, HeapRegion, Kind, RegionExt, ERR_CLOSED, ERR_LAYOUT_DRIFT, ERR_RANGE,
    ERR_TOO_SMALL,
};

layout! {
    /// A pose: position, then rotation.
    pub struct Pose(PoseView) = 28 {
        tx: f32 = 0, ty: f32 = 4, tz: f32 = 8,
        qx: f32 = 12, qy: f32 = 16, qz: f32 = 20, qw: f32 = 24,
    }

    /// A packet shaped like a hand-tracking wrist packet.
    pub struct Wrist(WristView) = 128 {
        op: i32 = 0,
        time: u64 = 8,
        window: Pose = 16,
        limit: f32 = 44,
        step: i32 = 48 out,
        seq: u32 = 52 sync,
        flags: [u8; 4] = 56,
        hands: [Pose; 2] = 60,
        live: bool = 116,
        wide: f64 = 120,
    }
}

layout! {
    /// `Wrist` as a stale Kotlin build would have it: `time` became an i64.
    pub struct WristStale(WristStaleView) = 128 {
        op: i32 = 0,
        time: i64 = 8,
    }
}

mod renamed {
    rexc_buffer::layout! {
        /// Same name, one field fewer: what a Kotlin file generated before `wide` was added records.
        pub struct Wrist(WristView) = 128 {
            op: i32 = 0,
            time: u64 = 8,
        }
    }
}

#[test]
fn descriptor_and_canonical_text() {
    assert_eq!(Wrist::DESC.size, 128);
    assert_eq!(Wrist::DESC.align, 8);
    assert_eq!(Pose::DESC.align, 4);
    assert_eq!(Wrist::DESC.fields[2].kind, Kind::Layout(Pose::DESC));
    assert!(Wrist::DESC.fields[4].out);
    assert!(Wrist::DESC.fields[5].sync);
    assert_eq!(
        Wrist::DESC.canonical(),
        "Wrist(128/8){op:i32@0,time:u64@8,window:Pose@16,limit:f32@44,step:i32@48,seq:u32@52,flags:[u8;4]@56,\
         hands:[Pose;2]@60,live:bool@116,wide:f64@120}+Pose(28/4){tx:f32@0,ty:f32@4,tz:f32@8,qx:f32@12,qy:f32@16,qz:f32@20,qw:f32@24}"
    );
}

#[test]
fn fields_read_back_and_land_at_their_offsets() {
    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    let wrist = region.view::<Wrist>().unwrap();
    wrist.op().set(-7);
    wrist.time().set(0x0102_0304_0506_0708);
    wrist.window().qw().set(1.5);
    wrist.flags().at(3).unwrap().set(9);
    wrist.hands().at(1).unwrap().tz().set(-2.25);
    wrist.live().set(true);
    wrist.wide().set(std::f64::consts::PI);
    assert!(wrist.flags().at(4).is_none());

    assert_eq!(wrist.op().get(), -7);
    assert_eq!(wrist.time().get(), 0x0102_0304_0506_0708);
    assert_eq!(wrist.window().qw().get(), 1.5);
    assert!(wrist.live().get());

    let mut bytes = [0u8; 128];
    region.bytes().read(0, &mut bytes).unwrap();
    assert_eq!(&bytes[0..4], &(-7i32).to_le_bytes());
    assert_eq!(&bytes[8..16], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(&bytes[40..44], &1.5f32.to_le_bytes());
    assert_eq!(bytes[59], 9);
    assert_eq!(&bytes[60 + 28 + 8..60 + 28 + 12], &(-2.25f32).to_le_bytes());
    assert_eq!(bytes[116], 1);
    assert_eq!(&bytes[120..128], &std::f64::consts::PI.to_le_bytes());
}

#[test]
fn a_second_view_shares_the_memory_and_the_record() {
    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    let a = region.view::<Wrist>().unwrap();
    let b = region.clone();
    let b = b.view::<Wrist>().unwrap();
    a.limit().set(0.5);
    assert_eq!(b.limit().get(), 0.5);
}

#[test]
fn drift_names_the_field() {
    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    region.view::<WristStale>().unwrap();
    let Err(error) = region.view::<Wrist>() else { panic!("bound a drifted layout") };
    assert_eq!(error.code, ERR_LAYOUT_DRIFT);
    assert!(error.message.contains("the buffer holds a layout WristStale"), "{error}");

    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    region.view::<renamed::Wrist>().unwrap();
    let error = region.view::<Wrist>().err().unwrap();
    assert_eq!(error.code, ERR_LAYOUT_DRIFT);
    assert!(error.message.contains("layout Wrist: field 'window' is missing on another Rust view"), "{error}");
    assert!(error.message.ends_with("regenerate the views"), "{error}");
}

#[test]
fn drift_messages_cover_kind_offset_extra_and_size() {
    let ours = "Wrist(16/8){op:i32@0,time:u64@8}";
    assert_eq!(
        rexc_buffer::describe_drift(ours, "Wrist(16/8){op:i32@0,time:i64@8}", "the Kotlin side"),
        "layout Wrist: field 'time' is u64 at 8 in Rust but i64 at 8 on the Kotlin side"
    );
    assert_eq!(
        rexc_buffer::describe_drift(ours, "Wrist(16/8){op:i32@0,time:u64@8,more:u8@12}", "the Swift side"),
        "layout Wrist: field 'more' (u8 at 12) exists only on the Swift side"
    );
    assert_eq!(
        rexc_buffer::describe_drift(ours, "Wrist(24/8){op:i32@0,time:u64@8}", "the Kotlin side"),
        "layout Wrist: it is 16 bytes in Rust but 24 on the Kotlin side"
    );
    assert_eq!(
        rexc_buffer::describe_drift(
            "A(28/4){p:Pose@0}+Pose(28/4){tx:f32@0}",
            "A(28/4){p:Pose@0}+Pose(28/4){tx:f64@0}",
            "the Kotlin side"
        ),
        "layout Pose: field 'tx' is f32 at 0 in Rust but f64 at 0 on the Kotlin side"
    );
}

#[test]
fn small_closed_and_out_of_range_buffers_are_errors() {
    let small = HeapRegion::new(64).unwrap();
    assert_eq!(small.view::<Wrist>().err().map(|e: Error| e.code.clone()), Some(ERR_TOO_SMALL.to_string()));

    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    let view = region.view::<Wrist>().unwrap();
    region.close();
    assert_eq!(region.view::<Wrist>().err().map(|e| e.code.clone()), Some(ERR_CLOSED.to_string()));
    // A view made before closing keeps working: closing retires the buffer, it frees nothing.
    view.op().set(3);
    assert_eq!(view.op().get(), 3);

    let mut out = [0u8; 8];
    assert_eq!(region.bytes().read(124, &mut out).err().map(|e| e.code.clone()), Some(ERR_RANGE.to_string()));
    assert_eq!(region.bytes().write(usize::MAX, &out).err().map(|e| e.code.clone()), Some(ERR_RANGE.to_string()));
}

#[test]
fn bulk_bytes_round_trip_at_any_offset() {
    let region = HeapRegion::new(100).unwrap();
    let data: Vec<u8> = (0..61).map(|i| i as u8 ^ 0x5a).collect();
    region.bytes().write(3, &data).unwrap();
    let mut back = vec![0u8; 61];
    region.bytes().read(3, &mut back).unwrap();
    assert_eq!(back, data);
    // SAFETY: nothing else touches the region during this test.
    let bytes = region.bytes();
    let slice = unsafe { bytes.as_slice() };
    assert_eq!(&slice[3..64], &data[..]);
    assert_eq!(slice[2], 0);
}

#[test]
fn dropping_one_holder_keeps_the_memory_for_the_other() {
    let region = HeapRegion::new(Wrist::SIZE).unwrap();
    let other = region.clone();
    region.view::<Wrist>().unwrap().op().set(42);
    assert_eq!(other.holders(), 2);
    drop(region);
    assert_eq!(other.holders(), 1);
    assert_eq!(other.view::<Wrist>().unwrap().op().get(), 42);
}

/// One thread writes an input and publishes it with a Release store of `seq`; the other waits for it
/// with Acquire loads, computes, writes `step` and publishes back through `op`. No call, no lock.
#[test]
fn two_threads_hand_frames_over_through_a_sync_field() {
    let frames: u32 = if cfg!(miri) { 20 } else { 10_000 };
    let region = Arc::new(HeapRegion::new(Wrist::SIZE).unwrap());
    let rust_side = {
        let region = Arc::clone(&region);
        thread::spawn(move || {
            let wrist = region.view::<Wrist>().unwrap();
            for frame in 1..=frames {
                while wrist.seq().load_acquire() != frame {
                    std::hint::spin_loop();
                }
                let input = wrist.time().get() as i32 + wrist.window().tx().get() as i32;
                wrist.step().set(input * 2);
                // `op` doubles as the reply's sequence word here: a release store of an i32.
                rexc_buffer::Scalar::store_release(&wrist.op(), frame as i32);
            }
        })
    };
    let wrist = region.view::<Wrist>().unwrap();
    let mut checked = 0;
    for frame in 1..=frames {
        wrist.time().set(frame as u64);
        wrist.window().tx().set(3.0);
        wrist.seq().store_release(frame);
        while wrist.op().load_acquire() != frame as i32 {
            std::hint::spin_loop();
        }
        assert_eq!(wrist.step().get(), (frame as i32 + 3) * 2);
        checked += 1;
    }
    rust_side.join().unwrap();
    assert_eq!(checked, frames);
}

#[test]
fn a_bound_region_hands_out_views_without_rechecking() {
    let bound = rexc_buffer::Bound::<_, Wrist>::new(HeapRegion::new(Wrist::SIZE).unwrap()).unwrap();
    bound.view().op().set(5);
    assert_eq!(bound.view().op().get(), 5);
    let stale = HeapRegion::new(Wrist::SIZE).unwrap();
    stale.view::<WristStale>().unwrap();
    assert_eq!(rexc_buffer::Bound::<_, Wrist>::new(stale).err().map(|e| e.code.clone()), Some(ERR_LAYOUT_DRIFT.to_string()));
}

#[repr(C)]
struct ReprCReference {
    tag: u8,
    count: u32,
    wide: u64,
    short: u16,
    active: Bool32,
    tail: u8,
}

#[repr(C)]
struct ReprCHeader {
    id: u32,
    kind: u8,
}

layout! {
    /// Empty layout: zero size, alignment 1.
    pub struct Empty(EmptyView) {}

    /// Auto-offset pose without trailing comma.
    pub struct AutoPose(AutoPoseView) {
        tx: f32, ty: f32, tz: f32,
        qx: f32, qy: f32, qz: f32, qw: f32
    }

    /// Matches `ReprCReference` byte-for-byte.
    pub struct PaddedAuto(PaddedAutoView) {
        tag: u8,
        count: u32,
        wide: u64,
        short: u16,
        active: Bool32,
        tail: u8,
    }

    /// Nested header with tail padding.
    pub struct AutoHeader(AutoHeaderView) {
        id: u32,
        kind: u8,
    }

    /// Mixed flags, nested auto-offset layout, arrays, and path-qualified `Bool32`.
    pub open struct OpenPacket(OpenPacketView) {
        /// Header with tail padding.
        header: AutoHeader,
        /// Byte immediately after padded header.
        after: u8,
        /// Output-only word boolean.
        ready: Bool32 out,
        /// Sequence word.
        seq: u32 sync,
        /// Array of word booleans.
        flags: [Bool32; 2],
        /// Output-only array of word booleans.
        ro_flags: [Bool32; 2] out,
        /// Array of nested auto-offset layouts.
        items: [AutoHeader; 2],
        /// Fully qualified Bool32 path.
        extra: rexc_buffer::Bool32
    }

    /// Doc before attr.
    #[rexc_buffer(open)]
    /// Doc after attr.
    pub struct OpenExplicit(OpenExplicitView) = 8 {
        flag: Bool32 = 0,
        val: i32 = 4 out,
    }
}

mod closed {
    rexc_buffer::layout! {
        /// Same layout as `OpenExplicit`, without `open`, to verify `canonical()` ignores `open`.
        pub struct OpenExplicit(OpenExplicitView) = 8 {
            flag: rexc_buffer::Bool32 = 0,
            val: i32 = 4 out,
        }
    }
}

#[test]
fn auto_offsets_match_repr_c_and_const_lookup() {
    assert_eq!(Empty::SIZE, 0);
    assert_eq!(Empty::ALIGN, 1);
    assert!(Empty::DESC.fields.is_empty());
    assert_eq!(Empty::field_offset("missing"), None);

    assert_eq!(AutoPose::SIZE, Pose::SIZE);
    assert_eq!(AutoPose::ALIGN, Pose::ALIGN);
    assert_eq!(
        AutoPose::DESC.canonical().replace("AutoPose", "Pose"),
        Pose::DESC.canonical()
    );

    const TAG_OFF: Option<usize> = PaddedAuto::field_offset("tag");
    const COUNT_OFF: Option<usize> = PaddedAuto::field_offset("count");
    const WIDE_OFF: Option<usize> = PaddedAuto::field_offset("wide");
    const SHORT_OFF: Option<usize> = PaddedAuto::field_offset("short");
    const ACTIVE_OFF: Option<usize> = PaddedAuto::field_offset("active");
    const TAIL_OFF: Option<usize> = PaddedAuto::field_offset("tail");

    assert_eq!(TAG_OFF, Some(std::mem::offset_of!(ReprCReference, tag)));
    assert_eq!(COUNT_OFF, Some(std::mem::offset_of!(ReprCReference, count)));
    assert_eq!(WIDE_OFF, Some(std::mem::offset_of!(ReprCReference, wide)));
    assert_eq!(SHORT_OFF, Some(std::mem::offset_of!(ReprCReference, short)));
    assert_eq!(ACTIVE_OFF, Some(std::mem::offset_of!(ReprCReference, active)));
    assert_eq!(TAIL_OFF, Some(std::mem::offset_of!(ReprCReference, tail)));
    assert_eq!(PaddedAuto::SIZE, std::mem::size_of::<ReprCReference>());
    assert_eq!(PaddedAuto::ALIGN, std::mem::align_of::<ReprCReference>());

    assert_eq!(AutoHeader::SIZE, std::mem::size_of::<ReprCHeader>());
    assert_eq!(AutoHeader::ALIGN, std::mem::align_of::<ReprCHeader>());
    assert_eq!(OpenPacket::field_offset("header"), Some(0));
    assert_eq!(OpenPacket::field_offset("after"), Some(8));
    assert_eq!(OpenPacket::field_offset("ready"), Some(12));
    assert_eq!(OpenPacket::field_offset("seq"), Some(16));
    assert_eq!(OpenPacket::field_offset("flags"), Some(20));
    assert_eq!(OpenPacket::field_offset("ro_flags"), Some(28));
    assert_eq!(OpenPacket::field_offset("items"), Some(36));
    assert_eq!(OpenPacket::field_offset("extra"), Some(52));
    assert_eq!(OpenPacket::SIZE, 56);
    assert_eq!(OpenPacket::ALIGN, 4);
    assert!(OpenPacket::DESC.fields[2].out);
    assert!(OpenPacket::DESC.fields[3].sync);
}

#[test]
fn bool32_layout_and_runtime_semantics() {
    assert_eq!(Kind::Bool32.size(), 4);
    assert_eq!(Kind::Bool32.align(), 4);
    assert_eq!(Kind::Bool32.spelling(), "bool32");
    assert!(!Kind::Bool32.is_sync_word());

    assert_eq!(std::mem::size_of::<Bool32>(), 4);
    assert_eq!(std::mem::align_of::<Bool32>(), 4);
    assert!(!Bool32::FALSE.get());
    assert!(Bool32::TRUE.get());
    assert!(Bool32(42).get());
    assert_eq!(Bool32::from(true), Bool32(1));
    assert_eq!(Bool32::from(false), Bool32(0));
    assert!(bool::from(Bool32(99)));
    assert!(!bool::from(Bool32::default()));

    let region = HeapRegion::new(OpenPacket::SIZE).unwrap();
    let pkt = region.view::<OpenPacket>().unwrap();
    pkt.header().id().set(7);
    pkt.header().kind().set(3);
    pkt.after().set(0xab);
    pkt.ready().set(true);
    pkt.flags().at(0).unwrap().set(true);
    pkt.flags().at(1).unwrap().set(false);
    assert!(pkt.flags().at(2).is_none());
    pkt.items().at(1).unwrap().id().set(99);
    pkt.extra().store_release(true);
    assert!(pkt.extra().load_acquire());

    assert!(pkt.ready().get());
    assert!(pkt.flags().at(0).unwrap().get());
    assert!(!pkt.flags().at(1).unwrap().get());
    assert_eq!(pkt.items().at(1).unwrap().id().get(), 99);

    let mut raw = [0u8; 56];
    region.bytes().read(0, &mut raw).unwrap();
    assert_eq!(raw[8], 0xab);
    assert_eq!(&raw[12..16], &1u32.to_le_bytes());
    assert_eq!(&raw[20..24], &1u32.to_le_bytes());
    assert_eq!(&raw[24..28], &0u32.to_le_bytes());
    assert_eq!(&raw[52..56], &1u32.to_le_bytes());

    // Any non-zero 4-byte pattern reads back as `true`.
    region.bytes().write(12, &0x0010_0000u32.to_le_bytes()).unwrap();
    assert!(pkt.ready().get());
    pkt.ready().set(false);
    let mut word = [0u8; 4];
    region.bytes().read(12, &mut word).unwrap();
    assert_eq!(word, 0u32.to_le_bytes());

    assert_eq!(
        rexc_buffer::describe_drift(
            "Flags(4/4){active:bool32@0}",
            "Flags(4/4){active:bool@0}",
            "the Kotlin side"
        ),
        "layout Flags: field 'active' is bool32 at 0 in Rust but bool at 0 on the Kotlin side"
    );
}

#[test]
fn open_flag_and_bool32_codegen_for_kotlin_and_swift() {
    assert!(!AutoPose::OPEN);
    assert!(!AutoPose::DESC.open);
    assert!(OpenPacket::OPEN);
    assert!(OpenPacket::DESC.open);
    assert!(OpenExplicit::OPEN);
    assert!(OpenExplicit::DESC.open);
    assert_eq!(OpenExplicit::DESC.doc, " Doc before attr.\n Doc after attr.\n");
    assert_eq!(OpenExplicit::DESC.canonical(), closed::OpenExplicit::DESC.canonical());

    let kt = codegen::kotlin("com.example.buffers", &[AutoPose::DESC, OpenPacket::DESC, OpenExplicit::DESC]);
    assert!(kt.contains("public class AutoPoseView("), "{kt}");
    assert!(kt.contains("public open class OpenPacketView("), "{kt}");
    assert!(kt.contains("public open class OpenExplicitView("), "{kt}");
    // Bool32 view accessors use ByteBuffer Int helpers.
    assert!(kt.contains("public val ready: Boolean get() = io.getInt(base + 12) != 0"), "{kt}");
    assert!(kt.contains("public var extra: Boolean\n    get() = io.getInt(base + 52) != 0\n    set(value) { io.putInt(base + 52, if (value) 1 else 0) }"), "{kt}");
    assert!(kt.contains("public fun flags(index: Int): Boolean = io.getInt(base + 20 + element(index, 2, 4)) != 0"), "{kt}");
    assert!(kt.contains("public fun setFlags(index: Int, value: Boolean) { io.putInt(base + 20 + element(index, 2, 4), if (value) 1 else 0) }"), "{kt}");
    // Bool32 snapshot accessors reuse existing RexcSnapshot i32/setI32 (no new runtime method).
    assert!(kt.contains("public val ready: Boolean get() = snapshot.i32(origin + 12) != 0"), "{kt}");
    assert!(kt.contains("public var extra: Boolean\n      get() = snapshot.i32(origin + 52) != 0\n      set(value) { snapshot.setI32(origin + 52, if (value) 1 else 0) }"), "{kt}");
    assert!(kt.contains("public fun flags(index: Int): Boolean = snapshot.i32(origin + 20 + snapshot.element(index, 2, 4)) != 0"), "{kt}");
    assert!(kt.contains("public fun setFlags(index: Int, value: Boolean): Unit = snapshot.setI32(origin + 20 + snapshot.element(index, 2, 4), if (value) 1 else 0)"), "{kt}");
    assert!(kt.contains("public fun roFlags(index: Int): Boolean = snapshot.i32(origin + 28 + snapshot.element(index, 2, 4)) != 0"), "{kt}");
    assert!(!kt.contains("snapshot.bool32"), "{kt}");
    assert!(!kt.contains("setBool32"), "{kt}");

    let sw = codegen::swift(&[AutoPose::DESC, OpenPacket::DESC, OpenExplicit::DESC]);
    assert!(sw.contains("rexc_load_u32(base + 12) != 0"), "{sw}");
    assert!(sw.contains("rexc_load_u32(base + 52) != 0"), "{sw}");
    assert!(sw.contains("rexc_store_u32(base + 52, newValue ? 1 : 0)"), "{sw}");
    assert!(sw.contains("snapshot.get(UInt32.self, at: origin + 12) != 0"), "{sw}");
    assert!(sw.contains("snapshot.get(UInt32.self, at: origin + 52) != 0"), "{sw}");
    assert!(sw.contains("snapshot.set(UInt32(newValue ? 1 : 0), at: origin + 52)"), "{sw}");
    assert!(sw.contains("snapshot.get(UInt32.self, at: origin + 20 + index * 4) != 0"), "{sw}");
    assert!(sw.contains("snapshot.set(UInt32(value ? 1 : 0), at: origin + 20 + index * 4)"), "{sw}");
}
