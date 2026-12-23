//! The calls a generated web file makes into wasm: a constant for each member, which looks the member's number up once.

use std::collections::BTreeMap;
use std::fmt::Write;

pub(super) struct WebCalls {
    module: String,
    /// Each member called, and whether it is async.
    members: BTreeMap<String, bool>,
}

impl WebCalls {
    pub(super) fn new(module: &str) -> Self {
        Self { module: module.to_string(), members: BTreeMap::new() }
    }

    /// The expression that calls `member`; a promise when it is async.
    pub(super) fn call(&mut self, member: &str, is_async: bool, arguments: &str) -> String {
        self.members.insert(member.to_string(), is_async);
        format!("__call_{member}({arguments})")
    }

    /// The names the constants need from `@improvelabs/rexc/web`.
    pub(super) fn imports(&self) -> Vec<&'static str> {
        [("rexcWebBind", false), ("rexcWebBindAsync", true)]
            .into_iter()
            .filter(|(_, is_async)| self.members.values().any(|member| member == is_async))
            .map(|(name, _)| name)
            .collect()
    }

    /// The constants. Marked pure, so a bundler still drops a module nothing uses.
    pub(super) fn declarations(&self) -> String {
        let mut out = String::new();
        for (member, is_async) in &self.members {
            let bind = if *is_async { "rexcWebBindAsync" } else { "rexcWebBind" };
            writeln!(out, "const __call_{member} = /* @__PURE__ */ {bind}({:?}, {member:?});", self.module).unwrap();
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out
    }
}
