# Embedded games on Linux

This trial measures the cost of finishing a Vulkan picture before
showing it with the Contract HUD (LLP 1231.000 D11). Build on Linux
with GTK 4.14 and PangoCairo development libraries, a system sans font,
Noto Color Emoji, a Vulkan device and the repository's
pinned SPIR-V validator on the path. Start at the repository root.

```sh
set -eu
export CARGO_BUILD_JOBS=4
out=$(mktemp -d)
export EXACT_LINUX_WORLD="$out/world.vulkan"
(
    cd game
    cargo run --locked -p chronobounce --example bake_shaders -- \
        --contract vulkan "$EXACT_LINUX_WORLD" --meta "$out/bake"
    export EXACT_LINUX_SHA=$(sed -n 's/^bundle_sha256=//p' "$out/bake")
    export EXACT_VULKAN_MANIFEST_SHA256=$(sed -n 's/^manifest_sha256=//p' "$out/bake")
    cargo test --locked --release -p exact-game-linux-trial --features system-text --lib -- --include-ignored --nocapture
    cargo build --locked --release -p exact-game-linux-trial --features system-text
    cp "${CARGO_TARGET_DIR:-target}/release/libexact_game_linux_trial.so" "$out/world.so"
)
export EXACT_WORLD_TRIAL_SHA256=$(sha256sum "$out/world.so" | cut -d' ' -f1)
cargo build --locked --profile host-dev -p exact-linux --features world-trial --example gtk-world
export WORLD="$out/gtk-world"
install -s "${CARGO_TARGET_DIR:-target}/host-dev/examples/gtk-world" "$WORLD"
xvfb-run -a dbus-run-session -- python3 host/linux/trials/gtk/desktop_test.py --world "$WORLD"
"$WORLD"
```

For Vector Swarm use `exact-game-vector-swarm` in the bake command.
Add `--no-default-features --features swarm` to both game trial commands. The root
build takes `--features swarm-trial`. Run the X11 check with
`--swarm "$WORLD"`. Each build needs its own output directory.
Vector Swarm requires Vulkan indirect drawing with a nonzero
first instance. Toggle blur, reset, pulse and spawn. The second
wave must appear. Reset returns the count to 24.

The ChronoBounce Vulkan test checks a damaged bake, the game record, both
sides of the arena and the status pill. Set `EXACT_SAMPLE_FRAMES=60`
before the test to time a sequence at each size. Each sample starts
before simulation and ends after readback. GTK display time is separate.
Use 600 samples per size for the frame budget. A readback queue asks for
host-cached staging. Both games reuse up to 2 MiB of CPU
stroke coverage per window. They wait for the painter's last submission
before reading the picture.

The normal trial presents one immutable GTK memory texture per
revision. Pass `--cairo` to the executable for the same scene on
a Cairo surface. The X11 check runs both. They share timing, input
and the native controls. Neither imports an external image.

The X11 check requires Xvfb, xdotool, AT-SPI and the Python Xlib
and pyatspi bindings. It resizes the window and uses the same
controls as a player. Press Aim Right, Fire, then Rewind during
flight. Expect five shots again, one shard and a score of 50.
Reset restores the initial state.

In Vector Swarm, drag on the arena. The test watches the white ship
leave its patrol, changes focus during the drag and checks that further
motion leaves it on patrol. The Vulkan test checks normalized positions
before and after a resize and rejects a nonfinite coordinate. A hidden
window pauses through the shared game lifecycle. GTK reports hiding
on unmap, minimize or compositor suspension. An occluded surface can
also stop receiving frame callbacks until the compositor shows it.

ChronoBounce and Vector Swarm embed their sample source and pin the game library and
baked shaders at build time. The library and shader bundle stay
beside the executable. The in-game captions use Pango and Cairo.
Look for a coloured lightning bolt and the caption text in the
game's ink. Vector Swarm also names Pango beside the blur mode.
The headless build without `system-text` retains the fallback font.

## Plant Life

The garden needs the project's compiled icon templates, baked art and
the ALSA development library. Use the repository toolchain to build
the Contract compiler and game shaders. Start in the repository root.

