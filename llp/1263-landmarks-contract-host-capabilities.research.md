# LLP 1263: Landmarks and declarative host capabilities

**Type:** Research
**Status:** Complete
**Systems:** Contract, Core layout, Apple, web, Duo Lab
**Related:** LLP 1123, LLP 1172.007, LLP 1172.013, LLP 1245.000 S3, LLP 1248, LLP 1263.000, LLP 1263.001, LLP 1263.002, LLP 1263.003, LLP 1263.004
**Scope:** Which platform behaviors remain available when an app moves its screen definitions into Contract?

## Findings

Landmarks exercises capabilities in combination. A photo fills a moving header. A map extends behind a bar while the badges keep clear of that bar and the keyboard. A sidebar can retain search focus while the result list occupies the other pane. The distinction that matters for a port is who owns each fact and when it changes.

### R1. Three different pieces of evidence

| Evidence | Observation | Limit |
|---|---|---|
| Mechanically migrated Landmarks template at `51e32047c05ce77a530ec71136fa15f784523e82`, iOS compiler tree `59c8d5e8b6` | First 20 diagnostics include six unresolved reads of five names, thirteen attribute errors and one unknown function. | The list is capped. Repeated errors do not count independent capabilities. |
| Trial with a window environment length and a stationary padded map overlay | All six name errors disappear. The first 20 diagnostics now include nineteen attribute errors and the function error. | This is a diagnostic experiment. A clean build and matching frames are separate checks. |
| Standalone iOS port with five native view types | 13 checks on a 402 × 874 phone, seven on a small phone, six on folded Duo and two on open Duo. Native actions align at y = 66 points. Gallery image bottom and title top agree at 389 and 403. | Simulator observations of one implementation. The 31 general template scenarios and two open Duo scenarios have different assertions. Physical hardware, full frame parity and original-source compilation remain open. |

To repeat the compiler comparison, copy the template's app directory with its modules, migrate `app.contract` with `contract migrate`, then run `contract build app.contract --target ios --json` in that directory. Keep a fresh copy for the trial. Replace the window term with `env(safe-area-inset-top)`. Place a stationary absolute overlay over the map, pad its four edges with the corresponding local insets and position the badges relative to a child filling the inner box. Remove only the displaced declarations and reads. Compare diagnostic classes and locations. An image height containing `50cqh` needs a separate check of the container basis even if name resolution succeeds.

An uncapped rerun at `9a004608ae` raised the diagnostic limits in the CLI, lowerer, type checker and syntax parser from 20 to 10,000 in an isolated build. The migrated template produced 43 errors (36 unknown attributes, six unknown tokens and one unknown function). The trial produced 32 (31 attributes and one function). The difference comprises the five measurement declarations and their six reads. Production limits stay in place.

Of the remaining errors, 23 concern transfer, including previews. Four concern safe-area exclusion and image extension. The others each occur once, for `decoding`, `navigationInspector`, `keyboardgeometrychange`, `searchResultsPlacement` and `escapeHtml`. These are lower bounds on the work. An isolated literal `height="calc(50cqh - env(safe-area-inset-top) / 2)"` fails with `lower-attr-value`. Test the dynamic heights against the actual container before claiming photo equivalence. A viewport unit cannot stand in for a pane.

The diagnostic cap hides later lowering failures. Isolating transfer on a copy exposed five grouped lists with both `appearance="auto"` and `listStyle="inset-grouped"`. The migration in LLP 1172.013 §4 step 2 keeps the list style, ids and keyboard policies on all five. Compare the migrated and hand-written plans separately from checking transfer, app sources and host admission.

### R2. A moving reader changes the question

For a 62-point window top, a controller top of 106 and a child starting 80 points below that controller's top, a sufficiently tall child reads 26 locally. When the title collapses to 47 the child reads zero. The window still reads 62. Replacing every occurrence of `var(--map-top)` with a fresh local read would make the position of a badge an input to its own position.

