# Standard modules

Exact's standard modules are prebuilt packages for platform features such as
in-app purchases, notifications, and the camera. Each one is in the checkout's
`packages/` folder and is named `@exact/<module>`. To add one, give your agent
the prompt, or run `bun exact.mjs add` in the app's folder:

<!-- tabs -->
<!-- tab: Agent prompt -->

```prompt Add a standard module
Add the Exact standard module that this app needs. The list of modules is https://github.com/expo/exact/blob/main/docs/modules.md, and the Exact checkout has the same page at docs/modules.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. Pick the module for the feature I asked for. If no module fits, or I did not name a feature, ask me.

3. Run `bun exact.mjs add <module>` in the app's folder.

4. Import what you use, as the command says. If it prints a grant, add the grant to app.ts.

5. Tell me which module you added and what the command printed.
```

<!-- tab: Terminal -->

```sh
bun exact.mjs add purchases
```

<!-- /tabs -->

`bun exact.mjs add` adds the module to the app's `package.json` as a path into the
checkout and installs it, so the module never differs from the Exact that the
app compiles against. It installs with the app's package manager: the
`packageManager` of the nearest `package.json` that names one, else the one whose
lockfile is nearest (pnpm, Yarn, npm or Bun), looking up to the repository's root,
else Bun. `--no-install` writes the dependency, installs nothing and says which
install to run. Then import what you use: `use … from "@exact/purchases"`
in `app.contract`, or `import` in `app.ts`. When a module needs the person's
permission, the command also prints the grant to add to `app.ts`. The
[permissions recipe](recipes/permissions.md) shows that flow.

Android's `CAMERA` and `RECORD_AUDIO` need more than their grant lines
(`device.camera`, `device.microphone`): the build declares each only when the
app also calls a name that opens the device in the app, `getUserMedia` for
either and `startSpeechRecognition` for the microphone. The build looks for the
call in the app's `.contract` and `.rs` files, and in `app.ts` and every script
its imports reach, through relative imports, `tsconfig.json` paths or `app.json`
`typescript.sources` mounts. A script that nothing imports, such as
a stale `dist/capture.js`, declares nothing. An app that writes a
line only for the usage key iOS shows before `takePhotoWithCameraApp` or
`recordVideoWithCameraApp` declares neither, since Android's camera app
records under its own permissions.

Many modules use the names of the matching web API. For example,
`@exact/geolocation` has the Geolocation API's `getCurrentPosition`, and
`@exact/purchases` follows the Digital Goods API. A module name links to its
recipe when one exists.

A call that returns nothing, such as `setAppShortcuts` or `requestReview`, is
written once for every host. On a host the module declares it unsupported on
(`unsupported` in its `exact.json`), the call does nothing, and the journal
says so once (`setAppShortcuts: not supported on web, where each call does
nothing`), which is not a refusal. In `app.ts` its promise rejects with
`NotSupportedError`. A feature the module finds missing only as it runs, such
as a browser without the Badging API under `setAppBadge`, is still refused in
the journal. A call that returns a value fails where the host lacks the
feature, so read the module's status source before showing a control that
depends on it, as in `if alarmState.available`.

## Sign-in and security

| Module | What it does |
| --- | --- |
| [`@exact/oauth`](recipes/oauth.md) | OAuth 2.0 and OpenID Connect sign-in from data code: authorization code with PKCE, token refresh, an authorized `fetch`, and sign-out. |
| [`@exact/sign-in`](recipes/sign-in.md) | Sign in with Apple and Google in the provider's sheet or popup, with an ID token for the app's server. |
| `@exact/passkeys` | Passkeys: register, sign in, and tell the credential manager what the server knows. |
| `@exact/local-auth` | A check of the person in front of the device, and secrets that only a person present can read. |
| `@exact/attestation` | A proof for the app's server that a request comes from a genuine build on a genuine device (App Attest and Play Integrity). |
| `@exact/age-range` | The person's age range, as the app stores provide it (Declared Age Range and Play Age Signals). `ageGates` are one to three whole ages from 0 through 150, ascending and at least two years apart; any other gate refuses `TypeError`. |
| `@exact/tracking-consent` | Apple's App Tracking Transparency prompt, on iOS and tvOS. |

## Payments and the app stores

| Module | What it does |
| --- | --- |
| [`@exact/purchases`](recipes/purchases.md) | In-app purchases and subscriptions through the App Store or Google Play. |
| `@exact/payments` | Payment for physical goods and services with Apple Pay or Google Pay. |
| `@exact/store-review` | The store's own rating prompt. |
| [`@exact/store-update`](recipes/store-update.md) | Whether the store has a newer binary of the app, its store page, and Google Play's in-app update flows. |

