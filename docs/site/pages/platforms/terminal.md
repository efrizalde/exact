# Develop and build for the terminal

A terminal app draws its views as text in character cells and runs its TypeScript in Exact's own runtime. `exact tui dev` runs it with live reload, and `exact tui build` packs it into one executable.

## Install the runner

On a Mac or Linux computer, follow [Install Exact](../start.md#install-exact), then install the terminal runner from the clone.

```sh
cargo install --locked --path host/tui-stub
```

This installs `exact-tui-build` and `exact-tui-stub` beside `exact`, where `exact tui` looks for them. `exact setup` does not check the terminal.

## Write a terminal app

A terminal app has its own Contract file, `terminal.contract`, and a TypeScript file, `app.ts`, for its data. Sizes are in character cells: `ch` for columns and `lh` for rows.

```contract
component App:
  resource greeting = hello() as shape string
  view:
    column padding="1lh 2ch" border="1px solid" border-radius=1:
      text greeting
```

```ts
export function hello(): string {
  return "Hello from the terminal";
}
```

A terminal can only draw some styles. The terminal compiler refuses the rest with these IDs:

- `terminal-length`: a length that is not `Nch`, `Nlh`, a percentage, `auto` or 0. A bare number means pixels.
- `terminal-refused`: a style a terminal cannot draw, such as `opacity`, `font-size`, `transform` or `box-shadow`.
- `terminal-tag`: an element a terminal cannot show: `canvas`, `video`, `audio`, `iframe`, `svg` or `picture`.

## Run and build it

```sh
exact tui dev terminal.contract app.ts
exact tui build terminal.contract app.ts -o my-app
./my-app
```

`exact tui dev` takes over the terminal and reloads in place after you save either file, then shows `Reloaded gen 1` and the time the reload took. Pass `--mode inline` to draw below the prompt and keep the terminal's scrollback, instead of the default full screen. Press Ctrl+C to quit. `exact tui build` writes one executable at the `-o` path.

The [live harness example](https://github.com/expo/exact/tree/main/host/tui-stub/examples/tui-live-harness) is a larger terminal app. It edits its own files while it runs and keeps TypeScript values across reloads with `tui.hot.state`.
