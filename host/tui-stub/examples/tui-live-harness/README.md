# Live-reloading terminal harness

A minimal self-modifying chat-style terminal app built with Contract and `ibex3`
TypeScript, running inline with native terminal scrollback. The published guide
is `docs/site/pages/terminal-harness.md` (`/docs/examples/terminal-harness`).

## Install the runner once

```bash
cargo install --locked --path host/tui-stub
```

`./host/tui-stub/build-stubs.sh` builds the same tools into `target/` instead,
with the size-optimized stubs. When running `exact tui` from a copy outside the
checkout, make sure `exact` is built and `exact-tui-build` is on `PATH`, beside
`exact`, or named by `EXACT_TUI_BUILD`.

## Run in live-reload dev mode

The commands below edit `terminal.contract` and `app.ts` in the directory the
harness runs from, so run it from a copy of this directory:

```bash
exact tui dev --mode inline terminal.contract app.ts
```

Pass `--emit-dts app.contract.d.ts` to write the TypeScript declarations for
`terminal.contract`. `exact tui build --mode inline terminal.contract app.ts -o harness`
writes one executable.

## Things to try live (without restarting)

- **Edit `terminal.contract`** in your editor (change the banner text, border color, or layout). It updates in place while keeping native scrollback and your prompt draft and caret.
- **Edit `app.ts`.** It reloads inside the running `ibex3` VM, keeping the transcript and turn counter through `tui.hot.state("harness", ...)` and clearing old intervals through `tui.hot.dispose(...)`.
- **Self-modify from inside the harness:**
  - `/help` lists the commands, and `/quit` exits.
  - `/theme amber` (or `cyan`, `emerald`, `rose`, `next`) patches `terminal.contract` on disk and reloads itself in place.
  - `/title MY CUSTOM HARNESS` patches the Contract header title live.
  - `/bump-ts` self-edits `AGENT_VERSION` in `app.ts` and reloads the TypeScript while keeping the transcript.
  - `/stream long task` runs an async streaming turn, so you can trigger a reload mid-stream and watch it finish.
  - `/pause` holds automatic reloads while you edit, `/apply` (or `Ctrl+Alt+R`) applies the staged reload, and `/resume` turns automatic reloads back on.
  - `/overlay <auto|errors-only|off>` (or the `--overlay` flag) lets your own UI draw the normal reload indicators (`errors-only`) or suppresses every automatic host strip (`off`; `Ctrl+Alt+D` still toggles diagnostics).
  - `/rollback` (or `Ctrl+Alt+Z`, or `kill -USR2 <pid>`) returns to the previous known-good generation in the 8-entry generation ring.
  - `/break-ts` injects a broken wire return into `app.ts` to show the automatic rollback of a version that fails within 500 ms, with the host's diagnostic overlay (`Ctrl+Alt+D` toggles full diagnostics).
