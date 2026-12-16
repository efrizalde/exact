```prompt Add a field that filters options as I type
Add a combobox to the Exact app in this folder: a field that filters a list of options while it keeps focus. Use https://github.com/expo/exact/blob/main/docs/recipes/combobox.md as the source for each step. The Exact checkout has the same page at docs/recipes/combobox.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say which field, where its options come from and what the app does with the chosen option, propose it from the app and ask me before you write code.

3. In app.contract, keep the query, whether the list is open, the index of the active option and the picked option in states, and filter the options in a derive that ignores case. An edit sets the query, resets the index and opens the list. Focus opens the list and blur closes it. A choice sets the picked option and the query, and closes the list.

4. Draw an `input role="combobox"` with an `aria-label`, `aria-expanded`, `aria-controls` that names the listbox, and `aria-activedescendant` that names the active option, or `""` for none. While the list is open and has options, draw a `scroll` with a `max-height` that holds a `column role="listbox"` of `button role="option"`, each with `aria-selected`, `tabindex=-1` and `retainFocus=true`, so a click keeps focus in the field.

5. Handle keys in the input's `key` action, and ignore them while `e.isComposing`. `ArrowDown`, `ArrowUp`, `Home` and `End` move the active option, call `preventDefault()`, and bring the option into view with `scrollIntoView(<id>, block="nearest")`. `Enter` chooses the active option while the list is open. `Escape` closes the list. Tab leaves the field. Actions read old state: after you assign the index, use a `let` value.

6. Add a test in app.test.contract like the recipe's: type a query, move with `type "<id>" key "ArrowDown"`, press `Enter`, and expect the picked option and `expect tree missing` for the listbox. Then expect `Escape` and `Tab` to close the list.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me which field changed and where its options come from, what the tests and checks reported, and the launch command for each target platform. Only the web exposes `aria-activedescendant`.
```