```sh
set -eu
export CARGO_BUILD_JOBS=4
out=$(mktemp -d)
export EXACT_LINUX_WORLD="$out/world.vulkan"
export EXACT_LINUX_ASSETS="$out/world.assets"
cargo run --locked -p contract --bin contract -- build apps/plant-life/app.contract --target linux -o "$out/world.plan"
export EXACT_WORLD_TRIAL_PLAN_SHA256=$(sha256sum "$out/world.plan" | cut -d' ' -f1)
(
    cd game
    cargo build --locked -p exact-game-plant-life --example bake_shaders
    bake="${CARGO_TARGET_DIR:-target}/debug/examples/bake_shaders"
    "$bake" --bake-assets "$EXACT_LINUX_ASSETS"
    "$bake" --contract vulkan "$EXACT_LINUX_WORLD" --meta "$out/bake" --assets "$EXACT_LINUX_ASSETS"
    "$bake" --verify vulkan "$EXACT_LINUX_WORLD" --assets "$EXACT_LINUX_ASSETS"
    export EXACT_LINUX_SHA=$(sed -n 's/^bundle_sha256=//p' "$out/bake")
    export EXACT_VULKAN_MANIFEST_SHA256=$(sed -n 's/^manifest_sha256=//p' "$out/bake")
    export EXACT_LINUX_ASSET_SHA=$(sha256sum "$EXACT_LINUX_ASSETS" | cut -d' ' -f1)
    cargo test --locked -p exact-game-linux-trial --no-default-features --features plant --lib -- --include-ignored
    cargo build --locked --release -p exact-game-linux-trial --no-default-features --features plant
    cp "${CARGO_TARGET_DIR:-target}/release/libexact_game_linux_trial.so" "$out/world.so"
)
export EXACT_WORLD_TRIAL_SHA256=$(sha256sum "$out/world.so" | cut -d' ' -f1)
cargo build --locked --profile host-dev -p exact-linux --features plant-trial --example gtk-world
export WORLD="$out/gtk-world"
install -s "${CARGO_TARGET_DIR:-target}/host-dev/examples/gtk-world" "$WORLD"
xvfb-run -a -s "-screen 0 1080x940x24" dbus-run-session -- python3 host/linux/trials/gtk/desktop_test.py --plant "$WORLD"
```

Keep all five files together. The trial starts at 1,000 × 840.
Narrower windows can overlap the shop and the action bar. The first
frame can take several seconds while the driver compiles shaders.

Walk with WASD or the arrow keys. Space jumps when a button or editor
doesn't have focus. E plants or harvests, Q waters, R refills and F
feeds. Z and C change the camera, V cycles the look and G toggles
smoothing. In the shop, the search field keeps its own keystrokes.
Try buying a seed, advancing an hour in Garden and harvesting the crop.

The game uses the default stereo output through ALSA. The device test
exercises both sample formats without playing through speakers. The
window test plays sound. Select a private output through
`ALSA_CONFIG_PATH` for an unattended run. A running feedbackd can
supply short taps according to its active profile. The garden
continues without either service.

## Install a provider beside the CLI

Use the build above for the game of your choice. From the repository
root, keep the exported digests and set `out` to that trial's directory.
Set `bin` to the directory containing the matching `exact` executable.
Choose one pair per build.

| app | feature |
| --- | --- |
| chronobounce | world-trial |
| vector-swarm | swarm-trial |
| plant-life | plant-trial |

```sh
export EXACT_WORLD_TRIAL_SHA256=$(sha256sum "$out/world.so" | cut -d' ' -f1)
export EXACT_LINUX_SHA=$(sha256sum "$out/world.vulkan" | cut -d' ' -f1)
if [ "$app" = plant-life ]; then
    export EXACT_LINUX_ASSET_SHA=$(sha256sum "$out/world.assets" | cut -d' ' -f1)
fi
cargo build --locked --profile host-dev -p exact-linux \
    --features "world-provider,$feature" --example gtk-world
dest="$bin/exact-linux-$app"
install -s "${CARGO_TARGET_DIR:-target}/host-dev/examples/gtk-world" "$dest"
mkdir -p "$dest.files"
install -m 644 "$out/world.so" "$out/world.vulkan" "$dest.files/"
if [ "$app" = plant-life ]; then
    install -m 644 "$out/world.assets" "$dest.files/"
fi
(cd "apps/$app" && "$bin/exact" build linux --release --version 0.14.0)
```

Use absolute paths. The build produces a movable directory and a
local Debian package. Both need GTK 4.14 and Vulkan. The desktop
launcher opens a disposable game. In the directory, run `./app --keep`
to save. Edit the HUD with `exact dev linux`. A successful edit starts
a fresh game. A failed launch leaves the previous window open.

## Keep progress

The trial normally forgets the game on exit. Run `"$WORLD" --keep`
to play a saved game. On the first run, change the aim or toggle
blur, then close the window. Start it the same way to continue.

The desktop picks `$XDG_DATA_HOME/exact/trials/<app>/<world>`.
Installed providers use a `format-1` subdirectory.
The data home defaults to `$HOME/.local/share`. Only one saved
window can use that directory. A disposable window can run alongside
it. Focus loss, hide and close trigger a save. During play the game
saves after 15 seconds without input. A drag delays that checkpoint.
Forced termination can lose progress since the last successful save.

If a write fails, fix the storage problem and choose Retry. Closing
without saving can lose the latest changes. An incompatible save
stays untouched. For a damaged save, choose Close to leave it in place.
Archive and start over keeps the rejected bytes in the same directory.

The X11 checks exercise retry, relaunch, a competing process, declining
recovery and archiving. The Vulkan tests save an admitted command before
a tick, then reopen twice. Expect one effect and a single period of
absence through hide and close.

Multiple contacts, physical audio output, sleep recovery, device
recovery and sustained full-HD frame pacing remain open. The CLI limits
embedded surfaces to the installed providers above.
