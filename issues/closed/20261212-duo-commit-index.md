# Safe areas and Duo in the two exact2 histories

**Status** Closed · 2026-12-18 · LLP 1245.000 S1, S3 and S4

**Resolution** The index accounts for 679 main-history revisions and 51
branch experiments. Commit `aad2854135` fixed the three regressions below.
On `8a1732bd2c`, the iOS 27.1 Duo simulator probe kept a single viewport
for a supplied inactive division. Removing the activity check split it.
Restoring the old styles in Core moved the reading column from 20 to 52
points and grew a 669-point scroll view to 4,529 points.

The keyboard case also exposed a defect in the authored Panes layout.
In the 669 × 951 laptop pose, a 328-point keyboard left only 127.5 points
below the hinge. Activity still occupied 455.5 points. Each scroll view
now fits the part of its segment inside the route. The Core test
`local_regions::duo_panes_keep_the_hinge_fixed_as_the_keyboard_covers_each_segment`
checks partial and full coverage, then dismissal, on `/panes`.

Run `cargo test --locked -p exact-core-engine --test layout_env_1245` and
`cargo test --locked -p exact-apple-tool --test s1_fold_host -- --nocapture`.
The [screen inventory](../20261212-ios-duo-safe-area-parity.md) remains
open for native comparisons, including fold timing, focus and real touches.
Use this index to find tests for those screens and related behavior such
as folding during search, list reuse and scrolling during a transition.

## What transfers

Three regressions reproduced on exact3 `95002b6e25` with these probes.

| Reference | Failing observation | Exact3 test and limit |
|---|---|---|
| `252e93f41d` and the active divider filter in `ExactViewIOS.swift` | An inactive division splits the flat inner panel. | `apple/tool/tests/s1_fold_host.rs` exercises active and inactive samples with identical frames. A bent hinge can report posture before any region activates. The probe supplies the frames on the simulator. It does not move the hinge. |
| `0fa5c27a98` | A closed screen's reading column begins at 52 points with a 20-point leading margin and an 84-point trailing strip. | `duo_reading_body_tracks_the_strip_without_centering_the_opposite_margin` measures the app style on both sides. The probe also checks the note header offsets with the same 16-point padding. |
| `e84a195b1b` | A 5,681-point document makes the scroll box 5,681 points tall on a 669-point screen. | `duo_panes_stay_in_their_segments_when_the_document_is_taller_than_the_screen` measures both app scroll boxes through book, laptop and book again. Both real Pane components retain their drafts and counters with 40 rows apiece. |

The last two tests run in `engine/core-engine/tests/layout_env_1245.rs`.
The pane check exercises both editors, the repeated content and a button.
It uses sampled viewport values. The native arrangement controller, actual
keyboard focus and menus still need device checks in the full app.

The Fold tab in `duo_fold_tab_keeps_the_selected_detail_through_close_and_reopen`
also checks the two equal halves in the open 951-point viewport. With two
fixture items the selected title stays 16 points inside the detail after
a fold and through close and reopen. The [measurement record](../20261212-ios-duo-safe-area-parity.md)
separates the Core cases from simulator sampling and native host tests.

