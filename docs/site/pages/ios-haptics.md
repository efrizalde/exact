# Core Haptics patterns on iOS

Bind an iOS haptic cue to an
[Apple Haptic and Audio Pattern (AHAP)](https://developer.apple.com/documentation/corehaptics/representing-haptic-patterns-in-ahap-files)
file to control its timing, intensity, sharpness, and audio. Custom AHAP
bindings run on iOS devices with Core Haptics hardware; unbound cues and
unsupported hardware fall back to UIKit feedback generators.

## Bind a cue in `app.json`

Copy [harvest.ahap](https://github.com/expo/exact/blob/main/apps/plant-life/haptics/harvest.ahap)
to `haptics/harvest.ahap` beside your `app.contract` and bind it under
`apple.haptics` in `app.json`:

```json
{
  "app": { "name": "Harvest", "id": "org.exact.harvest" },
  "apple": {
    "haptics": { "success": "haptics/harvest.ahap" }
  }
}
```

Trigger the cue in a Contract action. The two pulses in `harvest.ahap` play
once the action commits, even if the action leaves the screen unchanged:

```contract
component App:
  action play:
    haptic("success")
  view:
    button "Play harvest" press=play
```

The allowed cue keys are `selection`, `impact-light`, `impact-medium`,
`impact-heavy`, `impact-soft`, `impact-rigid`, `success`, `warning`, and
`error`. The alias `impact` means `impact-medium`; bind either spelling once.
The same bindings apply to haptic actions, press cues (`-exact-press-haptic`),
gesture cues, and game cues. See the
[rigid snap](https://github.com/expo/exact/blob/main/apps/apple-gestures/haptics/snap.ahap)
and Plant Life's
[continuous pulse with an intensity curve](https://github.com/expo/exact/blob/main/apps/plant-life/haptics/plant.ahap).
A bound pattern supplies its own intensity and sharpness; if UIKit plays an
impact cue instead, it uses the game's intensity.

## Pattern format and files

Use AHAP version 1 (`Version: 1.0`) with at least one `Event` in `Pattern`.
Events may overlap:

- `HapticContinuous` events require a positive `EventDuration` of at most 30
  seconds. `AudioContinuous` and looping `AudioCustom`
  (`EventWaveformLoopEnabled: true`) events also require a positive duration.
- Combine them with `HapticTransient`, `AudioContinuous`, or `AudioCustom`
  events. Set envelopes in `EventParameters`, schedule dynamic changes with
  `Parameter`, and interpolate between non-decreasing time-ordered points with
  `ParameterCurve` (point times are offsets relative to the curve's `Time`).
  Core Haptics applies device defaults and clamps values at playback.
- Keep `.ahap` patterns and custom audio files under `haptics/` without
  symlinks. An `AudioCustom` event's `EventWaveformPath` starts at the bundle
  root, for example `haptics/audio/chime.caf`. Only bound `.ahap` files and
  their referenced waveforms are staged into the app bundle.

Run `exact check ios` from the app directory to validate bindings, AHAP
structure, and `haptics/` paths. Test decoding, timing, and feel on a
supported iPhone.

## Build, updates, and fallback

Bindings require a per-app native iOS build whose embedded plan has a haptic
action, press cue (`-exact-press-haptic`), gesture, or game world; omit
`apple.haptics` if the embedded app has none of those cue sources. A compatible
delivered plan can reuse the binary's bindings. An over-the-air update that
adds a haptic action uses UIKit when the installed host accepts the plan (a
statically linked Core build may still need a new binary if the action uses
code the embedded plan did not link).

From a checkout of the Exact repository, build the sample apps with
`exact-apple-tool`:

```sh
cargo run -p exact-apple-tool -- build device core --app plant-life
cargo run -p exact-apple-tool -- build simulator core --app apple-gestures
```

Use `simulator` in place of `device` to inspect the bundle on a Mac (iOS
Simulator has no haptic hardware). The shared Simulator host supports haptic
actions and press cues; gestures, drag handles (`heightDragFor`,
`transformDragFor`), reorder lists, and declared game worlds require a
standalone build.

Unbound cues, unsupported hardware (including missing audio capability when a
bound pattern uses audio), an overfull pending queue (32 queued cues), and
playback failures fall back to the corresponding UIKit feedback generator,
which can be silent. The host stops active patterns when the scene deactivates.
Apple's
[file playback guide](https://developer.apple.com/documentation/corehaptics/playing-a-custom-haptic-pattern-from-a-file)
includes more examples.
