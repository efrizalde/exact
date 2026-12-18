//! Run the production window policy with deliberately reordered deliveries.
#![cfg(target_os = "macos")]
mod screen;

const POLICY: &str = include_str!("../orientationlock/OrientationPolicy.swift");
const CHECK: &str = r#"
import Foundation

var policy = OrientationPolicy(base: 13)
func step(_ id: UInt64, _ incarnation: UInt64, _ revision: UInt64, _ mask: UInt8, _ expected: UInt8?) {
  let change = policy.receive(id, .init(incarnation: incarnation, revision: revision, mask: mask))
  if change != expected || policy.mask & ~13 != 0 { exit(1) }
}
step(1, 1, 1, 4, 4)
step(1, 1, 1, 1, nil)
step(1, 1, 4, 4, nil)
step(1, 1, 3, 1, nil)
step(1, 2, 0, 1, 1)
step(1, 1, 8, 8, nil)
step(2, 1, 1, 12, 13)
if policy.receive(1, nil) != 12 { exit(2) }
step(2, 1, 2, 8, 8)
if policy.receive(2, nil) != 13 || policy.receive(2, nil) != nil { exit(3) }
"#;

#[test]
fn orientationlock_writes_only_for_new_masks_and_restores_the_window_on_detach() {
    let run = |source: &str, tag: &str| {
        screen::compile_and_run(
            tag,
            &[("OrientationPolicy.swift", source), ("main.swift", CHECK)],
            &[],
        )
        .status
        .success()
    };
    assert!(run(POLICY, "orientation"));
    for (tag, before, after) in [
        ("duplicate", "> (old.incarnation", ">= (old.incarnation"),
        (
            "stale",
            "next.incarnation, next.revision",
            "next.incarnation, UInt64.max",
        ),
        ("redundant", "desired != mask", "true"),
        ("widened", "shared == 0 ? base", "shared == 0 ? 15"),
    ] {
        assert_eq!(POLICY.matches(before).count(), 1);
        assert!(
            !run(&POLICY.replace(before, after), tag),
            "the {tag} mutation escaped"
        );
    }
}
