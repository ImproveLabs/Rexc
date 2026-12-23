use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::tick_listen::{rust_ticks, tick_subscription};

/// The fixture's listener answers this tick with the next one, emitted while it runs.
const REENTRANT_TICK: i32 = 20;

#[derive(rexc::Union)]
pub enum Scale {
    Idle,
    By(i32),
    Range { low: i32, high: i32 },
}

pub struct WebRust;

#[rexc::constant(typescript)]
pub const WEB_FIXTURE_VERSION: i32 = 7;

#[derive(rexc::Record)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(rexc::Enum)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(rexc::Union)]
pub enum Step {
    Idle,
    By { delta: i32 },
}

#[rexc::listener]
pub trait LiveMountListener: Send + Sync {
    fn changed(&self, value: i32);
}

/// Rust keeps one of these past the call that brings it.
#[rexc::listener]
pub trait WatchListener: Send + Sync {
    fn moved(&self, point: &Point, trail: &[Point]);
    fn named(&self, name: &str, note: Option<&str>);
    fn frame(&self, bytes: Vec<u8>, labels: HashMap<String, i32>);
    fn total(&self, value: u64, axis: Option<Axis>);
    fn ended(&self);
}

static WATCHER: Mutex<Option<Box<dyn WatchListener>>> = Mutex::new(None);

/// Counter object exercised through web `Symbol.dispose`.
pub struct WebCounter {
    value: i32,
}

#[rexc::object]
impl WebCounter {
    #[rexc(get)]
    pub fn value(&self) -> i32 {
        self.value
    }

    pub fn mount(&self, owner: i32, listener: Arc<dyn LiveMountListener>) {
        listener.changed(owner);
    }

    pub fn placement(&self) -> LiveViewOwner {
        LiveViewOwner { owner_id: self.value }
    }

    pub async fn add_later(&self, delta: i32) -> i32 {
        self.value + delta
    }

    pub fn bump(&self) -> i32 {
        self.value.saturating_add(1)
    }
}

/// Pure-Rust logic called from TypeScript through wasm (`REXC_WEB`).
#[rexc::module]
impl WebRust {
    pub fn platform_scale(n: i32) -> String {
        let scale = match n {
            0 => Scale::Idle,
            1 => Scale::Range { low: 1, high: 5 },
            _ => Scale::By(n),
        };
        match WebFixture::get().echo_scale(&scale) {
            Ok(Scale::Idle) => "idle".into(),
            Ok(Scale::By(value)) => value.to_string(),
            Ok(Scale::Range { low, high }) => format!("{low}..{high}"),
            Err(error) => error.code.to_string(),
        }
    }

    /// Optional bytes through the platform half and back, the property included, called from Rust.
    pub fn platform_bytes(data: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let web = WebFixture::get();
        web.set_attachment(web.maybe_reversed(data.as_deref()).expect("maybe_reversed").as_deref()).expect("set");
        web.attachment().expect("get")
    }

    /// Keeps the listener until `unwatch`, in place of the one before it.
    pub fn watch(listener: Box<dyn WatchListener>) {
        *WATCHER.lock().unwrap() = Some(listener);
    }

    /// Calls each method of the kept listener, in order.
    pub fn tell_watcher(name: String) {
        if let Some(watcher) = &*WATCHER.lock().unwrap() {
            watcher.moved(&Point { x: 1, y: 2 }, &[Point { x: 3, y: 4 }]);
            watcher.named(&name, None);
            watcher.named(&name, Some("again"));
            watcher.frame(vec![1, 2, 3], HashMap::from([("one".into(), 1)]));
            watcher.total(1 << 60, Some(Axis::Vertical));
            watcher.ended();
        }
    }

    pub fn unwatch() {
        *WATCHER.lock().unwrap() = None;
    }

    /// Takes the listener for the call alone and fails.
    pub fn refuse_watcher(_listener: Box<dyn WatchListener>) -> Result<i32, UsageError> {
        Err(UsageError::Invalid)
    }

    pub fn combine(a: i32, b: i32) -> i32 {
        a.saturating_add(b)
    }

    pub fn echo_u8(value: u8) -> u8 {
        value
    }

    pub fn echo_u16(value: u16) -> u16 {
        value
    }

    pub fn echo_u32(value: u32) -> u32 {
        value
    }

    pub fn echo_u64(value: u64) -> u64 {
        value
    }

    pub fn echo_i16(value: i16) -> i16 {
        value
    }

    pub fn echo_i64(value: i64) -> i64 {
        value
    }

    pub fn echo_f32(value: f32) -> f32 {
        value
    }

    pub fn echo_f64(value: f64) -> f64 {
        value
    }

    pub fn echo_date(value: rexc::Date) -> rexc::Date {
        value
    }

    pub fn echo_string(value: &str) -> String {
        value.to_string()
    }

    pub fn greet(name: &str) -> String {
        format!("hello, {name}")
    }

    pub fn translate(point: Point, dx: i32, dy: i32) -> Point {
        Point { x: point.x.saturating_add(dx), y: point.y.saturating_add(dy) }
    }