The compiler treats arbitrary variable names in style rows as design tokens. The five template declarations store measurements. A design token cannot supply a mounted controller's current allocation. Core already measures overlap and stops ordinary local reads at a consuming scroll view. The measured compiler also borrows an unused local edge to identify a keyboard term. A formula mentioning all four edges leaves it no spare edge.

A 466 × 678 headless Chromium fixture with explicit local CSS variables exercises the overlay geometry. With 16-point clearance and a 74 × 46 badge, the badge starts at (292, 582) for an 84-point right strip and 34-point bottom band. Switching the strip to the left and setting a 280-point keyboard moves it to (376, 336). Hit testing selects the map at (32, 32) and the badge inside its rectangle across five states. This checks CSS box behavior with injected measurements. Native gestures and automatic browser measurements need independent evidence.

### R3. Which code still belongs to the app?

| Boundary | Platform responsibility | App responsibility | Design |
|---|---|---|---|
| Window, route, descendant | Measure safe bands, adjusted scroll insets, keyboard overlap | Choose which space to read, photo crop and badge margins | LLP 1263.000 |
| Info presentation and photos | Adapt a presentation, own Back, extend pixels | Select a landmark and tab, author actions and alternative text | LLP 1263.001 |
| Search | Focus, keyboard transitions, placement | Query, result identity, empty state | LLP 1263.002 |
| Transfer | Offer representations, target acceptance, lift and cancellation | Membership, order, duplicate policy | LLP 1263.003 |

### R4. The section and the visible edge

An open Duo search list can scroll its section while the header stays visible. The section’s committed frame and the header’s normal slot bound its travel. UIKit already has the adjusted edge and the active gesture. A lightweight header can have no view of its own, leaving its label in the section beside the rows. Mount the header when eligible so the hit target follows the drawing. LLP 1263.004 defines this case.

### R5. The last card in a nested strip

On the iOS 27.1 Duo simulator, a controller reserved 84 points on the right. Its vertical list had zero adjusted right inset. UIKit gave a full-width horizontal strip inside that list 84 points, and a strip ending at the safe edge zero. The full-width strip also received zero when its contents fit exactly. Growing the contents restored the 84 points.

After a switch from cover to automatic fit, a strip with 256 points of overflow could keep an offset of 256 even though the last card now needed 340. Restore the right edge only for a reader who was there already. When both the controller and the host report the same 84 points, writing the offset before crediting UIKit can move the reader from 340 to 424 and back. The probe in `s1_fold_host` records each write during the transfer. It also checks an interior reader and a drag. LLP 1245.000 S3 governs the policy.

### R6. Launch the folded app from its icon

An explicit URL can hide a missing default. On a fresh folded simulator the migrated app opened Home. Opening `/landmarks` explicitly showed the gallery. The app already declares that path in `start_url`. Use the declared path on a fresh window, keeping the choice with the router (LLP 1212.003, LLP 1242 D3).

Check the gallery with no launch argument, then Home with an explicit root and Collections with its own link. A window with saved navigation must follow its restoration path. Opening the gallery before restoring a different stack would give the gallery an opportunity to start work before it disappears.

### R7. A fixture has to reach the app

Thirteen original hostless scenarios reached the migrated app’s data module. The entry imported a JSON file, so compiling the entry alone stopped all thirteen before the first observation. Run the original scenario bodies with the app’s own import through the native development build (LLP 1208 D4). Five checks observe badges, the map, gallery, detail and collection layouts. Four more read committed collection edits. Two exercise search focus and a new location with the same inspector selection. Two open context menus.

Remove the earned badge from the first landmark in a copy of the data. Opening the badge list must fail the check for `badge-1001`. Restore the data and run the same check again. This distinguishes live fixture data from a constant answer. It does not measure home indicator clearance on a device.

Running the 31 original tests individually on the migrated app gives fourteen hostless passes. The menu cases each aim at one landmark, choose Favorite by name and check the appended ID in the committed collection (LLP 1172.025.000 §1.5). The search scenario checks filtering, the empty state, pushing a result, Back and clearing the field. The inspector scenario selects Activities, dismisses Info and delivers the next location to the navigation root (LLP 1172.025.000 §1.4).

