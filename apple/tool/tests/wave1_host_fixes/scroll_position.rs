use super::check_simulator_probe;

#[test]
fn a_count_update_preserves_a_swipe_and_each_requested_axis_moves_independently() {
    let presenter = concat!(
        include_str!("../../../swift/ScrollPositionAxes.swift"),
        include_str!("../../../swift/ScrollPosition.swift"),
        include_str!("../ScrollPositionScene.swift")
    );
    let probe = include_str!("../ScrollPosition.swift");
    check_simulator_probe(&format!("{presenter}\n{probe}"), "scroll positions passed");
}
