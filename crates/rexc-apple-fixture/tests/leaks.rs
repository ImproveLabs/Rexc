//! What repeated hand-overs leave alive: every buffer and closure that crossed is counted, and none may stay. Its main
//! thread runs a CFRunLoop (`harness = false`, as `main_actor.rs`), for the members that run on the main actor.
use rexc::rexc_buffer::RegionExt;
use rexc::{block_on, AsyncClosure, Closure, RexcBuffer};
use rexc_apple_fixture::Leaks;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const TIMES: usize = 200;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRunLoopRun();
}

/// How many checks found something left: each is reported, and the test fails at the end.
static LEAKS: AtomicUsize = AtomicUsize::new(0);

/// Counts the closures that own one.
#[derive(Clone)]
struct Owned(#[allow(dead_code)] Arc<()>);

/// Runs `body` with a value for its closures to own, and checks that neither a buffer nor a closure outlives it.
fn leaves_nothing(what: &str, body: impl FnOnce(&Owned)) {
    let blocks = RexcBuffer::live_blocks();
    let owned = Owned(Arc::new(()));
    body(&owned);
    // Swift lets go of a finished async call's arguments a moment after it completed it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (RexcBuffer::live_blocks(), Arc::strong_count(&owned.0)) != (blocks, 1)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let left = (RexcBuffer::live_blocks() as i64 - blocks as i64, Arc::strong_count(&owned.0) - 1);
    println!("{what}: {} buffers and {} closures left", left.0, left.1);
    if left != (0, 0) {
        LEAKS.fetch_add(1, Ordering::Relaxed);
    }
}

fn buffer(first: u8) -> RexcBuffer {
    let buffer = RexcBuffer::allocate(64).unwrap();
    buffer.bytes().write(0, &[first]).unwrap();
    buffer
}

fn first(buffer: &RexcBuffer) -> u8 {
    let mut byte = [0];
    buffer.bytes().read(0, &mut byte).unwrap();
    byte[0]
}

fn checks() {
    let module = Leaks::get();

    leaves_nothing("a closure's buffers", |owned| {
        let owned = owned.clone();
        let change = Closure::new(move |buffer: RexcBuffer| {
            let _ = &owned;
            buffer
        });
        assert_eq!(module.pass(TIMES as i64, &buffer(1), &change).unwrap(), TIMES as i64);
    });

    leaves_nothing("refused calls", |owned| {
        let closed = buffer(0);
        closed.close();
        for _ in 0..TIMES {
            let owned = owned.clone();
            let call = Closure::new(move |value: i64| {
                let _ = &owned;
                value
            });
            let other = buffer(0);
            assert_eq!(module.refuse(&closed, &other, &call).unwrap_err().code, "ERR_REXC_BUFFER_CLOSED");
            assert_eq!(module.refuse_direct(&closed, &other).unwrap_err().code, "ERR_REXC_BUFFER_CLOSED");
            let later = block_on(module.refuse_later(&closed, &other, &call));
            assert_eq!(later.unwrap_err().code, "ERR_REXC_BUFFER_CLOSED");
        }
    });

    leaves_nothing("calls on the main thread", |_| {
        for index in 0..TIMES {
            // The caller's buffer is gone before the members run.
            let (value, direct) = {
                let buffer = buffer(index as u8);
                (module.on_main("four", &buffer), module.on_main_direct(&buffer))
            };
            assert_eq!(block_on(value).unwrap(), index as i64 % 256 + 4);
            assert_eq!(block_on(direct).unwrap(), index as i64 % 256);
        }
    });

    // One payload for several listeners: each takes its own reference.
    leaves_nothing("an event's buffers", |owned| {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::new(AtomicUsize::new(0));
        let listeners: Vec<_> = (0..3)
            .map(|index| {
                let (kept, heard, owned) = (kept.clone(), heard.clone(), owned.clone());
                module
                    .on_frame(move |payload| {
                        let _ = &owned;
                        let payload = payload.unwrap();
                        heard.fetch_add(1, Ordering::Relaxed);
                        if index == 0 {
                            kept.lock().unwrap().push(payload);
                        }
                    })
                    .unwrap()
            })
            .collect();
        module.send(TIMES as i64).unwrap();
        assert_eq!(heard.load(Ordering::Relaxed), 3 * TIMES);
        for (index, buffer) in kept.lock().unwrap().drain(..).enumerate() {
            assert_eq!(first(&buffer), index as u8, "a listener's buffer stays its own");
        }
        drop(listeners);
    });

    leaves_nothing("closures whose future nothing finishes", |owned| {
        for _ in 0..TIMES {
            let owned = owned.clone();
            let hook = AsyncClosure::new(move |_: String| {
                let owned = owned.clone();
                async move {
                    let _owned = owned;
                    std::future::pending::<rexc::Result<String>>().await
                }
            });
            assert_eq!(block_on(module.run("x", &hook)).unwrap_err().code, "ERR_REXC_CANCELLED");
        }
    });

    // Dropping the call cancels the Swift task, which cancels the closure's future in turn.
    leaves_nothing("futures of dropped calls", |owned| {
        for _ in 0..TIMES {
            let gate = Arc::new(Gate::default());
            let hook = gate.hook(owned);
            let call = module.run("x", &hook);
            gate.wait_until_polled();
            drop(call);
        }
    });

    leaves_nothing("a cancelled task", |owned| {
        // Cancelled before the closure is called, or while its future waits: nothing ever opens the gate.
        let mut polled = 0;
        for after in [0, 0, 0, 20_000, 20_000, 20_000] {
            let gate = Arc::new(Gate::default());
            let hook = gate.hook(owned);
            assert_eq!(block_on(module.run_cancelled(after, &hook)).unwrap(), "cancelled");
            polled += usize::from(gate.state.lock().unwrap().polled);
        }
        assert!(polled >= 3, "a call was cancelled before it began each time");

        // A closure that takes no notice: the result it had ready before the cancel stands.
        let ready = AsyncClosure::new(|text: String| async move { Ok(text) });
        assert_eq!(block_on(module.run_cancelled(20_000, &ready)).unwrap(), "x");
    });

    leaves_nothing("a cancel that meets the result", |owned| {
        let (mut cancelled, mut finished) = (0, 0);
        for round in 0..TIMES * 5 {
            let gate = Arc::new(Gate::default());
            let hook = gate.hook(owned);
            let opener = std::thread::spawn({
                let gate = gate.clone();
                move || {
                    std::thread::sleep(std::time::Duration::from_micros(50 + round as u64 % 100));
                    gate.open();
                }
            });
            match &*block_on(module.run_cancelled(100, &hook)).unwrap() {
                "cancelled" => cancelled += 1,
                "open" => finished += 1,
                other => panic!("{other}"),
            }
            opener.join().unwrap();
        }
        println!("{cancelled} calls were cancelled and {finished} finished first");
    });
}

/// What a closure's future waits for, until `open`: it keeps the future's waker, as a socket or a timer does.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
}

