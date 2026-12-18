# Run an app on Windows

The Windows preview opens a compiled Contract plan in one resizable Win32 window. It uses the same engine as the other platforms and draws with Exact's CPU painter. There is no `exact dev windows` or Windows package yet: compile the app to a plan, then open the plan with `exact-windows`.

## Install the tools

On Windows x64, install [Git](https://git-scm.com), [rustup](https://rustup.rs/), [Bun](https://bun.com/) and the [Visual Studio C++ build tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). Follow [Install Exact](../start.md#install-exact), then install the Contract compiler and the Windows runner from the clone.

```sh
cargo install --locked --path contract/cli
cargo install --locked --path host/windows
```

This installs `contract` and `exact-windows` beside `exact`. `exact setup` does not check Windows.

## Run the app

In the app's directory, compile `app.contract` to a plan for Windows and open it.

```sh
contract build app.contract --target windows -o app.plan
exact-windows app.plan
```

Compile the plan again after each change: the preview does not reload. To open a route other than `/`, pass its path after the plan, as in `exact-windows app.plan /items/a`. Alt+Left returns to the previous route.

## What the preview runs

`exact-windows` checks the whole plan, including controls behind conditions and routes not yet opened, before it opens a window. It refuses a plan that uses something the preview lacks and shows the reason.

- **Runs:** views, text, scroll views, lists, buttons and other controls, routes and navigation history. Text uses a bitmap font.
- **Not yet:** text fields, images, TypeScript functions, HTTP requests, host commands, native modules and links that open a browser or another window. The repository's [Windows notes](https://github.com/expo/exact/blob/main/host/windows/README.md) describe a separate forms runner that adds text fields.
- **Data:** the app keeps its state in memory. Closing the window discards it.

DirectWrite text, text services, UI Automation, GPU composition and a signed app package are still being qualified. Direct3D 12 is [out of scope for the beta](index.md#not-in-the-beta).
