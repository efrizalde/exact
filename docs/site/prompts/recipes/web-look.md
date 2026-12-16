```prompt Make my app look right on the web
Make the Exact app in this folder look like a well-made web app: say what each thing is, and leave its look to the platform. Use https://github.com/expo/exact/blob/main/docs/recipes/web-look.md as the source for each step. The Exact checkout has the same page at docs/recipes/web-look.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. Read app.contract and list each place that writes a look the platform draws: a `background-color`, `border`, `border-radius` or `font-size` on a `button`, a hex colour, a character or an emoji as an icon, and a row that only navigates but is not a `link`. Show me the list and ask before you change anything. What I write wins: keep each look I tell you to keep. If I named no accent colour, ask me whether the app has one.

3. Remove those four properties from each `button`: they make it your own box. Say emphasis with `buttonStyle`: `"bordered-prominent"` for the action people came for, and `"gray"`, `"plain"` or `"tinted"` for the others. Put `destructive=true` on anything that deletes, asked first with a `dialog role="alertdialog"`.

4. Write structure as the recipe's table says: a route's `header` with one heading and buttons, a sheet's `header` of a heading and buttons, a `row role="radiogroup"` of `button role="radio"` for a segmented control, and `listStyle="inset-grouped"` for grouped rows.

5. Write one colour, the accent: `accent-color` on a button or the root, as a role or a `light-dark(light, dark)` pair. Make each other colour a role (`-exact-secondary-background` for a card on a plain page) or remove it: a hex stays the same in dark mode. Make each icon an `image "symbol:<role>"`.

6. Make each row that only navigates a `link` with an `href`, so new tabs and Copy Link work. For a wide window, compose by what the content is: a centred column with a `max-width` for one number and its actions, two columns for a list and its detail. For a layout chosen by width, follow docs/recipes/responsive-columns.md.

7. Keep the existing tests passing without changing what they check.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me what you removed, what you wrote in its place, each look you kept, and what the tests and checks reported.
```
