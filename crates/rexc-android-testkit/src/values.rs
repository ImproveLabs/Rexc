use crate::generated::{Blob, Point, RexcTest};
use crate::jni::{host, new_string, show, JNIEnv, JString};
use rexc::android::Host;
use std::ffi::c_void;
use std::fmt::Write as _;

// --- Bytes, string maps, and values over the 256 KiB buffer ------------------------------------------

pub fn values_report(host: &Host) -> String {
    let rexc = RexcTest::bind(host).expect("bind");
    let mut out = String::new();
    // ByteArray in its JNI slot: one copy each way, and no buffer limit.
    let _ = writeln!(out, "checksum: {}", show(rexc.checksum(&[1, 2, 255])));
    let big = vec![7u8; 1_000_000];
    let _ = writeln!(out, "checksum 1 MB: {}", show(rexc.checksum(&big)));
    // The other primitive arrays as top-level arguments, also in their JNI slots.
    let ints: Vec<i32> = (1..=1_000_000).collect();
    let _ = writeln!(out, "sumInts 1M: {}", show(rexc.sum_ints(&ints)));
    let _ = writeln!(out, "sumLongs: {}", show(rexc.sum_longs(&[i64::MAX / 2, 1, -3])));
    let _ = writeln!(out, "sumFloats: {}", show(rexc.sum_floats(&[0.5, 0.25, -1.0])));
    let _ = writeln!(out, "sumDoubles: {}", show(rexc.sum_doubles(&[1.5, 2.25])));
    let _ = writeln!(out, "countTrue: {}", show(rexc.count_true(&[true, false, true, true])));
    let _ = writeln!(out, "sumInts empty: {}", show(rexc.sum_ints(&[])));
    let _ = writeln!(out, "scaleAll: {}", show(rexc.scale_all("x", &[1.0, 2.5], 2)));
    let _ = writeln!(out, "reversed: {}", show(rexc.reversed_bytes(&[1, 2, 3])));
    let mut ramp: Vec<u8> = (0..1_000_000u32).map(|i| i as u8).collect();
    let reversed = rexc.reversed_bytes(&ramp).expect("reversed 1 MB");
    ramp.reverse();
    let _ = writeln!(out, "reversed 1 MB: {}", reversed == ramp);
    // ByteArray? in the same slot, null for None: arguments, results (also from a suspend function) and a property.
    let _ = writeln!(out, "maybeReversed: {}", show(rexc.maybe_reversed(Some(&[1, 2, 3]))));
    let _ = writeln!(out, "maybeReversed empty: {}", show(rexc.maybe_reversed(Some(&[]))));
    let _ = writeln!(out, "maybeReversed none: {}", show(rexc.maybe_reversed(None)));
    let again = rexc.maybe_reversed(Some(&ramp)).expect("maybe reversed 1 MB").expect("some");
    let _ = writeln!(out, "maybeReversed 1 MB: {}", again.iter().rev().eq(ramp.iter()));
    let _ = writeln!(out, "maybeReversedLater: {}", show(rexc::block_on(rexc.maybe_reversed_later(Some(&[1, 2])))));
    let _ = writeln!(out, "maybeReversedLater none: {}", show(rexc::block_on(rexc.maybe_reversed_later(None))));
    let mut attachments = vec![show(rexc.attachment())];
    rexc.set_attachment(Some(&[7])).expect("set attachment");
    attachments.push(show(rexc.attachment()));
    rexc.set_attachment(None).expect("clear attachment");
    attachments.push(show(rexc.attachment()));
    let _ = writeln!(out, "attachment: {}", attachments.join(", "));
    // The other optional lists cross on the buffer.
    let lists = rexc.maybe_lists(Some(&[1, 2]), Some(&[3]), Some(&[0.5]), Some(&[1.5]), Some(&[true, false]));
    let _ = writeln!(out, "maybeLists: {}", show(lists));
    let _ = writeln!(out, "maybeLists none: {}", show(rexc.maybe_lists(None, None, None, None, None)));
    let _ = writeln!(out, "maybeInts: {}", show(rexc.maybe_ints(3)));
    let _ = writeln!(out, "maybeInts none: {}", show(rexc.maybe_ints(-1)));
    // ByteArray inside a buffered record.
    let blob = Blob { name: "b".into(), data: vec![9; 1000] };
    let _ = writeln!(out, "blobSize: {}", show(rexc.blob_size(&blob)));
    let _ = writeln!(out, "makeBlob: {}", show(rexc.make_blob("m", 5).map(|b| (b.name, b.data))));
    // Map<String, List<Int>> in, Map<String, Int> out.
    let scores: std::collections::HashMap<String, Vec<i32>> =
        [("a".to_string(), vec![1, 2]), ("b".to_string(), vec![])].into_iter().collect();
    let totals = rexc.totals(&scores).map(|map| {
        let mut entries: Vec<_> = map.into_iter().collect();
        entries.sort();
        entries
    });
    let _ = writeln!(out, "totals: {}", show(totals));
    // Over 256 KiB: 40,000 points are 640 KB of arguments, and of result.
    let points: Vec<Point> = (0..40_000).map(|i| Point { x: i as f64, y: 0.0 }).collect();
    let _ = writeln!(out, "pointCount 640 KB: {}", show(rexc.point_count(&points, "big")));
    let many = rexc.many_points(40_000);
    let _ = writeln!(out, "manyPoints 640 KB: {}", show(many.map(|p| (p.len(), p.last().map(|l| (l.x, l.y))))));
    // A small call right after, on the same thread: the buffer is still fine.
    let _ = writeln!(out, "after: {}", show(rexc.point_count(&points[..2], "small")));
    let text = "x".repeat(300_000);
    let _ = writeln!(out, "greet 300 KB: {}", show(rexc.greet(&text).map(|s| s.len())));
    let tricky = "crab \u{1F980}\0rocket \u{1F680} café 你好";
    let expected = format!("Hello, {tricky}");
    let emoji_nul_ok = rexc.greet(tricky).map(|s| s == expected).unwrap_or(false);
    let _ = writeln!(out, "greet emoji+nul: {emoji_nul_ok}");
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_values(env: JNIEnv, _: *mut c_void, api: i64, h: i64) -> JString {
    new_string(env, &values_report(&host(api, h)))
}
