# Duo Lab can meet the six-tab exit criteria without exercising its safe-area screens

**Status** Open · 2026-12-12

**Systems** Apple, Core layout, Contract, Duo Lab, Caltrain

**Related** LLP 1245 D4–D5, LLP 1245.000 S3–S4, LLP 1123

## What the audit found

At exact3 `b30982aabe5dd61b494d99506519dbce19b9b61f`, the waiver in
`rules/DEFERRED.md` includes Duo Lab and Caltrain. S1 and S2 cover viewport
sampling and multiline input. S3 and S4 have partial coverage. S4 names six tabs
and omits `/safe-areas`. The fixture in `copied/fixture.toml` comes from
exact2 `9d95ed765` (November 14). Its compile check cannot exercise the
native screens added in December.

The source snapshot for this inventory is exact2
`3ff4608c9ec9538a639d0df5b39ff49fbf5367ad`. Native hosts switched to content
roots in `1131a8318a`. The safe-area smoke suite arrived in `89fa14b886`.
The design reference is LLP 1123 at `c7d8e9962a28d2ca92757d7063f445793e6cd57b`
in its design repository. The local LLP 1123 is a stub. The
[commit index](closed/20261212-duo-commit-index.md) lists the focused checks
and the remaining work. Full screen comparisons are pending.

## Coverage in the shipping app

At `8a1732bd2c`, Duo Lab declares seven tabs. Of the 40 screen URLs below,
only `/safe-areas/scroll-policies` is in its route table. On the closed
iOS 27.1 Duo simulator, opening `/safe-areas/status-bar` keeps that URL
but shows “Page not found”. The two Contract driver checks pass with
those routes missing. The adapted C3 test below uses a separate app.

## Measurements on 2026-12-12

Reference snapshot `3ff4608c9e`, exact3 base `95002b6e25` plus the owner changes. Rerun the focused checks from the repository root.

| Check | Result | Scope |
|---|---|---|
| `cargo test --locked -p contract --test behavior duo_lab` | 2 passed | The 23 files emit the same tests arrays as the reference. The comparison includes 74 cases, 774 steps, 82 layout assertions, six focus assertions, 25 folds and 12 turns. It validates the test inputs. |
| `cargo test --locked -p exact-core-engine --test layout_env_1245` | 26 passed | Core samples, local inset expressions, rollback and keyboard policies. The Fold tab uses two supplied items. The pane test mounts the complete Pane component twice with the app's 40 rows, edits one draft and presses in the other. |
| `cargo test --locked -p exact-android --lib` | 16 passed | Hostless IME samples for three keyboard policies, cover and safe placement, duplicate updates, dismissal and refusal. Kotlin compiled against API 36. |
| `cargo test --locked -p exact-static-web --test dimensions local_inset_owners` | 3 passed | Generated CSS for inherited edge overrides and typed fallbacks. Refuse invalid lengths and unknown nested variables. |
| `cargo test --locked -p exact-apple-session --test window_abi_1212` | 2 passed | Includes a sheet override, stale generation, duplicate report return to group bounds and revision checks on scroll queries through the C ABI. |
| `cargo test --locked -p exact-apple-tool --test s1_fold_host` | Passed on iOS 27.1 | Simulator probe with supplied frames and the actual viewport bridge. Also exercises controller callbacks and scroll and indicator changes on UIKit views with a test bridge. |
| Reference `cargo test --locked -p contract --test it -- duo_lab` | 14 passed at the pin, 15 with one fixture repair | `KeyboardResizeScreen` requires `autoEdit`. Supply `autoEdit=false` only at its call in the test wrapper. No assertions changed. |
| Reference UIKit tests on iPhone 18 Pro, iOS 27.0 | 27 passed | LocalInsets, ScrollInsetsCrossAxis and ScrollInsetsTransition. |
| Reference UIKit tests on Duo, iOS 27.1 | 88 passed, four skipped | The same three classes plus ArrangementSizing and ContentOwners. Includes unfolded sheet bottoms, scroll position through a deeper inset and pane focus. The skips cover overlay rows, an overlay tap, full-screen presentation and tab-bar reach. |

