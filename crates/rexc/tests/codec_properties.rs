//! Properties of the codec over random values and bytes. proptest shrinks a failure to a small value and saves its seed in
//! `codec_properties.proptest-regressions` beside this file: commit that with the fix. Run with `--features jvm` too:
//! Android writes strings and unsigned integers its own way.
use proptest::collection::{hash_map, vec};
use proptest::prelude::*;
use rexc::{decode_all, Decode, Encode, JsOption, JsonValue, OrderedMap, Reader, Writer};
use std::collections::HashMap;
use std::fmt::Debug;

/// Its memory is its encoding, so a list of them is copied whole.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A fixed size on the wire, but padding in memory.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Padded {
    pub id: i32,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Scalars {
    pub flag: bool,
    pub signed_byte: i8,
    pub short: i16,
    pub long: i64,
    pub byte: u8,
    pub word: u16,
    pub count: u32,
    pub big: u64,
    pub single: f32,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Node {
    Empty,
    Text(String),
    At(Point),
    All(Scalars),
    Named { name: String, bytes: Option<Vec<u8>> },
    Children(Vec<Node>),
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Everything {
    pub nodes: Vec<Node>,
    pub points: Vec<Point>,
    pub padded: Vec<Padded>,
    pub flags: Vec<bool>,
    pub words: Vec<u16>,
    pub nested: Vec<Vec<Option<String>>>,
    pub map: HashMap<String, Vec<i32>>,
    pub ordered: OrderedMap<f64>,
    pub setting: JsOption<String>,
    pub json: JsonValue,
}

/// ASCII, accents, other scripts, emoji and control characters. Empty often, and past Swift's 15-byte small strings.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![Just(String::new()), "[ -~]{0,24}", vec(any::<char>(), 0..12).prop_map(String::from_iter)]
}

/// Every number but NaN, which equals nothing.
fn double() -> impl Strategy<Value = f64> {
    any::<f64>().prop_filter("not NaN", |value| !value.is_nan())
}

fn point() -> impl Strategy<Value = Point> {
    (double(), double()).prop_map(|(x, y)| Point { x, y })
}

fn scalars() -> impl Strategy<Value = Scalars> {
    let single = any::<f32>().prop_filter("not NaN", |value| !value.is_nan());
    (any::<(bool, i8, i16, i64, u8, u16, u32, u64)>(), single).prop_map(
        |((flag, signed_byte, short, long, byte, word, count, big), single)| Scalars {
            flag,
            signed_byte,
            short,
            long,
            byte,
            word,
            count,
            big,
            single,
        },
    )
}

fn node() -> impl Strategy<Value = Node> {
    let leaf = prop_oneof![
        Just(Node::Empty),
        text().prop_map(Node::Text),
        point().prop_map(Node::At),
        scalars().prop_map(Node::All),
        (text(), proptest::option::of(vec(any::<u8>(), 0..12))).prop_map(|(name, bytes)| Node::Named { name, bytes }),
    ];
    leaf.prop_recursive(4, 16, 4, |inner| vec(inner, 0..4).prop_map(Node::Children))
}

/// A key may be there twice: the codec keeps both.
fn ordered<V: Debug>(value: impl Strategy<Value = V>) -> impl Strategy<Value = OrderedMap<V>> {
    vec((text(), value), 0..4).prop_map(OrderedMap::from_vec)
}

fn json() -> impl Strategy<Value = JsonValue> {
    let leaf = prop_oneof![
        Just(JsonValue::Undefined),
        Just(JsonValue::Null),
        any::<bool>().prop_map(JsonValue::Bool),
        double().prop_map(JsonValue::Number),
        text().prop_map(JsonValue::String),
    ];
    leaf.prop_recursive(5, 24, 4, |inner| {
        prop_oneof![vec(inner.clone(), 0..4).prop_map(JsonValue::Array), ordered(inner).prop_map(JsonValue::Object)]
    })
}

fn everything() -> impl Strategy<Value = Everything> {
    let padded = any::<(i32, i64)>().prop_map(|(id, at)| Padded { id, at });
    let setting = prop_oneof![Just(JsOption::Undefined), Just(JsOption::Null), text().prop_map(JsOption::Value)];
    (
        vec(node(), 0..4),
        vec(point(), 0..4),
        vec(padded, 0..4),
        any::<[bool; 3]>().prop_map(Vec::from),
        vec(any::<u16>(), 0..6),
        vec(vec(proptest::option::of(text()), 0..3), 0..3),
        hash_map(text(), vec(any::<i32>(), 0..3), 0..3),
        ordered(double()),
        setting,
        json(),
    )
        .prop_map(|(nodes, points, padded, flags, words, nested, map, ordered, setting, json)| Everything {
            nodes,
            points,
            padded,
            flags,
            words,
            nested,
            map,
            ordered,
            setting,
            json,
        })
}

fn bytes_of<T: Encode + ?Sized>(value: &T) -> Vec<u8> {
    let mut out = Writer::new();
    value.encode(&mut out);
    out.into_bytes()
}

/// Damaged bytes that still decode must decode to a value that crosses as any other does. NaN equals nothing and two
/// maps have two orders, so the values are compared by the length of their text.
fn decodes_or_errs<T: Encode + Decode + Debug>(bytes: &[u8]) -> Result<(), TestCaseError> {
    if let Ok(value) = decode_all::<T>(bytes) {
        let again = decode_all::<T>(&bytes_of(&value)).unwrap();
        prop_assert_eq!(format!("{again:?}").len(), format!("{value:?}").len());
    }
    Ok(())
}

proptest! {
    #[test]
    fn a_value_comes_back_as_it_was(value in everything()) {
        prop_assert_eq!(decode_all::<Everything>(&bytes_of(&value)).unwrap(), value);
    }

    /// A call's arguments go through any of these, by size and by whether it is nested in another.
    #[test]
    fn every_writer_writes_the_same_bytes(value in everything(), room in 0usize..600) {
        let bytes = bytes_of(&value);

        let mut exact = vec![0u8; bytes.len()];
        let mut writer = Writer::into_vec(&mut exact);
        value.encode(&mut writer);
        prop_assert!(!writer.overflowed());
        prop_assert_eq!(writer.bytes(), &bytes[..]);

        let mut short = vec![0u8; bytes.len() - 1];
        let mut writer = Writer::into_vec(&mut short);
        value.encode(&mut writer);
        prop_assert!(writer.overflowed());

        let mut buffer = vec![0u8; room];
        // SAFETY: `buffer` outlives the writer.
        let mut writer = unsafe { Writer::spilling(buffer.as_mut_ptr(), room) };
        value.encode(&mut writer);
        prop_assert_eq!(writer.bytes(), &bytes[..]);
        prop_assert_eq!(writer.position(), bytes.len());

        let (outer, inner) = Writer::with_tls_scratch(|outer| {
            value.encode(outer);
            let inner = Writer::with_tls_scratch(|inner| {
                value.encode(inner);
                inner.bytes().to_vec()
            });
            (outer.bytes().to_vec(), inner)
        });
        prop_assert_eq!(&outer, &bytes);
        prop_assert_eq!(&inner, &bytes);
    }

    /// Lists of these are copied whole where memory allows it.
    #[test]
    fn a_list_is_its_count_and_then_each_item(points in vec(point(), 0..9), padded in vec(any::<(i32, i64)>(), 0..9)) {
        let padded: Vec<Padded> = padded.into_iter().map(|(id, at)| Padded { id, at }).collect();
        let mut one_by_one = Writer::new();
        one_by_one.put_count(points.len());
        points.iter().for_each(|point| point.encode(&mut one_by_one));
        prop_assert_eq!(bytes_of(&points), one_by_one.into_bytes());
        let mut one_by_one = Writer::new();
        one_by_one.put_count(padded.len());
        padded.iter().for_each(|item| item.encode(&mut one_by_one));
        prop_assert_eq!(bytes_of(&padded), one_by_one.into_bytes());
    }

    #[test]
    fn a_value_cut_short_is_an_error(value in everything(), at in any::<prop::sample::Index>()) {
        let bytes = bytes_of(&value);
        let end = at.index(bytes.len());
        let error = decode_all::<Everything>(&bytes[..end]).unwrap_err();
        prop_assert_eq!(error.code.as_str(), "ERR_REXC_DECODE");
    }

    #[test]
    fn a_reader_stops_where_the_value_ends(value in everything(), after in vec(any::<u8>(), 0..9)) {
        let mut bytes = bytes_of(&value);
        bytes.extend(&after);
        let mut reader = Reader::new(&bytes);
        prop_assert_eq!(Everything::decode(&mut reader).unwrap(), value);
        prop_assert_eq!(reader.remaining(), after.len());
    }

    #[test]
    fn damaged_bytes_never_panic(
        value in everything(),
        damage in vec((any::<prop::sample::Index>(), any::<u8>()), 1..5),
    ) {
        let mut bytes = bytes_of(&value);
        for (at, byte) in damage {
            let at = at.index(bytes.len());
            bytes[at] = byte;
        }
        decodes_or_errs::<Everything>(&bytes)?;
    }

    #[test]
    fn any_bytes_never_panic(bytes in vec(prop_oneof![0u8..8, any::<u8>()], 0..64)) {
        decodes_or_errs::<Everything>(&bytes)?;
        decodes_or_errs::<Node>(&bytes)?;
        decodes_or_errs::<JsonValue>(&bytes)?;
        decodes_or_errs::<String>(&bytes)?;
        decodes_or_errs::<Vec<Padded>>(&bytes)?;
        decodes_or_errs::<HashMap<String, Option<Vec<u8>>>>(&bytes)?;
        decodes_or_errs::<JsOption<Vec<u32>>>(&bytes)?;
    }
}
