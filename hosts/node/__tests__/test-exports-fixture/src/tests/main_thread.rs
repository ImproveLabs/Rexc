struct MainProbe;

#[rexc::commands]
impl MainProbe {
    fn thread(&self) -> Option<String> {
        std::thread::current().name().map(str::to_owned)
    }

    fn arguments(&self) -> Vec<String> {
        std::env::args().skip(1).collect()
    }
}

fn main() {
    rexc::testing::serve_with(|command, arguments| rexc::block_on(MainProbe.call(command, arguments)));
}
