// Converted by rexc-convert from the class-first manifests: edit it freely.

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Shape {
    Empty,
    Circle(f64),
    Dot(Point),
    Segment { from: Point, to: Point },
    Polygon(Vec<Point>),
    Nested(Length),
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Length {
    Points(f64),
    Named(String),
}

#[rexc::module(swift = "Handles")]
pub trait Handles {
    #[rexc(swift = "Token")]
    fn make_token(&self, name: &str) -> rexc::SharedRef;
    #[rexc(swift = "Token")]
    fn maybe_token(&self, name: Option<&str>) -> Option<rexc::SharedRef>;
    #[rexc(swift = "Stranger")]
    fn make_stranger(&self, name: &str) -> rexc::SharedRef;
    fn token_name(&self, #[rexc(swift = "Token")] token: Option<&rexc::SharedRef>) -> String;
    fn is_alive(&self, name: &str) -> bool;
    fn hold(&self, #[rexc(swift = "Token")] token: Option<&rexc::SharedRef>);
    #[rexc(swift = "Token")]
    fn held_token(&self) -> Option<rexc::SharedRef>;
    fn is_held(&self, #[rexc(swift = "Token")] token: &rexc::SharedRef) -> bool;
    fn with_token(&self, name: &str, #[rexc(swift = "Token")] r#use: &rexc::Closure<(rexc::SharedRef,), String>)
        -> String;
    fn from_closure(&self, make: &rexc::Closure<(), Option<rexc::SharedRef>>) -> String;
    fn announce_token(&self, name: &str);
    async fn name_later(&self, #[rexc(swift = "Token")] token: &rexc::SharedRef) -> String;
    #[rexc(swift = "Token")]
    async fn token_later(&self, name: &str) -> rexc::SharedRef;
    #[rexc(swift = "Token")]
    async fn maybe_token_later(&self, name: Option<&str>) -> Option<rexc::SharedRef>;
    #[rexc(swift = "Token", main_actor)]
    fn token_on_main(&self, name: &str) -> rexc::SharedRef;
    #[rexc(main_actor)]
    fn name_on_main(&self, #[rexc(swift = "Token")] token: &rexc::SharedRef) -> String;
    #[rexc(get)]
    fn described_count(&self) -> i64;
    #[rexc(get, swift = "Token")]
    fn current(&self) -> Option<rexc::SharedRef>;
    #[rexc(event)]
    fn token(#[rexc(swift = "Token")] payload: rexc::SharedRef);
}

#[rexc::module(swift = "MainThread")]
pub trait MainThread {
    #[rexc(main_actor)]
    async fn is_main_thread(&self) -> bool;
    #[rexc(main_actor)]
    async fn set_title(&self, title: &str) -> String;
    #[rexc(main_actor)]
    async fn current_title(&self) -> String;
    #[rexc(main_actor)]
    async fn title_length(&self) -> i64;
    #[rexc(main_actor)]
    fn peek_title(&self) -> String;
    fn occupy_cooperative_pool(&self) -> i64;
    fn release_cooperative_pool(&self, blocked: i64);
}

#[rexc::module(swift = "Shapes", rs)]
pub trait Shapes {
    fn describe(&self, shape: &Shape) -> String;
    fn round_trip(&self, shape: &Shape) -> Shape;
    fn all(&self, shapes: &[Shape]) -> Vec<Shape>;
    fn first(&self, shapes: &[Shape]) -> Option<Shape>;
    fn packed(&self, bytes: Option<&[u8]>) -> Option<Vec<u8>>;
    fn transform(&self, shape: &Shape, change: &rexc::Closure<(Shape,), Shape>) -> Shape;
    async fn later(&self, shape: &Shape) -> Shape;
    fn announce(&self, shape: &Shape);
    #[rexc(event)]
    fn drawn(payload: Shape);
    #[rexc(installed)]
    fn handlers(scale: rexc::Closure<(Shape, f64), Shape>, tag: rexc::Closure<(i64,), String>);
}

/// How far something reaches: a union with a tag, a case of one named value (which crosses as that value, REXC.md
/// 5.4) and a case of two (a record named after the case). Only a type here: a Swift Spec names its implementing class,
/// and the fixture has none for it.
#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Reach {
    Nowhere,
    Start { online: bool },
    Span { from: i32, to: i32 },
}