Run the reference UIKit classes using
`bun host/apple/build.mjs --ios --test --sim <udid> --only <classes>` in
the reference checkout. Use the class names above with the suffix
`IOSTests`. The pane and unfolded sheet files extend `ContentOwnersIOSTests`.

### Viewport comparison

A temporary UIKit probe ran both Swift fold computations on the same
view. The reference used the division query, viewport conversion and
`Segments.split`. Exact3 used the FoldHost observer and sampler with a
view double that requested a reading on layout or a viewport update.
Both reported the same posture, counts and rectangles in the settled
samples. The insets below are UIKit's, in top, right, bottom, left order.

| Display and angle | Window in points | Safe area | Segments |
|---|---:|---|---|
| iPhone 18 Pro | 402 × 874 | 62, 0, 34, 0 | One |
| Duo closed, 0° | 466 × 678 | 0, 84, 34, 0 | One |
| Duo open, 180° | 951 × 669 | 0, 84, 34, 0 | One |
| Duo book, 130° | 951 × 669 | 0, 84, 34, 0 | Width 455.5 each, second starts at 495.5 |
| Duo turned open, 180° | 669 × 951 | 82, 0, 34, 0 | One |
| Duo laptop, 130° | 669 × 951 | 82, 0, 34, 0 | Height 455.5 each, second starts at 495.5 |

The Duo started closed. Open, bend, open, turn, bend, open, turn back,
close and reopen. The keyboard stayed down. The two 130° readings each
had one active division. The closed panel's corner-adjusted margins were
20 on the left and 84 on the right. This compares geometry after each
action. It does not exercise the full app on either device. Screenshots
of this probe cannot qualify the 40 screens or their transitions.

### Route clearance in Core

Run `cargo test --locked -p exact-core-engine --test layout_env_1245 duo_visual`.
The original `keyboard-visual.contract` boots in a 402 × 874 document.
Without a route report the list ends at 874. With 62 above and 34 below,
the route starts at 62, occupies 778 points and ends the list at 840.
The draft and list frame survive keyboard presentation and dismissal.

The Core test supplies the report and checks 34 points of bottom reach
and 328 of keyboard overlap. The Swift probe writes the remaining 294
to both content and indicator insets, repeats the update, then dismisses
the keyboard. It checks the reader in the middle and at the bottom.
It also checks a 34-point gap below the session with zero port reach,
and a cover bar moving from 106 to 47 to zero without a new revision.
The C test queries an in-flight snapshot and refuses a stale revision
and a non-scroll node without overwriting the output.

A generated Core app on the closed Duo simulator (iOS 27.1) used
`keyboard-visual.contract` with a back action on the outlet and a local
top padding read on the header. The native title was visible. The
document measured 466 × 678. The route and native list each started
at y = 82 and measured 382 × 562. A cover variant with the navigation
bar hidden and the title in an ordinary column kept the full route
frame. Both runs used a dismissed keyboard.

A second closed Duo run added a fit-content sheet and presented the
software keyboard. Increasing the content from 140 to 240 points moved
the sheet button from y = 496 to 396. The list stayed at (0, 82) with
size 382 × 562. The 21-point text field moved from y = 607 to 337.
The keyboard began at 418. Presenting the sheet dismissed the keyboard.
After sheet dismissal and scrolling back, the field was at 607 with
its edit intact. This probe used an adapted route on iOS 27.1.

### The 15 reference checks

The rows follow `contract/cli/tests/it/duo_lab.rs` at the reference
snapshot. Use the 402 × 874 phone with 62 above and 34 below. The strip
variant adds 84 on the right.

Run the named Core checks with
`cargo test --locked -p exact-core-engine --test layout_env_1245`.
They use sampled geometry. The [driver tests](../contract/cli/tests/behavior/duo_lab.rs)
preserve inputs and reject malformed actions. Neither run establishes
native screen parity.

