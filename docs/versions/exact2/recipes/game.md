# Recipe: a game

A game is an Exact app with a world in a `canvas`. The gameplay is Rust, and the
menus, the HUD and the accessible controls are Contract. The engine is optional:
an app without a world carries none of it. To make a game, run in the Exact checkout:

```sh
bun scripts/exact.mjs new ../my-game --game
cd ../my-game
bun exact.mjs web
```

The starter plays. A player moves and jumps, lights two beacons, and buys from a
two-item shop with the coins a critter drops. It has pause, restart and touch
controls. The first `web` compiles the engine and takes some minutes. After that, a
Rust edit rebuilds only the game's module. The game's `AGENTS.md` lists its commands.

## Where the code goes

| File | Holds |
|---|---|
| `logic/src/lib.rs` | the `Game`: its `Options` (the canvas's arguments), `setup` and `tick` |
| `logic/tests/sim.rs` | simulation tests, run without a host |
| `app.contract` | the menus, the HUD and the `canvas` |
| `app.test.contract` | tests that tap the menus and the HUD |
| `proof.mjs` | the game's proof; `prove` writes its baselines to `pins.json` |

The build writes `.shells/`. Do not edit it. A `contract build` of a game's source
also resolves the game's defaults into `.shells/app.json` before it compiles, so a
partial `app.json` such as `{"userInterfaceStyle":"dark"}` builds without the error
`app.id is required`.

## The loop

In the game's folder:

1. `bun exact.mjs test-rust` runs the simulation tests and the determinism lints.
2. `bun exact.mjs test web` builds the game and runs `app.test.contract`.
3. `bun exact.mjs agent web "tap play" "type world key ArrowRight for 800" "screenshot out.png"`
   plays it. Look at the screenshot.
4. Replace the starter block in `proof.mjs` with checks of this game, then run
   `bun exact.mjs prove`. Run `prove --release` before you ship.

`mac --run`, `ios --run`, `android`, `windows --run` and `linux` build the other
hosts. On Apple platforms, a game's category is `games` or the genre that
`categories` names, and the system offers it Game Mode
([Store category](../reference.md#store-category-game-mode-and-memory)).

## Look a name up

`bun exact.mjs game vocab <name>` gives a component's fields and defaults, a `World`
verb or a method, with the game recipes that use it. Then read the
[game recipes](../../game/recipes/README.md),
[names from three.js, Unity and Godot](../../game/names.md), the
[engine guide](../../game/README.md) and [game pitfalls](../game-pitfalls.md).

## A game without a world

A card, dice or word game may need no engine. Make it with `exact new <path>`, tick
it with a `task` ([timers](timers.md)), and roll with [random rolls](random-rolls.md).
`@exact/gamepad` reads game controllers in any app
([modules](../modules.md#connected-devices)).
