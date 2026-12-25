// Compiled by tests/layouts.rs and read by the generator there: both have to describe the same views.
const FINGERS: usize = 4;

rexc_buffer::layout! {
    /// A pose: position, then rotation.
    pub struct Pose(PoseView) {
        tx: f32, ty: f32, tz: f32,
        qx: f32, qy: f32, qz: f32, qw: f32,
    }

    /// A hand's row.
    #[rexc_buffer(kotlin, swift)]
    pub struct Hand(HandView) {
        /// Whether it is tracked.
        tracked: bool,
        flags: u16,
        palm: Pose,
        pinch: [f32; 2 * FINGERS],
        rows: [Pose; 2],
        /// Says that the row is whole.
        sequence: u64 sync,
        answer: Bool32 out,
    }

    /// Kept at old offsets.
    #[rexc_buffer(kotlin)]
    pub open struct Tape(TapeView) = 64 {
        op: i32 = 0,
        hand: Pose = 16,
        step: i32 = 44 out sync,
        spare: [u8; 12] = 52,
    }

    pub struct Unused(UnusedView) {
        at: f64,
    }
}