| Input | Observation to retain | Exact3 coverage |
|---|---|---|
| Keyboard resize | Root, ordinary, ignore container, ignore keyboard, ignore both end at 840, 840, 874, 840, 874. With keys they end at 546, 546, 546, 840, 874. Dismissal restores the first set. | Core checks all five bottoms together in `local_regions::duo_row_tracks_the_keyboard_and_the_trailing_strip_independently`. The document stays 874 points tall. The same checks run with the 84-point strip. |
| Overlay composer | Composer stays at 840. Field ends at 840 → 546 → 840. A Core test includes an intermediate 200-point overlap with the field ending at 674. | Core checks both edges through dismissal in `owners::overlay_composer_tracks_only_keyboard_overlap_inside_the_route`. |
| Visual resize, partial | List keeps its frame. Bottom reach is 34 and keyboard overlap is 328. Core ends the list at 840 and retains the frame and edited field through dismissal. Core reports both terms. The adapted simulator route above exercises a live docked keyboard. | Core checks the list and draft in `duo_visual_list_ends_above_the_home_indicator` and `duo_visual_keyboard_keeps_list_frame_and_draft_across_dismissal`. |
| Four bars | Filters and toolbar end at x = 318. Toolbar bottom is 840. Center the second bar over it and leave 8 above it for the list. | Pending the stacked bar reservations. |
| Bar grammar | One side before options. Accept `left edge-effect region`. Refuse reversed options, missing side and two sides. | Pending the side and option parser cases. |
| Margins | Left and right pairs are 8/8, 16/16 and 30/17.5. | Pending the directional and readable margin pairs. |
| Container units | 201 × 77.8 becomes 150 wide under a 300-point owner with unchanged viewport. | Core checks the full width, narrow width and return in `container_units::duo_geometry_follows_the_route_while_the_screen_stays_fixed`. A viewport-sized sibling stays fixed. |
| Ignore | Full box reads the strip. Side and bottom probes read 84 and 34 respectively. The aligned 44-point child ends at 874. | The same Duo row test checks the full allocation, local readings and aligned child as the strip appears and disappears. The route narrows to 318 while the side row spans 402. |
| Safe-area padding | Minimum 16 leaves 84 on the strip side. Parent and cleared child read zero. A child that reaches back sees 20. | Core checks reentry and a narrower strip in `owners::nested_padding_only_charges_the_strip_a_child_reenters`. |
| Additional inset | Removing the addition leaves both boxes at 874 and both readings at 34. | Pending the removal and both readings. |
| Attribute lowering | Keep keyboard-bottom/top alignment distinct from both regions/center. Expand the addition to 0 above and 20 below and padding to auto above and 0 left. | Pending the alignment and shorthand comparisons. |
| Keyboard variables | Lower docked, undocked and fallback forms. Refuse an unknown nested variable. | Core checks fallback substitution in `owners::keyboard_remains_live_after_environment_fallback_substitution`. The undocked and invalid forms remain pending. |
| Outside overlay | Reads 62 above, then 62 on each side after rotation, with no bottom overlap. | Core compares the bar and page in `local_regions::outside_overlay_reads_only_the_session_edges_it_overlaps`. The bar follows the top and side insets through rotation and a strip change. Only the page reads the bottom inset. |
| Owner segments, partial | Endpoints 7/7 → 455.5/495.5 → 7/7 at fixed size. Document folds work. Local owner segments remain open. | Document segments run in `duo_fold_tab_keeps_the_selected_detail_through_close_and_reopen`. The two local fallback probes remain pending. |
| Moving edge | Both start at 168. Collapsing the title moves the live edge to 116 and keeps the held one at 168. | Pending the held edge comparison during collapse. |

The app inputs are retained separately from the shipping lab. The
reference asserts 39 distinct iOS routes explicitly and covers
`geometry` with a host-independent test. The other two menu entries
target web and desktop. Migration alone does not make the screens run.
The remaining dependencies include local geometry and native chain
readings, presenter and keyboard variables, fixed overlays and the
native scroll writer. Keep each screen open until the relevant host
has executed its assertions.

