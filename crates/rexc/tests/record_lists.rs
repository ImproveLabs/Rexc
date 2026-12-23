//! Lists of records: the bytes they cross as, which records are copied whole, and what damaged bytes answer.
use rexc::{decode_all, Decode, Encode, Reader, Writer};
use std::fmt::Debug;

/// Its memory is its encoding: no padding, fields in order.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A plain record inside a plain record.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Segment {
    pub from: Point,
    pub to: Point,
}

/// A fixed size on the wire, but padding in memory.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Padded {
    pub id: i32,
    pub at: i64,
}

/// A fixed size, with a field whose memory can't be copied from any bytes.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Flag {
    pub on: bool,
}

/// No fixed size.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Named {
    pub name: String,
    pub score: Option<i32>,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Empty {}

fn bytes<T: Encode + ?Sized>(value: &T) -> Vec<u8> {
    let mut out = Writer::new();
    value.encode(&mut out);
    out.into_bytes()
}

/// A list is its count and then each item as it is written alone, however the list is written.
fn list<T: Encode + Decode + Debug + PartialEq>(items: Vec<T>) -> Vec<u8> {
    let written = bytes(&items);
    let mut one_by_one = (items.len() as i32).to_le_bytes().to_vec();
    one_by_one.extend(items.iter().flat_map(|item| bytes(item)));
    assert_eq!(written, one_by_one);
    assert_eq!(decode_all::<Vec<T>>(&written).unwrap(), items);
    written
}

fn point(n: i32) -> Point {
    Point { x: f64::from(n) + 0.5, y: f64::from(-n) }
}

fn named(n: i32) -> Named {
    Named { name: format!("n{n} é漢"), score: (n % 2 == 0).then_some(n), points: (0..n).map(point).collect() }
}

#[test]
fn lists_are_their_count_and_their_items() {
    for n in [0, 1, 2, 7] {
        list((0..n).map(point).collect());
        list((0..n).map(|n| Segment { from: point(n), to: point(n + 1) }).collect());
        list((0..n).map(|n| Padded { id: n, at: i64::from(n) << 40 }).collect());
        list((0..n).map(|n| Flag { on: n % 2 == 0 }).collect());
        list((0..n).map(named).collect());
    }
    let written = list(vec![Padded { id: 1, at: 2 }, Padded { id: -1, at: -2 }]);
    let expected = [&[2, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0][..], &[255; 4], &[254], &[255; 7]].concat();
    assert_eq!(written, expected);
}

#[test]
fn a_records_size_is_its_fields_sizes() {
    fn size<T: Encode + Decode>() -> Option<usize> {
        assert_eq!(<T as Encode>::WIRE_SIZE, <T as Decode>::WIRE_SIZE);
        <T as Encode>::WIRE_SIZE
    }
    assert_eq!(size::<Point>(), Some(16));
    assert_eq!(size::<Segment>(), Some(32));
    assert_eq!(size::<Padded>(), Some(12));
    assert_eq!(size::<Flag>(), Some(1));
    assert_eq!(size::<Named>(), None);
    assert_eq!(size::<Empty>(), Some(0));
}

#[test]
fn only_a_record_whose_memory_is_its_encoding_is_copied_whole() {
    fn whole<T: Encode + Decode>() -> bool {
        assert_eq!(<T as Encode>::IS_CONTIGUOUS_LE_POD, <T as Decode>::IS_CONTIGUOUS_LE_POD);
        <T as Encode>::IS_CONTIGUOUS_LE_POD
    }
    let little = cfg!(target_endian = "little");
    assert_eq!(whole::<Point>(), little);
    assert_eq!(whole::<Segment>(), little);
    assert!(!whole::<Padded>());
    assert!(!whole::<Flag>());
    assert!(!whole::<Named>());
    assert!(!whole::<Empty>());
}

#[test]
fn a_list_reads_from_any_position() {
    // One byte in front leaves the items unaligned.
    let items: Vec<Point> = (0..3).map(point).collect();
    let mut out = Writer::new();
    out.put_bool(true);
    items.encode(&mut out);
    let written = out.into_bytes();
    let mut input = Reader::new(&written);
    assert!(input.bool().unwrap());
    assert_eq!(<Vec<Point> as Decode>::decode(&mut input).unwrap(), items);
    assert_eq!(input.remaining(), 0);
}

#[test]
fn damaged_lists_are_refused() {
    fn refused<T: Encode + Decode + Debug>(items: Vec<T>) {
        let written = bytes(&items);
        for end in 0..written.len() {
            assert!(decode_all::<Vec<T>>(&written[..end]).is_err(), "cut at {end} of {}", written.len());
        }
        for count in [-1, i32::MIN, i32::MAX, items.len() as i32 + 1] {
            let mut wrong = count.to_le_bytes().to_vec();
            wrong.extend(&written[4..]);
            let error = decode_all::<Vec<T>>(&wrong).unwrap_err();
            assert!(error.to_string().contains("ended early"), "{count}: {error}");
        }
    }
    refused((0..3).map(point).collect::<Vec<_>>());
    refused(vec![Padded { id: 1, at: 2 }, Padded { id: 3, at: 4 }]);
    refused(vec![Flag { on: true }, Flag { on: false }]);
    refused((0..3).map(named).collect::<Vec<_>>());
}