The [reference checks](../20261212-ios-duo-safe-area-parity.md#the-15-reference-checks)
map the safe-area observations to current Core tests. In particular, the
geometry screen changes the route width while leaving the window fixed.
Check both the route and the viewport values before assigning a mismatch
to the native host. The keyboard and ignore cases share one Core test,
`local_regions::duo_row_tracks_the_keyboard_and_the_trailing_strip_independently`.
It reads the route and child frames while the keyboard and trailing strip
change independently. Native focus and taps still need a device run.

## Treatment of each revision

The last column gives the recommended use of the revision. These are
triage decisions based on the changed paths, subject and topic. A mixed
revision can supply a test directly even when its implementation needs
adaptation. The label gives no assurance that the code has landed.

| Treatment | Count | How to use the revision |
|---|---:|---|
| Copy | 2 | Changes confined to portable screen inputs and supporting evidence. Keep their final form in the captured corpus. |
| Adapt | 451 | Changes with implementation paths in the relevant lanes. Use current semantics and recover behavior through the test in that row. Preserve Swift that depends only on UIKit where it fits the existing owner. |
| Evidence | 223 | Tests, docs, scripts, device verification or other hosts. Use the observation to check the port. |
| Retired | 3 | Keep control-bar visibility, reach and usable height as tests. The old inset credit and scrollbar gutter calculations were replaced by content roots and the scroll writer. |
| Trial | 51 | Branch experiments outside the main history. Check whether an observation is still missing before using one. |

One mixed example is `89fa14b8860a`. Its screen inputs are in
`contract/cli/tests/fixtures/duo-lab`. Its native observations require
S3. Use `1131a8318a31` for the change in ownership and the final source
snapshot for subsequent corrections.

## Reading the index

The earlier repository ends here at `0b5ce1a6909ea7453915f05d98b82fdc9c982a65`
(E). The release repository continues under a separate history, sampled
at `3ff4608c9ec9538a639d0df5b39ff49fbf5367ad` (R). Some early changes
arrived in bulk imports. A commit count therefore measures provenance,
not distinct defects.

The search covered all 1,538 commits reachable from those revisions with
the requested author identities, associated agent identity or explicit
coauthor credit. It considered subjects, messages, changed paths and
changed lines for inset, fold, viewport, keyboard, bar and container
behavior. It also screened 653 commits reachable only on other available
refs. Anonymous bot changes without credit cannot reliably be attributed.

The 679 main-history references below include dependencies, tests,
diagnostics, docs, prior approaches and related hosts. Of these, 533
have direct authorship, 89 have agent authorship and 57 have coauthor
credit. A, G and C mark those groups respectively. The last section
separates selected branch experiments from landed work.

Read each row as a lead. The fourth column points to one changed test or
fixture at that revision when available. A dash means no such path
was selected. Inspect the full change with `git show <revision>` in the
indicated repository. The topic summarizes the subject. An old policy
may have been superseded, particularly before `1131a8318a`. Use the
final behavior and current UIKit measurements to resolve conflicts.
Do not import a whole host, replace the session model or apply an old
intermediate change solely because it appears here.

## Fold geometry and layout regions (20)

Keep fractional edges, a real zero-width crease and a flat inactive division distinct. Replay a delayed activation without changing bounds. The FoldHost probe checks a division outside a child viewport and the retry limit. Check an occlusion clipped by Split View and a keyboard that cuts off the lower segment. Compare the sampled rectangles with rendered edges and hit targets. S1 handles the sampled grid. Delivery timing and local projection remain open.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `57ab536e3d5d` | Keep compact calc(env()) lengths finite and preserve cancellation | `kernel/tests/it/env.rs` | Adapt |
| E · C | `d5d6deddbf17` | Evaluate CSS length arithmetic and percentage comparisons | `contract/cli/tests/it/insets.rs` | Adapt |
| E · C | `b0e24ded455e` | the Duo follows UIKit through rotation and resizing | — | Evidence |
| E · C | `a5479ba5f985` | An escaped space no longer ends an env() variable's name | `kernel/tests/it/env.rs` | Adapt |
| E · C | `e905ecee09b5` | env() reads the platform's layout margins, readable width and corners | `kernel/tests/it/regions.rs` | Adapt |
| E · C | `78e5ccb2952e` | Duo lab: the laptop fold, and smoke checks for the band and sideways range | `scripts/smoke-duo.mjs` | Adapt |
| E · C | `aab59c1faed8` | Duo docs: what Xcode 27.1 shows, not its pre-releases | `scripts/smoke-duo.mjs` | Adapt |
| E · A | `f701bd1b332e` | docs: every iPhone Duo runs iOS 27.1 or later | — | Evidence |
| R · G | `feaef2ef52e4` | iOS: apply a resize before the trait or tint change that comes with it | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Adapt |
| R · G | `63c31a58c351` | A box reads its owner's segments by name (LLP 1123 D16, D10) | `contract/cli/tests/it/owner_segments.rs` | Adapt |
| R · A | `252e93f41dcf` | The iOS host reads the fold through UIKit's typed reserved regions | — | Adapt |
| R · A | `930f74d3eca8` | On iOS an agent's explicit size has none of the device's safe area | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Adapt |
| R · A | `115b14bd624a` | Rename the fold finding hinge, split pairs only with the phone open | `scripts/check-regions.test.mjs` | Adapt |
| R · A | `65026b2c3349` | A fold across a player beside its scroller names arrangement (LLP 1188 D4) | `scripts/check-regions.test.mjs` | Evidence |
| R · A | `cd2435523952` | Reserved regions reach exactGeometry, and mirrored goes | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `d900d08815b4` | The iOS host fits the first root to the window's aspect-fit guide | `host/apple/src/regions_tests.rs` | Adapt |
| R · A | `5ddda655fa01` | An owner's chrome carries the screen's auxiliary areas | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `e960def83a81` | A painted owner's update carries the fold's segments in its own space | `host/painted/src/presenter/owners_tests.rs` | Adapt |
| R · A | `2bdf0e795fac` | Filter live exactViewport readers on single-field viewport updates | `runner/tests/it/viewport.rs` | Adapt |
| R · A | `b62b5d40d2cd` | Keep UIKit's margins on a reserved region Split View clips | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |

## Duo Lab and arrangement (73)

Use the retained app and the two layout tests above. Carry over the remaining assertions from `scripts/duo/fold.test.contract`, the safe-area screens and the arrangement tests. Edit a draft and scroll before changing layouts. Reopen a hidden pane and verify the same draft, selection, position and Back target. Check divider placement and the note controls in every pose.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `2fb082d18128` | Give the Duo lab the platform's tab bar | — | Adapt |
| E · C | `db7388124b8d` | duo-lab keeps its screens clear of the Duo's rounded corners | — | Adapt |
| E · C | `e252e4da0776` | Use the platform's colour roles in the Duo lab and its smoke fixtures | — | Adapt |
| E · C | `0b6ef62f60c0` | Give the Duo lab's Reflow and Images UIKit's large titles | — | Adapt |
| E · C | `230acc9abcaf` | Keep the Duo lab's controls off the hinge, on the trailing segment | — | Adapt |
| E · C | `b27f874ea2c6` | duo-lab folded under the web's layout: panes and sheet end with the routes | `scripts/smoke-duo.mjs` | Adapt |
| E · G | `01da81eba738` | Duo Lab: centre panes that do not scroll, and move them on a fold | `scripts/smoke-duo.mjs` | Adapt |
| E · A | `a8749ba48b77` | Duo Lab has a native icon and a capitalized form title | — | Adapt |
| E · A | `1162dba46bf5` | duo-lab: the note screen says it hides the tab bar on purpose | — | Adapt |
| E · A | `846fde6f2644` | iOS scroll pump: no frames while text waits for a worker | `host/apple/tests/ExactKitTests/ScrollPumpIOSTests.swift` | Adapt |
| E · A | `2c78d3cf6649` | Duo Lab retains panes across native and authored layouts | `scripts/smoke-duo.mjs` | Adapt |
| E · A | `c733ee5423e6` | UIKit containers arrange retained authored panes | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| E · A | `3d8c492b374d` | Honor UIKit behavior for arranged panes | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · A | `a68d4e9ecdcb` | Duo Lab adds an Arrangement screen like the UIKit reference | — | Adapt |
| R · A | `2623fbea7300` | iOS arranged panes keep their route's edge while UIKit resizes them | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · A | `485676b16bc1` | The Arrangement screen names each menu once, and its diary is corrected | — | Adapt |
| R · A | `50ac36f133bf` | iOS: a pane UIKit hid keeps its place when its arrangement ends | `host/apple/tests/ExactKitTests/NativeListScrollIOSTests.swift` | Adapt |
| R · G | `2bfe919de662` | iOS: a pane UIKit shows again waits for a size to scroll or own an edge | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · A | `9a3efe9107f5` | Duo Lab's Fold detail draws each paragraph of an item's body | — | Adapt |
| R · G | `c6b5bfa66cc0` | The guide says how an arranged pane is sized, the diary is fixed | — | Evidence |
| R · G | `cba045b65484` | The Duo Lab test formats its ignore alignments without a reference | `contract/cli/tests/it/duo_lab.rs` | Evidence |
| R · A | `3d0d814e93ca` | The arrangement tests check what an iOS 27.1 Duo does | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Evidence |
| R · G | `874b8b3b4b07` | An arranged pane's percentages on the axis it is sized along are cyclic | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · G | `c0176d9f48c5` | An arranged pane keeps its owed scroll position while UIKit adopts its inset | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · A | `f5aefee7bf75` | Record what holds back telling hidden arranged panes as covers | — | Evidence |
| R · A | `1b411dbfaed5` | Document how a capped arranged pane handles a percentage height | — | Evidence |
| R · A | `369cf409d2ae` | Duo Lab's authored panes stay clear of an iOS book fold | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · G | `8636aa27383e` | An arranged pane leaves its scrollTop to UIKit once it joins its inset | `host/apple/tests/ExactKitTests/ArrangedScrollTopIOSTests.swift` | Adapt |
| R · A | `86cc22b0b5b8` | Record that an arranged pane's scroll handoff can stay open | — | Evidence |
| R · A | `3757b7a8b911` | A hidden arranged pane is covered whole by the covers report | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · A | `1f758305ea0b` | A closed popover or dialog that is a pane stays closed when shown again | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `26e41b971d25` | Queue the Arrangement flicker seen on a phone, and the smoke's seven | — | Evidence |
| R · A | `3fdb5e9d482c` | A hidden pane that becomes a bare layer is uncovered | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `ac85d318ae13` | An arranged pane's content moves in the animation UIKit lays it out in | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `ad22e229d8d4` | Duo Lab's panes clear a fold on the web and move as UIKit's do | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · A | `fdf8a5a34e0a` | Duo Lab clears each safe-area inset once | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · A | `ce5a56d36501` | arrangement: two parts UIKit stands together (LLP 1188 D3) | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `d25122f15023` | The schema digest's snapshot follows the arrangement rows | — | Adapt |
| R · A | `d4880f72f660` | An arranged pane's content reads the pane's own safe area | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `b61b578b58e6` | Duo Lab's web tabs move with a fold | `scripts/smoke-duo.mjs` | Adapt |
| R · A | `bff278abc179` | Duo Lab's web tabs keep off the hinge on a book fold | `scripts/smoke-duo.mjs` | Adapt |
| R · A | `1a422b511475` | Duo Lab: check the folded sheet's place and swap two tab icons | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `346e731a7de8` | Duo Lab: a bar's buttons at its end, and a line where folded panes meet | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `3919d15c10db` | Duo Lab: one height for every route header on the web | `apps/duo-lab/app.test.contract` | Adapt |
| R · A | `5970306f922a` | Scroll render bench: compare Duo Lab's Images with the phone's census (LLP 1144 D7) | `bench/scroll-render/run.test.mjs` | Adapt |
| R · A | `93ab356e1f30` | Duo Lab: five tabs of layout cases, each with an authored test | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `a8e1506ae31a` | Duo Lab's Next is gray, web bars centre a word on the title's x-height | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · A | `c33e9b0a04b6` | Duo Lab: a bar's items 16 points apart, one Back, a line between panes | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `e982b9dfa89c` | Duo Lab on the Duo: Fold's panes meet at a line, Panes names its layouts | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `f82e77fbd92e` | Duo Lab: Fold's detail slides to the crease, content keeps off it | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · A | `6bdd78dc30ae` | Duo Lab: the Keyboard and Scroll tabs' lists span the display | `scripts/smoke-duo.mjs` | Adapt |
| R · A | `b523ec7257ff` | Duo Lab: the Fold line is a right or bottom border beside the detail | `apps/duo-lab/app.test.contract` | Adapt |
| R · A | `ca820513ac2b` | Duo Lab: Panes and the note screen pad 20+ points at a bandless fold | `host/web-js/duo-panes.test.mjs` | Adapt |
| R · A | `dcb8c641eb0d` | Duo Lab: the Fold follow-ups' wording, and the foldables example's clearance | — | Adapt |
| R · A | `dd7b2c829c84` | Duo Lab: Panes' description opens the first pane, so the panes start under the bar | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `0fa5c27a9881` | Duo Lab: reading screens and note header use layout-margins corners | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `89fa14b8860a` | Duo Lab: complete safe-area screens, fixtures, and smoke checks | `scripts/duo/safe-areas.mjs` | Adapt |
| R · A | `cb94f492707d` | Adds fitted sheet to UI Gallery, updates Duo Lab, and bumps build 43 | `apps/ui-gallery/safe-areas.test.contract` | Adapt |
| R · A | `17eaa1f79145` | Scopes Duo Lab safe-area dialog IDs by route key | — | Copy |
| R · A | `19749dab2757` | Duo Lab: fix Fold right-pane horizontal scroll and hinge clearance | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `1f47a7d4e238` | Fixes Duo Lab web container-unit check and cleans shipped queue lines | — | Copy |
| R · A | `35fb4e2dac82` | iOS: keep arranged right-pane content and fills animated on partial fold | `host/apple/tests/ExactKitTests/ArrangementSizingIOSTests.swift` | Adapt |
| R · A | `c468be7ffb4d` | iOS & kernel: cut virtualized photo list scroll overhead and hitches | `host/apple/tests/ExactKitTests/ScrollPumpIOSTests.swift` | Adapt |
| R · A | `ee33db974d2f` | Duo Lab: use native button styles and tabular numbers across screens | `apps/duo-lab/fixtures/overscan.contract` | Adapt |
| R · A | `ebc5ca8e062d` | iOS tests: arrangement tests wait for the panes tab's route | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Evidence |
| R · A | `1556f7733c83` | Duo Lab: Restore the Fold separator shadow on iOS | — | Adapt |
| R · A | `240eb4bbbbd3` | Refine Safe Areas examples and keep keyboard focus | `apps/ui-gallery/safe-areas.test.contract` | Adapt |
| R · A | `a9cc4c5752bc` | Duo Lab: Match the Fold divider on Panes | — | Adapt |
| R · A | `db391a97adec` | Duo Lab: Run the horizontal Panes divider to both edges | — | Adapt |
| R · A | `ddb8a7efec55` | Polish Safe Areas sheets, keyboard, and fold rewraps | `apps/ui-gallery/safe-areas.test.contract` | Adapt |
| R · A | `dfeb90132256` | Duo Lab: Refine the Fold separator on iOS | — | Adapt |
| R · A | `1c2f37973097` | Honor the visible route’s bar preference in Duo Lab | — | Adapt |
| R · A | `e84a195b1bcd` | Duo Lab keeps both panes within the screen on a book fold | `scripts/smoke-duo.mjs` | Adapt |

## Content roots and observations (89)

Use the Core layout and plan tests for the S3 owner model. With a route and sheet open, change only the sheet inset. Check that a cleared child reads zero and its overlapping sibling reads the residual depth. Repeat with RTL, additional insets, captured values and feedback. Read the document inset independently. Retire the old credit rule and gate owner-specific behavior on executed comparisons.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `8d38b64a2297` | LLP 1123 stage 1: lay each iOS route out in its own container | `scripts/fixtures/tab-owner.contract` | Adapt |
| E · A | `37f22504e866` | Native cover reports survive served callbacks and page scrolling | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| E · A | `bd4338026be6` | Host facts move boxes without playing layout transitions | `host/apple/tests/it/presence.rs` | Adapt |
| R · A | `27fd41f617ec` | Reader index: an inset or declaration change reaches only its readers | `kernel/src/kernel/owner_tests.rs` | Adapt |
| R · A | `c9d43cdb1487` | Runtime custom properties: typed lengths resolved where declared | `kernel/src/kernel/owner_tests.rs` | Adapt |
| R · G | `cef6aa33ddc3` | Native targets: one helper fewer, merged tests and accurate comments | `kernel/src/kernel/targets_tests.rs` | Adapt |
| R · G | `d93a050dd38a` | Provenance: an owner's boxes observe its band less Exact's own writes | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `f5aa52699767` | Native targets: raw safe-area insets of the owner's chain and named views | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `fe967a787dd3` | Safe-area observations per box, solved after layout | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `03197540a083` | A mount under a reader walks each moved subtree once (LLP 1123 D9) | `kernel/src/kernel/observe_cost_tests.rs` | Adapt |
| R · G | `0b3c8e7d6cc4` | A box that ignores the safe area extends inside the root (LLP 1123 D4) | `host/web/src/element_tests.rs` | Adapt |
| R · G | `1e7f24c28951` | Seam tests for stage 2's readers, reservations and boxes that ignore | `kernel/src/kernel/seam_tests.rs` | Evidence |
| R · G | `20a32c6d0f47` | A block's measure solves the observations read under it | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `698469b4dce5` | A solve reports its last round's refusals, a reset keeps session state | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `82f5567d5d73` | Height targets measure with their readers solved (LLP 1123 D9) | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `b230dadd4783` | Content roots: an owner's root is laid out clear of its band | `host/web/src/element_tests.rs` | Adapt |
| R · G | `c91c69637fb4` | The safe area's geometry and what boxes take leave observe.rs | — | Adapt |
| R · G | `e88daf3c4bd0` | The local insets' docs say they are main's model, retired by LLP 1123 | — | Adapt |
| R · G | `f0558930043a` | a mount costs its boxes times their depth in the commit | — | Evidence |
| R · G | `f5e21413bada` | Reservations: a box's additional insets and safe-area padding | `host/web/src/element_tests.rs` | Adapt |
| R · G | `07de5e71e737` | A capture holds its declaring box's own reading (LLP 1123 D5) | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · G | `11e26e545d7a` | Apps read a node's geometry from the layout committed (LLP 1123 D6) | `runner/tests/it/main.rs` | Adapt |
| R · G | `129e35350357` | The bake refuses a geometry fact that moves what it reads (LLP 1123 D6) | `contract/cli/tests/it/main.rs` | Adapt |
| R · G | `19b1f521745f` | A popover, a scroller or a block re-measures only the readers under it | `kernel/src/kernel/seam_tests.rs` | Adapt |
| R · G | `280d4cecbcfb` | The cover-tabs page-edges test expects D3's route clearance | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Evidence |
| R · G | `2906c1ddaf54` | Contract lowers the safe-area ignore and reservations (LLP 1123 D4, D11) | `contract/cli/tests/it/duo_lab.rs` | Adapt |
| R · G | `42057f88c089` | Boxes read their margins as UIKit gives a view its own (LLP 1123 D8) | `contract/cli/tests/it/duo_lab.rs` | Adapt |
| R · G | `42241c8c951e` | Reservations and scrollers re-measure the readers and boxes under them | — | Adapt |
| R · G | `4b642fc0d75b` | Container units are a share of the owner's content root (LLP 1123 D16) | `contract/cli/tests/it/duo_lab.rs` | Adapt |
| R · G | `b22d5215050f` | A route padded by its own inset keeps its control bars (LLP 1123 D3) | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Retired |
| R · G | `b3ae6409ef4a` | A moved box re-measures the boxes that ignore under it, as its readers | `kernel/src/kernel/observe_cost_tests.rs` | Adapt |
| R · G | `fce5d88e1849` | A reader with no box keeps its input until it has one (LLP 1123 D9) | `kernel/src/kernel/observe_tests.rs` | Adapt |
| R · G | `19375befe91c` | iOS samples an owner's update and registers native targets (LLP 1123) | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · G | `38ed7c6a3018` | iOS records Exact's safe-area writes and their effects (LLP 1123 D11) | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · G | `96fb623a4e02` | A box reads a native target's raw safe area by name (LLP 1123 D5, D9) | `contract/cli/tests/it/main.rs` | Adapt |
| R · G | `c0b740aefa6c` | An owner's update is one kernel entry and one Apple record (LLP 1123 D2) | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · G | `d9f21f9e48ac` | An observation's start and end follow the box's direction (LLP 1123 D9) | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `245ddd424d62` | An owner's root writes its own insets to its controller on iOS | `host/apple/tests/ExactKitTests/ContributionsIOSTests.swift` | Adapt |
| R · A | `b1442067a183` | A box's reach keeps its laid-out box where the grid drew it | `host/apple/tests/ExactKitTests/BoxReachIOSTests.swift` | Adapt |
| R · A | `b77df3b3d432` | A frame that reaches under its owner's bars tells WebKit what they cover | `host/apple/tests/ExactKitTests/IframeEmbedTests.swift` | Adapt |
| R · A | `cdce9406a2fe` | The iOS host writes its own insets through the controller's ledger | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `011ed6a76bbf` | The kernel lays a root out in the window's aspect-fit guide | `kernel/src/kernel/root_fit_tests.rs` | Adapt |
| R · A | `1054702489a0` | The owner update carries the owner's chrome, which exactGeometry answers | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `2d6fe1a3d237` | The kernel takes the session's update, and the Apple host carries it | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `337bfcb65163` | The aspect-fit claim ends with its session and refuses a second claim | `host/apple/tests/ExactKitTests/AspectFitIOSTests.swift` | Adapt |
| R · A | `500d502f402d` | Owner and session updates carry a window map for exactGeometry | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `5bcb16f10705` | Aspect fit's row, and the fence keeps facts off popovers | `contract/cli/tests/it/main.rs` | Adapt |
| R · A | `6f72035e0237` | An owner's update is sampled with its block, when it is told | `host/apple/tests/ExactKitTests/OwnerSnapshotIOSTests.swift` | Adapt |
| R · A | `7269dfd5a817` | A reader can settle against its owner's largest band | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `77abd222d431` | The iOS owner update reports the tab content guide as tab-content | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `cf8143e911e0` | The owner update tests' window keeps its scene's size | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Evidence |
| R · A | `d41b125d7069` | Text and spacing rows take container units | `kernel/src/kernel/container_tests.rs` | Adapt |
| R · A | `e2b1a798a3e3` | Native targets carry their frames and the chain fact answers them | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `acaf22b6c04c` | iOS reports the root's margins less Exact's contributions | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `1c22385e4ef3` | The kernel keeps a route a host will present out of layout until its block | `kernel/src/kernel/block_tests.rs` | Adapt |
| R · A | `478ad7c48851` | Encode the session's update for the covers door on Apple hosts | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `62f7da980344` | Let a session lay out under stage 5's owner layout from its boot | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `79520fec3d7f` | D9's rounds take half steps from the eighth, in the kernel and the web | `host/web/tests/observed-area.test.mjs` | Adapt |
| R · A | `fa29901d620c` | Put stage 5's owner layout behind one kernel switch | `kernel/src/kernel/owner_layout_tests.rs` | Adapt |
| R · A | `05900297cb21` | The geometry budget counts every measurement that reaches logic | `runner/tests/it/main.rs` | Adapt |
| R · A | `0d5fe3464b42` | iOS: a report made inside UIKit's animation is answered inside it | `host/apple/tests/ExactKitTests/SplitInspectorAnimationIOSTests.swift` | Adapt |
| R · A | `4e87aee1ba15` | Sample the session's update from the session view on iOS | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `f03200012986` | The runner keeps one geometry budget, renewed by marked input | `runner/tests/it/main.rs` | Adapt |
| R · A | `497310e6dcc7` | iOS sessions in Exact's own window keep the geometry budget | `host/apple/tests/ExactKitTests/PersonActTests.swift` | Adapt |
| R · A | `720ef4bdc24f` | Debug builds check that the safe-area solve misses no change | — | Adapt |
| R · A | `4a0edd51bf30` | iOS: under the owner layout the routes' clearance is measured to their blocks | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Adapt |
| R · A | `604bc3d41189` | iOS: under the owner layout no cover pads a route or insets its scrollers | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `96055d9bd04a` | The geometry facts follow a report that changes only what they read | `runner/tests/it/geometry_facts.rs` | Adapt |
| R · A | `c267b0773059` | iOS: under the owner layout, owners' updates go with their blocks | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `1e0f1b3168df` | An owner's root its own placement sets in clears only what it does not | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `8eaaf7a66062` | iOS: under the owner layout, a detail shown in place waits for its block | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `8ed5f5b3ba45` | Under the owner layout a presented route waits for its block | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `9170f80e91c1` | iOS: under the owner layout, a detail shown in place waits for its block | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `c1cce99a9c5c` | Tell a view's scheme and preferences once an owner callback ends | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `edbf41184bb5` | A size report that changes nothing lays nothing out on Apple | `kernel/tests/it/content_region/exclusions.rs` | Adapt |
| R · A | `36cbd247fcf6` | Kernel: cache owner root placement offsets and fix region bar slots | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `7a47d8006ae2` | Lower: warns on safe-area oscillation shapes and live large-title reads | `contract/cli/tests/it/warnings_env.rs` | Adapt |
| R · A | `1131a8318a31` | Lay out every native host by content owners and local safe areas | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `22fd38f735e5` | Docs: add head title and description for /recipes/safe-areas | — | Evidence |
| R · A | `9c968683cc49` | Derive a box's corner variants from its window's corners | `scripts/duo/fold.test.contract` | Adapt |
| R · A | `d3ff6fe96b1f` | Kernel: update logical-sides cover test after retiring inset credit | `kernel/tests/it/browser_logical_sides.rs` | Evidence |
| R · A | `dcdbb7ff5282` | Apps use content-root safe areas and UI Gallery clears bands once | `examples/calendar/tests/calendar.rs` | Adapt |
| R · A | `4b3c8c6fd081` | Retires LLP 1123 queue items, updates docs, and bumps UI Gallery 42 | — | Adapt |
| R · A | `721f6c9d221e` | Complete LLP 1123 Apple host safe-area facts and layout fixes | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Adapt |
| R · A | `dd3ca75c4028` | Safe areas use native UIKit and AppKit propagation with additive bars | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `fababfcf2db6` | Kernel, runner, and compiler close LLP 1123 safe-area gaps | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `b67f7de7dab8` | iOS: primary navigation owners size once without autoresizing | `host/apple/tests/ExactKitTests/SplitFoldIOSTests.swift` | Adapt |
| R · A | `d75dce9eafbe` | iOS: ExactView lays out the primary owner even when the viewport has not changed | `host/apple/tests/ExactKitTests/SplitFoldIOSTests.swift` | Adapt |
| R · A | `00a7746eed2f` | The viewport case measures the route's laid-out height | `host/apple/tests/ExactKitTests/NavigationBasicsIOSTests.swift` | Evidence |

## Scroll geometry and indicators (106)

Compare scroll frame, visible port, adjusted inset, indicator, resting offset and range separately. A 172-point indicator left by an earlier pose must disappear on folding. Change a band at rest, at the end, mid-fling and after recycling. Check that a horizontal child does not inherit vertical clearance twice. The current policy switch in Viewport.swift covers only a subset.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `2c56cea561a0` | Fix virtual-list padding ownership and scroll alignment | `host/apple/tests/it/content_region.rs` | Adapt |
| E · C | `dc9d0b3b7f45` | iOS: use automatic insets for route scrollers | `host/apple/tests/ExactKitTests/NavigationTabsIOSTests.swift` | Adapt |
| E · C | `0a97703851ba` | Agent layout reports each scroller's range, rx and ry | `host/apple/tests/ExactKitTests/AgentScrollRangeIOSTests.swift` | Adapt |
| E · C | `7815da0eeb05` | iOS: a wheel and a drag leave a scroller and its bar as a person's scroll does | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Adapt |
| E · G | `f66c7d57f958` | Keep stationary native navigation outside the page scroller | `host/apple/tests/ExactKitTests/NavigationBasicsIOSTests.swift` | Adapt |
| E · A | `e859df70a795` | iOS: keep native navigation and route scrolling in their viewports | `host/apple/tests/ExactKitTests/AgentClockIOSTests.swift` | Adapt |
| E · A | `06a75b50c2e1` | Apple: let route content own scrolling and edge effects | `host/apple/tests/ExactKitTests/PadBarIOSTests.swift` | Adapt |
| E · A | `974fae4f42b1` | Apple: an unchanged native scroll inset policy is not written again | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Adapt |
| E · A | `caf3b2a8bf44` | Native headers follow top scrollers through neutral wrappers | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Adapt |
| R · A | `3bf7fd7d51af` | A native nil gives a route's scroll edge back to the automatic selection | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `b847377ea270` | A platform scroll inset keeps a scroller's box | `kernel/tests/it/cover.rs` | Retired |
| R · A | `8d33172f0bc7` | A native scroll-edge selection holds only the edges UIKit takes | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `f49473767039` | A platform inset lays out through the scrollbar gutter's code | `kernel/tests/it/cover.rs` | Retired |
| R · A | `1ca965b6d0b2` | A native scroll-edge selection settles at the route's next layout | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · G | `4967f1d03f17` | A scroller's own overflow clip no longer cuts off its band | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · G | `caab5bd33dba` | A scroller below a control bar gets no top inset for the bar | `host/apple/tests/ExactKitTests/LocalInsetsIOSTests.swift` | Adapt |
| R · G | `330551f4856b` | D13's reach and D14's scroll insets are kernel rows (LLP 1123) | `contract/cli/tests/it/main.rs` | Adapt |
| R · A | `0d09474a146f` | A scroller with a saved position carries no other over it | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · G | `34d06e206972` | The iOS edge-effect tests run in the test app's scene | `host/apple/tests/ExactKitTests/EdgeEffectIOSTests.swift` | Evidence |
| R · G | `61d1837c6d24` | iOS has D13's reach for a scroller's scroll view (LLP 1123) | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · G | `97477854f6fe` | iOS has D14's one writer of a scroller's insets (LLP 1123) | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `b6d819dedc17` | A route hatch reads its content scroll view when it asks | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Adapt |
| R · G | `b713a2e0c81d` | The kernel gives each scroller its reach and D14 terms (LLP 1123) | `kernel/src/kernel/bar_tests.rs` | Adapt |
| R · G | `202380a7b2ed` | A list's offsets follow a band or reach change by what moved | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · G | `2e1ef8e75725` | A windowed list reads the inset it draws through, not the page band | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · G | `6707b1ec808b` | A route coming back in a pop publishes the insets it returns to | `scripts/fixtures/bar-insets.contract` | Adapt |
| R · G | `67d4b462eef6` | A batch keeps scrollTop when a scroller's port inset changes inside it | `host/apple/tests/ExactKitTests/PixelGridIOSTests.swift` | Adapt |
| R · G | `8c56f086e496` | The kernel resolves a box's extension, extension takes no manual | `host/web/src/element_tests.rs` | Adapt |
| R · G | `978154034be7` | A windowed list draws through its reach along its axis, not across it | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · A | `24ff79efd008` | An edge-effect bar registers with the first scroller beneath it on iOS | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `8970420b8ae2` | A box that does not scroll reaches past its box on iOS | `host/apple/tests/ExactKitTests/BoxReachIOSTests.swift` | Adapt |
| R · A | `b11de822819f` | The iOS host mirrors a box's picture past its border box | `host/apple/tests/ExactKitTests/DragOutIOSTests.swift` | Adapt |
| R · A | `b4f4dd221d1d` | The iOS host gives each scroll edge its own effect style and visibility | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `1ef711bfa473` | A viewport under the iOS bar shows the top edge effect of the list it follows | `host/apple/tests/ExactKitTests/EdgeEffectIOSTests.swift` | Adapt |
| R · A | `29be6eec17cd` | A scroller below a large title runs under the tab bar | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `2ecc2366939c` | A scroller's own bars lie on its scrollport, behind a kernel flag | `host/apple/tests/ExactKitTests/ScrollportBarsIOSTests.swift` | Adapt |
| R · A | `3a7a01fccf81` | A scroller's indicators count its band and safe area once, beside a side strip | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `912a0d340ebc` | A route's covers and its keys are held apart while insets change in steps | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Adapt |
| R · A | `c718a4b67bed` | A grouped list's indicators keep beside its side safe area | `host/apple/tests/ExactKitTests/GroupedInsetsIOSTests.swift` | Adapt |
| R · A | `dcaaef323acc` | A viewport made after the bar took its route's list follows that list on iOS | `host/apple/tests/ExactKitTests/EdgeEffectIOSTests.swift` | Adapt |
| R · A | `2d0d6c4c3b60` | A scroller's vertical indicator takes no side safe area, and lies where UIKit's own does | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `a222c1efed8c` | iOS: an app's scrollsToTop stands while its scroller is the choice | `host/apple/tests/ExactKitTests/NativeListNavigationIOSTests.swift` | Adapt |
| R · A | `c950dcc00d92` | A route's scroller reaches the display's sides on iOS (LLP 1188 D2) | `host/apple/tests/ExactKitTests/SideReachIOSTests.swift` | Adapt |
| R · A | `66dcaac8fb3b` | The cover-root scroller test waits for the route's side clearance | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Evidence |
| R · A | `1a3e409d077a` | Exercise iOS scroll regressions through UIKit | `host/apple/tests/ExactKitTests/ScrollPumpIOSTests.swift` | Evidence |
| R · G | `7d4ff4695b4c` | A cover page's scroller takes the bottom edge without a tab bar | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · G | `825bf13d347d` | The bottom-edge checks allow half a device pixel | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `bd8b26ba75c6` | The bottom-edge scroller is judged by laid-out frames, not transforms | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `d2ff1da349ab` | Keep iOS scroll work within the effective insets and text lead | `host/apple/tests/ExactKitTests/ScrollPumpIOSTests.swift` | Adapt |
| R · A | `0146ce15c751` | iOS: a mirror's new layers start where the last frame showed it | `host/apple/tests/ExactKitTests/BoxExtensionIOSTests.swift` | Adapt |
| R · A | `17a70a935239` | Correct why a list's inset read lays out a fill's scroll view on iOS | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · A | `4ecdcadad4bc` | Record why a list's inset read lays out a fill's rows on iOS | — | Adapt |
| R · A | `b6ad8869da0d` | Keep a list's end through every geometry change of its port on iOS | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · A | `d0568a48f35d` | iOS: a route's side reach and mirrors are read from one layout | `host/apple/tests/ExactKitTests/SideReachIOSTests.swift` | Adapt |
| R · A | `819938d939a7` | iOS holds a scroller's children in one view inside its scroll view | `host/apple/tests/ExactKitTests/NodePoolIOSTests.swift` | Adapt |
| R · A | `9667c67a6a23` | Test a mirror's new strips at every display frame of an animation | `host/apple/tests/ExactKitTests/BoxExtensionIOSTests.swift` | Evidence |
| R · A | `b23b6691aaa5` | A scroller that passes the band passes it against its content's edge | `kernel/src/kernel/ignore_tests.rs` | Adapt |
| R · A | `0a7703ccc4a1` | iOS: D14's writer draws the scroll indicators by LLP 1123's measured rule | `host/apple/tests/ExactKitTests/BoxLayerIOSTests.swift` | Adapt |
| R · A | `5c73a52c4fb0` | iOS: under the owner layout, scrollers are written from the kernel's terms | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `7302511cad6f` | iOS: D14's writer holds the scrollers it writes | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `ff6cdd31a086` | iOS: a scroller the writer holds is written again in its own layout | — | Adapt |
| R · A | `098ce0cbb7fb` | iOS: a route a stack is given borrows its insets until UIKit places it | — | Adapt |
| R · A | `1186b4aed1f7` | Under the owner layout a scroller is written through one path | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `1db3b2b899ce` | iOS: a reselect rests at the top when the bar changes in flight | `host/apple/tests/ExactKitTests/SearchScopeIOSTests.swift` | Adapt |
| R · A | `50d0d358d073` | iOS: under the owner layout scrollTop counts from the writer's inset | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `5752a89e7eee` | iOS: under the owner layout the writer holds a scroller from its creation | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `6b9e8e297433` | iOS: a scroller's kernel terms reach a scroll view mounted after them | `host/apple/tests/ExactKitTests/GroupedReachIOSTests.swift` | Adapt |
| R · A | `6d7a748618a4` | iOS: under the owner layout the page pass runs once per batch | — | Adapt |
| R · A | `705df35f0ddb` | iOS: a fixed box on a page drawn past its area is drawn in the area | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `7d0d0ec8364b` | iOS: under the owner layout the pinned room is a writer's held term | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Adapt |
| R · A | `92083067a043` | iOS: scrollers keep their offset through the system's snapshots | `host/apple/tests/ExactKitTests/SnapshotPlacesIOSTests.swift` | Adapt |
| R · A | `94c11edc1ee9` | A page's edge scroller reaches through the session's margins | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `a06553522a26` | iOS: a hatch's check compares a written scroller with the writer's write | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `ee9c8ab444e4` | iOS: under the owner layout a route keeps the scrollers it registers | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `f0a9fc8e4bd8` | iOS: a smooth scrollTop write lands at its target when the bar changes in flight | `host/apple/tests/ExactKitTests/SearchScopeIOSTests.swift` | Adapt |
| R · A | `4a17eef5c615` | iOS: drive implicit viewports through D14's writer under owner layout | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `bdd6ad5373ba` | Kernel and Apple: compute and publish D14 scroller pinned depth | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `d3a9f733518f` | Kernel: clamp overflowing scroller band and reserved depths | `kernel/src/kernel/scroll_terms_tests.rs` | Adapt |
| R · A | `7527f6a7e54b` | iOS: moves Stage 5 route, refresh, and transparent-bar jobs | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `c869d66e65b9` | iOS: settle D14 scroll insets and edge registration on scroller swaps | `host/apple/tests/ExactKitTests/NavigationBottomEdgeIOSTests.swift` | Adapt |
| R · A | `cdb8448c5ba2` | Fall back bottom edge scroller so UIKit tab bar minimizes | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `f96574980324` | Pass side bands across a scroller's axis that does not scroll | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `01ac526f0f5f` | iOS: update top-reached test assertions and cover fixed spans | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Evidence |
| R · A | `1b00038e0bab` | iOS: clear scroll terms and D14 insets when NodePool recycles a node | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `736ea52405fb` | iOS: propagate UIKit safeAreaInsets to reached scrollers, add split detail placeholder, and fix Shelf Duo sidebar | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `efef0fb824c7` | Apple hosts preserve scroll momentum and defer cover frames in batches | `host/apple/tests/ExactKitTests/BoxReachIOSTests.swift` | Adapt |
| R · A | `f36881cafc5c` | iOS: report D14 scroll inset writes to collections | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · A | `f497decb0c00` | Keep carried rows on terms ops, gate endViewChange, skip quiet passes | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `4dc52dd41096` | iOS: harden scroll pool recycling and suppress stale padding rewrites | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `82090126b665` | Adds debug assertions and fast regression tests for scroll and launch bugs | `host/web/tests/keyboard-inset.test.mjs` | Adapt |
| R · A | `8bc5b53fd3ef` | Prevents bar-scroll anchoring freeze and segment launch animation | `host/apple/tests/ExactKitTests/SegmentedSizeIOSTests.swift` | Adapt |
| R · A | `dd4b1ab84a41` | iOS: smooth scrollTop animations retarget when insets change | `host/apple/tests/ExactKitTests/SmoothScrollRetargetIOSTests.swift` | Adapt |
| R · A | `09da13922cb4` | iOS: cross-passing vertical scrollers clear side bands in layout | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `25b5e8f8c5ee` | iOS: D14's writer lands the kept position clamped | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `623cf4740620` | iOS: a fling under a side band keeps UIKit's deceleration and bounce | `host/apple/tests/ExactKitTests/ScrollSnapIOSTests.swift` | Adapt |
| R · A | `8b8aa3a2ec8b` | iOS: active scroll preservation tracks scrollable axes per scroller | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `ed140754a3c5` | iOS: scrollers keep a sideways place only as far as each layout allows | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `4591dcf3eaf0` | iOS: measure scroll indicators again as a transition moves a route | `host/apple/tests/ExactKitTests/ScrollInsetsTransitionIOSTests.swift` | Adapt |
| R · A | `4c413a23f99c` | iOS: Keep scroll indicators at the edge through a Duo fold | `host/apple/tests/ExactKitTests/ScrollInsetsTransitionIOSTests.swift` | Adapt |
| R · A | `525fcf380d77` | the Duo's fold writes a 172-point indicator inset for a pass | — | Evidence |
| R · A | `57d4f61cd8c4` | iOS: an inset on a route's page viewport leaves its list's port alone | `host/apple/tests/ExactKitTests/CollectionPageBandIOSTests.swift` | Adapt |
| R · A | `620281e43860` | iOS: Let UIKit place scroll indicators by default | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `a3a475720661` | iOS: row lists, held sizes and negative insets add no hidden-axis range | `host/apple/tests/ExactKitTests/SideBandRangeIOSTests.swift` | Adapt |
| R · A | `a70ce241ac59` | Let Apple scroll views handle standard safe-area insets | `host/apple/tests/ExactKitTests/ScrollInsetsMacTests.swift` | Adapt |
| R · A | `8b457aca8c01` | Use vImage for opaque 8-bit iOS picture mirror blurs | `host/apple/tests/ExactKitTests/MirrorBlurIOSTests.swift` | Adapt |
| R · A | `dab971559dfb` | Sample the side-band mirror at the hero's window row | `host/apple/tests/ExactKitTests/BoxExtensionIOSTests.swift` | Evidence |

## Keyboard and focus (47)

Use Notes and Duo Lab. Compare the local guide with the editor bottom during a back swipe with a focus handoff. Count a docked keyboard once when the safe area rises. Test floating, hardware, hidden and interactively dismissed keyboards. Verify the caret and held scroll position, including the first frame after a cancelled dismissal.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `d8f5cc8aa5f9` | iOS: prepare navigation destinations synchronously through UIKit | `host/apple/tests/ExactKitTests/NavigationBarIOSTests.swift` | Adapt |
| E · C | `00dfae39b110` | Fix keyboard-form assertions with UIKit hit-testing | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Evidence |
| E · C | `6d2d52b47d3c` | The Duo smoke tells UIKit's dropped focus from Exact's | `scripts/smoke-duo.mjs` | Adapt |
| E · C | `7b9e56e93247` | iOS: no Done bar over a one-time code's pad, the bar takes the app's tint | `host/apple/tests/ExactKitTests/PadBarIOSTests.swift` | Adapt |
| E · C | `84cf0b128e7f` | iOS: keep a growing text area's caret above the keyboard | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Adapt |
| E · C | `bbc879cede93` | what the Duo smoke's runs showed about focus and the keyboard | — | Evidence |
| E · A | `b9d539406e91` | iOS: simulated folds follow the keyboard | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Adapt |
| E · A | `04bb4f9579af` | iOS: programmatic focus reveals virtualized form rows | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Adapt |
| E · A | `d0ff39d4ed89` | iOS: derive keyboard avoidance from the owning UIKit guide | `host/apple/tests/ExactKitTests/PadBarIOSTests.swift` | Adapt |
| E · A | `fd8a8ea0dcf8` | Add Duo keyboard device checks and focus diagnostics | `host/apple/tests/ExactKitTests/PushedTitleIOSTests.swift` | Adapt |
| E · A | `32b3025658f4` | Duo smoke checks where the note route ends above the keyboard | `scripts/smoke-duo.mjs` | Evidence |
| E · A | `c1d614de6bfd` | Apple: no keyboard reveal while a drag dismisses the keyboard | `host/apple/tests/ExactKitTests/RevealKeyboardIOSTests.swift` | Adapt |
| R · G | `a4f49833c8d7` | Pitfall: CoreSimulator restores the keyboard that axe type hides | — | Evidence |
| R · G | `7d317cbfebc6` | Boxes read the keyboard, docked and undocked (LLP 1123 D7, D9, D10) | `contract/cli/tests/it/duo_lab.rs` | Adapt |
| R · G | `e84abca6c7c3` | The kernel lays out the keyboard region (LLP 1123 D3, D4, D7, D9) | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `a86653769bc9` | KeyboardProbeIOSTests counts its own view and checks the queued layout | `host/apple/tests/ExactKitTests/KeyboardProbeIOSTests.swift` | Adapt |
| R · A | `2b6dd957e74c` | Let a scroller take UIKit's accessory keyboard dismiss modes | `host/apple/tests/ExactKitTests/RevealKeyboardIOSTests.swift` | Adapt |
| R · A | `2f2622c2869d` | A scroller's drag holds its window's keyboard dismiss padding | `host/apple/tests/ExactKitTests/RevealKeyboardIOSTests.swift` | Adapt |
| R · A | `cbd86250080e` | An owner's update carries the keyboard as its window's guides give it | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `a178fceede2c` | exactGeometry answers the keyboard, dismissed or unreported apart | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `01b50d5a586c` | A sheet takes a keyboard that rises while it presents once it lands | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Adapt |
| R · A | `38f663e7ba4c` | A bar's search field on the keys starts their dismissal at its top | `host/apple/tests/ExactKitTests/KeyboardDismissIOSTests.swift` | Adapt |
| R · A | `74e0765df8eb` | A bar's search field is on the keys only with evidence that it rests there | `host/apple/tests/ExactKitTests/KeyboardDismissIOSTests.swift` | Adapt |
| R · A | `75b7c463e506` | A content popover from glass lies over the keys on iOS | `host/apple/tests/ExactKitTests/KeysCoverIOSTests.swift` | Adapt |
| R · A | `cedddc78a0c0` | iOS: an unsaid keyboardDismissMode is UIKit's .none | `host/apple/tests/ExactKitTests/GroupedListIOSTests.swift` | Adapt |
| R · A | `2827849fe5aa` | Test keyboard drags and a list's smooth scroll with real fingers | `host/apple/tests/ExactKitTests/SearchScopeIOSTests.swift` | Adapt |
| R · A | `2f5ab85d5d0e` | iOS: keyboard drags and their scrollers end when their mounts end | `host/apple/tests/ExactKitTests/KeyboardDismissIOSTests.swift` | Adapt |
| R · A | `3c34a7e9cf66` | Test an unmounted view's keyboard probe, not every view it owns | `host/apple/tests/ExactKitTests/RevealKeyboardIOSTests.swift` | Evidence |
| R · A | `47a59bf9c0a6` | Let vertical scrollers reach under the keys (LLP 1123 D13, D14) | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `95724b9e75f3` | iOS: under the owner layout a focused route's block keeps its bounds | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Adapt |
| R · A | `9a2e65788c1d` | iOS: a held keyboard reveal follows its session's window, and a new sampler takes the pans under way | `host/apple/tests/ExactKitTests/KeyboardDismissIOSTests.swift` | Adapt |
| R · A | `b34ab05d0142` | Under the owner layout a scroller on a keyboard toolbar takes its lift | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `d1e52699c70e` | Check every frame of a keyboard toolbar's ride under the owner layout | `host/apple/tests/fixtures/keyboard-toolbar.contract` | Evidence |
| R · A | `5fb0562fedc0` | iOS: isolate keyboard layout guide and defer UIKit safe-area layout | `host/apple/tests/ExactKitTests/KeyboardProbeIOSTests.swift` | Adapt |
| R · A | `973238f89a16` | iOS: drive writer-held keyboard reveal from D14 pinned depth | `host/apple/tests/ExactKitTests/KeyboardFormIOSTests.swift` | Adapt |
| R · A | `d8ec87bfed05` | Add keyboardgeometrychange and keyboard drive operations | `host/web/tests/keyboard-height.test.mjs` | Adapt |
| R · A | `04049bc95863` | Skip unchanged keyboard fits in ExactView and preserve re-entrant fits | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `b806bcc718c0` | iOS: bound post-pan keyboard display link and drop dead flag | `host/apple/tests/ExactKitTests/KeyboardGeometryIOSTests.swift` | Adapt |
| R · A | `bec3f35a8656` | Implements document env(keyboard-inset-*) virtual keyboard variables | `kernel/tests/it/keyboard_inset.rs` | Adapt |
| R · A | `0aaf1c7924f8` | iOS: a touch in the search results keeps the search field editing | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `6b943512bf7d` | iOS: a touch UIKit forwards from a hosted controller keeps editing | `host/apple/tests/ExactKitTests/PlatformDefaultsIOSTests.swift` | Adapt |
| R · A | `6e2bf8faad44` | iOS: an owner update that moves the keys keeps the page anchored | `host/apple/tests/ExactKitTests/ScrollAnchoringIOSTests.swift` | Adapt |
| R · A | `807fc7265313` | iOS: SearchLevelsIOSTests waits for the keyboard to hide | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Evidence |
| R · A | `cfc93e0a2f39` | iOS: a focused field moves the page only when it is covered | `scripts/fixtures/keyboard-form.contract` | Adapt |
| R · A | `c7dd40ce9917` | Fit iOS popovers and follow the keyboard transcript's end | `apps/ui-gallery/safe-areas.test.contract` | Adapt |
| R · A | `1b9cf84e57c6` | Measure keyboard clearance from the home tab’s safe area | `host/apple/tests/ExactKitTests/RevealKeyboardIOSTests.swift` | Evidence |
| R · A | `4cd2df55546b` | Keep content above the keyboard when focus changes during a back swipe | `host/apple/tests/ExactKitTests/NavigationBarIOSTests.swift` | Adapt |

## Split navigation and search (57)

Run through the real navigation stack. Open search on the folded list, unfold while editing, then cancel a swipe back. Assert the selected detail, visible results, keyboard, first and last reachable rows and title height. Measure the column frames in window coordinates because document dimensions can stay unchanged.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `61d2fa6c0c3d` | LLP 1127: a list and its detail on iOS are UIKit's split view | — | Evidence |
| E · C | `704d9e6797f9` | LLP 1127 r18: selections set the base, every host described | — | Evidence |
| E · C | `2d0adf2bf966` | Foldables guidance: scrolling content stays in place on a fold | — | Evidence |
| E · C | `68f9dd0f0a4d` | Foldables guidance: a moved pane's own title, a grouped list's written background is its ground on iOS | `host/apple/tests/ExactKitTests/GroupedListIOSTests.swift` | Adapt |
| E · A | `6d84583fdf94` | iOS: preserve native Back ownership and route clearance | `host/apple/tests/ExactKitTests/NavigationBasicsIOSTests.swift` | Adapt |
| E · A | `2557e1122fe6` | iOS: Back history preserves visits and native search input | `host/apple/tests/ExactKitTests/ModalStackIOSTests.swift` | Adapt |
| E · A | `4f30a9d0b254` | iOS: search cancellation follows UIKit's query reset | `host/apple/tests/ExactKitTests/ModalStackIOSTests.swift` | Adapt |
| E · A | `173c9902e978` | Apple: the app follows a pop UIKit finished | `host/apple/tests/ExactKitTests/NavigationPopIOSTests.swift` | Adapt |
| R · G | `aa7e604250e4` | iOS: a list and its detail are UIKit's split view (LLP 1127) | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `0337e96294b3` | iOS: a pushed route stays when UIKit drops it with a move of its tab | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · G | `913854340214` | The compiler judges navigationSplit by the values the hosts read | `contract/cli/tests/it/miswiring.rs` | Adapt |
| R · G | `b43dc00014c0` | On an iPhone a stack splits where its root route asks | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · G | `d0e4ac4d1376` | Two split tests hold what they claim, and the vocab says what iOS shows | `host/web-js/document-render.test.mjs` | Adapt |
| R · G | `f2b40269ea2a` | The refusal of a computed split off a route names a repair that compiles | `contract/cli/tests/it/navigation_split.rs` | Adapt |
| R · A | `ebfaa78bf519` | On an iPhone Duo, filters keep a place and a tab tapped again ends at UIKit's top | `host/apple/tests/ExactKitTests/SearchScopeIOSTests.swift` | Adapt |
| R · A | `4c61cef48b67` | Let a split's sidebar show UIKit's sidebar material | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `17904d42ccf6` | SplitIOSTests applies its held batches through a closure | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Evidence |
| R · A | `5ef00f183ea5` | A test pins a route's bar search on the folded iPhone Duo | `host/apple/tests/ExactKitTests/HeaderSearchFieldIOSTests.swift` | Evidence |
| R · A | `69da4684bbb3` | iOS: UIKit's split view, search levels, safe areas, mirrors and lifts | `host/apple/tests/ExactKitTests/ShownIOSTests.swift` | Adapt |
| R · A | `96ba0dee18d2` | The bar's search stand-in is the search bar's field as it reads now | `host/apple/tests/ExactKitTests/NavigationBarIOSTests.swift` | Adapt |
| R · A | `0eea8a3d8c42` | iOS: restore the split's rest test and the search results' band | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `3d79d983ba5b` | iOS: search results clear the bottom band UIKit reports for them | `host/apple/tests/ExactKitTests/SearchLevelsIOSTests.swift` | Adapt |
| R · A | `44f0df4ea266` | iOS: a fit leaves a moving split's layout to UIKit | `host/apple/tests/ExactKitTests/SplitFoldIOSTests.swift` | Adapt |
| R · A | `79354993d260` | iOS: the split finishes a column's own transition when it folds | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `855302e664d2` | iOS: a folded launch starts on the split's list | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Adapt |
| R · A | `88c31d188db1` | iOS: a fit holds the split's layout only while UIKit moves its columns | `host/apple/tests/ExactKitTests/SplitFoldIOSTests.swift` | Adapt |
| R · A | `1fe9087549f4` | Search results run under the bars and keep their frame on iOS | `host/apple/tests/ExactKitTests/SearchLevelsIOSTests.swift` | Adapt |
| R · A | `4d24660be63a` | iOS: a resting search field stays open across tabs and backgrounding | `host/apple/tests/ExactKitTests/PushedTitleIOSTests.swift` | Adapt |
| R · A | `6421d710b957` | Detail search results clear the search field above the keys on iOS | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `a134055cb74b` | A paired search's route keeps its list at its foot while results show | `kernel/src/kernel/owner_layout_tests.rs` | Adapt |
| R · A | `ed98d0718283` | A search's results come back without animating their rows on iOS | `host/apple/tests/ExactKitTests/GroupedPressIOSTests.swift` | Adapt |
| R · A | `2ccd74e97c4e` | Duo smoke: results at their end come back from the background in place | `scripts/duo/search.mjs` | Evidence |
| R · A | `367443ef8e1f` | iOS: a route under a column's top waits through the pop that shows it | `host/apple/tests/ExactKitTests/SplitInPlaceIOSTests.swift` | Adapt |
| R · A | `954715f92789` | iOS: under the owner layout a paired search's results are a D2 owner | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `9a906b29ab66` | iOS: search results follow the field UIKit floats above the keys | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `a037978e1793` | iOS: drop the search field's tab hold and the background report hold | `host/apple/tests/ExactKitTests/NavigationTabsTitleIOSTests.swift` | Adapt |
| R · A | `a4de004020a1` | iOS: a return from the background gives the search field no editing back | `scripts/smoke-duo.mjs` | Adapt |
| R · A | `b4ad81e18eba` | iOS: under the owner layout a paired search's fallback list takes its rule | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `f1dd6dc98ce1` | Test: a kept query's focus moves the sidebar's rows once | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Evidence |
| R · A | `023b9130ab5d` | what a background stay on the Duo moves, and one offset path | — | Evidence |
| R · A | `0f56cdc0b444` | iOS & Kernel: fix Duo split observation, sheet push focus, overlay foot | `kernel/src/kernel/owner_layout_tests.rs` | Adapt |
| R · A | `00b573d9be80` | iOS: read UIKit's search safe area and clear the floating capsule | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `1b8489996d32` | iOS: a split's paired search rule applies to its owner, not every column | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `c5062afcbc3c` | Implements iOS/iPadOS D15 split and sidebar controls | `host/apple/tests/ExactKitTests/SplitControlsIOSTests.swift` | Adapt |
| R · A | `f4bb107d87f5` | iOS: cover sidebar search and plain scroller bar slide motion | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Evidence |
| R · A | `fa99143186da` | Scope route and search-results layout publishes to changed owners | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `89004f3bdc91` | iOS: fixes paired header search close and presentation races | `host/apple/tests/ExactKitTests/SearchCloseClearIOSTests.swift` | Adapt |
| R · A | `0daa04584871` | iOS, tvOS: a Back the platform delivers runs while something moves | `host/apple/tests/ExactKitTests/SplitInspectorAnimationIOSTests.swift` | Adapt |
| R · A | `dd53ac58ae9a` | iOS: Back and tab reselect under the inspector go back past both | `host/apple/tests/ExactKitTests/SplitTabsIOSTests.swift` | Adapt |
| R · A | `1c5018dbc9c2` | iOS: split search results show under a large title that collapses | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `5a9f2145742b` | iOS: search results release the title's space after Back | — | Adapt |
| R · A | `8cc29467265d` | iOS keeps the query visible through a paired search close | `host/apple/tests/ExactKitTests/SearchDraftIOSTests.swift` | Adapt |
| R · A | `e7ce35580fd2` | iOS: a hosted test checks search title clearance after Back | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Evidence |
| R · A | `f60eefa9b274` | iOS leaves search focus to its controller when split columns move | — | Adapt |
| R · A | `930c2b03bf24` | Close the search through UIKit in the replacement-during-close test | `host/apple/tests/ExactKitTests/SearchKeyboardIOSTests.swift` | Evidence |
| R · A | `074bbb8a80a1` | The tree joins a collapsed bar search's button to its input | `host/apple/tests/ExactKitTests/NavigationBarSearchIOSTests.swift` | Adapt |
| R · A | `c7dd826a8a9f` | Check visible layout and reachable search positions after unfolding | `scripts/agent-rebuild.test.mjs` | Evidence |

## Presentations and native views (39)

Use sheet, dialog and popover controls. Present from a scrolled or transformed owner. Change detent, keyboard and fold while the presenter stays visible. Check local bounds, reachability behind an undimmed sheet, anchor movement, fitted height and stable dismissal. Compare against the presented controller, keeping visual scale separate from layout.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `f922474d1ae3` | Top-layer geometry: popover frames on iOS, inherited hit state | `host/apple/tests/ExactKitTests/NativeButtonsIOSTests.swift` | Adapt |
| E · C | `c5b2ad8e66f6` | iOS: point a sheet at its invoker with UIKit's arrow, never over it | `host/apple/tests/ExactKitTests/NativeContextsIOSTests.swift` | Adapt |
| E · C | `413139f4f059` | where Exact's native sheet, alert and tab bar sit on the Duo | — | Evidence |
| E · C | `da06b4371167` | feat: navigationInitialDetent says the detent a sheet opens at | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| E · C | `493ffa9cd8c1` | iOS: a dialog's sheet centres it between its side insets | `host/apple/tests/ExactKitTests/DialogSheetIOSTests.swift` | Adapt |
| E · C | `e05bef1d0e66` | Duo under Xcode 27.1: UIKit's alerts and sheets on folds, measured | — | Evidence |
| E · C | `4e2f679849db` | Alerts: a long message scrolls, the title and buttons stay in view | `host/web/agent.test.mjs` | Adapt |
| E · C | `692699a29431` | Keep a document's popovers, touches and agent views with it beside the viewport | `host/apple/tests/ExactKitTests/AgentClockIOSTests.swift` | Adapt |
| R · A | `069ba269ba86` | A sheet route says its held detent, edge attachment, scroll expansion and sizing | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `19d272c1c59c` | A sheet at or below its undimmed detent leaves the screen under it live | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `810b44675f12` | On a closed iPhone Duo hidePopover dismisses a bar item's menu | `host/apple/tests/ExactKitTests/NavigationBarMenuIOSTests.swift` | Adapt |
| R · A | `16087853e656` | The undimmed sheet test leaves Bump uncovered on any screen | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Evidence |
| R · A | `3e553020474b` | The host clears a consenting native view through its controller and gives it back | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `46790f03db0e` | A sheet can take its preferred width, and sizing is page or form | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `5d5dc5fdc955` | A sheet route can take UIKit's automatic sizing | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `6095aa49ccaa` | The host writes a native view's lent scroll views and gives them back | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `641dd51d3478` | A popover route's authored size reaches its popover | `host/apple/src/style/crossing_tests.rs` | Adapt |
| R · A | `6bc548e675e5` | A route can be presented as a popover | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `7f6f343d6e4f` | Native adapters measure in their own coordinates and release on moves | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `8a84c71aab54` | A text area that reaches keeps its text where layout put it | `host/apple/tests/ExactKitTests/BoxReachIOSTests.swift` | Adapt |
| R · A | `8e7e540077d2` | The host contains a consenting view with no controller in one it makes | `host/apple/tests/ExactKitTests/PackageScreenIOSTests.swift` | Adapt |
| R · A | `d212606ba737` | A reached web view's viewport range follows its band in a configuration | `host/apple/tests/ExactKitTests/IframeEmbedTests.swift` | Adapt |
| R · A | `e2e6cb090a13` | A native view can declare how it takes part in its owner's safe area | `host/apple/tests/ExactKitTests/PackageScreenIOSTests.swift` | Adapt |
| R · A | `feac5e79ed9f` | A sheet route is the platform's sheet unless it says otherwise | `host/apple/tests/ExactKitTests/ModalDetentIOSTests.swift` | Adapt |
| R · A | `433974b41edf` | A grouped list in a sheet reaches the sheet's side clearance | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Adapt |
| R · A | `44d68850d116` | A sheet's content is drawn where it is laid out while UIKit presents it | `host/apple/tests/fixtures/keyboard-sheet.contract` | Adapt |
| R · A | `fa4190a1a6ba` | Check a sheet's list reach against the presented route's own controller | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Evidence |
| R · A | `bacafc371d86` | iOS: a route UIKit presents takes its safe area in UIKit's own layout | — | Adapt |
| R · A | `a27acc0442a7` | iOS: a dialog's sheet changes height in UIKit's detent animation | — | Adapt |
| R · A | `ba5c64206a9b` | Queue the dialog sheet detent animation test that fails on main | — | Evidence |
| R · A | `c679776c1ec9` | iOS: a window follows its keyboard drags, and dialogs take their mode | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Adapt |
| R · A | `d5d47e88af34` | Test that a dialog sheet UIKit dismisses gives its scroller back | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Evidence |
| R · A | `95043ad6550d` | Fitted-sheet transaction in kernel and painted host (LLP 1123 D7) | `kernel/src/kernel/keyboard_tests.rs` | Adapt |
| R · A | `a261a8380ee1` | iOS: drive DialogSheetIOS's host scroller through D14's writer | `host/apple/tests/ExactKitTests/DialogTopLayerIOSTests.swift` | Adapt |
| R · A | `6b6bc3dd9958` | iOS: wire fit-content sheets onto D7 fitted transaction | `host/apple/src/abi_owner_update_tests.rs` | Adapt |
| R · A | `3f58ded90959` | Implements navigationSizing="fitted" across iOS, painted, and web | `host/painted/src/presenter/owners_edge_tests.rs` | Adapt |
| R · A | `b619ddc7753f` | Fixes UIKit presentation corners, transformed maps, and Duo bar checks | `kernel/src/kernel/owner_update_tests.rs` | Adapt |
| R · A | `aaf29c17a7ce` | Keyboard sheet tests measure laid-out boxes, not reached bounds | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Evidence |
| R · A | `a394d851438a` | Refit iOS dialogs when the navigation bar changes height | `host/apple/tests/ExactKitTests/FittedSheetOwnerIOSTests.swift` | Adapt |

## Bars and grouped lists (86)

Exercise the side tab bar, More, large titles, search and a grouped list with a changing strip. Check both edges and the first and last cells. Include a transparent bar while scrolling and verify that updates settle. A route that changes the bar must restore its previous state on return.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · A | `2e3cdb995566` | Apple host (iOS): size the tab container before it enters the window | — | Evidence |
| E · A | `9e19e1c1f4a4` | Apple host (iOS): size the tab container before it enters the window | — | Adapt |
| E · C | `1c49d0dac194` | why Duo bar items sit under the status capsule | — | Evidence |
| E · C | `800fcd047d45` | iOS: leave large titles to UIKit, only the frozen clock pulls one open | `host/apple/tests/ExactKitTests/PushedTitleIOSTests.swift` | Adapt |
| E · C | `b8715cec30c0` | iOS: a grouped list's custom rows start at UIKit's cell margin | `host/apple/tests/ExactKitTests/GroupedMarginsIOSTests.swift` | Adapt |
| E · C | `4d991432f908` | iOS check: a row under the floating bar is covered by its glass | `host/apple/tests/ExactKitTests/AgentCheckIOSTests.swift` | Adapt |
| E · C | `83b5ceae4c03` | Duo XCTests allow for its vertical bar: no large title, no top inset | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Evidence |
| E · A | `e6bb1feb3ffa` | Apple: the tab bar follows a root's tablist changed mid-transition | `host/apple/tests/ExactKitTests/NavigationTabsIOSTests.swift` | Adapt |
| E · A | `e49f171fbd41` | iOS: navigation refits when its scene returns to the foreground | `host/apple/tests/ExactKitTests/NavigationRefitIOSTests.swift` | Adapt |
| E · A | `6b4331f62b10` | iOS: the tablist the tab bar replaces stays hidden after a restart | `host/apple/tests/ExactKitTests/NavigationTabsIOSTests.swift` | Adapt |
| E · A | `73bee05917b6` | Native tab containers adopt replacement tablists | `host/apple/tests/ExactKitTests/NavigationTabsIOSTests.swift` | Adapt |
| R · G | `deb892dc425f` | UIKit selects tabs, and each tab has one controller made with the container | `scripts/fixtures/tab-owner.contract` | Adapt |
| R · A | `7a756f161836` | Exact holds the More it adopts, and a sync waits while UIKit pops More | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · A | `4652d7ab7abb` | A tab tapped during More's Back syncs, and the Back reaches the router | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · A | `74634a265e3b` | iOS tabs follow UIKit's stacks and selection as the state | `host/apple/tests/ExactKitTests/TabsIOSTests.swift` | Adapt |
| R · A | `b82e5a35d25a` | The router's selection of a tab More holds keeps its routes | `host/apple/tests/ExactKitTests/UIKitTabFactsIOSTests.swift` | Adapt |
| R · A | `e50579339052` | Document the tab hook and native tab behavior | `host/apple/tests/fixtures/overflowing-tabs.contract` | Adapt |
| R · A | `9ae25284c571` | A root's tablist changed mid-transition moves the tab bar when it ends | `host/apple/tests/ExactKitTests/NavigationTabsIOSTests.swift` | Adapt |
| R · A | `07fe7b2f64a5` | TabEdge tests press the grid header's buttons as the bar item does | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Evidence |
| R · G | `12819a3f8665` | A route's control bars stay on the sides it opts out of | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · G | `5aa0d10be061` | UI Gallery's pages start beside the sidebar | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · G | `65389027148c` | UI Gallery's navigation bar is UIKit's own from iOS 26 | — | Adapt |
| R · G | `bfa8fb3e78ea` | Bars lie in slots on their parent's edges (LLP 1123 D12) | `contract/cli/tests/it/duo_lab.rs` | Adapt |
| R · G | `ce41c6d12681` | UI Gallery leaves its tint, bar and edge effect to UIKit | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · G | `2aa7b700fcee` | The launch ground reads inset-sized headers and rows behind an if | `bake/src/receipt/launch_tests.rs` | Adapt |
| R · G | `582b220e0f09` | A bar lies past its parent's own observation (LLP 1123 D12) | `kernel/src/kernel/bar_tests.rs` | Adapt |
| R · G | `63a58ef31363` | UI Gallery's header keeps its blur while the range control slides | — | Adapt |
| R · G | `7275ff8579aa` | UI Gallery's header holds still as the sidebar is dragged in | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · G | `a07571da05db` | UI Gallery's docked range bar ends level with the sidebar's bar | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · G | `f428a37338b0` | UI Gallery measures the sidebar's bar again after a missed try | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · A | `42cf8d33a35c` | iOS insets the routes from a box beside them wherever it sits | `host/apple/tests/ExactKitTests/TabsIOSTests.swift` | Adapt |
| R · G | `5e9bf108dfc9` | iOS grouped lists follow D13's reach (LLP 1123) | `host/apple/tests/ExactKitTests/ReachIOSTests.swift` | Adapt |
| R · A | `8c44813ed9ea` | iOS lifts a node beside the tab panels over the native container | `host/apple/tests/ExactKitTests/TabsIOSTests.swift` | Adapt |
| R · G | `d63c466d6977` | UI Gallery measures the list's bar from the list, after its layout | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · A | `35da4e4280e3` | UI Gallery's docked range bar ends level with the list's bar again | `apps/ui-gallery/tests/GalleryUITests.swift` | Adapt |
| R · A | `be8d10be1130` | iOS shows a row above the tab panels and starts the bars below it | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Adapt |
| R · A | `db41c3420f69` | Show a tablist's named element as the iOS tab bar accessory | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Adapt |
| R · A | `10145b0ba48f` | A readout in the iOS navigation bar takes the bar's type and colour for what it leaves unsaid (LLP 1141.004 D3) | `host/apple/tests/ExactKitTests/BarHostedIOSTests.swift` | Adapt |
| R · A | `1f567db8acea` | iOS: a resize behind the Home Screen leaves no More among the tabs | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · A | `224f0402e0f1` | An owner root's bar lies on UIKit's bar layout region | `kernel/src/kernel/bar_region_tests.rs` | Adapt |
| R · A | `27e9eafcf40a` | A grouped list takes its insets references and its rows' margins on iOS | `host/apple/tests/ExactKitTests/GroupedInsetsIOSTests.swift` | Adapt |
| R · A | `6029958afba4` | A Markdown row keeps UIKit's margin beside an accessory | — | Adapt |
| R · A | `797727e599e5` | A readout that comes into the iOS bar is laid out at its whole width | `host/apple/tests/ExactKitTests/BarHostedIOSTests.swift` | Adapt |
| R · A | `98e80767760c` | a grouped list over a side band re-lays out per frame | — | Evidence |
| R · G | `9bf581d0b1e4` | UI Gallery styles only its scroller's top edge hard | — | Adapt |
| R · A | `c673bf3692fc` | A narrow readout in the iOS bar sits at the bar's edge in the item nearest it | `host/apple/tests/ExactKitTests/BarHostedIOSTests.swift` | Adapt |
| R · A | `cd14c124503d` | A control bar over a list a level down keeps its touches on iOS (LLP 1131 D3) | `host/apple/tests/ExactKitTests/PageEdgesIOSTests.swift` | Adapt |
| R · A | `610736ee9fb1` | A grouped list takes the side it reaches over through its sections | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `95ee5fc88e18` | iOS: the tab container is laid out once UIKit has changed its tabs | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · A | `ba360d641cdb` | A route sets its controller's allocation, vertical bar and margins | `host/apple/tests/ExactKitTests/RouteAllocationIOSTests.swift` | Adapt |
| R · A | `c59e8dbe6a00` | A lent table or flow layout takes the list rows its box says | `host/apple/tests/ExactKitTests/ScrollInsetsIOSTests.swift` | Adapt |
| R · A | `dd44ecd61eb9` | An owner's configuration moves with iPadOS's floating tab bar | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `eeec4c1de8fb` | iOS: More's Edit marks the tab UIKit will replace | `host/apple/tests/ExactKitTests/NavigationMoreEditIOSTests.swift` | Adapt |
| R · A | `5b98df5acf99` | On iOS a row above the tablist sits on the shown tab bar | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Adapt |
| R · A | `8dfa6b5380f4` | iOS: keep the tab bar's hidden state with its flag on a phone | `host/apple/tests/ExactKitTests/NavigationMoreIOSTests.swift` | Adapt |
| R · A | `37a645bad4a8` | UI Gallery's range bar waits for the measured sidebar bar height | `apps/ui-gallery/app.test.ts` | Adapt |
| R · A | `56c0a87d6a04` | iOS counts a padded list row's content box as the row's | `host/apple/tests/ExactKitTests/ListRowsIOSTests.swift` | Adapt |
| R · A | `f7d76e830f3f` | A plain list's pressed row and lines reach the screen's edge | `host/apple/tests/ExactKitTests/GroupedPressIOSTests.swift` | Adapt |
| R · A | `4843ef44880b` | iOS: a grouped cell's new side strip starts where the cell shows | `host/apple/tests/ExactKitTests/GroupedPressIOSTests.swift` | Adapt |
| R · A | `d8bac76fe010` | A grouped list's sticky section header stays at its top on iOS | `host/apple/tests/ExactKitTests/GroupedStickyHeadersIOSTests.swift` | Adapt |
| R · A | `271d943fefe1` | iOS: under the owner layout the launch holder keeps a route its block fills | `host/apple/tests/ExactKitTests/NavigationBootIOSTests.swift` | Adapt |
| R · A | `a95c28468596` | iOS: a large title's scroller takes its inline bar for its top indicator | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `f2eb91b86e74` | iOS: D14's writer holds a grouped list's collection with its room | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Adapt |
| R · A | `21c0b1ff3442` | iOS: a grouped list keeps its reading position through the background | `host/apple/tests/ExactKitTests/GroupedReadingIOSTests.swift` | Adapt |
| R · A | `456b90be9075` | iOS: a grouped list keeps the heights its rows gave, as UIKit's table does | `host/apple/tests/ExactKitTests/GroupedHeightsIOSTests.swift` | Adapt |
| R · A | `8368039490aa` | iOS: every writer of a grouped list's frame keeps its side reach | `host/apple/tests/ExactKitTests/GroupedReachIOSTests.swift` | Adapt |
| R · A | `89012dd7dc67` | Search scope fixture: the filter is a top bar with an edge effect | `scripts/fixtures/search-scope.contract` | Evidence |
| R · A | `19c5849b6927` | UI Gallery: a Safe areas section | `apps/ui-gallery/safe-areas.test.contract` | Adapt |
| R · A | `7fda4e5a750f` | iOS: settle route safe area after scrollIntoView collapses a title | `host/apple/tests/ExactKitTests/NativeListNavigationIOSTests.swift` | Adapt |
| R · A | `8e489332aa5e` | iOS: span grouped lists across side bands via layout margins | `host/apple/tests/ExactKitTests/SplitPopIOSTests.swift` | Adapt |
| R · A | `92e41f185200` | Track live separator insets and target grouped-list height invalidation | `host/apple/tests/ExactKitTests/GroupedCustomRowsIOSTests.swift` | Adapt |
| R · A | `2d1167fb0bac` | iOS: a grouped list shrinks its content width as its bounds narrow | `host/apple/tests/ExactKitTests/GroupedInsetsIOSTests.swift` | Adapt |
| R · A | `3d6b3e0b3f0c` | Redesigns UI Gallery Safe areas index as a grouped menu | — | Adapt |
| R · A | `4c88de8ef44b` | iOS: bar coverage reads UIKit's hit-test visibility from one helper | `host/apple/tests/ExactKitTests/AccessibilityTreeIOSTests.swift` | Adapt |
| R · A | `6b21ec468c8a` | iOS test: a grouped list keeps its layout as its top safe area moves | `host/apple/tests/ExactKitTests/GroupedReachIOSTests.swift` | Adapt |
| R · A | `cdb00ad81c9f` | iOS: a grouped list off the window leaves its layout to UIKit | `host/apple/tests/ExactKitTests/GroupedListFirstLayoutIOSTests.swift` | Adapt |
| R · A | `e1543fc80712` | iOS: a grouped layout takes its insets reference when it is made | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Adapt |
| R · A | `3b8f9a5ee8c1` | Keep Gallery's large titles sharp on the unfolded Duo | — | Adapt |
| R · A | `1c0fce03cddd` | Keep top control bars below expanding iOS large titles | `scripts/duo/gallery-header.test.contract` | Adapt |
| R · A | `4e3b386ea77c` | Keep the launch holder while sampling the paired search band | — | Adapt |
| R · A | `92f13664b4c0` | A barless launch under a top band draws before UIKit builds navigation | `host/apple/tests/ExactKitTests/NavigationBootIOSTests.swift` | Adapt |
| R · A | `cee9a72fc81a` | Read the laid-out size in the tab bar room check and bar item refit | — | Adapt |
| R · A | `ed6850296151` | Control bars reuse UIKit's scroll-edge registration | — | Adapt |
| R · A | `1df800b0592b` | Tab tests read the Duo's side tab bar as beside the content | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Evidence |
| R · A | `338489ba8e7f` | Check the named navigation bar as UI Gallery scrolls | `apps/ui-gallery/tests/GalleryUITests.swift` | Evidence |
| R · A | `6e576c97ee5f` | Check that a popped navigation bar leaves through the side | `host/apple/tests/ExactKitTests/TabStacksIOSTests.swift` | Evidence |

## Device verification (40)

Use independent native measurements and real touches on both panels. Assert the actual display, orientation and keyboard state. Record skipped cases separately. A simulated layout size alone cannot verify an inner-panel touch or a temporary system overlay.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `3e96a1b917fc` | The Duo smoke turns the device at three poses | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `b92d9bf8676f` | The Duo smoke drops the work no check reads and checks more | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `1e85026bc91d` | check: fix false card, disabled-label and edge-effect findings | `host/apple/tests/ExactKitTests/AgentCheckIOSTests.swift` | Evidence |
| E · C | `517817cd800b` | The Duo smoke waits on events, at one hinge angle per fold state | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `59e7aabac736` | Real taps reach the iPhone Duo's inner display | — | Evidence |
| E · C | `8c39376b9358` | Four iOS XCTests no longer assume an iPhone in portrait | `host/apple/tests/ExactKitTests/DialogSheetIOSTests.swift` | Evidence |
| E · C | `57c559d210b3` | smoke duo: the rotate leg spends the turn SpringBoard takes after a fold | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `8dcc615e2d4c` | Real touches on the Duo wait out SpringBoard's fold cloak | `host/apple/cloak.test.mjs` | Evidence |
| E · C | `b9ed2767b410` | Real drags play through XCTest's synthesizer, on the app's display | `scripts/smoke-touch.mjs` | Evidence |
| E · C | `1193e299eee9` | iOS real drags: a held drag stops with the finger | — | Evidence |
| E · C | `140e08cd881d` | smoke duo: drive with UIKit's bars, and the layout says where a scroller's port starts | `host/apple/tests/ExactKitTests/AgentScrollRangeIOSTests.swift` | Evidence |
| E · C | `4a1cd436037a` | Real taps say when the app had the down only after the lift, the touch smoke taps the switch again | `scripts/agent-drag.test.mjs` | Evidence |
| E · C | `9d5a2a0d5c06` | smoke duo: real touches on every panel, and a tap that is none fails | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `e7ed2e69a657` | smoke duo: a resize leg, the Fold screen in each window UIKit gives a resizable session | `scripts/smoke-duo.mjs` | Evidence |
| E · C | `39bf88c05820` | the Duo's Split View tried headless, a host fixture crash, the resize leg's scrolled list, a fixed entry goes | — | Evidence |
| E · A | `5cb6e14d6918` | iOS: target SpringBoard gestures at the Duo's inner display | — | Evidence |
| E · A | `874c70e2527b` | iOS: gestures keep their display and omitted bars limit AX coverage | `host/apple/tests/ExactKitTests/ModalStackIOSTests.swift` | Evidence |
| E · A | `10ecfde8d7d8` | Touch failures distinguish injection from app delivery | `scripts/agent-drag.test.mjs` | Evidence |
| E · A | `b88c766cfa85` | Apple: an agent's tap finds a glass bar item UIKit hosts outside its bar | `host/apple/tests/ExactKitTests/NavigationBarIOSTests.swift` | Evidence |
| E · A | `efae18a259f1` | iOS agent: a bar down the side of a scroll view narrows its visible port | `host/apple/tests/ExactKitTests/AgentScrollRangeIOSTests.swift` | Evidence |
| E · A | `1af930b5a837` | Duo smoke: Back in the sample host's middle and trailing panes | `scripts/smoke-duo.mjs` | Evidence |
| E · A | `8472d8149621` | Frame health card: screen corners, Details in the card, a Share menu | `host/apple/tests/ExactKitTests/FrameHealthIOSTests.swift` | Evidence |
| E · A | `f67127569ab2` | Frame Health menu item, Build Information insets, continuous corners | `host/apple/tests/ExactKitTests/FrameHealthIOSTests.swift` | Evidence |
| E · A | `976c407792b8` | Frame health: full hairline, corner-aware header, collect on demand | `host/apple/tests/ExactKitTests/FrameHealthIOSTests.swift` | Evidence |
| E · A | `ae4a800a4328` | ready waits for UIKit, simulator touches wait for SpringBoard | `host/apple/tests/ExactKitTests/AddressedTapIOSTests.swift` | Evidence |
| E · A | `99fd8ca92c75` | Frame Health rests anywhere along window edges | `host/apple/tests/ExactKitTests/FrameHealthIOSTests.swift` | Evidence |
| R · A | `ac9acec120fa` | The agent's tap reaches a bar item where UIKit draws it | `host/apple/tests/ExactKitTests/AgentBarPointerIOSTests.swift` | Evidence |
| R · A | `63348e7060f3` | On iOS the Frame Health card rests anywhere along the window's edges, past the safe area | `host/apple/tests/ExactKitTests/FrameHealthIOSTests.swift` | Evidence |
| R · A | `47009e1c6e37` | The swipe test no longer sends the app Home on an iPhone Duo | `host/apple/tests/ExactKitTests/SwipeOneOpenIOSTests.swift` | Evidence |
| R · A | `634b776e315c` | Shorter fold notes, and a symbol test without checks that cannot fail | `host/apple/tests/ExactKitTests/GroupedCustomRowsIOSTests.swift` | Evidence |
| R · G | `cd3793db10bd` | The agent taps a bar item UIKit draws beside the bar on a closed Duo | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Evidence |
| R · A | `4c6c3cb86b20` | The iOS agent's touch finds a tab that comes out of UIKit's More | `host/apple/tests/ExactKitTests/NavigationBarItemsIOSTests.swift` | Evidence |
| R · A | `7a566a0e1d10` | iOS tests read a Duo's insets, corners and bars | `host/apple/tests/ExactKitTests/TabEdgeIOSTests.swift` | Evidence |
| R · A | `bd41a84a7962` | The agent finds an iPhone Duo's overflowed and first bar items | `host/apple/tests/ExactKitTests/AgentBarPointerIOSTests.swift` | Evidence |
| R · A | `0baca7366609` | check on iOS leaves out four findings on correct screens (LLP 1188 D4) | `scripts/check-regions.test.mjs` | Evidence |
| R · A | `6d592c54d2e9` | Queue the Duo suite's failures on main | — | Evidence |
| R · A | `97959b970e39` | verify ios reads a Duo's poses, check finds edges and folds | `scripts/check-regions.test.mjs` | Evidence |
| R · A | `44517b53c026` | Five iOS tests hold on the iPhone Duo and the iPhone 18 Pro | `host/apple/tests/ExactKitTests/CoverBootIOSTests.swift` | Evidence |
| R · A | `6ea56ed9bba4` | Two iOS tests check what they test on the iPhone Duo | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Evidence |
| R · A | `0f133b9ea6cd` | iOS: the test runner supports touches on the unfolded Duo | `host/apple/toolchain.test.mjs` | Evidence |

## Other host references (122)

These are comparison points for the shared rules and browser fallbacks. Separate platform-specific rendering and deferred features from iOS cutover. Transfer a shared case only where the platform exposes the corresponding behavior.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `3387fdd58180` | Web: a sheet is iOS's: it rises and slides back, and a wide window's card is a sheet's height | `host/web/tests/wide.test.mjs` | Evidence |
| E · A | `3f1dc5726378` | Web: keep the root still while app screens scroll | `host/web-js/document-render.test.mjs` | Evidence |
| E · A | `5219fe02cfad` | Web navigation follows CSS and JavaScript fold signals | `host/web/tests/wide.test.mjs` | Evidence |
| R · G | `643c479ed949` | web: a list and its detail split at a foldable browser's fold | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `35823d3b8f67` | The web's JS target plays no layout transition on a resize | `host/web-js/layout-transition.test.mjs` | Evidence |
| R · A | `7fbabcf16e8f` | The JS web target fits the root to the visual viewport under resizes-content | `host/web/tests/keyboard-height.test.mjs` | Evidence |
| R · A | `b2acc37e2d56` | The web's root tab bar keeps its tabs above the home indicator | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `10a892574a9e` | AppKit's ledger of Exact's tagged safe-area writes | `host/apple/tests/ExactKitTests/ContributionsMacTests.swift` | Evidence |
| R · G | `636123735a56` | On the web a stack splits only where its root route asks | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `6cc0a813ea8f` | AppKit samples an owner's update from its container | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `6fb82ec63a1b` | AppKit reports an owner's chain and relations, and registers targets | `host/apple/tests/ExactKitTests/OwnerUpdateIOSTests.swift` | Evidence |
| R · A | `d72d03138a88` | D14's writer on AppKit | `host/apple/tests/ExactKitTests/ScrollInsetsMacTests.swift` | Evidence |
| R · A | `f56ce944a4b2` | The terminal answers the geometry facts after each layout | `host/terminal/tests/it/main.rs` | Evidence |
| R · A | `0132082e3b3a` | A web sheet's slide down lives with its stack in sheet-stack.js | — | Evidence |
| R · A | `09694206e9d4` | A painted scroller's claim reaches the runner's geometry and reveal | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `0fe40700feae` | D14's writer holds an AppKit scroll view from its first write to its release | `host/apple/tests/ExactKitTests/ScrollInsetsMacTests.swift` | Evidence |
| R · A | `120b7bc6e9b6` | The web finds its safe-area readers in the page | `host/web/tests/observations.test.mjs` | Evidence |
| R · G | `1dcd0945e172` | A refused painted split is tried again for another column | `host/painted/src/presenter/split_regression_tests.rs` | Evidence |
| R · A | `21b859f515cf` | The web passes the keyboard through sideways scrollers, as the kernel does | `host/web/tests/reach-insets.test.mjs` | Evidence |
| R · G | `23c0fba1dd8b` | The painted split keeps a refusal's viewport as itself | `host/painted/src/presenter/split_regression_tests.rs` | Evidence |
| R · A | `23deda5781bf` | The web's rounds keep their settled values where nothing can transition | — | Evidence |
| R · A | `260bc4b0aefa` | The wasm web target answers geometry facts from the browser's layout | `runner/tests/it/main.rs` | Evidence |
| R · A | `2ac5cdfd1ef5` | The painted hosts' safe-area executors fix six cases they got wrong | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `33c4daab75da` | A claimed painted list tells the runner its reached port | — | Evidence |
| R · A | `37618a6d43da` | The web measures how far each box reaches | `host/web/tests/reach-measure.test.mjs` | Evidence |
| R · A | `38852de41faa` | The web's readers count what the boxes around them reserve | `host/web/tests/observed-reservations.test.mjs` | Evidence |
| R · A | `39f137828a54` | A popover route on the Mac is an AppKit popover beside its anchor | `host/apple/tests/ExactKitTests/RoutePopoverMacTests.swift` | Evidence |
| R · A | `3baa1a21f803` | A web reader's provisional inputs start no transition | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `3c09f51a80fc` | The Mac's split items take their controls from the elements that project them | `contract/cli/tests/it/main.rs` | Evidence |
| R · A | `4121457dfc8a` | AppKit's stage 4 executors own only what they set and keep no stale state | `host/apple/tests/ExactKitTests/BoxReachMacTests.swift` | Evidence |
| R · A | `4f239f9b2e6c` | The web's executor carries its declarations through style writes | `host/web/tests/carried-inputs.test.mjs` | Evidence |
| R · A | `5169b9f1df99` | A web reader in a scrolled fixed panel is measured at rest | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `51809fc3fe82` | The web's rounds read each reader's scrollers once per transaction | — | Evidence |
| R · A | `555807e37f4c` | A Mac frame tells WebKit what its owner's band covers | `host/apple/tests/ExactKitTests/IframeEmbedTests.swift` | Evidence |
| R · A | `55e83c360836` | A painted claimed list reveals a row in its clear region | — | Evidence |
| R · A | `62692db4c530` | The web measures safe-area readers along their containing blocks | `host/web/tests/observations.test.mjs` | Evidence |
| R · G | `65750cae87c3` | A split's first detail shows no Back control on the web | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `680ce88080cc` | The painted hosts report each route's owner update from the shell | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · G | `6a3d9e574d9d` | The Mac split's pane keeps its placeholder beside a staged batch | `host/apple/src/collection_tests.rs` | Evidence |
| R · A | `7561a407b6f8` | AppKit reports an owner's margins, with no minimum or readable width | `contract/cli/tests/it/duo_lab.rs` | Evidence |
| R · A | `78306aa9b17d` | An Android hosted view's insets keep each bar its own | `host/android/canvas/src/test/java/dev/exact/canvas/HostedInsetsTest.kt` | Evidence |
| R · A | `79636f93fbd2` | Android's reader is told a claimed scroller's record | `host/android/canvas/src/test/java/dev/exact/canvas/ScrollingTest.kt` | Evidence |
| R · A | `7fdb389c8373` | Android's safe-area adapters wait for activation and inset natively | `host/android/canvas/src/test/java/dev/exact/canvas/HostedInsetsTest.kt` | Evidence |
| R · A | `81ccfa921d78` | The web writes each box's reach where its surface reads it | `host/web/tests/reach-measure.test.mjs` | Evidence |
| R · A | `83295fed9166` | An Android hosted view meets the window's insets where it lies | `host/android/canvas/src/test/java/dev/exact/canvas/HostedInsetsTest.kt` | Evidence |
| R · A | `8552d20f9b50` | The web finds class-held readers and scrollers, and seeds each input by name | `host/web/tests/reach-insets.test.mjs` | Evidence |
| R · A | `8c3d458c6b07` | The web's rounds restyle only what a round can change | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `91dd2acdb2b7` | An AppKit box that does not scroll draws its reach | `host/apple/tests/ExactKitTests/BoxReachMacTests.swift` | Evidence |
| R · A | `9919dcddc082` | A painted scroller reaches and takes content insets when its executor says so | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `99e525b9747a` | The terminal's geometry facts stop at D6's bound | `host/terminal/tests/it/geometry.rs` | Evidence |
| R · A | `a250bb6f5346` | A painted box reaches past its border box when its executor says so | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `a29dbe507a2f` | Web geometry facts keep each reader apart and leave transformed spaces out | `host/web-js/facts.test.mjs` | Evidence |
| R · A | `b06d6b2dd98b` | The web follows safe-area readers that an animation moves, each frame | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `b32035119ab1` | The web's observers see only the settled safe-area layout | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `b431c2ad9695` | The painted hosts' owner updates hold on a desktop shell | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `ba392c0da68a` | An AppKit native view declares its safe area to the host | `host/apple/tests/ExactKitTests/NativeSafeAreaMacTests.swift` | Evidence |
| R · A | `bb0928cc09ae` | An AppKit scroller reaches with its scroll view and holds its bars still | `host/apple/tests/ExactKitTests/BoxReachMacTests.swift` | Evidence |
| R · A | `c4cc14b76a36` | A painted box's colour-only extension paints its colour around it, once | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · G | `c5735db6b014` | A painted split refusal stands only while its viewport does | `host/painted/src/presenter/split_regression_tests.rs` | Evidence |
| R · A | `c7dcc142effb` | The web answers geometry facts from the browser's layout | `host/web-js/facts.test.mjs` | Evidence |
| R · A | `cbed5e53a4a8` | The web gives each reader its own safe-area observation | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `cd9cb619bbd4` | The web measures how far a box's colour extends | `host/web/tests/reach-extension.test.mjs` | Evidence |
| R · A | `ce17cb1ebb0c` | The web accounts for observer deliveries a commit caused | `host/web/tests/observer-accounting.test.mjs` | Evidence |
| R · A | `cf2b5e1d5d2b` | The painted host keeps a claimed follower at its end | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `d153758ce993` | Android's reader tells the keyboard's depth as its animation moves it | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `d3a0de458a73` | The web measures how deep the unsafe area occupies each scroller | `host/web/tests/reach-insets.test.mjs` | Evidence |
| R · A | `d745fa6fd398` | The painted host's claims hold under zoom, negative insets and fractions | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `d885904c2847` | The web's safe-area rounds solve as the kernel's and measure at rest | `host/web-js/facts.test.mjs` | Evidence |
| R · A | `dd0448e4f02f` | An AppKit box mirrors its picture past its border box | `host/apple/tests/ExactKitTests/BoxExtensionMacTests.swift` | Evidence |
| R · A | `e44b96ece31b` | The web presents a popover route as the browser's own popover | `host/web-js/route-popovers.test.mjs` | Evidence |
| R · A | `ead4280d87ca` | A route says whether AppKit's content is full size | `contract/cli/tests/it/navigation_popover.rs` | Evidence |
| R · A | `ecfa60b58429` | AppKit's stage 4 executors keep offsets, margins and paint exact | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `fa7a49b2741a` | A painted scroller's own bars keep their place over its content | `host/painted/src/presenter/reach_tests.rs` | Evidence |
| R · A | `faf512fedec4` | The web's executor measures a route's transparent bar as part of its band | `host/web/tests/observed-bars.test.mjs` | Evidence |
| R · A | `fbc7e302d2a5` | The web's readers take their keyboard in D9's rounds | `host/web/tests/observations.test.mjs` | Evidence |
| R · A | `fce46eda8c4c` | A web popover route keeps its presentation and is drawn as the sheet | `host/web-js/src/navigation_tests.rs` | Evidence |
| R · A | `fcef773970f7` | A painted owner's update carries the window's keyboard in its own space | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `fec7f473128f` | The web's executor follows the kernel's area | `host/web/tests/reach-insets.test.mjs` | Evidence |
| R · G | `1d0eb53700fa` | The wasm agent's fold preference is tested in a browser | `host/web/tests/display-mode.test.mjs` | Evidence |
| R · A | `1f1b794f9821` | The web follows an animation until none runs, and stops at the top layer | `host/web/tests/keyboard-inset.test.mjs` | Evidence |
| R · A | `c0013ce14415` | The web's executor keeps clipped scrolls and stops at the top layer | `host/web/tests/keyboard-inset.test.mjs` | Evidence |
| R · A | `e03fcb0144cd` | The web's safe-area executor follows the kernel past the review's cases | `host/web/tests/reach-insets.test.mjs` | Evidence |
| R · A | `efb50fca24d1` | The web's executor carries scrolls through transforms and keeps list boxes | `host/web/tests/keyboard-inset.test.mjs` | Evidence |
| R · A | `63ee35291386` | The painted split credits a row with the visit its own press opens | `host/painted/src/presenter/split_tests.rs` | Evidence |
| R · A | `7252cdc5c1b5` | The wasm host ends layout moves at a resize, not at every page fact | `host/web/tests/presence.test.mjs` | Evidence |
| R · A | `907b96314a8d` | The web's wasm target follows every resize under the chain rule | `host/web/tests/resize-chain.test.mjs` | Evidence |
| R · A | `9c0d5e235762` | Web: a split's list and detail bars are level | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `1d43eaf83f35` | Web: a route that fills the window scrolls the page | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `3b1effde53b7` | Web: a fold moves a split's columns on UIKit's spring | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `6b1f48512e9d` | Web: a split's bars keep their own heights, UI Gallery writes its alike | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `877f1260af71` | Web: a list that scrolled the page splits again as the window widens | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `d153ab2092d6` | Web: a split's detail scrolls the page beside its list | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `e73fb4b6edef` | Web: a split's fold motion follows its route's layout transition | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `f7773e6ba1f2` | Web: hold a page route's bar fixed to the window, not sticky | `host/web/tests/zz-push.tmp.mjs` | Evidence |
| R · A | `00382af053b3` | Web: a split's list keeps its scrolls from the page beside it | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `0bcfa0a1bad5` | Painted hosts: under the owner layout scrollers reach and are inset | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `1f5817133a74` | Painted hosts: under the owner layout every route is an owner | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `27060944f061` | AppKit: under the owner layout the kernel's reach and terms are written | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `3232d609c5ab` | Web: a route's frosted bar still lets it scroll the page | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `343c83a8d9b0` | Publish a one-canvas host's route blocks in the document (LLP 1123 D2) | `kernel/src/kernel/block_space_tests.rs` | Evidence |
| R · A | `61db69020c55` | tvOS: set the screen's overscan compensation from overscan (LLP 1123 D16) | `contract/cli/tests/it/main.rs` | Evidence |
| R · A | `cb088ab5cd37` | tvOS: sample owners and write scrollers as iOS does (LLP 1123 D2, D14) | `kernel/src/kernel/owner_update_tests.rs` | Evidence |
| R · A | `ee29a95e6de5` | Web: a split's opaque bar colors Safari's toolbar, as a lone route's does | `host/web-js/page-scroll.test.mjs` | Evidence |
| R · A | `fbb51cadf26c` | AppKit: under the owner layout owners' updates go with their blocks | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `1d0155082ecb` | Painted: release all-zero scroll claims | `host/android/canvas/src/test/java/dev/exact/canvas/OwnerTouchTest.kt` | Evidence |
| R · A | `66790be0e61c` | Painted: a sheet's route is drawn where its band puts it (LLP 1123) | `host/painted/src/presenter/stage/owner_tests.rs` | Evidence |
| R · A | `9960e9b44b12` | Web: the root bar splits a bottom inset past 20 points around its tabs | `host/web/tests/wide.test.mjs` | Evidence |
| R · A | `d65afb79e9de` | Painted: a split's list is a pane in its column's block (LLP 1123) | `kernel/src/kernel/owner_update_tests.rs` | Evidence |
| R · A | `0cf9ca54ba31` | Painted host: paint each content owner's D3 background canvas | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `320eab513a2e` | Painted host: deliver keyboard progress and bar rooms to owners | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `4402f5f2a930` | AppKit host: hold owner-layout box scrollers from creation | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `5001c8413b49` | Painted host: stage visible covered sheets with their projected bars | `host/painted/src/presenter/stage/rules_tests.rs` | Evidence |
| R · A | `79a3473d1650` | Painted: pre-apply stable sheet band changes in project_bars | `host/painted/src/presenter/stage/owner_tests.rs` | Evidence |
| R · A | `aae4b90df17c` | Web: take the browser's safe-area forms, with no solver | `host/web/tests/local-insets.test.mjs` | Evidence |
| R · A | `27938fbdb952` | Painted, macOS, and Android: finishes Stage 5 safe-area host executors | `host/apple/tests/ExactKitTests/OwnerUpdateMacTests.swift` | Evidence |
| R · A | `402fc5f1df61` | Fix painted owner-layout band clipping and parent collapse | `host/painted/src/presenter/owners_tests.rs` | Evidence |
| R · A | `4344e6e6b016` | macOS scroll, collection, and safe-area paths align with AppKit motion | `host/apple/tests/ExactKitTests/ScrollInsetsMacTests.swift` | Evidence |
| R · A | `711975b22946` | Kernel, web, and Android scroll and safe areas preserve host motion | `kernel/src/kernel/owner_update_tests.rs` | Evidence |
| R · A | `7edcc4370c84` | Completes LLP 1123 on painted, Android, desktop, terminal, and runner | `host/painted/src/presenter/owners_edge_tests.rs` | Evidence |
| R · A | `913ddbc96ec8` | iOS and tvOS scroll, zoom, and safe-area paths align with UIKit motion | `host/apple/tests/ExactKitTests/ScrollSnapIOSTests.swift` | Evidence |
| R · A | `955f65fb0b69` | Qualifies V6 web keyboard matrix and hardens fitVisualViewport reveals | `host/web/tests/keyboard-inset.test.mjs` | Evidence |
| R · A | `aaf48a5e8b77` | Fixes LLP 1123 safe areas, chrome, and geometry on web hosts | `host/web-js/facts.test.mjs` | Evidence |

## Branch experiments (51)

These 51 branch examples preserve additional failure scenarios, including prototypes and earlier forms of later fixes. Use them for counterexamples. Confirm each against the release revision before adopting any rule.

| Source | Revision | Topic | Test or fixture | Treatment |
|---|---|---|---|---|
| E · C | `8fcaddee4f9d` | issues: the open iPhone Duo and real-touch work, with its context | — | Trial |
| E · C | `fa4b8bc0b308` | Kernel: a covered route's absolute children follow its cover | `kernel/tests/it/cover.rs` | Trial |
| R · G | `16a5e5e9ad3f` | iOS: an image's background extends into the safe areas it meets | — | Trial |
| R · G | `28192d2227d8` | iOS: a route clears its own safe area whatever the document's fit (LLP 1123 D3, in part) | — | Trial |
| R · G | `2c4244efcb07` | iOS and tvOS: -exact-safe-area turns off a route's own clearance per edge (LLP 1123 D4) | `host/apple/tests/ExactKitTests/RouteSafeAreaIOSTests.swift` | Trial |
| E · G | `7bf1b191aa4b` | LLP 1123 r24 and LLP 1127 r30: an owner's values, background extension, container units, and the split's inspector | — | Trial |
| E · G | `c912baa891ad` | iOS agent: the iPhone Duo's vertical bar of items, as a finger meets it | `host/apple/tests/ExactKitTests/NavigationBarIOSTests.swift` | Trial |
| R · G | `d102b044994e` | iOS: a covered route whose title collapses keeps its scroller's bands | — | Trial |
| E · G | `01658fe24a31` | iOS: an editing route stays on the keyboard as it leaves (LLP 1123 D9) | — | Trial |
| E · G | `0eb561216cea` | Duo smoke checks where the column panes sit and what their routes fill | `scripts/smoke-duo.mjs` | Trial |
| R · G | `174ede225180` | Content owners' --exact-* values on iOS routes (LLP 1123 D9) | `host/apple/tests/ExactKitTests/ScrollToTopIOSTests.swift` | Trial |
| E · G | `754c419509a2` | iOS: a split's sidebar route is clear (LLP 1127 D7) | — | Trial |
| E · G | `bbcabf8e31bc` | iOS: a list at its end stays there when an overlay inset changes | — | Trial |
| E · G | `d4926eccd64a` | Apple: arranged panes share one header band and hold still in a slide | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Trial |
| E · G | `f5e9cfc79c0e` | Kernel: a list drawn as written reaches under a covered side (LLP 1123) | `kernel/tests/it/cover.rs` | Trial |
| E · G | `12829acdce9a` | WIP proto: surfaces at the safe area's edge reach the allocation natively | — | Trial |
| E · G | `4892e0c5ae6d` | WIP proto: one safe-area property, layout-decided axes, resting top | — | Trial |
| E · G | `7664f26f6462` | WIP proto: the resting top counts the route's additional inset | — | Trial |
| E · G | `7c3ad26eb439` | WIP proto: structural scroll axes, resting offsets kept as insets change | — | Trial |
| E · G | `dbb837f18015` | WIP proto: only a nested scroller reaches through a list's padding | — | Trial |
| E · G | `4a9ad8f61596` | WIP proto: rule 4 works on the 18 Pro: far ops typed, an owed far pass lays out, the fixture gets native tabs | `scripts/fixtures/edge-follow.contract` | Trial |
| R · G | `1d29d64c7d99` | Duo Lab: written Fold items, and Next on the username field | — | Trial |
| E · G | `31bff5a0b71e` | Take the keys down from the top of the search bar on an open Duo | `host/apple/tests/ExactKitTests/PushedTitleIOSTests.swift` | Trial |
| E · G | `3f458f9fc449` | Count a bar search's keys once when UIKit's safe area rises to them | `host/apple/tests/ExactKitTests/PushedTitleIOSTests.swift` | Trial |
| E · G | `b890e7dbd53a` | WIP proto: rule 4 follows a minimizing bar, and a route UIKit moves unprompted | `scripts/fixtures/edge-follow.contract` | Trial |
| E · G | `2abb33c9588a` | WIP proto: a live mode (simulator default ExactProtoLive) laying out on every safe-area change, with per-frame CPU timing | — | Trial |
| R · G | `28f22dda95bf` | A grouped list's card margins are from its box where its view reaches past it | `host/apple/tests/ExactKitTests/GroupedMarginsIOSTests.swift` | Trial |
| R · G | `33ee8554b1bf` | What follows the safe area moves when UIKit lays it out | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `867936f6751b` | A grouped list keeps its rows in their cells while its route's edge moves | `host/apple/tests/ExactKitTests/GroupedCarriedRowsIOSTests.swift` | Trial |
| R · G | `aa1ccbb2c330` | A reaching scroller's content inset follows its reach, not UIKit's new safe area | `host/apple/tests/ExactKitTests/SafeReachTimingIOSTests.swift` | Trial |
| R · G | `d673c4c62736` | A wrapped top scroller is found by its box where it reaches past it | `host/apple/tests/ExactKitTests/NavigationCollapseIOSTests.swift` | Trial |
| R · G | `a90d192ec5fa` | Safe-area reach applies to a box before the boxes inside it | `host/apple/tests/ExactKitTests/GroupedMarginsIOSTests.swift` | Trial |
| R · G | `28f813a88372` | Show a route chosen after an iPhone Duo unfolds at its list | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `9bc583a563e1` | iOS: the safe-area prototype, where a route's scrollers reach its edges | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `028c20693851` | iOS: an arranged pane owns the bottom while it ends within the cover | `host/apple/tests/ExactKitTests/ContentOwnersIOSTests.swift` | Trial |
| R · G | `3bf7b4028b12` | env(safe-area-inset-*) reads what its context leaves the box | `kernel/src/kernel/owner_tests.rs` | Trial |
| R · G | `3f7c36205699` | Duo Lab clears the safe area once, and its web panes follow a fold | `scripts/smoke-duo.mjs` | Trial |
| R · G | `b744420b2069` | A sideways place UIKit clamped stays until the scroller shows it | `host/apple/tests/ExactKitTests/ScrollAnchoringIOSTests.swift` | Trial |
| R · G | `0d95932b6266` | A route's sides are told on the pixel grid, so they settle | `host/apple/tests/ExactKitTests/CoverPixelGridIOSTests.swift` | Trial |
| R · G | `44a6b5dc6124` | iOS: a grouped list's cards sit at its controller's margins | `host/apple/tests/ExactKitTests/SearchLevelsIOSTests.swift` | Trial |
| R · G | `916fdbb7f854` | iOS: a row that scrolls sideways reaches as far as its scroller | `host/apple/tests/ExactKitTests/SideReachIOSTests.swift` | Trial |
| R · G | `9304ca7b65b9` | iOS: a route's scroller reaches under the sides UIKit gives its route | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `b51bb604fec3` | iOS: a picture mirrors itself across its route's side clearance | `host/apple/tests/ExactKitTests/SideReachIOSTests.swift` | Trial |
| R · G | `cc42c5155463` | iOS: a route's covers follow UIKit's layout of its safe area | `contract/cli/tests/it/collection_into_view.rs` | Trial |
| R · G | `1c9ea73e52ce` | iOS: the split follows UIKit's fold, and search results ride the search's move | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `a3d64dd5b1c0` | iOS: search stays in front through a fold, and the sidebar through a turn | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `eef9c99315f6` | iOS: a fold changes the sidebar look once, as UIKit asks | `host/apple/tests/ExactKitTests/SplitIOSTests.swift` | Trial |
| R · G | `0fe18df8dc5d` | iOS: a fold lays the app out once, after its size class changes | `host/apple/tests/ExactKitTests/SplitFoldIOSTests.swift` | Trial |
| R · G | `5587943a6f2d` | Test: a folded list keeps its rows as its search opens and closes | `host/apple/tests/ExactKitTests/SearchResultsEdgesIOSTests.swift` | Trial |
| R · A | `fe13c998f612` | iOS: under the owner layout a focused route's block keeps its bounds | `host/apple/tests/ExactKitTests/KeyboardSheetIOSTests.swift` | Trial |
| R · A | `ca9d775c1f0c` | WIP: test of a container height unit in a fitted sheet | `host/painted/src/presenter/stage/owner_tests.rs` | Trial |