### Status bar and sheet clearance (C3)

Run `cargo test -p exact-apple-tool --test navigation_phase system_bars_follow -- --ignored`.
The adapted route uses all four local insets. Compare its controls with
the controller's safe area layout guide after hiding the bars, restoring
them, pushing, presenting, dismissing and returning. While the sheet is
up, compare each page with its own guide. LLP 1105 describes the sampling
and the check for a delayed move.

In the iOS 26.5 simulator the top edge moved 20 → 0 → 20 points on the SE
and stayed at 62 on the 17 Pro. On the iOS 27.1 Duo it stayed at zero
with the cover upright or the inner display wide. The guide and top button
agreed at every sampled commit during these toggles.

To check the Duo separately, leave the large sheet up. Start open, bend to
130°, reopen, turn to portrait on the inner display, bend and reopen, turn
back, close and reopen. The sheet's safe width changed from 653 to 459⅓
points at the first bend and to 374 when closed. The presenter's safe
width was 867 when wide and 382 when closed. In portrait the two safe
widths were 653 and 669. Every sampled edge differed by less than 0.01
point. These comparisons use settled positions between posture changes.
They cover the adapted route, leaving the full lab's native chain readouts
and physical device checks open.

## Scroll Policies on 2026-12-18 (C40)

Run `cargo test -p exact-apple-tool --test navigation_phase duo_scroll -- --include-ignored`.
The release app opens `/safe-areas/scroll-policies`. Check the initial
verdict, select Never, then add 20 points per edge. Switch between fixed
and automatic indicators and try all four content adjustment modes.
Remove the margin. At each of the 11 stops, compare the mounted list
with the controller’s safe area layout guide to within half a point.

| Simulator, keyboard hidden | List size | Adjusted top and bottom | With 20 points added |
|---|---|---|---|
| iPhone 17 Pro, iOS 26.5 | 402 × 874 | 168 and 83 | 188 and 103 |
| iPhone 18 Pro, iOS 27.0 | 402 × 874 | 168 and 83 | 188 and 103 |
| Closed Duo, iOS 27.1 | 466 × 678 | 82 and 34 | 102 and 54 |

The vertical offset stayed at the negative adjusted top. The explicit
vertical indicator insets stayed zero. All three restored the initial
pair. On the iPhone 17 Pro, forcing automatic indicators in the app
left the verdict at “as expected”. The native comparison rejected the
first toggle. The open display, folds and paired reference runs remain
pending.

## S3 acceptance case

The `caltrain_cover_and_sheet_clear_once` test takes the deck padding
from Caltrain and mounts it in a small routed app. Cover leaves the
deck button at 82 points (62 from document `env()` plus 20 authored).
A sheet takes its own 390 × 844 allocation. Under a 106-point top bar,
the cleared button observes zero and an overlapping sibling observes 106.
After collapse the readings are zero and 47. Dismissing the sheet leaves
the deck in place and invalidates the old target.

`owner_refusal_keeps_the_previous_allocation_and_reactive_restore`
forces layout overflow, retries with a valid allocation, then withdraws
the report after an authored change. The scroll probe checks a partial
overlap and zero below the scroll port. The Contract probes combine
document and local lengths, follow a bar collapse and refuse a
self-moving box without publishing intermediate frames. The nested
scroll test checks all three keyboard policies.

Static Apple builds select the new path for a literal keyboard policy
or a local safe-area or keyboard style read. A fit sheet keeps intrinsic
height through growth, width changes and owner withdrawal. Nested
padding clears an 84-point strip once. A child that reaches back 20
points observes 20. When the strip narrows to 8 it observes at most 8.

For a non-routed composer the host reports the gap below the session
with the keyboard height. At 328 points of keyboard, 34 points already
cleared leave 294 for the composer. With content resize, all 328 are
already clear. Both cases keep the original keyboard height available.
Combining a document fallback and a keyboard read with `max()` tracks
34 → 328 → 34 as the keyboard moves.