## Notifications and background work

| Module | What it does |
| --- | --- |
| `@exact/notifications` | Local notifications, their clicks, the app badge, and the permission. |
| `@exact/push` | Push messages from the app's own server, including Expo push token exchange. |
| `@exact/alarms` | An alert at a time or after a countdown that rings through silent mode and Focus. |
| `@exact/calls` | Voice and video calls in the system's call interface: CallKit on iOS, Core-Telecom on Android, and Media Session on the web. |
| [`@exact/background`](recipes/background-work.md) | Work the platform runs while the app is not on screen. |
| [`@exact/background-transfer`](recipes/background-transfers.md) | Uploads and downloads that the system finishes after the app leaves the screen. |

## Location and maps

| Module | What it does |
| --- | --- |
| [`@exact/geolocation`](recipes/permissions.md) | Where the device is. |
| `@exact/geocoding` | Places for an address or a coordinate, from the platform's geocoder. |
| `@exact/geofencing` | Regions the platform watches while the app is closed, with an event when the device enters or leaves one. |
| `@exact/maps` | The `exact-map` view: MapKit on Apple, the Maps SDK on Android, and the app's raster tiles on the web. A `MapMarker` carries `badge` (`option<MapBadge>`, a text pill with `label`, `backgroundColor`, `color`, `borderColor` and `selected` colours), `image` (`option<MapMarkerImage>`, requiring `image=none` on markers without an image), and `zIndex`. `MapMarkerImage` takes an `assets/` `src`, `width` and `height` in `1..128` CSS px, `anchor: option<MapMarkerAnchor>` in `[0, 1]` (pass `anchor=none` for bottom centre `(0.5, 1.0)`), and `selected: option<string>` (pass `selected=none` to scale `src` `1.06×` about its anchor when selected); source images are capped at `16,384` px per side on every host, `image` takes precedence over `badge`, and a missing, oversized, or unreadable image falls back to the platform's default marker. On iOS, macOS and tvOS, `apple.mapType` (`standard`, `satellite`, `hybrid`, `mutedStandard`) and `apple.emphasisStyle` (`default`, `muted`) set MapKit's `preferredConfiguration` before the first `MapsModule.hatch` call and restore the prior configuration when cleared; an authored `apple.emphasisStyle` wins over `mutedStandard` and alone selects a standard map, while `satellite` and `hybrid` ignore emphasis. On Android, `android.mapType` (`normal`, `satellite`, `hybrid`, `terrain`) sets `GoogleMap.mapType` before `MapsModule.hatch` runs at `onMapReady` and restores the snapshotted prior type when cleared (under the agent, plain tiles still win), and `android.mapId` passes a Google Cloud map ID through `GoogleMapOptions().mapId(id)` at creation (a later change after mount is refused with one journal and log line naming `android.mapId`, keeping the existing view). Do not set `preferredConfiguration` (Apple) or `mapType` (Android) in `MapsModule.hatch` when the matching style words are authored. Known differences: a replacement platform provider that ignores these words leaves the map unstyled with no build error; a computed enum style word must be enum-typed; and changing a computed word delivers a props update to the other platforms' providers (the web map redraws its markers, while Android reconciles selection only when `selected` or `markers` changed), while a literal never changes. An Android development build with no Maps key makes no map: the view's box shows text saying the key is missing, a log line says so, and no `load` is raised. |

## Camera, media, and speech

| Module | What it does |
| --- | --- |
| `@exact/camera` | A viewfinder and photo capture, and a photo or video from the system camera. |
| `@exact/media-capture` | Camera and microphone streams (`getUserMedia`), which the camera and recording modules share. |
| `@exact/recording` | Camera and microphone streams recorded to files, and audio levels. Its `<audio-waveform>` view draws a track's level as bars: each bar's height shows the level in dBFS on a scale from 50 dB below full scale to full scale, and the bars scroll by one bar every 50 ms of the session's time. |
| `@exact/photos` | The person's photo library: read photos (`PhotoAsset`, including optional `location: PhotoLocation` from `PHAsset.location` on Apple and EXIF GPS under `ACCESS_MEDIA_LOCATION` on Android), read what changed since a token (`photoChanges`), and add new photos and movies. |
| `@exact/speech-recognition` | Speech to text from the microphone, a stream, or a file. |
| `@exact/speech-synthesis` | Text spoken aloud. |

## On-device recognition and models

| Module | What it does |
| --- | --- |
| `@exact/barcode-detection` | Barcodes and QR codes in a still image, or live in a camera stream the app shows. |
| `@exact/face-detection` | Faces in a still image. |
| `@exact/text-detection` | Text in a still image. |
| `@exact/translation` | Translation and language detection on the device. |
| `@exact/language-model` | The device's own language model. |

