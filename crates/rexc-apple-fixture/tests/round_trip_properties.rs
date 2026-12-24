//! Random values cross to Swift and back: Swift's decoder reads what Rust wrote, and Rust's what Swift wrote. proptest
//! shrinks a failure and saves its seed in `round_trip_properties.proptest-regressions`: commit that with the fix.
use proptest::collection::{hash_map, vec};
use proptest::option;
use proptest::prelude::*;
use rexc::{JsOption, JsonValue, OrderedMap};
use rexc_apple_fixture::*;

/// ASCII, accents, other scripts, emoji and control characters. Empty often, and past Swift's 15-byte small strings.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![Just(String::new()), "[ -~]{0,24}", vec(any::<char>(), 0..12).prop_map(String::from_iter)]
}

/// Every number but NaN, which equals nothing.
fn double() -> impl Strategy<Value = f64> {
    any::<f64>().prop_filter("not NaN", |value| !value.is_nan())
}

fn location() -> impl Strategy<Value = Location> {
    (text(), any::<i32>()).prop_map(|(aisle, shelf)| Location { aisle, shelf })
}

fn item() -> impl Strategy<Value = Item> {
    let condition = prop_oneof![Just(Condition::New), Just(Condition::Used), Just(Condition::NeedsRepair)];
    // Swift copies `Data` another way from 4096 bytes on.
    let photo = prop_oneof![9 => vec(any::<u8>(), 0..20), 1 => vec(any::<u8>(), 4090..4100)];
    (any::<i64>(), text(), any::<u32>(), condition, vec(text(), 0..3), option::of(location()), photo).prop_map(
        |(id, name, quantity, condition, tags, location, photo)| Item {
            id,
            name,
            quantity,
            condition,
            tags,
            location,
            photo,
        },
    )
}

fn review() -> impl Strategy<Value = Review> {
    prop_oneof![
        Just(Review::Approved),
        (text(), any::<bool>()).prop_map(|(reason, again)| Review::Rejected { reason, again }),
        any::<i32>().prop_map(Review::Pending),
    ]
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        item().prop_map(Change::Added),
        any::<i64>().prop_map(Change::Removed),
        (any::<i64>(), location()).prop_map(|(id, to)| Change::Moved { id, to }),
        review().prop_map(Change::Reviewed),
        (any::<i64>(), review()).prop_map(|(id, review)| Change::Rated { id, review }),
        Just(Change::Cleared),
    ]
}

/// Swift compares strings by canonical equivalence, so two of these keys can be one key in its `Dictionary`. Real keys
/// that differ only that way are not worth a test here; ASCII ones never do.
fn dictionary_key() -> impl Strategy<Value = String> {
    "[ -~]{0,20}"
}

fn stock() -> impl Strategy<Value = Stock> {
    let by_aisle = hash_map(dictionary_key(), vec(any::<i64>(), 0..4), 0..4);
    (vec(item(), 0..4), by_aisle, option::of(change()), double(), vec(review(), 0..4)).prop_map(
        |(items, by_aisle, last_change, weight_kg, reviews)| Stock { items, by_aisle, last_change, weight_kg, reviews },
    )
}

fn point() -> impl Strategy<Value = Point> {
    (double(), double()).prop_map(|(x, y)| Point { x, y })
}

fn shape() -> impl Strategy<Value = Shape> {
    prop_oneof![
        Just(Shape::Empty),
        double().prop_map(Shape::Circle),
        point().prop_map(Shape::Dot),
        (point(), point()).prop_map(|(from, to)| Shape::Segment { from, to }),
        vec(point(), 0..5).prop_map(Shape::Polygon),
        double().prop_map(|points| Shape::Nested(Length::Points(points))),
        text().prop_map(|name| Shape::Nested(Length::Named(name))),
    ]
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
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(JsonValue::Array),
            vec((text(), inner), 0..4).prop_map(|entries| JsonValue::Object(OrderedMap::from_vec(entries))),
        ]
    })
}

proptest! {
    #[test]
    fn text_comes_back_from_swift(text in text()) {
        prop_assert_eq!(Clipboard::get().echo(&text).unwrap(), text);
    }

    #[test]
    fn records_come_back_from_swift(stock in stock()) {
        prop_assert_eq!(Inventory::get().echo(&stock).unwrap(), stock);
    }

    #[test]
    fn unions_come_back_from_swift(shapes in vec(shape(), 0..6)) {
        prop_assert_eq!(Shapes::get().all(&shapes).unwrap(), shapes);
    }

    #[test]
    fn json_comes_back_from_swift(value in json()) {
        prop_assert_eq!(Inventory::get().echo_json(&value).unwrap(), value);
    }

    #[test]
    fn ordered_maps_come_back_from_swift(entries in vec((text(), any::<i32>()), 0..6), kind in 0..3) {
        let limits = match kind {
            0 => JsOption::Undefined,
            1 => JsOption::Null,
            _ => JsOption::Value(OrderedMap::from_vec(entries)),
        };
        prop_assert_eq!(Inventory::get().echo_limits(&limits).unwrap(), limits);
    }
}
