# Recipe: app.json, assets and modules

`$schema` lists the manifest keys.

```json
{
  "$schema": "../exact2/scripts/app.schema.json",
  "app": { "id": "com.yourcompany.sample", "name": "Sample" },
  "name": "Sample",
  "modules": ["waveform-view"],
  "audio_session": "playback",
  "icons": [{ "src": "assets/icon-1024.png", "purpose": "any maskable" }],
  "protocol_handlers": [{ "protocol": "sample", "url": "/p/%s" }]
}
```

- **`assets/` and `deck/`** ship except `.DS_Store`. Paths omit a leading slash: `image "assets/logo.png"`, `sound`/`playSound`, a `font` block's `400 = "assets/Inter-Regular.ttf"` (`font-family="Inter"`).
- **`modules/apple/*.swift`** (or `*.xcframework`) is the [native module](native-module.md); `modules/web/index.js` is the web side. List hyphenated [native view](native-views.md) tags in `modules` (else `bake-unknown-module`).
- **`audio_session`**: `ambient` (default), `playback`, or `playback-mix`. [Sessions](../reference.md#sounds).
- **`app.id` / `app.name`** come from `exact new`; `app.ts` reads `app.id`. [Release](porting-and-release.md).
- **`host.ios.launchImage`** `{ "src": "assets/splash.png", "width": 276 }` (Android: `host.android.launchImage`). **`host.ios.icon`**: `"art/App.icon"` (`color_scheme_dark.icons` for dark).
- **`protocol_handlers`** maps `sample://p/abc` to `/p/sample%3A%2F%2Fp%2Fabc` at `%s` (`p "/p/:d"`). Cold opens its tab; running, `go` pushes on the active tab, `open` on the route's (`vocab navigate`).
- **Other keys:** `userInterfaceStyle` (`dark`/`light`), `categories`, `data` (`data-*` for hatches), `forma`, `commands` (`exact.mjs` verbs).
- **`strings`**: `{ "base": "en" }` sets the base locale for `strings/<locale>.json`.
- **`env`**: inlined at build, never secrets ([REST server](rest-backend.md)). **`host.web.head`**: [website](website.md).
- **`host.ios.appClip`** `{}`: adds an App Clip (`<app id>.Clip`; `applinks:` becomes `appclips:`).
- [Apple bundle metadata](../reference.md#apple-bundle-metadata) comes from [grants](permissions.md) and vendor SDK keys in `infoPlist`.
- **`host.android`**: Kotlin `permissions`, kept translation `locales`.
- **iOS rebuilds** (`bun exact.mjs ios`) on `app.json`, assets, Swift, grants, `appId`, canvas surfaces, fonts, strings or Rust data; other Contract and TS edits reload ([driving iOS](ios-driving.md)).

## Import from outside the app

Mount an outside directory under a lowercase name beside `app.ts` in `typescript.sources` (types and values are captured):

```json
{ "typescript": { "sources": { "shared": "../shared" } } }
```

```ts
import type { ZoneWire } from './shared/types.ts';
```

A mount's name acts as a directory beside `app.ts` (relative path outside the app, not containing it, not reserved). With `shared.ts` beside `app.ts`, `./shared` resolves `shared.ts`; write the file name (`./shared.ts`, `./shared/index.ts`) to choose either source. Mounts may not overlap. Capture keeps `.ts`, `.js`, `.mjs`, `.cjs`, `.json`, skips `dist`, `node_modules`, `target` and dot-directories, and refuses source symlinks.
