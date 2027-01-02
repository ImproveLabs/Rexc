//! What the tests in TypeScript call of the depot beside its own commands.

use super::Depot;

#[derive(Default)]
struct DepotProbe {
    depot: Depot,
    last: std::cell::RefCell<Last>,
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

    fn is_on_main_thread(&self) -> bool {
        std::thread::current().name() == Some("main")
    }

    /// The file that says so once this is dropped.
    fn write_when_dropped(&self, file: String) {
        *self.last.borrow_mut() = Last::Writes(file);
    }

    fn fall_when_dropped(&self) {
        *self.last.borrow_mut() = Last::Falls;
    }

    fn fall_beside(&self, is_meant: bool) {
        if is_meant {
            rexc::testing::expect_panics();
        }
        std::thread::spawn(|| panic!("a thread fell")).join().unwrap_err();
    }

    /// Of a program that has what this one leaves open to others.
    fn open_descriptors_of_a_child(&self) -> String {
        let out = std::process::Command::new("/bin/ls").args(["-lL", "/dev/fd/"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }
}

#[derive(Default)]
enum Last {
    #[default]
    Nothing,
    Writes(String),
    Falls,
}

impl Drop for Last {
    fn drop(&mut self) {
        match self {
            Last::Nothing => {}
            Last::Writes(file) => std::fs::write(file, "dropped").unwrap(),
            Last::Falls => panic!("fell while it was dropped"),
        }
    }
}

struct Scale {
    weight: u32,
}

#[rexc::commands(test_entry = serve_by_hand)]
impl Scale {
    fn of(&self, crates: u32) -> u32 {
        self.weight * crates
    }
}

/// Serves by itself, with what lives as long as the test.
#[rexc::test_entry]
fn serve_by_hand() {
    let scale = Scale { weight: 5 };
    rexc::testing::serve_with(|command, arguments| rexc::block_on(scale.call(command, arguments)));
}

struct Weight(u32);

#[rexc::commands(test = Weight(3))]
impl Weight {
    fn of(&self, crates: u32) -> u32 {
        self.0 * crates
    }
}
