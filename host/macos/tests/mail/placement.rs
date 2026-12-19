use super::exercise_list_fixture;

#[test]
#[ignore = "opens and follows list ends from scene placement requests on the AppKit worker"]
fn list_placement_on_appkit() {
    exercise_list_placement(true);
}

#[test]
#[ignore = "checks list placement with the worker disabled"]
fn list_placement_on_main() {
    exercise_list_placement(false);
}

fn exercise_list_placement(worker: bool) {
    exercise_list_fixture(
        worker,
        "Placement",
        include_str!("placement.contract"),
        include_str!("PlacementWindow.swift"),
    );
}
