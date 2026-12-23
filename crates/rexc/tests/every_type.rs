//! Every type the derives take to cross everywhere by its name alone (`always_crosses` in rexc-macros): this file has to
//! compile for every backend, with and without `js`, and each value has to come back as it was.
use rexc::{decode_all, Decode, Encode, Wire, Writer};
use std::collections::HashMap;
use std::fmt::Debug;

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Scalars {
    pub flag: bool,
    pub signed_byte: i8,
    pub short: i16,
    pub integer: i32,
    pub long: i64,
    pub byte: u8,
    pub word: u16,
    pub count: u32,
    pub big: u64,
    pub single: f32,
    pub double: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Containers {
    pub maybe: Option<String>,
    pub lists: Vec<Vec<i32>>,
    pub flags: Vec<bool>,
    pub words: Vec<u16>,
    pub bytes: Vec<u8>,
    pub map: HashMap<String, f64>,
    pub path: std::collections::HashMap<String, Option<Vec<String>>>,
    pub qualified: std::option::Option<std::vec::Vec<u64>>,
}

/// Fields of one type in several cases, a field name used twice, and a case that holds the union itself.
#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Step {
    Idle,
    Number(i32),
    All(Scalars),
    Move { x: f64, y: f64, label: String },
    Turn { x: f64, label: Option<String> },
    Then { steps: Vec<Step> },
}

fn back<T: Encode + Decode + Debug + PartialEq>(value: &T) {
    let mut out = Writer::new();
    value.encode(&mut out);
    assert_eq!(&decode_all::<T>(&out.into_bytes()).unwrap(), value);
}

fn scalars() -> Scalars {
    Scalars {
        flag: true,
        signed_byte: i8::MIN,
        short: i16::MIN,
        integer: i32::MIN,
        long: i64::MIN,
        byte: u8::MAX,
        word: u16::MAX,
        count: u32::MAX,
        big: u64::MAX,
        single: f32::MIN_POSITIVE,
        double: f64::MAX,
        text: "é漢".into(),
    }
}

fn steps() -> Vec<Step> {
    vec![
        Step::Idle,
        Step::Number(-7),
        Step::All(scalars()),
        Step::Move { x: 1.5, y: -2.5, label: "a".into() },
        Step::Turn { x: 0.25, label: None },
        Step::Then { steps: vec![Step::Idle, Step::Turn { x: 1.0, label: Some("b".into()) }] },
    ]
}

#[test]
fn every_value_comes_back() {
    back(&scalars());
    back(&vec![scalars(); 3]);
    back(&Containers {
        maybe: Some("x".into()),
        lists: vec![vec![], vec![1, 2, 3]],
        flags: vec![true, false, true],
        words: vec![0, u16::MAX],
        bytes: vec![0, 128, 255],
        map: HashMap::from([("a".into(), 1.5)]),
        path: HashMap::from([("b".into(), Some(vec!["c".into()])), ("d".into(), None)]),
        qualified: Some(vec![0, u64::MAX]),
    });
    for step in steps() {
        back(&step);
    }
    back(&steps());
}

#[test]
fn texts_name_every_field() {
    fn text<T: Wire>() -> String {
        rexc::wire::Text::of::<T>()
    }
    let scalars = "Scalars{flag:bool,signed_byte:i8,short:i16,integer:i32,long:i64,byte:u8,word:u16,count:u32,big:u64,\
                   single:f32,double:f64,text:string}";
    assert_eq!(text::<Scalars>(), scalars);
    assert_eq!(
        text::<Containers>(),
        "Containers{maybe:string?,lists:[[i32]],flags:[bool],words:[u16],bytes:bytes,map:{string:f64},\
         path:{string:[string]?},qualified:[u64]?}"
    );
    assert_eq!(
        text::<Step>(),
        format!(
            "Step(Idle:tag|Number:i32|All:{scalars}|Move:Move{{x:f64,y:f64,label:string}}|Turn:Turn{{x:f64,label:string?}}|\
             Then:[Step])"
        )
    );
}

#[test]
fn a_damaged_union_is_refused() {
    let mut out = Writer::new();
    steps().encode(&mut out);
    let written = out.into_bytes();
    for end in 0..written.len() {
        assert!(decode_all::<Vec<Step>>(&written[..end]).is_err(), "cut at {end} of {}", written.len());
    }
    let error = decode_all::<Step>(&9i32.to_le_bytes()).unwrap_err();
    assert_eq!((error.code.as_str(), error.message.as_str()), ("ERR_REXC_DECODE", "9 is not a Step case"));
}

#[cfg(feature = "js")]
#[test]
fn every_type_has_a_javascript_form() {
    fn check<T: rexc::js::ToJs + rexc::js::FromJs + rexc::js::Visit + rexc::js::Snapshot>() {}
    check::<Scalars>();
    check::<Containers>();
    check::<Step>();
}

#[cfg(feature = "js")]
#[test]
fn a_snapshot_copies_every_field() {
    use rexc::js::Snapshot;
    assert_eq!(scalars().snapshot(), scalars());
    assert_eq!(steps().iter().map(Snapshot::snapshot).collect::<Vec<Step>>(), steps());
}
