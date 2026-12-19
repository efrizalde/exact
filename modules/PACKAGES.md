<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Standard packages

Exact includes 13 standard packages, named `@exact/<name>`, for device
and platform features such as the clipboard, the camera and sign-in. They
come with the Exact toolchain, so there is nothing to install. List a
package in `app.json`, add the grants it asks for and import its
operations in Contract.

Some features need no package. See [built-in features](BUILTINS.md).
For a feature that no package covers, [build an app-owned
module](AUTHORING.md).

## Where packages run

Standard packages run on the web. On iOS, Android, macOS and Linux,
`exact check` refuses calls to standard packages except `writeText`
from `@exact/clipboard` called as a statement. For other device features
on those targets, [build an app-owned module](AUTHORING.md).

When `exact check ios` reports `modules.send`, it names each operation
the host cannot run, even if you imported it under an alias. Adding a
grant cannot supply a missing implementation. The JSON finding groups
the related command, send and completion errors under `consequences`.

Some packages also name targets that they do not support. `exact check`
refuses a call on those targets with `contract-module-target-unsupported`.

| Package | Use it for | On the web |
|---|---|---|
| [`@exact/auth-session`](#exactauth-session) | Sign in through the system browser | `openAuthSession` |
| [`@exact/background`](#exactbackground) | Recurring and one-shot background sync | Refused |
| [`@exact/clipboard`](#exactclipboard) | Read and write the clipboard | All operations |
| [`@exact/device`](#exactdevice) | Device and network details | All operations |
| [`@exact/keyboard`](#exactkeyboard) | Hide the software keyboard | `dismiss` |
| [`@exact/local-auth`](#exactlocal-auth) | Biometric or passcode check | Refused |
| [`@exact/local-server`](#exactlocal-server) | Listen on a local port | Refused |
| [`@exact/media`](#exactmedia) | Record audio and take photos | All operations |
| [`@exact/notifications`](#exactnotifications) | Local reminders | `scheduleLocal` |
| [`@exact/oauth`](#exactoauth) | OAuth 2.0 and OpenID Connect | Refused |
| [`@exact/photos`](#exactphotos) | Pick photos and videos | `pickMedia` |
| [`@exact/sign-in`](#exactsign-in) | Sign in with Apple or Google | Sign-in requires the provider's browser SDK |
| [`@exact/webview`](#exactwebview) | Web view storage partitions | Refused |

Contract imports a package's operations and result shapes. It cannot
import the streams and views that some packages declare, such as
`networkChanges` or `Viewfinder`. `exact check` refuses the import with
`contract-module-stream-unsupported` or
`contract-module-view-unsupported`. `app.ts` cannot call a standard
package: the web build refuses the import with `web.static-required`.

## Add a package

Name the package under `packages` in `app.json`. Add the grants that the
operations you call require under `grants`.

```json
{
  "app": { "id": "com.example.notes", "name": "Notes" },
  "packages": ["@exact/clipboard"],
  "grants": ["clipboard.read", "clipboard.write"]
}
```

Some packages need more settings. Put a package's settings under
`config`, keyed by the package name. Put each Apple usage description
under `apple.permissions`. Put each Android permission under the
top-level `permissions`, with the reason the app needs it.

```json
{
  "app": { "id": "com.example.notes", "name": "Notes" },
  "packages": ["@exact/sign-in", "@exact/media"],
  "grants": ["signin.google", "media.camera"],
  "config": {
    "@exact/sign-in": { "google.serverClientId": "1234-abcd.apps.googleusercontent.com" }
  },
  "apple": {
    "permissions": { "NSCameraUsageDescription": "Take a photo for a note." }
  },
  "permissions": { "android.permission.CAMERA": "Take a photo for a note." }
}
```

`packages` lists the standard packages and the [app-owned
modules](AUTHORING.md) that Contract imports. The separate `modules` key
names code that the app ships in its own `modules/` folder, such as a
custom view tag or the browser code for its app sources. See the [web
data guide](../web/DATA.md).

Run `exact check` with a target, such as `exact check web` or
`exact check ios`, to compare `app.json` with the operations the app
calls. Without a target, `exact check` does not check grants, settings
or permissions.

| Diagnostic | Cause |
|---|---|
| `manifest-package-unlisted` | Contract imports a package that `packages` does not list. |
| `manifest-package-unused` | `packages` lists a package that no Contract file imports. |
| `manifest-grant-missing` | A called operation needs a grant that `grants` does not list. |
| `manifest-config-missing` | A called operation needs a `config` value that is missing or empty. |
| `manifest-usage-description-missing` | An Apple target needs a usage description under `apple.permissions`. |
| `manifest-android-permission-missing` | Android needs a permission under `permissions`. |
| `contract-module-target-unsupported` | The package does not run on the selected target. |

## Call an operation

Import the operations and result shapes you use with `use`. Send an
operation that returns a value to a mutation. The mutation's `then`
action runs after a successful reply. Call an operation that returns
nothing as a statement. Pass options by name.

```contract
use getInfo, DeviceInfo from "@exact/device"

component App:
  state summary = "Not read"
  mutation info as shape DeviceInfo then show
  action read:
    send info = getInfo()
  action show:
    match info:
      some(value):
        summary = value.os + " on " + value.arch
      none:
        summary = "No reply"
  view:
    column:
      button "Read device" press=read
      text (failed(info) ? "Read failed" : summary)
```

A refused or failed call leaves the mutation failed. Read its code with
`match failure(info) { case some(x) => x.code, case none => "" }`.

## Packages

Each table lists every grant an operation needs, including the grants of
the part of the package it belongs to.

### `@exact/auth-session`

Opens a sign-in page in the system browser and returns the callback URL
after it checks the `state` value. On the web, the page opens in a popup.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `openAuthSession` | `url: string`, `callback: string`, `state: string`, `ephemeral?: bool` | `AuthResult` | `auth.callback` |

`AuthResult` is `{ callbackUrl: string, ephemeral: bool }`. The `url` must
use `https`, or `http` on a loopback address. On the web, also list the
callback in `grants` as `"auth.callback <callback URL>"`, or the call
fails with `GrantDenied`.

### `@exact/background`

Registers recurring or one-shot background sync work declared under
`background_tasks` in `app.json`.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `queryAvailability` | none | `BackgroundAvailability` | `background.sync` |
| `registerSync` | `taskId: string`, `minIntervalMs: number` | `bool` | `background.sync` |
| `requestSync` | `taskId: string`, `minDelayMs?: number` | `bool` | `background.sync` |
| `unregisterSync` | `taskId: string` | `bool` | `background.sync` |
| `enqueueTransfer` | `transferId: string`, `url: string` | `TransferReceipt` | `background.transfer`, `net.fetch` for the origin of `url` |

`BackgroundAvailability` is
`{ supported: bool, lifetime: "system-relaunch" | "while-running" | "none", minRecurringIntervalMs?: number, reason?: string }`.
`TransferReceipt` is `{ transferId: string, bytesTransferred: number }`.
`minIntervalMs` is between 15000 and 31536000000 (365 days), and
`minDelayMs` is between 0 and 31536000000; fixed task constraints live in
`background_tasks` in `app.json` (Android WorkManager enforces `any`,
`connected`, and `unmetered`; iOS `processing` maps both `connected` and
`unmetered` to `requiresNetworkConnectivity`, and iOS `refresh` exposes no OS
network flag). On Android, `permissions` needs
`android.permission.ACCESS_NETWORK_STATE` and
`android.permission.RECEIVE_BOOT_COMPLETED` for sync; `enqueueTransfer` is
refused on Android and the web with `contract-module-target-unsupported`,
and on iOS, macOS and Linux with `manifest-grant-scope-owed` because
`app.json` cannot yet scope a grant to an origin. On the web, Contract
calls are refused with `contract-module-target-unsupported` and the web
adapter reports `{ supported: false, lifetime: "none" }`.

### `@exact/clipboard`

Reads and writes the system clipboard. `writeHtml` sanitizes the HTML,
writes it and returns the sanitized HTML. `writePng` sanitizes a PNG or
APNG image before it writes it.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `readText` | none | `ClipboardText` | `clipboard.read` |
| `writeText` | `text: string` | none | `clipboard.write` |
| `writeHtml` | `html: string` | `string` | `clipboard.write` |
| `writePng` | `png: bytes` | none | `clipboard.write` |

`ClipboardText` is `{ text: string? }`, with no text when the clipboard
is empty. Call `readText` from an action that a person starts, such as a
button press. An image can be up to 64 MiB. On iOS, Android, macOS and
Linux, an app can call `writeText` only.

### `@exact/device`

Reads details about the device and its network connection.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `getInfo` | none | `DeviceInfo` | none |
| `getNetwork` | none | `NetworkState` | none |

`DeviceInfo` is `{ os: string, arch: string, logicalCpus: number }`. On
the web, `os` is `"web"`. `NetworkState` is `{ connection: string,
isInternetReachable: bool?, saveData: bool }`, where `connection` is
`"unknown"`, `"none"`, `"wifi"`, `"cellular"` or `"ethernet"`. On Android,
`permissions` needs `android.permission.ACCESS_NETWORK_STATE`.

### `@exact/keyboard`

Hides the software keyboard.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `dismiss` | none | none | none |

On the web, `dismiss` removes focus from a text field in the app. Not on
macOS or Linux.

### `@exact/local-auth`

Asks the person to confirm their identity with a biometric check or the
device passcode.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `canAuthenticate` | none | `LocalAuthCapabilities` | `local-auth` |
| `authenticate` | `reason: string` | `bool` | `local-auth` |

`LocalAuthCapabilities` is `{ biometry: string, canProtectSecrets: bool }`,
where `biometry` is `"none"`, `"weak-class2"` or `"strong-class3"`. Apple
targets need `NSFaceIDUsageDescription` under `apple.permissions`, and
Android needs `android.permission.USE_BIOMETRIC` under `permissions`.
Not on the web or Linux.

### `@exact/local-server`

Opens a listener on a loopback address or a Unix domain socket.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `bindLoopback` | `host: string`, `port: number` | `ListenerInfo` | `net.listen.loopback` |
| `bindUnixSocket` | `path: string` | `ListenerInfo` | `ipc.listen` |
| `closeListener` | `listenerId: number` | `bool` | `net.listen.loopback` |

`ListenerInfo` is `{ listenerId: number, address: string }`. `host` is
`127.0.0.1`, `::1` or `localhost`, and port `0` picks a free port. On
Android, `permissions` needs `android.permission.INTERNET` for loopback
listeners, and `bindUnixSocket` is refused with
`contract-module-target-unsupported`. Not on the web.

### `@exact/media`

Records audio from the microphone and takes photos with the camera.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `startAudioRecording` | none | none | `media.microphone` |
| `stopAudioRecording` | none | `RecordingOutput` | `media.microphone` |
| `takePhoto` | none | `string` | `media.camera` |

`RecordingOutput` is `{ durationMs: number, fragmentedMp4: bool, path: string? }`.
On the web, match `result.path` and pass the string in `some(path)` to a
`local/` provider. Each finished clip has its own `app:/tmp/` file.
Cancelling before the microphone opens yields no file.

Declare `requires fs.read` in the provider's `module.contract` and add
`"fs.read app:/tmp"` to the app's `grants`. In `implementation({storage})`,
`await storage.fs.readFile(path)` returns a fresh `ArrayBuffer` on each
attempt. To discard the clip, declare `requires fs.write`, grant
`"fs.write app:/tmp"` and call `await storage.fs.rm(path)`. The session
drops any remaining clips when it ends. A path cannot reopen a clip after
a reload.

On the web, `takePhoto` returns a `blob:` URL for the photo. For the
microphone, add `NSMicrophoneUsageDescription` under `apple.permissions`
and `android.permission.RECORD_AUDIO` under `permissions`. For the camera,
add `NSCameraUsageDescription` and `android.permission.CAMERA`. Not on
Linux.

### `@exact/notifications`

Schedules local notifications.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `scheduleLocal` | `id: string`, `title: string` | none | `notifications.deliver` |
| `subscribePush` | none | `PushSubscription` | `notifications.push` |
| `unsubscribePush` | none | none | `notifications.push` |

`PushSubscription` is `{ token: string, apnsEnvironment: string? }`.
On the web, `scheduleLocal` requires notification permission for the site.
The package does not request it. On Android, add
`android.permission.POST_NOTIFICATIONS` to `permissions` for `scheduleLocal`.

Web and Android target checks and builds refuse `subscribePush` and
`unsubscribePush` with `contract-module-target-unsupported`. Windows, macOS
and Linux have no notification provider and refuse all three operations.

### `@exact/oauth`

Signs in with OAuth 2.0 or OpenID Connect, using PKCE, and refreshes the
access token.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `signIn` | `issuer: string` | `TokenBundle` | `net.fetch` for the origin of `issuer` |
| `refresh` | none | `TokenBundle` | `net.fetch` for the issuer's origin |

`TokenBundle` is `{ accessToken: string, expiresAtSecs: number }`.
`exact check` refuses both operations on every target with
`manifest-grant-scope-owed`, because `app.json` cannot yet scope a grant
to an origin. For an app that signs in to its own backend, see the
[account sign-in](BUILTINS.md#sign-in-to-an-account) built-ins.

### `@exact/photos`

Lets the person pick photos and videos, and reads the photo library.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `pickMedia` | none | `PhotoAsset[]` | none |
| `queryLibrary` | none | `PhotoAsset[]` | `photos.library` |

`PhotoAsset` is `{ id: string, kind: string }`, where `kind` is `"image"`
or `"video"`. `pickMedia` opens the system picker and needs no grant. Call
it from an action that a person starts. For `queryLibrary`, add
`NSPhotoLibraryUsageDescription` under `apple.permissions`. Android refuses
`queryLibrary` with `contract-module-target-unsupported`. On the web,
`queryLibrary` passes `exact check` but fails at runtime. Not on Linux.

On iOS, if the images are in Files, use
`input type="file" accept="image/*" multiple change=picked aria-label="Choose images"`.
The document picker passes the selected files to
`action picked(files: Picked[])`. The Photos library needs a separate picker.

### `@exact/sign-in`

Shows the Sign in with Apple or Sign in with Google sheet and returns an
identity token for the app's server.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `signInWithApple` | `nonce: string` | `SignInCredential` | `signin.apple` |
| `getAppleCredentialState` | `userId: string` | `enum<"authorized", "revoked", "not-found", "transferred">` | `signin.apple` |
| `signInWithGoogle` | `nonce: string` | `SignInCredential` | `signin.google` |

`SignInCredential` is `{ provider: string, identityToken: string,
userId: string }`, where `provider` is `"apple"` or `"google"`. Pass a new
nonce of 16 to 256 bytes to each sign-in. The Apple operations need
`apple.clientId` under `config["@exact/sign-in"]`, and the Google operation
needs `google.serverClientId` in the same object.

On the web, load Sign in with Apple JS (`AppleID.auth`) or Google Identity
Services (`google.accounts.id`) before calling the corresponding operation.
The page includes the client ID for each provider the app uses. A sign-in
call fails with `Unavailable` if its SDK is missing.
`getAppleCredentialState` reports `"authorized"` for a user who signed in
with Apple in this session and `"not-found"` for an unknown user.

Android refuses `signInWithApple` and `getAppleCredentialState` with
`contract-module-target-unsupported`. Not on Linux.

### `@exact/webview`

Lists and deletes the persistent storage partitions of the app's web
views.

| Operation | Options | Result | Grants |
|---|---|---|---|
| `listPartitions` | none | `PartitionSummary[]` | `webview.partition.admin`, `webview.partition.attach` |
| `deletePartition` | `partitionId: string` | none | `webview.partition.admin`, `webview.partition.attach` |

`PartitionSummary` is `{ partitionId: string }`. The package's `WebView`
view cannot be imported from Contract. Not on the web or Linux.

## Features without a standard package

The Exact 2 docs name packages that are not in this list, such as
`@exact/geolocation`, `@exact/maps`, `@exact/contacts`, `@exact/calendar`,
`@exact/health`, `@exact/nfc`, `@exact/passkeys`, `@exact/payments`,
`@exact/purchases`, `@exact/push`, `@exact/speech-recognition` and
`@exact/widgets`. `exact check` refuses an import from one of them with
`contract-use-standard-unavailable`. Build an [app-owned
module](AUTHORING.md) for one of these features.
