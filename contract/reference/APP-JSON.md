<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# App manifest and grants reference

Put `app.json` beside `app.contract`. It describes the app's identity, packages and platform settings. The only required top-level key is `app`, with `id` and `name`. Run `exact check` to catch unknown keys and other errors against `tools/browser/app.schema.json`.

The schema covers more than any one host supports. Run `exact check ios` or `exact check web`, for example, to verify the packages, grants and settings for that host.

- List [module capabilities](#module-capabilities) such as `clipboard.write` in the `grants` array in `app.json`.
- Declare [grant lines](#grant-lines) such as `clock` in the data module when a host requires them.

```json
{
  "app": { "id": "com.example.sample", "name": "Sample" },
  "name": "Sample",
  "start_url": "/",
  "icons": [{ "src": "assets/icon-1024.png", "purpose": "any maskable" }],
  "grants": ["clipboard.write"]
}
```

Rebuild each target after changing the manifest or grants. Run `exact build ios` for iOS or `exact --static-web build . --out dist` for a static site.

## Identity and install

To publish a web app manifest with a static site, set `start_url` to a path such as `/` and list at least one icon in `icons`. The build includes `id`, `name`, `short_name`, `display`, `start_url`, `theme_color`, `background_color`, `launch_handler.client_mode` and `icons` when supplied.

Use the optional `host.web.head` array for extra tags. Omitting it has the same effect as supplying an empty array.

| Key | Value | What it does |
|---|---|---|
| `$schema` | path or URL | An editor uses this for completions and checks. An app under `apps/` can use `../../tools/browser/app.schema.json`. |
| `app` | object, required | Set `id` to a reverse-DNS identifier you own, such as `com.example.myapp`. Each part must start with a letter. Apple uses it as the bundle identifier. Set `name` to the native display name. The defaults for `version` and `buildNumber` are `"1.0.0"` and `"1"`. `origin` names the web sign-in origin. `command` names an Exact 2 CLI shim. |
| `name` | string | The full name in the web manifest and the default web page title. |
| `short_name` | string | The name where space is short, such as a home screen or a dock tile. |
| `id` | string | The web manifest's `id`; usually the same as `app.id`. |
| `description` | string | What the app does, in a sentence, for an install prompt or a store listing. |
| `start_url` | string | The first path of an installed web app or a fresh routed iOS window. A path other than `/` on iOS needs a linked host. |
| `display` | `fullscreen`, `standalone`, `minimal-ui` or `browser` | How an installed web app is framed. `standalone` gives it its own window without browser chrome. |
| `display_override` | list of display modes | Preferred display modes in order, such as `window-controls-overlay` for content beside the window controls. |
| `orientation` | Screen Orientation value, such as `portrait` | The default orientation. iPhone and Android lock to it; iPad keeps every orientation, as its multitasking requires. |
| `lang` | BCP 47 tag | The page's `<html lang>` and the web manifest's language. Default: `en`. |
| `icons` | list of `{ src, sizes, type, purpose }` | Put icons under `assets/`. Static web accepts PNG, SVG, ICO and WebP and uses the first icon as the favicon. For an iOS distribution build, supply an Icon Composer project in `host.ios.icon` or a square `maskable` or `any` icon of at least 1024 px. |
| `background_color` | `#RGB`, `#RRGGBB` or `#RRGGBBAA` | The first frame's background: the web page, the iOS launch screen and the Android launch window. Unset, each platform uses its own. |
| `theme_color` | color | The web manifest's theme color, which a browser uses for its toolbar and an installed app's title bar. |
| `color_scheme_dark` | object | Replacements in a dark scheme: `background_color`, `theme_color` and `icons`. |
| `userInterfaceStyle` | `automatic`, `light` or `dark` | The appearance from launch. `automatic` (default) follows the device; `light` or `dark` fixes it on iOS, tvOS, macOS and the web. Android, Linux and Windows follow the device. |
| `categories` | list of categories, such as `productivity` or `puzzle-games` | What the app is, for a store or catalog. The first one Apple has sets the Apple bundle's category, and a game category turns Game Mode on. |
| `privacy_policy` | https URL | The URL of the privacy policy for the app's store listings. |

## System integration

How the app appears outside its own window: the system's menus, share sheets, links, widgets and purchases.

| Key | Value | What it does |
|---|---|---|
| `shortcuts` | list of `{ name, url, short_name, description, icons }` | Menu items for the app icon. Each opens its `url` at the navigation root. Set `navigate=` on the root component's outermost node. |
| `protocol_handlers` | list of `{ protocol, url }` | URL schemes the app opens. A native host delivers the whole incoming URL at the `%s` of `url`, an absolute app path such as `/open?u=%s`. `distribution_only: true` registers a handler in Apple bundles only for an archive or `--distribution` build (and skips registering it on local module routes). |
| `file_handlers` | list of `{ action, accept, name }` | The file types the app can open and the action to run for each. |
| `share_target` | `{ action, params, method, enctype }` | The `action` path names the receiving route and `params` names the shared fields. Omit this key for iOS. Exact does not build an iOS share extension. |
| `launch_handler` | `{ client_mode }` | Where a launch or an opened document lands: `navigate-existing` (default) delivers it to the front window, `navigate-new` opens a window per document, and `focus-existing` brings the front window forward. |
| `open_url` | `{ schemes }` | URL schemes `openURL` may hand to the system beyond `http`, `https`, `mailto` and `tel`, such as an editor's `vscode`. An undeclared scheme stays refused. |
| `intents` | `{ entities, tools }` | Describes Contract tools for Apple App Intents, Android AppFunctions and WebMCP. The prebuilt iOS host cannot run these tools through Siri or Shortcuts. |
| `widgets` | list of widget entries | Home Screen and Lock Screen widgets: each a `kind`, the `component` that draws it, its `props`, `refresh`, `families` and `preview`. |
| `live_activities` | list of Live Activity entries | Live Activities: each a `kind`, the `component` that draws it, its `state` and `preview`, with `push` for updates by push. |
| `watch` | `{ source, component }` | The app's Apple Watch screen: a Contract file beside `app.contract` and its root component, compiled to its own live plan. |
| `purchases` | `{ catalog }` | In-app purchases: `catalog` is a JSON file of products, relative to `app.json`, whose ids are the products set up in App Store Connect and Play Console. |
| `audio_session` | `ambient`, `playback` or `playback-mix` | The audio session the app's sounds share. `ambient` (default) mixes with other apps and obeys the silent switch, `playback` ignores the switch and interrupts other audio, and `playback-mix` ignores the switch and mixes with other audio. |
| `background_tasks` | list of `{ id, kind, handler, constraints }` | Background sync tasks. `kind` is `refresh` or `processing`; `handler` names the exported zero-argument app source; `constraints` fixes network (`any`, `connected`, `unmetered`) and platform power flags (`ios.requiresExternalPower`, `android.charging`). iOS derives `UIBackgroundModes`, physical `BGTaskSchedulerPermittedIdentifiers` slots, and pre-scene registration from this list. See [`@exact/background`](../../modules/PACKAGES.md#exactbackground). |

### Tool metadata on iOS

Each `intents.tools` key names a Contract `tool`. Its entry requires a nonempty `title`. The optional `doors` list selects descriptors for `apple`, `android` or `web`. A `destroys` tool can select only `apple`.

- Under `parameters`, use the action's parameter names. Each accepts `title` and `description`. A string can name an `entity` declared in `intents.entities`. A number can specify `"type": "integer"`.
- The only Apple settings are `apple.phrases` (a list of strings, each containing `${applicationName}`) and `apple.authentication` (`required`, `local` or `always`).

The Apple descriptor records the tool's inputs, result schema and confirmation requirement. It does not register a shortcut. Use `description` to explain an input and the Contract `fails when` clause to report failure. No manifest key sets a custom Siri prompt for a missing value or offers to open the app on failure.

For a parameter's `prompt`, `apple.openOnFailure`, `apple.systemImage` or `apple.tool`, `exact check` reports `[app-manifest]` with `Remove unknown key` at the field's path. `exact build ios --plan` stops with `build.stamp-refused`. Remove the named key.

With a valid tool and its metadata, `exact build ios --plan --json` exits 0 with `stampable: false`. The `native_reasons` list identifies two blockers.

- `/intents` requires a native binary (`manifest_native_binary`).
- The prebuilt host cannot run the Contract `table.tools` entries (`core_engine_unsupported`).

For the prebuilt host, omit both `intents` and the `tool` declarations. Call the underlying action from a control and handle missing input and failures in the app.

## Packages and modules

Which packages and native modules the app links, and how each is configured.

| Key | Value | What it does |
|---|---|---|
| `packages` | list of names, or an object | List the packages Contract imports, such as `@exact/clipboard` or `local/camera`. A list gives each package empty settings. An object gives each package its settings by target, as its interface declares them. Refer to a secret by the environment variable that holds it, such as `{ "env": "EXACT_GOOGLE_MAPS_API_KEY" }`. |
| `modules` | list of tags | Custom element tags served by the app's module. An undeclared custom tag can cause `bake-unknown-module`. On the web, `"app-sources"` without a `modules/web` directory selects [trusted browser sources](../../web/DATA.md#trusted-browser-sources). |
| `grants` | list of strings | The [module capabilities](#module-capabilities) and any scoped entries the provider requires. |
| `link` | list of runner capability names or `local/<slug>` | Runner capabilities (such as `markdown`, `motion`, `router`, `sqlite`, `auth_session` or `presence`) or `local/<slug>` packages that a production native build links ahead of use. Otherwise a build links what the app and its grants use. These are distinct from `app.json` `grants`. |
| `config` | object | Named configuration strings by first-party package id. |
| `moduleConfig` | object | Settings keyed by module name. Settings alone do not activate a launch module. |
| `implementations` | object | The implementation each module interface binds on a target when the build cannot choose alone, as `{ "@exact/geolocation": { "web": "@fast/geolocation-web" } }`. Two candidates with no entry here are refused (`bake-implementation-ambiguous`). |
| `launch` | list of module names | Launch modules in startup order on macOS. iOS refuses these entries with `contract-module-target-unsupported`. |
| `hatches` | list of words, or an object | The app's hatch words: a node marked `hatch="word"` hands its platform view to the app module. An object names the platforms that handle each word, as `{ "avatar": ["ios", "macos", "web"] }`. A word the Contract uses that this key lacks is refused (`bake-undeclared-hatch`). |
| `data` | list of words | The app's `data-*` attribute words, without `data-`. A `data-*` attribute in the Contract that this key lacks is refused (`bake-undeclared-data`). |
| `permissions` | object | Permission names and usage text, shared by platforms. Standard packages with Android permissions require each permission here (for example, `"android.permission.CAMERA": "Take a photo."`). |
| `android` | `{ permissions }` | List of Android permissions the app approves for `AndroidManifest.xml` fragments from the local modules it selects. |
| `apple` | object | Apple build switches: `permissions` (usage text by permission name), `haptics` (a haptic cue to an AHAP file under `haptics/`), `twoFingerWorlds` and `launchLink`. |
| `worlds` | object | 3D game world surfaces on iOS, macOS, Android, Linux and the web: each Contract canvas surface name to its Rust world crate. Android supports a single `"world"` surface key. |

## Module capabilities

List the capabilities your operations require in `app.json`. Run `exact check` with a target, such as `exact check ios`, to catch a missing capability (`manifest-grant-missing`). A check without a target can pass with a missing grant.

See [standard packages](../../modules/PACKAGES.md) for target support and per-package requirements. If a target check reports a missing setting, use the diagnostic to find the key.

- For `manifest-usage-description-missing`, add the Apple usage text in `apple.permissions`.
- For `manifest-android-permission-missing`, add the Android permission and its purpose in top-level `permissions`.
- For `manifest-config-missing`, supply the package setting in `config`.

For example, an app that takes photos and copies text includes these entries in its manifest.

```json
{
  "grants": ["media.camera", "clipboard.write"]
}
```

The table includes the streams and views declared by each package. Contract can import the operations and result shapes. It refuses imports of standard package streams (`contract-module-stream-unsupported`) and views (`contract-module-view-unsupported`).

| Capability | Package | Needed by |
|---|---|---|
| `auth.callback` | `@exact/auth-session` | `openAuthSession`. On the web, also add `"auth.callback <callback URL>"` to the same array. |
| `background.sync` | `@exact/background` | `queryAvailability`, `registerSync`, `requestSync` and `unregisterSync` |
| `background.transfer` | `@exact/background` | `enqueueTransfer` and the `transferProgress` stream (`enqueueTransfer` also needs a URL-origin grant) |
| `clipboard.read` | `@exact/clipboard` | `readText` |
| `clipboard.write` | `@exact/clipboard` | `writeText`, `writeHtml`, `writePng`, and the built-in `copyText` |
| `ipc.listen` | `@exact/local-server` | `bindUnixSocket` |
| `local-auth` | `@exact/local-auth` | `authenticate` and `canAuthenticate` |
| `media.camera` | `@exact/media` | `takePhoto` and the `Viewfinder` view |
| `media.microphone` | `@exact/media` | `startAudioRecording`, `stopAudioRecording` and the `pcmTap` stream |
| `net.listen.loopback` | `@exact/local-server` | `bindLoopback`, `closeListener` and the `requests` stream |
| `notifications.deliver` | `@exact/notifications` | `scheduleLocal` and the `actions` stream |
| `notifications.push` | `@exact/notifications` | `subscribePush`, `unsubscribePush` and the `silentPush` stream |
| `photos.library` | `@exact/photos` | `queryLibrary`; picking photos (`pickMedia`) needs no grant |
| `signin.apple` | `@exact/sign-in` | `signInWithApple` and `getAppleCredentialState` (also needs `config["@exact/sign-in"]["apple.clientId"]`) |
| `signin.google` | `@exact/sign-in` | `signInWithGoogle` (also needs `config["@exact/sign-in"]["google.serverClientId"]`) |
| `webview.partition.admin` | `@exact/webview` | `listPartitions` and `deletePartition` (also requires `webview.partition.attach`) |
| `webview.partition.attach` | `@exact/webview` | A `WebView` in a storage partition, `listPartitions` and `deletePartition` |

For a [web provider that reads recordings](../../modules/PACKAGES.md#exactmedia), declare `requires fs.read` in the local module and list `"fs.read app:/tmp"` in `app.json` grants. To delete a clip, declare `requires fs.write` and grant `"fs.write app:/tmp"`.

The manifest cannot scope a standard package grant to a URL origin or path prefix. Both `@exact/oauth` operations fail with `manifest-grant-scope-owed`. The same applies to `enqueueTransfer` on iOS, macOS and Linux. Android and the web refuse that operation with `contract-module-target-unsupported`.

## Grant lines

### Named TypeScript sources

Each named `app.ts` call in the native TypeScript runtime starts with fresh module state. Grant `clock` for `Date` and `crypto.random` for `crypto.getRandomValues`, `crypto.randomUUID` and `crypto.subtle.digest`. Put the lines in one string literal or a template without interpolation.

```ts
export const grants = `clock
crypto.random`;
```

For an app that calls a named TypeScript source, `exact check ios`, `exact check android` and `exact check --strict` flag a computed grant string, `timers` or `sqlite.open` with `contract-ts-grants`. Use `after(ms, action)` in a Contract task for a delay. For SQLite on iOS, expose the operations through an [app-owned module](../../modules/AUTHORING.md). A `net.fetch` line cannot add a `fetch` global. Declare HTTP requests as [Contract sources](../../web/DATA.md#data-layers-and-appts).

### Data module grants

Each line limits an operation that a host already provides. Granting a file path, for example, does not give an `app.ts` function a file API. The default web build has its own [rules for TypeScript sources](../../web/DATA.md).

For example, an iOS request can read an additional secret already in the Keychain. Declare the grant in `app.ts`.

```ts
export const grants = "secret.keep device.key";
```

If the app uses a Rust data crate instead, return the literal from `grants()` in `data/src/lib.rs`. The data module parser skips blank lines and lines beginning with `#` and rejects the set if a line fails to parse.

| Line | Target | Operation |
|---|---|---|
| `net.fetch https://api.example.com` | An `http` or `https` origin: scheme, host and optional port, no path | `fetch` to that origin. |
| `net.fetch https://*.example.com` | `*` as the leftmost label of a domain with at least two labels | `fetch` to every host strictly under the domain. |
| `net.fetch https:` | A scheme alone | `fetch` to every origin of the scheme. |
| `net.fetch local-network` | The word `local-network` | `fetch` to devices on the local network. |
| `net.websocket wss://feed.example.com` | The same four forms, with `ws` and `wss` | A `WebSocket` to the target. |
| `net.dns-sd _wled._tcp` | A DNS-SD service type | Discovering that service on the local network. |
| `net.listen unix:/tmp/app` | `unix:` or `unix:<absolute path prefix>` | Listening on a Unix domain socket with `exactListen` on desktop hosts. |
| `fs.read app:/`, `fs.write doc:/` | An absolute path, `app:/`, `doc:/`, `home:/<folder>` or, for `fs.read` only, `bundle:/` (JSON-quote a path with spaces) | Reading or writing files under the path. `home:/` needs a folder under it. |
| `doc.keep` | None | Keeping chosen `doc:/` documents across launches (`recentDocuments` and `forgetDocument`). |
| `sqlite.open doc:/notes.db` | A path, as for `fs.write` | Opening the SQLite database. |
| `env.read HOME` | An environment variable's name, or `login:<NAME>` for a login shell variable | Reading the variable. |
| `secret.keep session` | A name of 1 to 64 lowercase letters, digits, `.`, `_` or `-`. Include at least one character other than `.` and avoid the reserved prefix `exact.presence.` | Keeping a secret in the platform's keychain. You can require [user presence](#require-user-presence). |
| `secret.hold ssh.password` | A secret name, as for `secret.keep` | Holding a volatile secret for the current launch only. Cannot share a name with `secret.keep` (`secret-name-twice`). |
| `storage.kv drafts` | A scope of 1 to 64 lowercase letters, digits, `.`, `_` or `-`, with at least one character other than `.` | A key-value store under the scope. |
| `process.spawn /usr/bin/tar` | An absolute path, a `bundle:/`, `home:/` or `app:/` path (never a bare namespace or `doc:/`), or `path:<name>` for a program on `PATH` | Starting the program. |
| `surface.read world`, `surface.write world` | A canvas surface name | Capturing or restoring the named surface. |
| `device.camera cameraPurpose` | A device name and the strings key of its purpose | Camera access. See [Device grants](#device-grants). |
| `auth.session https://accounts.example.com` | An origin, or `https://*.domain` | Signing in through the system browser at the origin. |
| `auth.callback com.example.app:/oauth` | The exact callback URI | Receiving the sign-in callback. |
| `auth.passkey example.com` | A relying-party ID | Passkey operations for a module interface that requests `auth.passkey`. |
| `browser.automation` | None | Driving a partitioned web view for a module interface that requests it. |
| `payment.apple-pay merchant.com.example.shop`, `payment.google-pay` | A merchant ID for Apple Pay, no target for Google Pay | Platform payment sheets for a module interface that requests them. |

`exact check` warns when the app reaches a runner-gated device (`device.midi` through `exactMIDI()`, `requestMIDIAccess` or `sendMIDI`) without its line or with a purpose key missing from the strings table (`grant-device-missing`). It also warns when the app starts a program through `@exact/child-process` without a `process.spawn` line, or calls a native module that asks permission without the line its interface names (`grant-missing`). Each warning gives the line to add. A passing check does not validate every grant line.

### Require user presence

To protect a kept secret, add one policy after its name, as in `secret.keep session user-presence`. Choose `user-presence`, `biometry-any`, `biometry-current-set` or `device-credential`.

After the policy, you can add `optional` to let the user choose whether to protect the secret. Put any platform options last.

- Apple accepts `apple.accessible=whenPasscodeSetThisDeviceOnly` or `apple.accessible=whenUnlockedThisDeviceOnly` for accessibility. Other options are `apple.orWatch` and `apple.orCompanion`.
- Android accepts `android.strongBox`.

## Device grants

The list maps each device grant to its iOS usage keys and Android permissions. Host support depends on the operation. For a package such as `@exact/media`, follow its [module capability requirements](#module-capabilities) even when a device line names the same hardware.

For a line marked `<key>`, supply a key from the base strings table so the purpose can be translated.

```ts
export const grants = 'device.geolocation-approximate locationPurpose';
```

`strings/en.json` holds `{ "locationPurpose": "Shows the weather where you are." }`. Omit the key for a line that takes none, such as `device.push`.

- `device.microphone <key>`: iOS `NSMicrophoneUsageDescription`; Android `RECORD_AUDIO`.
- `device.microphone-background <key>`: Android `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MICROPHONE`; needs `device.microphone`.
- `device.calls <key>`: Android `MANAGE_OWN_CALLS`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_PHONE_CALL`, `FOREGROUND_SERVICE_MICROPHONE`, `USE_FULL_SCREEN_INTENT`; needs `device.microphone`.
- `device.camera <key>`: iOS `NSCameraUsageDescription`.
- `device.geolocation <key>`: iOS `NSLocationWhenInUseUsageDescription`; Android `ACCESS_FINE_LOCATION`, `ACCESS_COARSE_LOCATION`.
- `device.geolocation-approximate <key>`: iOS `NSLocationWhenInUseUsageDescription`; Android `ACCESS_COARSE_LOCATION`; instead of `device.geolocation`.
- `device.geolocation-background <key>`: iOS `NSLocationAlwaysAndWhenInUseUsageDescription`; Android `ACCESS_BACKGROUND_LOCATION`, `RECEIVE_BOOT_COMPLETED`; needs `device.geolocation`; not with `device.geolocation-approximate`.
- `device.notifications <key>`: Android `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED`.
- `device.push`: needs `device.notifications`.
- `device.speech-recognition <key>`: iOS `NSSpeechRecognitionUsageDescription`.
- `device.photos-add <key>`: iOS `NSPhotoLibraryAddUsageDescription`.
- `device.photos <key>`: iOS `NSPhotoLibraryUsageDescription`; Android `READ_EXTERNAL_STORAGE maxSdkVersion=32`, `READ_MEDIA_IMAGES`, `READ_MEDIA_VISUAL_USER_SELECTED`, `ACCESS_MEDIA_LOCATION`.
- `device.health-read <key>`: iOS `NSHealthShareUsageDescription`; companion key `NSHealthUpdateUsageDescription`.
- `device.health-write <key>`: iOS `NSHealthUpdateUsageDescription`; companion key `NSHealthShareUsageDescription`.
- `device.contacts <key>`: iOS `NSContactsUsageDescription`; Android `READ_CONTACTS`.
- `device.calendar <key>`: iOS `NSCalendarsFullAccessUsageDescription`; Android `READ_CALENDAR`; Android `WRITE_CALENDAR` for writes.
- `device.calendar-write-only <key>`: iOS `NSCalendarsWriteOnlyAccessUsageDescription`; Android `READ_CALENDAR`, `WRITE_CALENDAR`.
- `device.local-network <key>`: iOS `NSLocalNetworkUsageDescription`.
- `device.local-auth <key>`: iOS `NSFaceIDUsageDescription`; Android `USE_BIOMETRIC`.
- `device.midi <key>`: no iOS key or Android permission.
- `device.motion <key>`: no iOS key or Android permission.
- `device.background-sync`: no iOS key or Android permission.
- `device.periodic-background-sync`: no iOS key or Android permission.
- `device.background-fetch`: no iOS key or Android permission.
- `device.login-item`: no iOS key or Android permission.
- `device.global-shortcuts`: no iOS key or Android permission.
- `device.attestation`: no iOS key or Android permission.
- `device.age-range`: no iOS key or Android permission.
- `device.shareplay`: no iOS key or Android permission.
- `device.tracking <key>`: iOS `NSUserTrackingUsageDescription`.
- `device.alarms <key>`: iOS `NSAlarmKitUsageDescription`; Android `SCHEDULE_EXACT_ALARM`, `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED`, `WAKE_LOCK`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_SYSTEM_EXEMPTED`.
- `device.nfc <key>`: iOS `NFCReaderUsageDescription`; Android `NFC`.
- `device.serial`: no iOS key or Android permission.
- `device.hid`: no iOS key or Android permission.
- `device.usb`: no iOS key or Android permission.

A companion key uses the same purpose text when the other HealthKit grant is absent. An Android calendar operation that writes events also needs `WRITE_CALENDAR`. A package can require additional permissions. For example, `@exact/media` requires `android.permission.CAMERA` for `takePhoto`.

When a line needs another, include both lines. For example, declare `device.microphone` alongside `device.microphone-background`, each with a purpose key. Choose only one of `device.geolocation-approximate` and `device.geolocation`.

## Data, build and run

How the app's TypeScript and Rust run, what the build reads and which commands the app adds.

| Key | Value | What it does |
|---|---|---|
| `env` | list of names or `{ name, launch }` entries | Public settings read as `import.meta.env.NAME`. The trusted web source build checks for undeclared and unused names and takes each value from the environment, then `.env.local`, then `.env` beside `app.json`. The values ship with the app. Keep secrets out of them. |
| `strings` | `{ base }` | The string tables in `strings/<locale>.json` beside `app.contract`, read by `t("key")`. `base` (default `en`) is the locale every `t` is checked against and the others fall back to. |
| `typescript` | `{ placement, sources, platforms }` | Where `app.ts` runs: `placement` is `main` (default) or `worker`, globally or per platform. `sources` names directories outside the app that its TypeScript imports, as `{ "core": "../../src/core" }`. |
| `rust` | `true`, `false`, a mode or an object | On the web, `module.package` names the Rust logic crate. Rebuild and relaunch after editing app Rust code. The schema still accepts replacement modes, but Exact 3 does not replace a running app's Rust crate. |
| `server` | `{ database }` | Server configuration for tests and verification. `database: false` declares a server that keeps no database. |
| `commands` | object | The app's own verbs for the `exact.mjs` app script that Exact 2 created, each a command as an argument list. Exact 3 does not ship `exact.mjs`, so nothing runs them. |
| `before_build` | argument list | A command that Exact 2's `exact.mjs` ran before each build to prepare files the repository does not hold, such as `["bun", "scripts/fetch.mjs"]`. Exact 3 does not ship `exact.mjs`, so nothing runs it. |
| `preload` | object | Named requests sent at process start, by hosts that support them: `url`, `method`, `headers`, `body`, `timeoutMs` and `when` (`start` or `foreground`). Strings may use `{secret:NAME}` for a `secret.keep` grant and `{env:NAME}` for a declared setting. |
| `event_streams` | object | Declared event streams, each with an `on_event` handler and optional `on_open`, `on_end` and `idle_ms`. A publication target must support them. |
| `auth` | object | System browser sign-in. `{ "scope": ... }` names the scope; `kind: "oauth2-pkce"` sets `issuer`, `authorizationEndpoint`, `tokenEndpoint`, `clientId`, `scopes`, `callback` and the kept `secret`, with `web` for a [same-origin cookie session](#web-cookie-sessions). |
| `forma` | path | The app's design: a `.forma` file relative to `app.json`. Default: `app.forma` beside `app.contract`, when there is one. |
| `frame_health` | `{ mode }` | Frame timing preference. `core` requests counters from launch and `off` disables them. |
| `regions` | object | Linked region requests and their transport and artifact limits. |
| `brand` | `{ logo, wordmark }` | The app's logo and wordmark (`image`, `text`, `font` and `weight`). |
| `verify` | `{ accept }` | Findings of `verify`'s check that are the app's design, such as a brand palette's contrast, so the check accepts them. |
| `dev` | `{ rebuild }` | Rebuild preferences for `rust` and `typescript`, each `"save"` (default) or `"manual"`. |

### Web cookie sessions

Set `auth.web.kind` to `"cookie-session"`, provide a valid `auth.issuer` and set `session`, `signIn` and `signOut` to paths on the page's origin. Use an account operation such as `exactAccount()` in Contract. The manifest alone leaves API requests anonymous. The backend holds tokens and sets an `HttpOnly`, `Secure`, `SameSite=Lax` cookie.

Every backend must implement the following checks, including backends for pages without routes.

1. Mint a new login generation at each sign-in, even for the same subject. Encode at least 128 random bits as unpadded base64url. Keep the generation through token refresh. Signed out uses the literal `none`.
2. Return `Exact-Login: <generation>` and `Cache-Control: no-store` on the session GET. Its JSON body keeps three string fields. Set `state` to `signed-in` with a nonempty `subject`. Any other `state` counts as signed out and takes an empty `subject`. `error` may describe a failure. The session request carries no generation.
3. Before running any handler for a declared same-origin source or either account POST, compare the request's `Exact-Login` with the generation derived from the cookie. If absent, malformed or different, return an empty `409` with `Exact-Login: changed` and `Cache-Control: no-store`. Reveal neither the login nor the subject. Perform no application read, write, upstream call or cookie change.
4. For every accepted request, return the generation derived from the incoming cookie in `Exact-Login`, even on an application conflict or a POST that changes the cookie. The browser cannot detect a backend that applies a mismatched write and falsely confirms it. See the [reference middleware](https://github.com/expo/exact/blob/main/web/tests/auth-cookie/login.mjs).

Exact reserves the header and sends it only to the page's origin. The generation stays in memory and out of app code, storage, URLs, cross-tab messages and logs. Exclude this header from server logs too. A session answer without the generation blocks all source traffic. A source answer that does not confirm it cancels pending work, clears private answers and drafts, and triggers a session check. Queued writes fail with `login-changed`. A failed check or a repeated rejected generation leaves the account in `error`, and the console says what was missing. When a document opens under another subject, the other tabs clear their work at once. When it opens under the same subject, they read the session again and clear their work only if the generation changed. The page needs [Web Locks](https://developer.mozilla.org/en-US/docs/Web/API/Web_Locks_API) and reports `error` without them.

Use a live, whole document. The publisher refuses snapshots, split regions, embedding, fragments and `keep`. It refuses `event_streams`, whose answers cannot confirm the header, and a source that declares `Exact-Login` itself. Contract has no source form for EventSource, WebSocket, beacon or navigation requests. Routed account pages also refuse `persist`.

## Hosts and release

Per-platform host settings, how people install the app and where its updates come from.

| Key | Value | What it does |
|---|---|---|
| `host` | object | Each platform's host settings under `web`, `ios`, `macos`, `android`, `linux`, `windows`, `tvos` and `watchos`. The schema accepts `head`, `csp` and `cspReportOnly` in `host.web`. Static builds accept local stylesheet links and deferred scripts in `head`. `host.ios` takes, among others, `buildNumber`, `deviceFamily`, `minimumOS`, `icon` (an Icon Composer project), `launchImage`, `appClip`, `associatedDomains`, `backgroundModes` and `urlSchemes`; raw `host.ios.infoPlist` and `host.ios.entitlements` dictionaries are refused (use typed fields and grants). `host.macos` takes `minimumOS`, `activationPolicy`, `window`, `urlSchemes`, `store`, `storeSources`, `workspace`, `prewarmReader` and `workerEngine`. `host.windows` takes `window`, and `windows`, `linux` and `android` accept `painter`. |
| `install` | object | How people install the app, under `web`, `ios` and `macos`: `methods` (each a `kind`, such as `browser`, `testflight`, `app-store`, `download` or `terminal`, and a `url`), an optional `recommended` method and further `urls`. |
| `deploy` | object | Where the app's updates come from and how they apply: `channel`, `channels`, `signing` (`keys`, `key`), `activate` (`next-launch`, `app-decides` or `immediate`) and per-platform `store`. It is policy, never identity. |
| `toolchain` | content hash | Written by the toolchain: the web toolchain archive the app is pinned to. |
| `toolchainRelease` | object | Written by the updater with the pin: the accepted signed toolchain release. |
| `toolchainVerifiedRelease` | object | Written by `exact update --check`: a newer signed release it verified, removed when the update is applied. |
| `toolchainTrustMigrated` | boolean | Set by trust enrollment and by an update verified through the app's trust state. |

Do not edit the four `toolchain` keys by hand.

### macOS window size

All four dimensions in `host.macos.window` measure the content area in points. A standard title bar takes additional space above it.

- `width` and `height` set the main window's opening size. They default to 900 by 640.
- `minWidth` and `minHeight` set the minimum size for the main window and windows opened by name, including Settings. They default to 320 by 240.

Each dimension must be positive. The minimum width and height cannot exceed the corresponding opening dimensions.

## Static web build

Switches for `exact --static-web build`. See the [web reference](../../web/README.md) for the build itself.

| Key | Value | What it does |
|---|---|---|
| `web` | `{ url_states, snapshots }` | The finite URL states a static build publishes and their snapshots; see [URL snapshots](../../web/README.md#url-snapshots). |
| `web_host` | `patterns` or `exact-path` | Whether the host that serves the build routes by pattern (`patterns`, default) or only by exact path (`exact-path`). A single client shell needs `patterns`. |
| `web_routes` | object | `client_shell` publishes one document for all client routes. With `reserved_literals`, a literal path wins over a later capture, including in tabs. This option excludes typed parameters, redirects and static pages. `preserve_query_order` keeps query keys in order. `numbered_queries` lists keys that also accept a suffix such as `-1`. |
| `web_entries` | list of paths | Paths to pre-render beyond `/`. |
| `web_closure_limit` | integer from 1 to 4096 | The most URLs the build pre-renders as cold documents. Default: 512. |
| `web_drawers` | object | Canvas 2D drawers by name, each `{ wasm, memory_pages }`: a WebAssembly file inside the app and its fixed memory, 1 to 65536 pages. |
| `web_live_markdown` | boolean | Render changing Markdown documents and keyed resource rows with the shared Rust reader. |
| `web_mounted_references` | boolean | Resolve dynamic ID references against unique targets in the mounted app. |
| `web_previews` | `{ origin }` or `{ origins }` | The fixed origins of sandboxed web previews. |
| `web_settings` | `{ namespace, version, slots }` | Root settings kept under stable same-origin storage keys. `namespace` defaults to `app.id`. |
| `web_shortcuts` | `{ in_editors, repeat, when_hidden }` | Run visible buttons' `aria-keyshortcuts` in the current document or modal: `in_editors` chords also act in text fields, `repeat` chords on a held key, and `when_hidden` names buttons whose shortcuts work while hidden. |
| `web_source_worker` | worker name | A worker in `modules/web` that a live Markdown reader with app sources runs in. |
| `web_styled_markdown` | boolean | Draw inserted Markdown fields as styled text with source offsets and local undo. |
| `web_tooltips` | object | How manual tooltips show: `placement` (`above` or `below`), delays, `viewport_inset` and dismissal. |
| `web_worlds` | object | Built game directories inside the app, by Contract canvas surface name. |
