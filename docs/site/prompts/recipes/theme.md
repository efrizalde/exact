```prompt Give my app its colours
Give the Exact app in this folder its brand colours for light and dark mode. Use https://github.com/expo/exact/blob/main/docs/recipes/theme.md as the source for each step. The Exact checkout has the same page at docs/recipes/theme.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not give the brand's colours for light and dark, ask me for them before you write code.

3. Use a role where the platform has one (`-exact-label`, `-exact-secondary-label`, `-exact-secondary-background`). Write brand tokens in the design file named by `app.json`'s `"forma"` key, defaulting to `app.forma` beside `app.contract`. Use `light-dark(<light>, <dark>)`, or `scheme=fixed` for a colour shared on purpose. A text colour on a surface says `pair=<surface>`.

   If `app.contract` has an inline `theme`, move its entries to a `theme` block under the design file's `forma app` header. Write each as `name = value` with unquoted CSS. Use the `-exact-` spelling for Exact role values, such as `card = -exact-secondary-grouped-background`, and keep references to declared tokens as written. Remove the inline block to avoid `forma-two-sources`.

   - Use `bun exact.mjs forma import css <file>` for `:root` and `prefers-color-scheme: dark`.

   - Use `bun exact.mjs forma import shadcn <file> <server url> --app .` for `:root` and `.dark` or `bun exact.mjs forma import tailwind <file> <server url> --app .` for Tailwind v4's `@theme`. If the app has neither a design file nor an inline theme, create the design file with the single line `forma app` first. `forma serve` and `forma tool` need the file at startup. The JavaScript web loop picks up the new file at the same URL. If you add the file while the Wasm web loop is running, as for a game, restart the loop or use `bun exact.mjs forma serve .` for the import.

   - Pass the owning server's printed loopback URL. If `bun exact.mjs forma tool .` owns the design, review the proposal at that URL (port 7740 by default, or `EXACT_TOOL_PORT` when set). If the web loop or `bun exact.mjs forma serve .` owns the design, use `bun exact.mjs forma tool . --via <server url>` and review at the URL it prints. Start `forma serve .` if no server owns the design.

4. Set `AccentColor` only when I gave an explicit brand tint, with both sides at 3:1 or more under white. Leave the shadcn Neutral `AccentColor` offer unchecked: a prominent button using Neutral `--primary` as `AccentColor` warns `forma-contrast` at 1.25:1 under white in dark mode. Give each icon token an `sf` and a one-colour `svg` under assets/ for the other hosts.

5. In app.contract, name the tokens (`color="<token>"`, `background-color="<token>"`) in place of hex values. Run `bun exact.mjs forma check .` and fix its warnings.

6. Add a test in app.test.contract that says `prefer prefers-color-scheme dark` before an `expect` or `screenshot`, then the same with `light`.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me the tokens, the roles you used instead of tokens, what forma check, the tests and the checks reported, and the launch command for each target platform.
```
