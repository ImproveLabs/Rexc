#![allow(dead_code)]
mod depot;
mod typing;

/// `test-exports-main-fixture` has these tests without Rust's harness, which takes no notice of this.
#[cfg(test)]
fn main() -> std::process::ExitCode {
    rexc::testing::main()
}
