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
build. The initial Android Play product has no world renderer.

## Check one pair of updates

Use this workflow when a release operator has supplied all of the following.

- `delivery.json` contains the exact bootstrap from the intended iOS or Android
  build. Verify its provenance separately.
- `prior/update.json` contains signed recovery metadata. For a first update
  use a signed snapshot of the embedded generation.
- `next/manifest.json` contains the proposed bundle manifest. Each generation
  has its own `blobs/<sha256>` files, including the bytes indexed as
  `evolution.json` in its manifest.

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
