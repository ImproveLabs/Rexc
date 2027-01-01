//! What the tests in TypeScript call of the depot beside its own commands.

use super::Depot;

#[derive(Default)]
struct DepotProbe {
    depot: Depot,
}

#[rexc::commands(test)]
impl DepotProbe {
    fn is_full(&self) -> bool {
        self.depot.is_full()
    }

    fn folder(&self) -> String {
        std::env::current_dir().unwrap().display().to_string()
    }

    fn variable(&self, name: String) -> Option<String> {
        std::env::var(name).ok()
    }

    fn fall(&self) {
        panic!("the depot fell");
    }
}

struct Weight(u32);

#[rexc::commands(test = Weight(3))]
impl Weight {
    fn of(&self, crates: u32) -> u32 {
        self.0 * crates
    }
}
