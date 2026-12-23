// Converted by rexc-convert from the class-first manifests: edit it freely.

pub use rexc_shared_types::types::{Anchor, Placement};

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Blob {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct KeyEvent {
    pub code: i32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Prompt {
    pub question: String,
    pub consent: Consent,
    pub previous: Option<Consent>,
    pub history: Vec<Consent>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Sizes {
    pub small: u8,
    pub medium: u16,
    pub large: u32,
    pub maybe: Option<u16>,
    pub many: Vec<u32>,
    pub named: std::collections::HashMap<String, u8>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Tick {
    pub count: i32,
    pub label: String,
    pub at: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct WindowId {
    pub value: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, rexc::Enum)]
pub enum Mode {
    Fast,
    Slow,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Aim {
    At(Target),
    Toward { target: Target, previous: Option<Target>, path: Vec<Target> },
    Away,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Change {
    Opened { id: i32, title: String },
    Launched { id: i32, title: String },
    Placed(Option<f64>),
    Count(i32),
    Total(i32),
    Suspended(WindowId),
    Forget(WindowId),
    Paused(String),
    Resumed(String),
    Answered(Consent),
    Asked(Prompt),
    Moved(Placement),
    Docked { to: Anchor, from: Option<Anchor> },
    Closed,
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Consent {
    Granted,
    Denied { reason: String, retry: bool },
    Later(i32),
}

#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Target {
    Index(i32),
    At { x: f64, y: f64 },
    None,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct ActivityChange {
    pub activity: rexc::ActivityId,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Offset {
    pub dx: f64,
    pub dy: f64,
}

#[derive(rexc::ErrorCodes)]
pub enum ClipboardError {
    /// No clipboard entry named {name}
    #[rexc(code = "ERR_CLIPBOARD_ENTRY")]
    Missing { name: String, retry_after_ms: u32 },
    #[rexc(code = "ERR_CLIPBOARD_BUSY")]
    Busy { message: String, history: Vec<String> },
}

#[rexc::module(kotlin = "rexc.extra.ClipboardModule")]
pub trait Clipboard {
    fn write(&self, value: &str);
    fn read(&self) -> String;
    #[rexc(throws(ClipboardError), rs)]
    fn entry(&self, name: &str) -> String;
    #[rexc(throws(ClipboardError), rs)]
    async fn entry_later(&self) -> String;
}

#[rexc::module(kotlin = "rexc.extra.PlacementsModule")]
pub trait Placements {
    fn nudge(&self, placement: &Placement, dx: f64) -> Placement;
    fn anchors(&self) -> Vec<Anchor>;
}

#[rexc::module(kotlin = "rexc.test.AdderModule")]
pub trait Adder {
    fn add(&self, a: i32, b: i32) -> i32;

    #[rexc(js)]
    fn bump_from_js(&self);

    #[rexc(rs)]
    fn bump_from_rust(&self, by: i32) -> i32;

    #[rexc(event, rs)]
    fn rust_tick(by: i32);

    #[rexc(event, js)]
    fn js_tick(value: i32);
}

#[rexc::module(kotlin = "rexc.test.BufferModule")]
pub trait RexcBuffers {
    fn frame(&self) -> rexc::RexcBuffer;
    fn exchange(&self, tick: i32);
    fn allocated_bytes(&self) -> i64;
    fn reset_checks(&self);
    fn checked(&self) -> i32;
    fn errors(&self) -> i32;
    fn first_error(&self) -> String;
    fn touch(&self, buffer: &rexc::RexcBuffer, offset: i32, value: i32) -> rexc::RexcBuffer;
    fn sum(&self, buffer: &rexc::RexcBuffer, stride: i32) -> i64;
    fn last_address(&self) -> i64;
    fn echo(&self, buffer: &rexc::RexcBuffer) -> rexc::RexcBuffer;
    fn echo_bytes(&self, data: &[u8]) -> Vec<u8>;
    fn take(&self, buffer: &rexc::RexcBuffer);
    async fn sum_later(&self, buffer: &rexc::RexcBuffer) -> i32;
    fn nop(&self, value: i32);
    fn exchange_bytes(&self, commands: &[u8], tick: i32) -> Vec<u8>;
    fn close_frame(&self);
    fn fresh_frame(&self) -> rexc::RexcBuffer;
    async fn frame_later(&self) -> rexc::RexcBuffer;
    async fn frame_now(&self) -> rexc::RexcBuffer;
    async fn closed_later(&self) -> rexc::RexcBuffer;
    fn forget_frame(&self);
    fn frame_collected(&self) -> bool;
    fn view_status(&self, buffer: &rexc::RexcBuffer) -> String;
    fn stale_view(&self, buffer: &rexc::RexcBuffer) -> String;
    fn wrist_view(&self, buffer: &rexc::RexcBuffer) -> String;
    fn with_frame(&self, through: &rexc::Closure<(rexc::RexcBuffer, i32), i32>, tick: i32) -> i32;
    fn with_frames(&self, through: &rexc::Closure<(Vec<rexc::RexcBuffer>,), i32>) -> i32;
    async fn with_frame_later(&self, through: &rexc::AsyncClosure<(rexc::RexcBuffer,), i32>) -> i32;
}

#[rexc::module(kotlin = "rexc.test.ChangesModule")]
pub trait Changes {
    #[rexc(rs)]
    fn echo(&self, change: &Change) -> Change;
    #[rexc(rs)]
    fn relay(&self, change: &Change, through: &rexc::Closure<(Change,), Change>) -> Change;
    #[rexc(rs)]
    fn announce(&self, change: &Change);
    #[rexc(rs)]
    fn aim(&self, aim: &Aim) -> Aim;
    fn place(&self, placement: &Placement) -> Placement;
    fn reanchor(&self, placement: &Placement, through: &rexc::Closure<(Placement,), Anchor>) -> Placement;
    fn sizes(&self, sizes: &Sizes) -> Sizes;
    fn past_sizes(&self) -> Sizes;
    fn seen(&self) -> i32;
    #[rexc(get, set, rs)]
    fn last(&self) -> Option<Change>;
    #[rexc(event, rs)]
    fn change(payload: Change);
    #[rexc(event)]
    fn placed(payload: Placement);
}

#[rexc::module(kotlin = "rexc.test.RexcTestModule")]
pub trait RexcTest {
    fn add(&self, a: i32, b: i32) -> i32;
    fn scale(&self, x: f64, by: f64) -> f64;
    fn is_even(&self, n: i64) -> bool;
    fn greet(&self, name: &str) -> String;
    fn maybe_greet(&self, name: Option<&str>) -> Option<String>;
    fn centroid(&self, points: &[Point]) -> Point;
    fn describe(&self, mode: Mode, target: &Target) -> String;
    fn pick(&self, index: i32) -> Target;
    async fn double_later(&self, x: i32, delay_ms: i64) -> i32;
    async fn fail(&self, code: &str) -> i32;
    async fn hang(&self) -> i32;
    async fn triple_later(&self, x: i32, delay_ms: i64) -> i32;
    async fn await_closure(&self, f: &rexc::AsyncClosure<(i32,), i32>, x: i32, timeout_ms: i64) -> String;
    async fn relay(&self, f: &rexc::AsyncClosure<(i32,), i32>, x: i32) -> i32;
    fn on_async(&self, handler: &rexc::AsyncClosure<(i32,), i32>);
    async fn call_async_handler(&self, x: i32) -> String;
    async fn await_text(&self, f: &rexc::AsyncClosure<(String,), String>, text: &str) -> i32;
    fn text_length(&self, f: &rexc::Closure<(String,), i32>, text: &str) -> i32;
    fn sum_ints(&self, values: &[i32]) -> i64;
    fn sum_longs(&self, values: &[i64]) -> i64;
    fn sum_floats(&self, values: &[f32]) -> f64;
    fn sum_doubles(&self, values: &[f64]) -> f64;
    fn count_true(&self, values: &[bool]) -> i32;
    fn scale_all(&self, label: &str, values: &[f64], factor: i32) -> String;
    #[rexc(name = "emitTick")]
    fn send_tick(&self, count: i32);
    fn echo_tick(&self, tick: &Tick) -> Tick;
    fn thread_name(&self) -> String;
    fn clipboard_text(&self) -> Option<String>;
    fn checksum(&self, bytes: &[u8]) -> i64;
    fn reversed_bytes(&self, bytes: &[u8]) -> Vec<u8>;
    fn maybe_reversed(&self, bytes: Option<&[u8]>) -> Option<Vec<u8>>;
    async fn maybe_reversed_later(&self, bytes: Option<&[u8]>) -> Option<Vec<u8>>;
    fn maybe_lists(
        &self,
        ints: Option<&[i32]>,
        longs: Option<&[i64]>,
        floats: Option<&[f32]>,
        doubles: Option<&[f64]>,
        flags: Option<&[bool]>,
    ) -> String;
    fn maybe_ints(&self, count: i32) -> Option<Vec<i32>>;
    fn blob_size(&self, blob: &Blob) -> i32;
    fn make_blob(&self, name: &str, size: i32) -> Blob;
    fn totals(&self, scores: &std::collections::HashMap<String, Vec<i32>>) -> std::collections::HashMap<String, i32>;
    fn point_count(&self, points: &[Point], label: &str) -> String;
    fn many_points(&self, count: i32) -> Vec<Point>;
    fn on_key(&self, handler: &rexc::Closure<(KeyEvent,), bool>);
    fn press_key(&self, code: i32) -> bool;
    fn press_key_on_thread(&self, code: i32) -> String;
    fn forget_key_handler(&self);
    fn on_int(&self, handler: &rexc::Closure<(i32,), i32>);
    fn on_primitive(&self, handler: &rexc::Closure<(i32,), i32>);
    fn on_action(&self, handler: &rexc::Closure<(), ()>);
    fn on_ready(&self, handler: &rexc::Closure<(), bool>);
    fn on_rekey(&self, handler: &rexc::Closure<(KeyEvent,), KeyEvent>);
    fn press_primitive(&self, code: i32) -> i32;
    fn primitives(
        &self,
        f: &rexc::Closure<(i32,), i32>,
        mix: &rexc::Closure<(i32, i64, f32, f64, bool), f64>,
        action: &rexc::Closure<(), ()>,
        float_of: &rexc::Closure<(i64,), f32>,
        test: &rexc::Closure<(f64,), bool>,
    ) -> String;
    fn twice(&self, f: &rexc::Closure<(i32,), i32>, x: i32) -> i32;
    fn map_points(&self, points: &[Point], transform: &rexc::Closure<(Point,), Point>) -> Vec<Point>;
    fn each(&self, labels: &[String], visit: &rexc::Closure<(i32, String), ()>) -> i32;
    fn spread(&self, join: &rexc::Closure<(i32, i64, f64, bool, String, f32, Vec<i32>, Point), String>) -> String;
    fn map_target(&self, target: &Target, transform: &rexc::Closure<(Target,), Target>) -> Target;
    fn map_bytes(&self, bytes: &[u8], transform: &rexc::Closure<(Vec<u8>,), Vec<u8>>) -> Vec<u8>;
    fn visit_blob(&self, bytes: &[u8], name: &str, times: i32, visit: &rexc::Closure<(&[u8], &str, i32), i32>) -> i32;
    fn fail_now(&self, code: &str) -> i32;
    fn fail_plain(&self, message: &str) -> i32;
    #[rexc(kotlin = "rexc.test.Token")]
    fn make_token(&self, name: &str) -> rexc::SharedRef;
    #[rexc(kotlin = "rexc.test.Token")]
    async fn token_later(&self, name: &str) -> rexc::SharedRef;
    #[rexc(kotlin = "rexc.test.Token")]
    fn maybe_token(&self, name: Option<&str>) -> Option<rexc::SharedRef>;
    fn token_name(&self, #[rexc(kotlin = "rexc.test.Token")] token: Option<&rexc::SharedRef>) -> String;
    fn with_token(
        &self,
        name: &str,
        #[rexc(kotlin = "rexc.test.Token")] r#use: &rexc::Closure<(rexc::SharedRef,), String>,
    ) -> String;
    fn from_closure(&self, make: &rexc::Closure<(), Option<rexc::SharedRef>>) -> String;
    #[rexc(name = "emitToken")]
    fn send_token(&self, name: &str);
    fn hold(&self, value: Option<&rexc::SharedRef>);
    fn held(&self) -> Option<rexc::SharedRef>;
    fn describe_object(&self, value: &rexc::SharedRef) -> String;
    fn block_for(&self, ms: i32) -> i32;
    #[rexc(get, set)]
    fn counter(&self) -> i32;
    #[rexc(get)]
    fn title(&self) -> String;
    #[rexc(get, set, kotlin = "rexc.test.Token")]
    fn current_token(&self) -> Option<rexc::SharedRef>;
    #[rexc(get, set)]
    fn attachment(&self) -> Option<Vec<u8>>;
    #[rexc(event, observed)]
    fn tick(payload: Tick);
    #[rexc(event)]
    fn token(#[rexc(kotlin = "rexc.test.Token")] payload: rexc::SharedRef);
    #[rexc(installed)]
    fn profiles(create: rexc::Closure<(KeyEvent,), bool>, release: rexc::Closure<(i64,), ()>);
    #[rexc(installed)]
    fn installed_int(run: rexc::Closure<(i32,), i32>);
    fn has_profiles(&self) -> bool;
    fn create_profile(&self, code: i32, name: &str) -> bool;
    fn release_profile(&self, id: i64);
    fn has_installed_int(&self) -> bool;
    fn call_installed_int(&self, x: i32) -> i32;
}

#[rexc::module(kotlin = "dev.improve.rexc.extra.ActivityServicesModule")]
pub trait ActivityServices {
    fn activities(&self) -> Vec<rexc::ActivityId>;
    fn describe(&self, activity: rexc::ActivityId) -> String;
    fn environment(&self) -> String;
    fn front(&self) -> String;
    fn react_package(&self) -> String;
    #[rexc(event)]
    fn activity_change(payload: ActivityChange);
}

#[rexc::module(kotlin = "dev.improve.rexc.extra.UptimeModule")]
pub trait Uptime {
    fn uptime_millis(&self) -> i64;
    fn length(&self, offset: &Offset) -> f64;
}

/// How far something reaches: a union with a tag, a case of one named value (which crosses as that value, REXC.md
/// 5.4) and a case of two (a record named after the case).
#[derive(Debug, Clone, PartialEq, rexc::Union)]
pub enum Reach {
    Nowhere,
    Start { online: bool },
    Span { from: i32, to: i32 },
}

/// A module no Kotlin class implements yet: its Spec pins the texts of [`Reach`].
#[rexc::module(kotlin = "rexc.test.ReachModule")]
pub trait Reaches {
    fn widen(&self, reach: &Reach) -> Reach;
}
