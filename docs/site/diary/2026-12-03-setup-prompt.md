surfaces: web
agent: Claude Code, Claude Fable 5.2, with Codex GPT-6.2 Sol
task: make a setup prompt work on a machine without Rust and in a browser without JavaScript

### Rough

- Contract cannot show something only where the page's script does not run. Without JavaScript the home page's
  prompt frame showed four lines of the prompt and a Show more button that does nothing. `@media (scripting: none)`
  is refused (`syntax-media`: "`@media` supports viewport width only") and there is no `noscript`, which took about
  twenty minutes to establish. The frame now has a View markdown link for every reader; Show more and the copy button
  still do nothing without the script. A `scripting` media feature would have let the link take the button's place
  there; a rule in the site's stylesheet keyed on a `data-` word could, at the cost of styling outside the Contract.
- `exact setup --platform web` takes prebuilt tools only when it runs in an app's directory. In the checkout, with a
  matching tool set in the cache, it stops at "rustup is not on PATH, so setup installed nothing", which says nothing
  of the app. The prompt ran it in the checkout; it now makes the app first and runs it through the app's
  `.exact/checkout` link, which needs no path worked out.
- No tools origin is pinned (`docs/reference.md`, "The tools origin"), so the path without Rust runs only with a set
  that `bun scripts/tools.mjs keep` built on a machine that has Rust. The prompt therefore still says what to do when
  setup asks for rustup.

### Lean in

- `exact new` makes an app with no Rust and no `node_modules`, so a prompt can make the app before it installs
  anything.
- The frame's link took the page actions menu's styles with one `use` line.

### Needed

none

### Checkpoints

- editing app.contract / app.ts: smooth
- driving the app (`exact.mjs test web`): smooth
