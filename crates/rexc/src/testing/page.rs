//! What WebAssembly serves: the page asks for the commands of a value or the functions of a module by its entry.

use super::{line, read, Answer, Export};
use crate::commands::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use wasm_bindgen::prelude::wasm_bindgen;

/// Answers the commands of one value.
type Commands = Box<dyn Fn(String, Value) -> Answer>;

/// A value whose commands are served. Nothing is made that no test asks for.
pub struct Served {
    /// The path of the `#[test]` that serves it elsewhere.
    pub entry: &'static str,
    pub make: fn() -> Commands,
}

// The linker has every exported function run the constructors that this needs, and a second run of them changes nothing.
inventory::collect!(Served);

/// A page has one thread, whose panic always ends it.
pub fn expect_panics() {}

/// The `main` of a crate's tests without Rust's harness has nothing to do here: the page calls [`rexc_test_answer()`].
pub fn main() -> std::process::ExitCode {
    std::process::ExitCode::SUCCESS
}

thread_local! {
    /// By their entries.
    static MADE: RefCell<HashMap<&'static str, Rc<Commands>>> = RefCell::default();
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn error(message: &str);
}

/// A path without the crate, as the generated client has it. At the root of a crate nothing is left of a module's.
fn own(path: &str) -> &str {
    path.split_once("::").map_or("", |(_, own)| own)
}

/// What answers the call, if the page has `serves`.
fn answering(serves: &str, command: &str, arguments: Value) -> Option<Answer> {
    if let Some(served) = inventory::iter::<Served>.into_iter().find(|it| [it.entry, own(it.entry)].contains(&serves)) {
        let made = MADE.with_borrow(|made| made.get(served.entry).cloned());
        // Nothing is borrowed while it is made.
        let commands = made.unwrap_or_else(|| {
            let commands = Rc::new((served.make)());
            MADE.with_borrow_mut(|made| made.insert(served.entry, Rc::clone(&commands)));
            commands
        });
        return Some(commands(command.to_owned(), arguments));
    }
    let module = serves.rsplit_once("::").map_or("", |(module, _)| module);
    let is_of_module = |export: &&Export| [export.module, own(export.module)].contains(&module);
    let mut exports = inventory::iter::<Export>.into_iter().filter(is_of_module).peekable();
    exports.peek()?;
    Some(match exports.find(|export| export.name == command) {
        Some(export) => (export.call)(arguments),
        None => Box::pin(std::future::ready(Err(crate::commands::unknown(module, command)))),
    })
}

/// Answers one line of the test with what `serves` names: `@improvelabs/rexc/test` calls it. A command can wait for what the
/// page's event loop does.
///
/// # Panics
/// When the page doesn't serve it. A panic ends the page.
#[wasm_bindgen]
pub async fn rexc_test_answer(serves: String, request: String) -> String {
    // There is no standard error, where Rust would print what panicked.
    std::panic::set_hook(Box::new(|panic| error(&panic.to_string())));
    let (command, arguments) = read(&request);
    let answer = answering(&serves, &command, arguments).unwrap_or_else(|| panic!("this page serves no {serves}"));
    // A panic ends the page, so nothing sees what it left half done.
    line(AssertUnwindSafe(answer).await)
}