The keyboard case checks that results are absent at launch and present after focus and a resting overlap of 300 points with an empty query. It then releases the measurement (LLP 1172.025.000 §1.6). Native presentation and timing need a separate host replay. Five tests require a named host. Twelve require transfer operations. The complete file stops at the first `expect drag` assertion.

### R8. A visible label can outlive a wrong edit

A detail title alone does not tell whether Favorite appended the correct landmark. Read the computed collection after the data turn. Adding and removing a favorite, accepting a picker selection and confirming deletion exercise four original assertions on nested fields. Changing one expected ID must identify the mismatching path. The same read can check the initial query and the depth of an inspector stack. UIKit still owns the side-strip gesture and search field.

### R9. A sheet has two sizes

On an iPhone 17 simulator running iOS 27.2, a medium sheet in a 402 × 874 window had a local width of 402 points. UIKit displayed it at 386 points. A 44-point button with 16-point margins measured 42.25 points high with 15.36-point margins on screen. At the large detent it measured 44 points high again. The bottom safe area stayed at 34 local points.

Compare Info with a button in a separate UIKit navigation sheet with the same grabber and detents. Both controls began at y = 430.39 in the window at medium and 78 at large. The Landmarks picker matched the reference rectangle within half a point through expansion, reduction, a cancelled drag and reopening. The recorded short drag moved the sheet edge from about 415 to 467 and back. Activities stayed selected. Dismissing Info returned to the same detail and one Back returned to the gallery. These observations cover settled frames and interaction. They do not establish the cost of every transition frame.

In a separate UIKit sheet, focusing a text field expanded the sheet before the keyboard finished opening. Its guide and the converted keyboard both covered the last 328 local points. Resigning focus restored the medium sheet. The resting guide covered the bottom safe area while the keyboard overlap was zero. The focused medium geometry in the conversion test is synthetic (LLP 1245.000 S3).

### R10. A search with and without a selected page

On the open Duo simulator (iOS 27.1, 951 × 669 points), the same search field can put its results in two different places. At `/`, the empty detail uses the projected column starting at x = 320. At `/landmarks`, UIKit gives the selected page the full window width and a 320-point left safe area. Both put the first result at x = 340.

A separate UIKit double-column split with a transparent navigation bar and a child results controller measured a zero window top inset and a 24-point top inset on the detail and its child. The child’s vertical scroll view reported an adjusted top inset of 24 and an initial vertical offset of −24. Resigning search focus left both values unchanged.

At the default text size the header occupied 40⅓ points. In Landmarks the first row began 40⅓ points below the empty detail’s list top and 64⅓ points below the selected page’s list top. Both positions returned after a 240-point drag, a native clear and a new query. The selected page also kept its adjustment after closing and reopening the device with Info visible and returning to the gallery. The two measurements distinguish the header’s own height from the clearance UIKit supplies (LLP 1263.002, LLP 1263.004).

The release velocity matters for the intermediate assertion at `/`. A simulator replay moved from (600, 315) to (600, 75) at 960 points per second and lifted immediately, matching the original 250 ms movement. The eighth row started 586⅓ points below the list top and settled 93 points above it, satisfying the 340-point upper bound. A second replay moved at 300 points per second and held for 200 ms before lifting. The same row settled 356⅓ points below the list top. Both restored the first row to 40⅓ points after clearing and retyping. Keep the bound for the original gesture. Measure displacement separately when testing a drag that stops before release.

### R11. What covers the inspector?

There are three independent surfaces above the split controller’s material. The visit’s content view can hide it even with a transparent route and list. The route and list can each hide it even with a clear content view. Test the controller independently by mounting the same visit twice around a collapse, starting with a distinct sheet background. Check that only the attached controller goes clear, and that the sheet recovers its own color and opacity. Compare transparent content with the grouped list defaults separately (LLP 1263.001 D1).

On the open dual display the system material became visible only after all three surfaces yielded. Forcing both fills clear in the contract also made the compact sheet’s white cards disappear into the white background. The resolved color alone cannot establish who supplied it. An explicit declaration can produce the same pair of colors as a grouped default. Read the compiler’s authored flag and leave both colors in the scene so the same visit can regain its grouped background without another layout.

