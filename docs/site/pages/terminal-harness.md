# Terminal harness

The terminal harness (`host/tui-stub/examples/tui-live-harness`) is a small
chat-style terminal app that reloads while it runs. Its layout is a Contract
file, `terminal.contract`, with sizes in character cells, and its logic is
TypeScript, `app.ts`. Edit either file, or ask the harness to edit itself, and
the running app updates in place, keeping the terminal's scrollback and your
unsent prompt.

## Install the terminal runner

After [building the CLI](start.md), install the terminal runner once from a
checkout of the Exact repository, on macOS or Linux:

```sh
cargo install --locked --path host/tui-stub
```

It installs `exact-tui-build`, which `exact tui` runs, and `exact-tui-stub`,
the runner it packages an app into. Make sure both `exact` and
`exact-tui-build` are on your `PATH` (or set `EXACT_TUI_BUILD`).

## Run the harness

Copy `host/tui-stub/examples/tui-live-harness` out of the checkout, then run
it from the copy:

```sh
exact tui dev --mode inline terminal.contract app.ts
```

`--mode inline` draws the app below your prompt and leaves its output in the
terminal's scrollback. Without it, the app takes over the whole terminal.
The harness's commands edit `terminal.contract` and `app.ts` in the directory
you run it from, which is why you run it from a copy.

To write one executable instead, run `exact tui build`:

```sh
exact tui build --mode inline terminal.contract app.ts -o harness
./harness
```

## Try a reload

While the harness runs, change the banner text in `terminal.contract` and
save it: the screen updates and the transcript stays. Change `app.ts` and the
new code runs in the same TypeScript engine. The transcript and turn counter
survive because the code keeps them with `tui.hot.state("harness", ...)`, and
`tui.hot.dispose(...)` stops the old code's timers.

Type a command at the prompt and press Enter:

| Command | What it does |
| --- | --- |
| `/help` | Lists the commands |
| `/theme amber` | Rewrites the colors in `terminal.contract` (`cyan`, `amber`, `emerald`, `rose`, or `next`) and reloads |
| `/title <text>` | Rewrites the header title in `terminal.contract` |
| `/bump-ts` | Rewrites `AGENT_VERSION` in `app.ts` and reloads the TypeScript |
| `/stream <text>` | Starts a reply that streams, so you can reload partway through |
| `/pause`, `/apply`, `/resume` | `/pause` holds edits, `/apply` (or `Ctrl+Alt+R`) applies staged edits, and `/resume` turns automatic reloads back on |
| `/overlay <auto\|errors-only\|off>` | Chooses which reload indicators the host draws. `Ctrl+Alt+D` shows diagnostics |
| `/rollback` | Returns to the previous working version, from the last eight kept. `Ctrl+Alt+Z` does the same |
| `/break-ts` | Breaks `app.ts` on purpose. A version that fails in its first 500 ms rolls back to the last working one, and the error shows |
| `/quit` | Exits |

`exact tui dev` also takes `--overlay auto|errors-only|off` and
`--reload manual`, which starts with automatic reloads off.
