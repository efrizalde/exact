# Develop and build for Linux

The Linux host is an alpha. It shows an app in a GTK 4 window on Wayland or X11, for Linux on x86-64 only. Check an app for Linux on any computer, then run and build it on Linux.

## Check an app for Linux

`exact check linux` works on any computer and reports what the alpha cannot show:

```sh
exact check linux
```

For example, a keyframe animation produces this message.

```text
Linux alpha supports static controls without tools, embedded surfaces, sounds or animations
```

Linux also refuses `looks` declarations and radio buttons. The presenters below support text fields, buttons, progress bars, selects, checkboxes, switches, sliders and date, time and file inputs. See [forms and events](../interactions.md) for examples.

## Install the tools

On Linux x86-64, install a C compiler, `pkg-config` and the GTK 4.14 or later development files. On Ubuntu 24.04, run the following command.

```sh
sudo apt install build-essential pkg-config libgtk-4-dev
```

Follow [Install Exact](../start.md#install-exact). The `exact` command looks beside itself for GTK programs called presenters. Install the core presenters from the clone.

```sh
cargo install --locked --path host/linux --features local,sends,commands,script --bins
```

`exact setup` then reports `linux ready`. Until then it reports `linux unavailable` and names the presenter it is missing, such as `exact-linux-desktop`. On a computer other than Linux x86-64, it reports that Linux builds need one. Apps that use optional Linux capabilities such as collections or accounts need the matching Cargo features from [host/linux/Cargo.toml](https://github.com/expo/exact/blob/main/host/linux/Cargo.toml).

An app with an `app.ts` also needs the [TypeScript tools](../start.md#typescript-tools).

## Run and build the app

```sh
exact dev linux
exact build linux
```

`exact dev linux` opens the app and restarts it after each valid change. `exact build linux` writes the app to `target/exact-linux/build/` under the current directory and prints the command that runs it: an executable named `app`, with the app's `app.exact` beside it.

Add `--release` to also write a Debian package, `<app.id>_<version>_amd64.deb`, with `libgtk-4-1` 4.14 or later and `libc6` 2.39 or later as its base dependencies (optional features such as symbols, camera, accounts, Vulkan or updates add extra packages). Pass `--version` with a dotted numeric version to set the `.deb` version; `--build-number` also needs `--release` and is only accepted when the app reads `exactDelivery.buildNumber`.

A built or installed app keeps its data in `exact/apps/<app.id>` under `$XDG_DATA_HOME` (or `$HOME/.local/share` when that is unset), and `exact dev linux` keeps a separate directory at `exact/dev/<app.id>`.