### R12. Choosing a value and repeating a press

A native segmented control gives two equal choices in a 370-point row. Its accessible items expose their titles but omit the individual button identifiers. A tap on the selected segment can leave the value unchanged without delivering the button’s action. Keep the two button actions for a tab list that permits repeated presses. A control that chooses a value would require a different contract.

### R13. What belongs to a Mac grouped card?

Measure a grouped form twice, once on the window and once in an attached sheet. Hide the scroll background and sample the centre of the card away from text, corners and separators. On macOS 27.2.1 a transparent capture of a 410 × 385 point form at 1× gave black at 8/255 opacity in light appearance and white at 8/255 in dark appearance in both windows.

Check the overlay on a coloured ground. At the same point, a background of sRGB (51, 133, 222) gave (49, 129, 215) in light appearance and (57, 137, 223) in dark appearance. Both values held in the two windows with ordinary and increased contrast. Sample the card separately from the separator. The latter reached 20/255 opacity over the clear background.

All 16 captures showed three lines for four visible rows. The card spanned x = 20 through 389. The lines spanned x = 30 through 379 at y = 110, 175 and 240. A line occupies one point between rows in this sample. The pixels immediately above and below each line matched the card. A black or white overlay of 12/255 over the tinted card predicts every line sample within one byte per channel. Applying 20/255 over the card would count the card twice.

The fill belongs to the section. An explicit list colour belongs to the list and an unpainted pinned header borrows it. Test the header’s position and the layer’s fill through a change of appearance with an inset applied. A matching opaque colour cannot establish ownership. LLP 1258.003 D4 governs the selection.

### R14. Which inset belongs to a UIKit row?

Put a five-row inset grouped table in a navigation controller. Use the default content configuration, a star on the second and fourth rows and disclosure indicators on the last three. Capture both reading directions in light and dark appearance. Read the label and cell frames in window coordinates and sample each line at 3×.

On the Duo simulator (iOS 27.1), the 466 and 951 point windows both reported 84 points of right safe area in left-to-right layout. The cards began at x = 20 and measured 362 and 847 points across. On the phone simulator (iOS 27.2), the 402 point window had no side inset and the card began at x = 16 with width 370. These outer margins belong to the controller.

All 48 lines began at the label, 20 points inside the card for plain rows and 60 for rows with the star at the default body size. Each ended 20 points before the trailing edge even beside a disclosure indicator. The distances mirrored in right-to-left layout. Each line occupied the last point of its row. There was no fifth line. Drawing the system separator over the secondary grouped background gave the same sampled sRGB values as the table, (231, 231, 232) in light appearance and (56, 56, 59) in dark appearance.

LLP 1263.004 D5 uses the measured inner distances. A change in the controller’s safe area can move the card without changing those distances. The measurements cover this configuration only. Custom cells, other text sizes and swipe interactions need separate comparisons.

### R15. Where does the section text start?

An inset-grouped table in a navigation controller supplied a default header, a plain text row and a footer. Six simulator runs measured the leading edges of the three label frames at 3× display scale. In left-to-right layout the phone at 402 × 874 on iOS 27.2 placed the card at 16 points and all three labels at 36. The Duo at 466 × 678 and 951 × 669 on iOS 27.1 placed the card at 20 and the labels at 40. In right-to-left layout the row ended 20 points inside the opposite card edge, including on the Duo with its 84-point right safe area. The footer extended one display pixel beyond the row label and the heading extended two. On the open Duo the three right edges were 847, 847⅓ and 847⅔ points.

In the open Duo inspector the list began at 587 points, the Metadata heading at 619 and the Coordinates row at 627. A fixed 32-point label inset missed the row by eight points on the Duo and four on the phone. LLP 1263.004 D6 follows the card and its text inset independently. This comparison covers the default text size and plain rows. An image can move a row’s title farther inward.

### R16. A badge can fit while its symbol is too small

