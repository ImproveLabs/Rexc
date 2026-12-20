//! Views over a Rust-only region: accessors, nesting, arrays, drift, closing, bulk bytes and two
//! threads handing a frame over through a `sync` field. Runs under Miri (`cargo +nightly miri test`).

use std::sync::Arc;
use std::thread;

use rexc_buffer::{layout, Error, HeapRegion, Kind, RegionExt, ERR_CLOSED, ERR_LAYOUT_DRIFT, ERR_RANGE, ERR_TOO_SMALL};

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