    pub fn axis_name(axis: Axis) -> String {
        match axis {
            Axis::Horizontal => "horizontal".into(),
            Axis::Vertical => "vertical".into(),
        }
    }

    pub fn apply_step(value: i32, step: Step) -> i32 {
        match step {
            Step::Idle => value,
            Step::By { delta } => value.saturating_add(delta),
        }
    }

    pub fn make_counter(start: i32) -> Arc<WebCounter> {
        Arc::new(WebCounter { value: start })
    }

    pub fn emit_fixture_tick(count: i32) {
        rexc::web::emit("WebFixture", "tick", count);
    }

    pub fn begin_rust_tick_listen() {
        *tick_subscription().lock().expect("tick subscription") = Some(
            rexc::web::subscribe_event::<i32, _>("WebFixture", "tick", |result| {
                if let Ok(value) = result {
                    rust_ticks().lock().expect("rust ticks").push(value);
                    // A listener may emit in turn.
                    if value == REENTRANT_TICK {
                        rexc::web::emit("WebFixture", "tick", REENTRANT_TICK + 1);
                    }
                }
            })
            .expect("subscribe tick"),
        );
    }

    pub fn drain_rust_ticks() -> Vec<i32> {
        std::mem::take(&mut *rust_ticks().lock().expect("rust ticks"))
    }

    pub fn end_rust_tick_listen() {
        tick_subscription().lock().expect("tick subscription").take();
    }

    /// Makes a closure that Rust keeps until `let_go_of_closures`: the id JavaScript calls it by.
    pub fn keep_closure(is_async: bool) -> i32 {
        #[cfg(target_arch = "wasm32")]
        return crate::kept::keep(is_async);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = is_async;
            0
        }
    }

    /// Drops or detaches what `keep_closure` kept, leaving a held reference to each when `hold`.
    pub fn let_go_of_closures(detach: bool, hold: bool) {
        #[cfg(target_arch = "wasm32")]
        crate::kept::let_go(detach, hold);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (detach, hold);
    }

    /// Drops the held references: how many could still be called.
    pub fn drop_held_closures() -> i32 {
        #[cfg(target_arch = "wasm32")]
        return crate::kept::drop_held();
        #[cfg(not(target_arch = "wasm32"))]
        0
    }

    /// The Rust functions of kept closures that are still alive.
    pub fn live_closures() -> i32 {
        #[cfg(target_arch = "wasm32")]
        return crate::kept::live();
        #[cfg(not(target_arch = "wasm32"))]
        0
    }

    /// Whether the futures of kept async closures finish or wait.
    pub fn set_closure_gate(open: bool) {
        #[cfg(target_arch = "wasm32")]
        crate::kept::set_gate(open);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = open;
    }

    /// As `pass_closure_to_platform`, with a closure that borrows its arguments.
    pub fn pass_borrowing_closure_to_platform(bytes: &[u8], name: &str) -> i32 {
        #[cfg(target_arch = "wasm32")]
        {
            let visit = rexc::Closure::borrowing(|bytes: &[u8], name: &str| {
                bytes.iter().map(|byte| i32::from(*byte)).sum::<i32>() + name.len() as i32
            });
            assert_eq!(
                visit.call((bytes, name)).expect("call"),
                WebFixture::get().visit_blob(bytes, name, &visit).expect("visit_blob")
            );
            WebFixture::get().visit_blob(bytes, name, &visit).expect("visit_blob")
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (bytes, name);
            0
        }
    }

    /// The web platform calls a Rust closure of two arguments, then one whose only argument is a list.
    pub fn pass_wide_closures_to_platform(values: Vec<i32>) -> i32 {
        #[cfg(target_arch = "wasm32")]
        {
            let scale = rexc::Closure::new(|value: i32, by: i32| value * by);
            let total = rexc::Closure::new(|values: Vec<i32>| values.iter().sum::<i32>());
            WebFixture::get().run_wide_callbacks(&values, &scale, &total).expect("run_wide_callbacks")
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = values;
            0
        }
    }

    /// Rust calls the JavaScript closure the web host keeps as `id` with a list.
    pub fn call_list_closure(id: i32, values: Vec<i32>) -> i32 {
        #[cfg(target_arch = "wasm32")]
        {
            rexc::Closure::<(Vec<i32>,), i32>::from_id(id as u64).call((values,)).expect("call")
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (id, values);
            0
        }
    }

    /// Rust creates a closure, passes it to the web platform, then drops it.
    pub fn pass_closure_to_platform() -> i32 {
        #[cfg(target_arch = "wasm32")]
        {
            let closure = rexc::Closure::new(|n: i32| n.saturating_add(1));
            let result = WebFixture::get().run_callback(&closure).expect("run_callback");
            drop(closure);
            result
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            0
        }
    }
}

