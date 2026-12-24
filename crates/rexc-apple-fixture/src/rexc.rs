//! The modules the end-to-end tests call, declared in Rust (REXC.md, section 5). `rexc-codegen generate` writes their
//! Swift Specs and types into `rexc-apple/Sources/RexcAppleFixture/rexc-apple-fixture` (`[package.metadata.rexc]`), and the Swift
//! classes in `rexc-apple/Sources/RexcAppleFixture` implement them.

/// How `Clipboard::format` sees a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, rexc::Enum)]
pub enum ClipFormat {
    Plain,
    Rich,
}
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct ClipboardChange {
    pub text: String,
    pub count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, rexc::Record)]
pub struct ClipItem {
    pub text: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Item {
    pub id: i64,
    pub name: String,
    pub quantity: u32,
    pub condition: Condition,
    pub tags: Vec<String>,
    pub location: Option<Location>,
    pub photo: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Location {
    pub aisle: String,
    pub shelf: i32,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Stock {
    pub items: Vec<Item>,
    pub by_aisle: std::collections::HashMap<String, Vec<i64>>,
    pub last_change: Option<Change>,
    pub weight_kg: f64,
    pub reviews: Vec<Review>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, rexc::Enum)]
pub enum Condition {
    New,
    Used,
    NeedsRepair,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Change {
    Added(Item),
    Removed(i64),
    Moved { id: i64, to: Location },
    Reviewed(Review),
    Rated { id: i64, review: Review },
    Cleared,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Review {
    Approved,
    Rejected { reason: String, again: bool },
    Pending(i32),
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

#[rexc::module(swift = "RexcBuffers")]
pub trait RexcBuffers {
    fn frame(&self) -> rexc::RexcBuffer;
    fn exchange(&self, tick: i32);
    fn reset_checks(&self);
    fn checked(&self) -> i64;
    fn errors(&self) -> i64;
    fn first_error(&self) -> String;
    fn swift_driven(&self, frames: i64, start: i64, step: u64, context: u64, snapshot: bool) -> i64;
    fn no_call(&self, buffer: &rexc::RexcBuffer, frames: i64, start: i64) -> i64;
    fn touch(&self, buffer: &rexc::RexcBuffer, offset: i64, value: u8) -> rexc::RexcBuffer;
    fn sum(&self, buffer: &rexc::RexcBuffer, stride: i64) -> i64;
    fn last_address(&self) -> i64;
    fn echo(&self, buffer: &rexc::RexcBuffer) -> rexc::RexcBuffer;
    fn echo_bytes(&self, data: &[u8]) -> Vec<u8>;
    fn maybe_bytes(&self, data: Option<&[u8]>) -> Option<Vec<u8>>;
    async fn maybe_bytes_later(&self, data: Option<&[u8]>) -> Option<Vec<u8>>;
    #[rexc(get, set)]
    fn attachment(&self) -> Option<Vec<u8>>;
    fn take(&self, buffer: &rexc::RexcBuffer);
    fn nop(&self, value: i32);
    async fn sum_later(&self, buffer: &rexc::RexcBuffer) -> i64;
    fn exchange_bytes(&self, commands: &[u8], tick: i32) -> Vec<u8>;
    fn close_frame(&self);
    fn fresh_frame(&self) -> rexc::RexcBuffer;
    async fn frame_later(&self) -> rexc::RexcBuffer;
    async fn closed_later(&self) -> rexc::RexcBuffer;
    fn forget_frame(&self);
    fn frame_released(&self) -> bool;
    fn live_blocks(&self) -> i64;
    fn view_status(&self, buffer: &rexc::RexcBuffer) -> String;
    fn stale_view(&self, buffer: &rexc::RexcBuffer) -> String;
    fn wrist_view(&self, buffer: &rexc::RexcBuffer) -> String;
    fn phase_checks(&self, step: u64, context: u64) -> String;
    fn bench_swift(&self, n: i64) -> String;
}

#[rexc::module(swift = "BuildInfo")]
pub trait BuildInfo {
    #[rexc(get)]
    fn swift_language_mode(&self) -> i32;
}

#[rexc::module(swift = "Callbacks")]
pub trait Callbacks {
    fn map(&self, items: &[String], transform: &rexc::Closure<(String,), String>) -> Vec<String>;
    fn adjust(&self, item: &ClipItem, change: &rexc::Closure<(ClipItem, i64), ClipItem>) -> ClipItem;
    fn count(&self, limit: i64, report: &rexc::Closure<(i64,), ()>);
    fn store(&self, transform: &rexc::Closure<(String,), String>);
    fn call_stored(&self, text: &str) -> String;
    fn release_stored(&self);
    fn iterate(&self, times: i64, start: i64, step: &rexc::Closure<(i64,), i64>) -> i64;
    async fn map_async(&self, text: &str, transform: &rexc::AsyncClosure<(String,), String>) -> String;
    fn spread(&self, join: &rexc::Closure<(i32, i64, f64, bool, String, f32, Vec<i32>, Vec<u8>), String>) -> String;
    fn mix(&self, times: i64, f: &rexc::Closure<(i32, i64, f32, f64, bool), f64>) -> f64;
    fn visit_blob(&self, bytes: &[u8], name: &str, times: i32, visit: &rexc::Closure<(&[u8], &str, i32), i32>) -> i32;
    fn sum_known(&self, times: i64, f: &rexc::Closure<(i64,), Option<f64>>) -> f64;
    fn twice(&self, value: i64) -> i64;
    #[rexc(installed)]
    fn profiles(create: rexc::Closure<(ClipItem,), bool>, release: rexc::Closure<(i64,), ()>);
    #[rexc(installed)]
    fn stepper(step: rexc::Closure<(i64,), i64>);
    #[rexc(installed)]
    fn async_hook(run: rexc::AsyncClosure<(String,), String>);
    fn has_profiles(&self) -> bool;
    fn create_profile(&self, item: &ClipItem) -> bool;
    fn release_profile(&self, id: i64);
    fn has_stepper(&self) -> bool;
    fn step_installed(&self, value: i64) -> i64;
    fn iterate_installed(&self, times: i64, start: i64) -> i64;
    fn iterate_installed_lookup(&self, times: i64, start: i64) -> i64;
    async fn run_async_hook(&self, text: &str) -> String;
}

#[derive(rexc::ErrorCodes)]
pub enum ClipboardError {
    #[rexc(code = "ERR_CLIPBOARD_EMPTY")]
    Empty { message: String, attempts: u32 },
    /// Nothing to pick
    #[rexc(code = "ERR_NOTHING_TO_PICK")]
    NothingToPick { delay_ms: i64 },
}

#[rexc::module(swift = "Clipboard")]
pub trait Clipboard {
    fn add(&self, a: i64, b: i64) -> i64;
    fn scale(&self, value: f64, factor: f32) -> f64;
    fn read(&self) -> Option<String>;
    fn write(&self, text: &str);
    fn echo(&self, text: &str) -> String;
    fn round_trip(&self, item: &ClipItem) -> ClipItem;
    fn noop(&self);
    fn store(&self, item: &ClipItem) -> i64;
    fn items(&self, tag: Option<&str>) -> Vec<ClipItem>;
    fn format(&self, text: &str) -> ClipFormat;
    #[rexc(throws(ClipboardError))]
    fn must_read(&self) -> String;
    #[rexc(throws(ClipboardError))]
    async fn pick(&self, delay_ms: i64) -> String;
    async fn clear(&self);
    fn simulate_java_script_listener(&self, event: &str, listening: bool);
    fn clear_and_notify(&self);
    #[rexc(get)]
    fn ready(&self) -> bool;
    #[rexc(get)]
    fn change_count(&self) -> i64;
    #[rexc(get)]
    fn cancellations(&self) -> i64;
    #[rexc(get)]
    fn hooks(&self) -> Vec<String>;
    /// Sent by `write`, with the new text and the number of writes so far.
    #[rexc(event, observed)]
    fn changed(payload: ClipboardChange);
    /// Sent by `clear_and_notify`.
    #[rexc(event, observed)]
    fn cleared();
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
    fn from_closure(&self, #[rexc(swift = "Token")] make: &rexc::Closure<(), Option<rexc::SharedRef>>) -> String;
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

#[rexc::module(swift = "Inventory", rs)]
pub trait Inventory {
    fn apply(&self, change: &Change) -> Stock;
    fn condition(&self, id: i64) -> Option<Condition>;
    fn echo(&self, stock: &Stock) -> Stock;
    fn echo_json(&self, value: &rexc::JsonValue) -> rexc::JsonValue;
    fn echo_limits(&self, limits: &rexc::JsOption<rexc::OrderedMap<i32>>) -> rexc::JsOption<rexc::OrderedMap<i32>>;
    #[rexc(event)]
    fn changed(payload: Change);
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
    fn transform(&self, shape: &Shape, change: &rexc::Closure<(Shape,), Shape>) -> Shape;
    async fn later(&self, shape: &Shape) -> Shape;
    fn announce(&self, shape: &Shape);
    #[rexc(event)]
    fn drawn(payload: Shape);
}

#[rexc::module(swift = "Leaks", rs)]
pub trait Leaks {
    fn pass(
        &self,
        times: i64,
        buffer: &rexc::RexcBuffer,
        change: &rexc::Closure<(rexc::RexcBuffer,), rexc::RexcBuffer>,
    ) -> i64;
    fn refuse(&self, first: &rexc::RexcBuffer, second: &rexc::RexcBuffer, call: &rexc::Closure<(i64,), i64>);
    fn refuse_direct(&self, first: &rexc::RexcBuffer, second: &rexc::RexcBuffer);
    async fn refuse_later(
        &self,
        first: &rexc::RexcBuffer,
        second: &rexc::RexcBuffer,
        call: &rexc::Closure<(i64,), i64>,
    );
    #[rexc(main_actor)]
    fn on_main(&self, label: &str, buffer: &rexc::RexcBuffer) -> i64;
    #[rexc(main_actor)]
    fn on_main_direct(&self, buffer: &rexc::RexcBuffer) -> i64;
    fn send(&self, times: i64);
    async fn run(&self, text: &str, hook: &rexc::AsyncClosure<(String,), String>) -> String;
    async fn run_cancelled(&self, after: i64, hook: &rexc::AsyncClosure<(String,), String>) -> String;
    #[rexc(event)]
    fn frame(payload: rexc::RexcBuffer);
}
