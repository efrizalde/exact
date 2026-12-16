# Recipe: over-the-air updates

Installed iOS, macOS (Developer ID), Android and Linux apps take signed updates
to Contract, assets and `app.ts` (including pure-JS npm packages and
pure-Contract `@exact/*` libraries). Changing `grants`, native code, or native
`@exact/*` packages needs a new binary, as do Mac App Store builds (`exact
appstore` bakes `"0"`, App Review 2.4.5(vii); [store update](store-update.md);
[reference](../reference.md#over-the-air-updates)).

1. **Make a key.** `bun <exact2>/scripts/deploy.mjs keygen myapp` writes a
   composite `MLDSA65-Ed25519-SHA512` key to `$HOME/.config/exact/keys/myapp.pem`
   and prints the public half. For `"appdrop"`, add `--algorithm ed25519`.
2. **Declare it in `app.json`:**

   ```json
   "deploy": {
     "store": { "ios": "A", "macos": "A", "android": "A" },
     "channels": { "prod": "https://updates.example.com" },
     "signing": { "key": "myapp", "keys": { "myapp": "<public half>" } },
     "activate": "app-decides"
   }
   ```

   - `store`: `"A"` links the update store; `"0"` (and absent `android`) links none.
   - `channels`: HTTPS URL serving step 4's directory, or `"appdrop"` (no server; Ed25519 keys only).
   - `signing.keys`: all bare Ed25519 (32 bytes, canonical base64) or all composite
     `MLDSA65-Ed25519-SHA512:<base64>` (1,984 bytes, RFC 10073). Mixing kinds is
     refused at bake and load. Moving kinds is a new binary with its own stream;
     installed binaries stay on theirs ([steps](../reference.md#signing-keys)).
   - `activate`: `next-launch` (default; cold launch or `deliveryActivate()`),
     `app-decides` (`deliveryActivate()` only), or `immediate` (foreground).
   - `check.interval`: seconds between foreground checks (default 900; min 60 on resume).
3. **Build the binary.** Release builds with a store need `EXACT_UPDATE_GENESIS=1`
   (seq 0) or `EXACT_UPDATE_RECEIPT` ([phone builds](mobile-build.md)):

   ```sh
   EXACT_UPDATE_GENESIS=1 bun exact.mjs ios --release
   EXACT_UPDATE_TRUST=production EXACT_UPDATE_GENESIS=1 bun exact.mjs android --release
   ```

4. **Start the stream.** Run `bun exact.mjs push --origin ../origin` (omit
   `--origin` for `"appdrop"` on `push` and `deploy`).
5. **Publish edits.** Run `push` (`--watch` on save) or `deploy` (commits at `HEAD`; `--dirty` for working tree):

   ```sh
   bun exact.mjs deploy --origin ../origin
   bun exact.mjs deploy --origin ../origin --yes
   ```

6. **Offer it.** `staged` is true while an update waits:

```contract
shape Delivery
  staged: bool

component App
  resource delivery = exactDelivery() as shape Delivery
  action update
    deliveryActivate()
  view
    column
      if delivery.staged
        row testId="update-banner"
          text "An update is ready." flex=1
          button press=update testId="update-now"
            text "Update"
```

`deliveryActivate()` and `immediate` wait for composition, pointers, scroll
deceleration, gestures and (for module updates) in-flight requests, then apply
without retry (`state.replacement.pending` names the hold).
