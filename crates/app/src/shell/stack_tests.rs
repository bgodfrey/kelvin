use super::State;

#[test]
fn state_stays_small_because_a_debug_build_copies_it_many_times_on_the_main_thread_stack() {
    let size = std::mem::size_of::<State>();
    assert!(size < 28_864, "State is {size} bytes; box the dialog that grew it");
}