On a 402 by 874 point iPhone simulator, the map and route filled the window. Opening the five badges left the toggle 50 points above the bottom edge. The 76 point badge tiles alone could pass every frame check while a default-size hexagon hid behind each white glyph. Measure the system image with its requested font (LLP 1172.006 §1 and LLP 1252). In each 3× screenshot, count pixels within 12 levels per RGB channel of the badge color in the central 60 point square. The reference and the corrected host both gave 141 by 158 pixel bounds on all five hexagons. Omitting the font reduced their width to 49 or 50 pixels.

In the collection editor the name, description and grid each left 26 points at both sides. The Select button began 20 points inside the card. The first tile began 20 points below the button. Check both distances relative to the native button because its intrinsic height can change. These are native view observations, separate from the authored tests in R7.

### R17. A symbol-only command can lose its foreground

On an iPhone 17 Pro simulator with iOS 27.2 the collection editor gave Delete a system red foreground. Its header button had a symbol and an accessible name but no caption. The bar kept the action and lost the colour. The scene needs the button's own foreground independently of the caption. LLP 1172.007 E7 lets UIKit resolve the tint. In light and dark appearances Delete was red both before the alert and after Keep. Back stayed disabled until Done. Opening the collection by URL and pressing Back after Done returned to the home menu.

### R18. A zero inset can change the grid below a button

Select with zero padding measured 72 by 34 points. The reference measured 48⅓ by 20⅓. Both cards left 20 points above and below Select. At 17 point body size the UIKit label measured 48 by 20⅓. A button width of 47⅔ moved the final letter to a second line. With outward title rounding and the box supplying both insets, the button measured 48 by 20⅓ and the card matched the reference height of 394⅓. Its top still differed by 1⅔ points. At the largest standard text size, the 62⅓ by 27⅔ point title fit on one line in a 63 by 27⅔ point button.

For AppKit push cells the measured width of each of three captions at 13, 17 and 23 points exceeded the rounded text width by 24 points. Keep this allowance on AppKit. LLP 1258.003 D1 distinguishes an axis with two authored insets on UIKit.

### R19. The editor can be taller than its text

The missing 1⅔ points in R18 came from the Name field. A 17 point label measured 20⅓ points high. A borderless UIKit text field with the same font measured 22. With 16 points of padding on each edge the field grew from 52⅓ to 54. The Description field, grid and first tile then began at 282, 462 and 522⅓ points down the window, matching the reference on the 402 by 874 point iOS 27.2 simulator.

At the largest standard text size the field measured 61⅓ points including padding. In both runs the Description field kept its explicit 120 point outer height. Compare the single-line editor with the native control at each size and measure a label with the same sample separately (LLP 1172.006 §1).

### R20. A stable field frame can hide a keyboard difference

Typing in Name left the field and grid at the same coordinates in both hosts. After Return the reference had no keyboard and the port still had one. The single-line field has an Enter hint and no submit handler. Compare first responder ownership as well as the final frames (LLP 1263.002 D3).

### R21. Scroll travel and the accessible frame can disagree

On the 402 by 874 point iPhone simulator, the collection editor reached the same last row in both builds. The grid ended at 520 points with the keyboard up and 814 after Return. Yet the scroll view reported the entire 874 point window to accessibility even while the keyboard covered its lower portion.

Read the scroll frame, the Name field and the grid at rest, on focus, at the end, after Return and back at the top. With the visible area from LLP 1245.000 S3, the frame began at 116 points throughout. Its five heights were 724, 430, 430, 724 and 724 points, matching the reference. The two content frames kept their positions at each checkpoint. On the Duo simulator, changing just the share of an inset paid by document padding left the accessible edge aligned with the reorder target.

## Confidence and exit criteria

Confidence is high for the reported diagnostics and the measured frames. Other applications and host versions need independent checks. Track each original scenario as unchanged, migrated with a stated equivalence test, or pending. A native screen can serve as an oracle while a declaration is being implemented. Remove that screen only after the same inputs drive the same observable results through Contract. Keep compiler acceptance, emitted host behavior and device evidence separate.