Stacked bar reservations, local owner segments, automatic web tab and
sheet overrides, the remaining scroll transitions and device checks for
`nav-large` and `sheet-page` remain open.
Use `kernel/src/kernel/content_root_tests.rs` and `observe_tests.rs`
at the reference snapshot for those cases.

## Screen inventory

Each name is a suffix of `/safe-areas/` in exact2's
`apps/duo-lab/safe-areas/screens.contract`. The case IDs come from that
index. These are targets for comparison. Some source tests check only part
of the behavior. Retain each original assertion when adapting a screen.

| Screen | Cases | What to compare |
|---|---|---|
| `status-bar` | C3 | Hide and restore the status bar. The content returns to its original position. |
| `nav-inline` | C7, C12 | A header moved into the bar leaves no second gap. |
| `nav-large` | C8, C9 | First row, inset and header agree through collapse and push. |
| `nav-search` | C10 | Search activation changes the space under the bar. |
| `nav-toolbar` | C11b | The last control stays above the native toolbar. |
| `more` | C11, C41 | The route reads the correct navigation and tab controllers under More. |
| `vertical-bar` | C12a | Toggle the vertical bar and check its side and the space left for content. |
| `strip` | C13, C14 | Content clears the cover strip while the scroll view reaches the edge. |
| `carousel` | C14, C33 | The rail scrolls under the strip while its end items remain reachable. |
| `camera` | C14a | Compare the inner camera exclusion with the actual reserved region. |
| `segments` | C15 | Change posture at fixed bounds. Route segments update and disappear when flat. |
| `sheet-page` | C16, C17, C23 | The sheet owns its dimensions while the underlying document keeps its size. |
| `sheet-detents` | C18, C20, C24a, C26 | Check each stop with and without the keyboard and test input behind an undimmed sheet. |
| `sheet-form` | C19 | Only the attached sheet inherits the window's bottom obstruction. |
| `sheet-fitted` | C24 | Changing content resizes the sheet and its height settles. |
| `sheet-nested` | C22 | The inner sheet reads its immediate presenter. |
| `fullscreen` | C21 | The presented route clears its own window edges. |
| `popover` | C24b | Verify the anchor and presenter when a compact width changes the presentation. |
| `dialog` | C24b | A centered box reads zero and a top banner sees the top inset. |
| `panes` | C24c | Grow and shrink the lower pane. Only that pane takes the bottom inset. |
| `moving-edge` | C8, C11a | One hero follows the collapsing title while the other keeps the largest inset. |

The 21 screens above each have a sibling `<screen>.test.contract`. The next
19 use `apps/duo-lab/safe-area-screens.test.contract`. Together the files
contain 40 explicitly iOS tests. Keyboard has two and geometry has a shared
test. The other two index entries are `web-owners` (V6) and `mac-window` (C47).

| Screen | Cases | What to compare |
|---|---|---|
| `keyboard` | C25, C27, C28 | Check the field and last row with docked, floating, hardware and dismissed keyboards. |
| `keyboard-resize` | C29 | Both columns end at the keyboard while the document keeps its height. |
| `keyboard-tracking` | C29a | Compare the composer with the keyboard frame as it approaches and leaves. |
| `composer` | C33a | Keep the list between the controls and the moving composer. |
| `edge-art` | C30 | Artwork fills the unsafe edges while text stays clear. |
| `ignore` | C31 | Each edge opted out of clearance reports its overlap. |
| `padding` | C32, C36 | Compare minimum spacing with the local inset and check what children read. |
| `additional` | C36 | Add, reduce and remove an inset without feeding it back into the next measurement. |
| `bars` | C37 | Check the list against authored bars on all four edges. |
| `extended-layout` | C38 | Check the visible route's bar preference and bounds after each toggle. |
| `reach` | C39 | Painting beyond an edge leaves geometry and observations unchanged. |
| `extend` | C39 | Reflected pixels stay behind children and leave layout unchanged. |
| `scroll-policies` | C40 | Check adjusted content and indicator insets separately in each mode. |
| `ancestors` | C41 | Compare each reported inset with the matching controller in the chain. |
| `captures` | C41 | A sheet can read the measurement captured by its ancestor. |
| `margins` | C34 | Compare margins, readable width and corner adjustments with UIKit. |
| `geometry` | C35 | Check container units in local space and the next update after reading geometry. |
| `native-views` | C42 | Check the native view's visible edge separately from its layout box. |
| `feedback` | C44 | An unstable measurement reports the chain responsible. |

