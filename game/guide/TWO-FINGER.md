<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Two-finger input on iOS

A game world on iOS reads one pointer by default. A world can opt in to two
contacts in the same UIKit view, so a player can steer with one thumb and jump
with the other.

## Opt in a world surface

`worlds` in `app.json` maps each Contract canvas surface to its Rust world
crate. List the surface under `apple.twoFingerWorlds` as well. For a surface
named `arena`:

```json
{
  "worlds": {
    "arena": "my-game"
  },
  "apple": {
    "twoFingerWorlds": ["arena"]
  }
}
```

Each entry must name a surface that `worlds` declares, and may appear once.
JSON Schema validation (`exact check` and `exact build ios`) refuses duplicate
entries, and the iOS native build (`exact-apple-tool`) refuses any entry that
does not name a surface in `worlds`. Other surfaces keep their single primary
pointer.

## Read the contacts in a tick

In the game's tick, `input.player(player).contacts()` yields this tick's
`(ContactSlot, &Pointer)` pairs in the order they arrived. `ContactSlot` is
`First` or `Second`, and each `Pointer` has a `phase` (`Down`, `Move`, `Up` or
`Cancel`) and a `position` in sixty-fourths of a point:

```rust
use exact_game_core::{ContactSlot, Input, Player, PointerPhase, World};

fn tick(w: &mut World, input: &Input, _: &()) {
    let mut controls = w.resource_mut::<Controls>();
    for (slot, p) in input.player(Player(0)).contacts() {
        let held = matches!(p.phase, PointerPhase::Down | PointerPhase::Move);
        match slot {
            ContactSlot::First => {
                controls.steering = held;
                controls.position = p.position[0];
            }
            ContactSlot::Second => {
                controls.jump_held = held;
                controls.jumps += u32::from(p.phase == PointerPhase::Down);
            }
        }
    }
}
```

To give each thumb a fixed control, choose the control from the position of the
`Down` and keep that choice until the same slot reports `Up` or `Cancel`. When
the app is hidden, interrupted, loses focus or saves, each held slot is
cancelled at the next tick. A surface that did not opt in reads its primary
pointer through `pointers()`, and `contacts()` yields nothing.

## Record and test without a device

The iOS build tool (`exact-apple-tool`) compiles the app's world archive with
`--cfg=exact_game_two_contacts` whenever any surface opts in, so recordings of
its fixed ticks keep both contacts. To read those recordings, or to run a test
that calls `contacts()`, in a build with no Apple host, pass the same
configuration to Cargo:

```sh
RUSTFLAGS=--cfg=exact_game_two_contacts cargo test
```

Without it, `contacts()` yields nothing.