## Sensors and device state

| Module | What it does |
| --- | --- |
| [`@exact/device`](recipes/device.md) | The battery, the network type, data saving, and the power state, as live values. |
| `@exact/motion` | Acceleration, rotation, the magnetic field, and orientation. |
| `@exact/altimeter` | Air pressure, and the change in height since reading began. |
| `@exact/pedometer` | The steps the device counted since a given time. |
| `@exact/health` | Steps, distance, active energy, and workouts from the platform's health store. |
| [`@exact/nfc`](recipes/nfc.md) | Read and write NFC tags. |

## The person's data and sharing

| Module | What it does |
| --- | --- |
| `@exact/contacts` | The person's contacts, from the system's picker or the address book. |
| `@exact/calendar` | The person's calendars: add an event in the system's editor, or read and write events. On Android, `saveEvent` and `removeEvent` refuse a recurring series (one with a rule or a list of dates) and an occurrence of one with `NotSupportedError`, and write nothing. |
| `@exact/compose` | The system's mail and message composers, filled in for the person to send. |
| `@exact/clipboard` | Read and write clipboard text and images. On macOS, iOS, Android and Windows, check for pasteable types and clipboard changes without reading the contents. |

## The Home Screen and system search

| Module | What it does |
| --- | --- |
| [`@exact/app-icon`](recipes/alternate-app-icons.md) | The app's icon, chosen from the alternate icons the app ships. |
| `@exact/quick-actions` | The menu on the app's icon. On Android a shortcut's `apple.symbol` is its icon too; one with no `apple.symbol`, or one Android has no glyph for, keeps the launcher's default icon. |
| `@exact/search-index` | The app's content in the system's search. |
| `@exact/widgets` | The configurations of the widgets that the person placed, on iOS and macOS. |

## Desktop

| Module | What it does |
| --- | --- |
| `@exact/dock` | Ask for the person's attention from the Dock or the taskbar. On Windows the taskbar button flashes until the window comes forward for a `critical` request, three times otherwise, or `windows.count` times when the author passes it (a whole number of at least 1, else a `TypeError`). |
| `@exact/login-item` | Open the app when the person logs in. |
| `@exact/global-shortcuts` | Global keyboard shortcuts and listen-only outside pointer button edges while another app is in front (macOS and Windows). |
| [`@exact/desktop-accessibility`](../packages/desktop-accessibility/README.md) | The ARIA role, accessible name, frame, and owning app of the control at a desktop screen point. |
| [`@exact/window-management`](recipes/displays.md) | The displays, where the pointer is, and the window's own outer frame (`getWindowBounds`, desktop hosts and the web). |
| [`@exact/screen-capture`](recipes/screen-capture.md) | Still images of a display, a region, or a window. |
| `@exact/child-process` | Programs that a desktop app's data code starts. |

## Connected devices

| Module | What it does |
| --- | --- |
| [`@exact/usb`](recipes/usb-hid-serial.md) | USB devices and their transfers. |
| [`@exact/hid`](recipes/usb-hid-serial.md) | HID devices and their reports. |
| [`@exact/serial`](recipes/usb-hid-serial.md) | Serial ports: line settings, signals, and the bytes in and out. |
| `@exact/gamepad` | Connected game controllers, their button labels, rumble, and light. |
| [`@exact/local-network`](recipes/local-network.md) | Services on the local network, found by DNS-SD. |

## Web pages

| Module | What it does |
| --- | --- |
| [`@exact/in-app-browser`](recipes/in-app-browser.md) | A web page over the app with the platform's browser controls, or in the browser beside it. |
| `@exact/browser` | Clear the data of a partitioned `iframe`. |
| [`@exact/browser-automation`](recipes/wait-for-a-frame-click.md) | Scripts, input, and dialogs in a partitioned `iframe`'s page. |

## Data and graphics

| Module | What it does |
| --- | --- |
| [`@exact/convex`](recipes/convex.md) | Convex from data code: live queries, mutations, and actions over one socket. |
| [`@exact/model-viewer`](recipes/model-viewer.md) | A glTF model on a canvas, with camera controls, preset views, and labels. |
| [`@exact/shader`](recipes/gpu-shader.md) | A canvas that a WGSL fragment shader draws. |

## Expo Observe

Expo Observe is built into Exact. It is not a package, so `bun exact.mjs add`
does not install it. An app turns it on in `app.json`, as
[Measure an app with Expo Observe](recipes/observe.md) shows.
