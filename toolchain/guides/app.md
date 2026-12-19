<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Build an app and check a mobile update

Run these commands in the app directory. Setup checks host prerequisites.
It does not check signing identities or the availability of store exporters.

```sh
exact setup --check
exact fmt --check app.contract
exact check app.contract --json
exact verify
exact build web --release --profile direct
```

The web needs no platform SDK on any computer. For a website, the last
command is the release: it writes the site to `.exact/build/web/` in the
app directory.

## Inspect mobile releases

```sh
exact build ios --release --profile app-store --plan --json
exact build android --release --profile play --plan --json
```

Exit zero means the plan completed. Read `result.state` and `result.blockers`.
Without a prepared input these plans are `blocked`. Follow the
[store guide](store.md) to prepare a module or archive, export locally
and review optional service handoffs. Development stamping still uses
the matching iOS host pack.

A game runs the same commands: `exact check` and `exact verify` cover its
Contract HUD, and `exact build web` adds the world only when `web_worlds` in
`app.json` names a built game directory.
[Package the game](../../web/AUTHORING.md#package-a-game-and-its-contract-hud)
to build the HUD and the world together. The `app-store` and `play` plans report
`permits_native_code_ota: false`: a store release takes no compiled Rust
through an update, so a change to a game's simulation ships as a new store
build. The [Play worker](store.md#prepare-on-a-trusted-checkout) packages
the Android renderer when the app declares a world.

## Opt a build into signed updates

Place the release operator's `delivery.json` in the app directory before
building. The file (at most 32 KiB) carries the signed
trust root (`root_text` and `root_version`), `domain`, `channel`, an
HTTPS `origin` URL (or literal loopback HTTP for local testing), and the
build's `target`, `runtime_abi`, `plan_format` and `schema_version`.
Omit credentials, query strings and fragments from the URL.

- On iOS, the [Mac worker](store.md#prepare-on-a-mac) validates and
  bundles the file when it builds a native app from source. The prebuilt
  development host used by `exact build ios` refuses it.
- On macOS, build from source without a host pack, collections or bundled
  HTML pages to include the validated file.
- Static web builds validate and bundle the file unless you build a
  fragment. The generated page stages updates and displays the embedded build.
- Linux reads `delivery.json` only when `host.linux.updates` is set in
  `app.json`. See [Linux signed updates](../../docs/site/pages/platforms/linux.md#signed-updates).
- The Android hybrid builder (`exact build android` and
  `toolchain/mobile_worker.py`) does not bundle `delivery.json` yet.

The release operator generates the keys and trust root and signs the
update metadata. The CLI verifies those signatures.

## Check one pair of updates

Use this workflow when a release operator has supplied all of the following.

- `delivery.json` is the exact copy from the intended iOS, Android or Linux
  build. Verify its provenance separately.
- `prior/update.json` contains signed recovery metadata. For a first update
  use a signed snapshot of the embedded generation.
- `next/manifest.json` contains the proposed bundle manifest. Each generation
  has its own `blobs/<sha256>` files. Mobile manifests include `evolution.json`.
  Linux manifests list `app.exact` alone for next launch and also include
  the build's unchanged `evolution.json` for live updates.

```sh
exact push --check --bootstrap delivery.json --recovery prior/update.json \
  --candidate next/manifest.json --json
```

Save `result.comparison` as `comparison`. Give the external release signer the
exact manifest identified by `result.manifest_sha256` and `result.manifest_bytes`.
The signer assigns a new sequence and returns signed update metadata in
`next/update.json`. The CLI does not issue signatures.

```sh
exact push --stage --bootstrap delivery.json --recovery prior/update.json \
  --candidate next/update.json --expect "$comparison" --out stage --json
```

Use a fresh directory under an existing parent. Check the release identities
and the file receipts. The local result contains `stage/candidate.json` and
verified blobs. Neither command changes a live origin, verifies that a device
runs the named predecessor or tests recovery on hardware.

## Show the release in the app

On iOS and macOS, a build that bundles `delivery.json` checks for
updates after the first frame and applies a staged release on the next
launch without an app command.

On iOS, a Check Now button can call `deliveryCheck()` with the same
configuration. Read `checkStatus`, `staged` and the running `seq`
through `exactDelivery()`.

Linux also supplies the version and build number. In live mode, a Linux
app can offer an update when `staged` is true and switch to it with
`deliveryActivate()`. That command has no effect on iOS, Android or
macOS. See [Read the app's release](../../modules/BUILTINS.md#read-the-apps-release)
for iOS and Linux examples.
