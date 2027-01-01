//! Commands that an app has for its own page, and what its tests add.

use std::cell::RefCell;

#[derive(Default)]
pub struct Depot {
    crates: RefCell<Vec<String>>,
    limit: usize,
}

impl Depot {
    /// Only the tests have it, so an app that compiled any of their serving wouldn't build.
    #[cfg(test)]
    fn small() -> Depot {
        Depot { limit: 2, ..Depot::default() }
    }

    fn is_full(&self) -> bool {
        self.crates.borrow().len() >= self.limit
    }
}

#[rexc::commands(test = Depot::small())]
impl Depot {
    /// How many there are then.
    async fn store(&self, label: String) -> Result<usize, String> {
        if self.is_full() {
            return Err(format!("no room for {label}"));
        }
        self.crates.borrow_mut().push(label);
        Ok(self.crates.borrow().len())
    }
}

#[cfg(test)]
#[path = "tests/depot_probe.rs"]
mod depot_probe;