#[rexc::module(web = "WebFixturePlatform")]
pub trait WebFixture {
    fn echo_scale(&self, scale: &Scale) -> Scale;
    fn add(&self, a: i32, b: i32) -> i32;
    fn echo(&self, text: &str) -> String;
    fn reversed(&self, data: &[u8]) -> Vec<u8>;
    fn maybe_reversed(&self, data: Option<&[u8]>) -> Option<Vec<u8>>;
    fn maybe(&self, value: Option<i32>) -> Option<i32>;
    fn sorted(&self, values: &[i32]) -> Vec<i32>;
    fn flip(&self, value: bool) -> bool;
    #[rexc(get)]
    fn label(&self) -> String;
    #[rexc(get, set)]
    fn caption(&self) -> String;
    #[rexc(get, set)]
    fn attachment(&self) -> Option<Vec<u8>>;
    async fn delayed(&self, ms: i32) -> i32;
    async fn echo_owner(&self, owner: &OwnerUsageRow) -> OwnerUsageRow;
    async fn echo_delayed(&self, text: &str) -> String;
    fn run_callback(&self, f: &rexc::Closure<(i32,), i32>) -> i32;
    fn visit_blob(&self, bytes: &[u8], name: &str, visit: &rexc::Closure<(&[u8], &str), i32>) -> i32;
    fn run_wide_callbacks(
        &self,
        values: &[i32],
        scale: &rexc::Closure<(i32, i32), i32>,
        total: &rexc::Closure<(Vec<i32>,), i32>,
    ) -> i32;
    fn touch_buffer(&self, buffer: &rexc::RexcBuffer) -> i32;
    fn activity_label(&self, activity: rexc::ActivityId) -> String;
    fn shared_kind(&self, value: &rexc::SharedRef) -> String;
    #[rexc(event)]
    fn tick(count: i32);
}

#[derive(rexc::Record)]
pub struct LiveViewOwner {
    pub owner_id: i32,
}

#[rexc::record]
pub struct OwnerUsageRow {
    pub display_name: String,
    pub last_seen: Option<i32>,
    pub axis: Axis,
    pub bytes: Vec<u8>,
}

#[derive(rexc::Union)]
#[rexc(tag = "kind")]
pub enum UsageChange {
    ClearAll,
    SetOwner(OwnerUsageRow),
    MoveBy { delta_x: i32, next_axis: Axis },
}

#[derive(rexc::ErrorCodes)]
pub enum UsageError {
    #[rexc(code = "ERR_INVALID_OWNER", message = "Invalid owner.")]
    Invalid,
}

#[derive(rexc::Record)]
pub struct CounterBox {
    pub item: Arc<WebCounter>,
    pub more: Vec<Option<Arc<WebCounter>>>,
}

#[derive(rexc::Union)]
#[rexc(tag = "kind")]
pub enum CounterState {
    Empty,
    Full { item: Arc<WebCounter> },
    Group(CounterBox),
}

#[derive(rexc::Record)]
pub struct CounterIndex {
    pub rows: HashMap<String, CounterBox>,
}

pub struct WorkspaceShell;

#[rexc::module]
impl WorkspaceShell {
    pub fn echo_counters(items: Vec<Arc<WebCounter>>) -> Vec<Arc<WebCounter>> {
        items
    }

    pub fn echo_boxes(rows: HashMap<String, CounterBox>) -> HashMap<String, CounterBox> {
        rows
    }

    pub fn echo_index(index: CounterIndex) -> CounterIndex {
        index
    }

    pub fn owned_counter(n: i32) -> WebCounter {
        WebCounter { value: n }
    }

    pub fn echo_box(value: CounterBox) -> CounterBox {
        value
    }

    pub async fn boxed_counter(n: i32) -> CounterBox {
        CounterBox { item: WebRust::make_counter(n), more: vec![None, Some(WebRust::make_counter(n + 1))] }
    }

    pub async fn echo_state(state: CounterState) -> CounterState {
        state
    }

    pub fn extension_usage() -> HashMap<String, OwnerUsageRow> {
        HashMap::from([(
            "sample".into(),
            OwnerUsageRow { display_name: "Rexc".into(), last_seen: None, axis: Axis::Vertical, bytes: vec![1, 2] },
        )])
    }

    pub fn nested(
        rows: Option<HashMap<String, Vec<Option<OwnerUsageRow>>>>,
    ) -> Option<HashMap<String, Vec<Option<OwnerUsageRow>>>> {
        rows
    }

    pub async fn read_counter(counter: &WebCounter) -> i32 {
        counter.value()
    }

    pub async fn validate_owner(owner: &OwnerUsageRow) -> Result<(), UsageError> {
        if owner.display_name.is_empty() {
            Err(UsageError::Invalid)
        } else {
            Ok(())
        }
    }

    pub async fn apply_change(change: UsageChange) -> UsageChange {
        change
    }

    pub async fn delayed_owner(owner: &OwnerUsageRow) -> String {
        let echoed = WebFixture::get().echo_owner(owner).await.unwrap();
        let value = rexc::AsyncCall::ready(Ok(echoed.display_name)).await.unwrap();
        WebFixture::get().echo_delayed(&value).await.unwrap()
    }
}