#[derive(Default)]
struct GateState {
    open: bool,
    polled: bool,
    waker: Option<std::task::Waker>,
}

impl Gate {
    /// A closure whose future owns `owned` while it waits for the gate.
    fn hook(self: &Arc<Self>, owned: &Owned) -> AsyncClosure<(String,), String> {
        let (gate, owned) = (self.clone(), owned.clone());
        AsyncClosure::new(move |_: String| {
            let (gate, owned) = (gate.clone(), owned.clone());
            async move {
                let _owned = owned;
                std::future::poll_fn(|cx| {
                    let mut state = gate.state.lock().unwrap();
                    state.polled = true;
                    state.waker = Some(cx.waker().clone());
                    if state.open {
                        std::task::Poll::Ready(())
                    } else {
                        std::task::Poll::Pending
                    }
                })
                .await;
                Ok("open".to_string())
            }
        })
    }

    fn wait_until_polled(&self) {
        while !self.state.lock().unwrap().polled {
            std::thread::yield_now();
        }
    }

    fn open(&self) {
        let mut state = self.state.lock().unwrap();
        state.open = true;
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

fn main() {
    std::thread::spawn(|| {
        let result = std::panic::catch_unwind(checks);
        std::process::exit(if result.is_ok() && LEAKS.load(Ordering::Relaxed) == 0 { 0 } else { 1 });
    });
    unsafe { CFRunLoopRun() }
    unreachable!("the run loop has no sources to finish on");
}
