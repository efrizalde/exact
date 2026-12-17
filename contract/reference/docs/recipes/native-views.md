# Recipe: native views

A view needing a platform API (such as an embedded web document via `@exact/webview` or
platform media) is declared through a typed package's `views` schema (`modules/registry/declarations/`)
or an app module listed in `app.json`'s `modules` (hyphenated tag names). A screen of custom
drawing or animation is boxes, SVG and keyframes. Contract places a declared native view tag:

```text
component Clip
  state last = ""
  action seeked(at: string)
    last = at
  view
    column
      video-view source="intro.mp4" message=seeked aria-label="Intro" height=180
      text last testId="last"
```

For an app-owned UIKit or AppKit view, call `events.intrinsicSize(view.intrinsicContentSize)`
from your `ExactNativeInstance` when the control has a natural size. Send both
dimensions in points. Report changes after updating props and send `.zero` to
clear the size. For example, a switch can report its natural size when created
and leave both Contract dimensions automatic. A fixed width or height still
applies. With one automatic dimension, layout uses the natural aspect ratio.

## Choosing a value on iOS

Use a native segmented control when the app only needs a change of value.
Pass the selection down as a prop and bind the change handler by name.

```text
settings-scope mode=scope change=selectScope width="100%" height=44
```

In the [UIKit module](../../../../apple/tool/tests/settings_rows/modules/apple/SettingsRows.swift),
each segment has a `UIAction` with a stable accessibility identifier. Its action
sends the key with `events.change(key)`. Read `mode` on creation and in `setProps`
so the control reflects a reset or a return from another screen. Applying the
prop must leave the change handler silent.

Tapping the selected segment again leaves the value unchanged. Keep individual
buttons when a second press should run an action, such as scrolling back to the top.

## Activating an iOS settings row

An app can register an inset-grouped `UITableView` as a native view. Give the table
its own scrolling area. In `tableView(_:didSelectRowAt:)`, clear the selection
and send the stable row key with `events.message(key)`. Send a message on each
activation, including the same row after Back. Contract's message handler maps
known keys to routes. It leaves the stack alone for an unknown key.

The [settings-row fixture](../../../../apple/tool/tests/settings_rows/app.contract)
shows the route handler. Its [UIKit module](../../../../apple/tool/tests/settings_rows/modules/apple/SettingsRows.swift)
owns the cells and removes the delegate when the instance retires. Run its
touch check on a Mac with the iOS simulator:

```sh
cargo test -p exact-apple-tool --test native_views settings_rows_route_each_selection_once -- --ignored
```

## App-owned views on macOS

List the custom tag in `app.json` and put its Swift implementation in `modules/apple/`.
For example, the following settings also select a startup module and one data file.
Each setting is optional.

```json
{
  "app": { "id": "org.example.gallery", "name": "Gallery" },
  "modules": ["sample-panel"],
  "launch": ["catalog"],
  "host": {
    "macos": {
      "resources": [{ "from": "data/colors.json", "to": "Resources/Gallery/colors.json" }]
    }
  }
}
```

Set `let exactModule: ExactModule.Type = GalleryModule.self`. In that subclass of
`ExactModule`, register an `ExactNativeFactory` for `"sample-panel"` in `views`.
The factory returns an `ExactNativeInstance` whose `view` is an `NSView`. Use
`setProps` to update it, `events.message(text)` to call the Contract `message`
action, and `destroy()` to cancel any ongoing work. A scrolled-out row can retire
while the window stays open. On macOS the factory normally runs after the first
scene is acknowledged. Pass `firstFrame: true` to `ExactNativeFactory` for a
lightweight control that must appear in that scene. If `setProps` throws, the
host can destroy the instance and recreate it with the latest props.

The example links `modules/catalog/apple/launch/*.swift`. Name the entry type
by capitalizing the first letter of the module name and appending `Launch`.
Give each Swift file a distinct name across the app and its modules. For a module
named `apple`, the files under `modules/apple/apple/launch/` belong to startup only.

```swift
import Foundation

enum CatalogLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    let url = Bundle.main.url(forResource: "colors", withExtension: "json",
                              subdirectory: "Gallery")
    guard url != nil else { throw CocoaError(.fileNoSuchFile) }
    return {}
  }
}
```

Launch parts run in list order on the main actor before any session opens. Start
expensive work asynchronously. Return a closure to release resources at termination
or if a later part fails. Module names must be distinct and match `[a-z][a-z0-9]*`.

Resource sources are regular files or directories relative to the app. Destinations
are relative to `Contents` and must start with `Resources/`. Choose distinct paths
outside generated files, `assets`, `webviews` and localization directories. Keep
links, configuration secrets and signing keys out of resource trees. Run
`exact check macos` to check declarations and `exact build macos` to compile the
Swift entry points.

## Package views

In the separate package runtime, native view implementations conform to `ExactNativeView` from the ABI-stable
Swift 6 runtime boundary in `modules/apple-runtime/`, separating snapshot-only synchronous
measurement from `@MainActor` command application (`P2`, `P12`):

```swift
public final class VideoViewHost: ExactNativeView, @unchecked Sendable {
    public func measure(maxWidth: Double, maxHeight: Double) -> MeasuredSize {
        MeasuredSize(width: min(maxWidth, 320), height: min(maxHeight, 180))
    }

    @MainActor
    public func apply(command: ViewCommandEnvelope) throws {
        // Apply sequenced, incarnation-checked view commands on the main actor.
    }
}
```

- **Props and events:** package views accept only their declared props and events (`exact check`
  refuses unknown attributes); app-declared module tags pass string props and standard box
  attributes and events (`press`, `change`, `hover`, `focus`, `blur`, `keydown`, `submit`,
  `load`, `message`).
- **Measurement:** `measure(maxWidth:maxHeight:)` reads only published snapshot state and never
  blocks on main or acquires a door reservation (`P2`).
- **Commands:** mutations enter `@MainActor apply(command:)` through `ViewCommandEnvelope` with
  `commandSeq`, `viewId`, `incarnation`, `requiredMountRevision`, and `ViewReplayPolicy`.
- **Sessions and driving:** drive screens containing native views via `exact dev ios` (toggle
  logs with `l`) or `exact open ios /` and `exact press ios <test-id>`.
- **Zero cost when unused (`P9`):** native view link units enter only through the generated
  registry when declared by the app.
