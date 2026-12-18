//! Check each earlier raw world against its pinned ticks, the rolling
//! platform replay or the refusal for nonzero reserved bytes.
mod tier {
    pub use exact_game_physics_2d as physics;
    pub type Velocity = physics::Velocity2D;
    pub fn rigid(kind: u8, reserved: [u8; 2]) -> physics::RigidBody2D {
        physics::RigidBody2D {
            motion_kind: kind,
            reserved,
            ..Default::default()
        }
    }
    pub fn unit_mass() -> physics::MassProps2D {
        physics::MassProps2D {
            inv_mass: 1.,
            inv_inertia: 6.,
            ..Default::default()
        }
    }
}
#[path = "../../core/tests/shared/earlier_rows.rs"]
mod shared;

const TICKS: usize = 90;

#[test]
fn raw_worlds_continue_as_the_earlier_tree_stepped_them() {
    let now = shared::record(TICKS);
    if std::env::var_os("EARLIER_ROWS_PRINT").is_some() {
        for line in &now {
            println!("{line}");
        }
        return;
    }
    let earlier: Vec<&str> = include_str!("earlier_rows.txt").lines().collect();
    assert_eq!(now.len(), earlier.len(), "case count");
    let rolling = include_str!("main-durable/rolling-platform.obs").trim_end();
    let mut refused = 0;
    let mut platforms = 0;
    for (current, saved) in now.iter().zip(earlier) {
        if saved.starts_with("resting reserved [") && !saved.starts_with("resting reserved [0, 0] ")
        {
            let (case, _) = saved.split_once("] ").unwrap();
            let errors = r#" Invalid("reserved_body_flags")"#.repeat(TICKS);
            assert_eq!(current, &format!("{case}]{errors}"));
            refused += 1;
        } else if saved.starts_with("raw kinematic target ") {
            platforms += 1;
            // The platform starts moving on the first tick. Its disc
            // keeps the contact radius along the platform normal.
            assert_eq!(saved.split_whitespace().nth(3), Some("93cc57ff23df3480"));
            assert_eq!(current.split_whitespace().nth(3), Some("0f93d18ea9bbc0d8"));
            assert_eq!(current, rolling);
        } else {
            assert_eq!(current, saved);
        }
    }
    assert_eq!(refused, 9);
    assert_eq!(platforms, 1);
}

mod common;

#[test]
fn saved_positions_remain_within_the_continuation_bound() {
    let mut sim = shared::rolling_platform();
    let rows: Vec<_> = include_str!("main-durable/platform.xy").lines().collect();
    assert_eq!(rows.len(), 90);
    let mut peak = 0f32;
    for (i, row) in rows.into_iter().enumerate() {
        sim.edit(tier::physics::step).unwrap();
        let delta = common::position_difference(&sim, &[2], row);
        if i + 1 == 1 {
            assert!(delta > 0.);
        }
        peak = peak.max(delta);
    }
    println!("90-tick platform maximum displacement {peak}");
    assert!(peak <= 0.0001, "displacement {peak} exceeds 0.0001");
}