## Evidence for closing the issue

1. Map each case to an exact3 test or an explicit scope decision in S3 or S4.
   Start with the 15 hostless tests in `contract/cli/tests/it/duo_lab.rs`
   and the separate `apps/duo-lab/fixtures/` for root auto, cover, embedded
   controllers, split views, aspect fit and keyboards. Keep fast tests in
   the gate. Retain a failing mutation for each claimed behavior.
2. Preserve native assertions from `host/apple/tests/ExactKitTests/`,
   especially `LocalInsetsIOSTests`, `ContentOwnersUnfoldedSheetIOSTests`,
   `ScrollInsetsCrossAxisIOSTests` and `ScrollInsetsTransitionIOSTests`.
   Include the indicator change during a fold (`4c413a23f9`), keyboard
   focus during a back swipe (`4cd2df5554`) and both pane bottoms on a
   book fold (`e84a195b1b`). Review later changes to these paths at cutover.
3. In the device tier, compare the same actions on both builds with
   UIKit as the reference for disputed behavior. Use exact2's
   `scripts/duo/safe-areas.mjs` for open and closed, and
   `scripts/duo/fold.test.contract` for book and laptop folds. Check on a
   conventional iPhone too. Record build, OS, pose, keyboard state, frames,
   offsets, reachable taps and screenshots. Check focus, selection and
   scroll position through transitions.
4. Check native scroll frames independently of the app's own verdicts.
   On `nav-large`, `strip` and `carousel`, compare the distance from the
   frame to the scrollport with the obstruction to within half a point.
   On the closed Duo with a 34-point bottom inset, the lower pane should
   measure 234 → 284 → 234 points. The open layout hides that pane.
5. Record executed cases by pose. The exact2 driver in
   `scripts/smoke-duo.mjs` can exit zero on
   an unsupported simulator and can skip software keyboard checks. Mark
   missing runs as pending. Keep severe failures open under LLP 1245 D4–D5
   until the regression test passes and its negative control fails.

## Landmarks acceptance case

Use the Landmarks template at `51e32047c05ce77a530ec71136fa15f784523e82`
with the reference engine at `7fdeb616b6670b0822ca693bec2df2beaed8c82e`.
Keep the 31 general cases and both open Duo cases intact. Run each on
its declared platforms. The open Duo tests need platform touches.

1. Migrate a copy of `landmarks/app/app.contract`. Check that the window
   and map declarations remain on their original elements. Syntax
   migration succeeds. Lowering still refuses the six uses of the five
   capture names. Moving the local reads to the moving children changes
   their meaning.
2. The alternative in LLP 1245.000 S3 uses a document environment length
   in the hero and a padded overlay with a positioned inner box for the
   badges. This clears the six name errors in a trial build. The iOS build
   still refuses safe-area ignore and extend, keyboard geometry events,
   search placement, the inspector, drag and drop, and `escapeHtml`.
   Keep those behaviors in the app while resolving the diagnostics.
3. With the build runnable, compare the compact map, hero pull, search,
   detail transition, favorites, editing and inspector on a phone and
   closed Duo. Open the Duo to 180 degrees and replay both cases in
   `duo/open.test.contract`. Check the single Back action and the restored
   40-point search gap. Compare keyboard and sheet transitions as well as
   settled frames.

The Core map case isolates the window term using a fixed 200-point
base. It does not exercise container units or the pull gesture. The
UIKit test uses a nested controller, a grouped list and an injected
84-point side band. It counts invalidations added by the writer after
UIKit settles each top change. It leaves total work during a live
navigation transition and full app parity open.
