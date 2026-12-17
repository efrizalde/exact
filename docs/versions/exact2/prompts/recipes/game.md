```prompt Make a game
Make a game with Exact: a world in a canvas, with the gameplay in Rust and the menus and the HUD in Contract. Use https://github.com/expo/exact/blob/main/docs/recipes/game.md as the source for each step. The Exact checkout has the same page at docs/recipes/game.md.

1. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is. Run `bun <exact2>/scripts/exact.mjs setup --check`. If it names a missing tool, run `bun <exact2>/scripts/exact.mjs setup`.

2. If I did not say what the game is (what the player does, how a round is won or lost, and which platforms it ships on), ask me before you write code. If it needs no world, such as a card, dice or word game, make an app with `bun <exact2>/scripts/exact.mjs new <name>` and follow the recipe's last section instead.

3. Make the game: `bun <exact2>/scripts/exact.mjs new <name> --game`, then `cd <name>`. Read its AGENTS.md: it lists the commands and the loop.

4. Write the gameplay in logic/src/lib.rs and the menus and the HUD in app.contract. Look a name up with `bun exact.mjs game vocab <name>` and the game recipes before you read engine source.

5. Add a simulation test in logic/tests/sim.rs for each rule of the game, and a test in app.test.contract for each menu and HUD control you add.

6. Follow the recipe's loop: `bun exact.mjs test-rust`, then `bun exact.mjs test web`, then play the game with `bun exact.mjs agent web` and look at a screenshot. Then replace the starter block in proof.mjs with checks of this game and run `bun exact.mjs prove`. Fix the game, not the test. If a failure stays after three rounds of fixes, or the starter had it before you changed anything, record it (step 8) and report it; do not keep trying.

7. For each other platform I named, build and run the game with its command from the recipe: `mac --run`, `ios --run`, `android`, `windows --run` or `linux`.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me what you built, what the tests and the proof reported, and the command to play the game on each platform.
```
