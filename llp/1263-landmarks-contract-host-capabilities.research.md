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

Running the 31 original tests individually on the migrated app gives eighteen hostless passes. The menu cases each aim at one landmark, choose Favorite by name and check the appended ID in the committed collection (LLP 1172.025.000 §1.5). The search scenario checks filtering, the empty state, pushing a result, Back and clearing the field. The inspector scenario selects Activities, dismisses Info and delivers the next location to the navigation root (LLP 1172.025.000 §1.4).

The keyboard case checks that results are absent at launch and present after focus and a resting overlap of 300 points with an empty query. It then releases the measurement (LLP 1172.025.000 §1.6). Native presentation and timing need a separate host replay. The complete file parses, including the eight transfer scenarios. A single hostless run passes eighteen cases and reports the required hosts for the other thirteen. R79 and R80 cover all eight cases that name iOS. R81 covers all seven that name macOS. Six also name iOS. Four web-only scenarios still lack a passing replay. A pass on one host leaves the other named hosts to check separately.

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

A UIKit segmented control with two titles divides 370 points equally by default. On the iOS 27.1 Duo simulator, assigning widths of 148 and 222 points and giving each segment a `UIAction` with its own accessibility identifier preserved both widths, both identifiers and the 44-point hit targets. Tapping the selected segment delivered no action, value change or primary action. Momentary tracking cleared selection. Keep the two button actions for a tab list that permits repeated presses. Use the published selection as the authority (LLP 1263.001 D1).

The Info picker only assigns a value. In an iOS trial the app supplied a native segmented control, sent the key through `events.change` and read the selection back from a prop. On the same simulator the 248-point row split into 99 and 149 points. Folding with Activities selected transferred the panel to a sheet with a 342-point row split into 136 and 206 points. Both targets stayed 44 points high. Switching back to Map and reopening preserved the selected identifier and the visible panel. This measures the app-owned control. The shared tab list still needs each press and its individual test target.

AppKit exposes a single-choice row through a segmented cell. On macOS, overriding the control’s child lookup prevented identifier assignments to the native segments, even when the override simply forwarded to AppKit. Filtering hidden children at the cell preserved the per-button identifiers and keyboard focus (LLP 1252 D3).

For Info, declare the row as `role="radiogroup"` and each button as `role="radio"`. Bind `aria-checked` to the same value that chooses the panel. The Map and Activities actions only assign that value. Keep their identifiers, 2 to 3 width ratio and 44 point minimum height. This selects the host’s segmented control on both Apple platforms without an app-specific view.

On the iOS 27.2 Duo simulator the two targets still covered 248 points in the column and 342 in the sheet. The edge taps and end restoration in R82 passed. Choose Activities before folding, tap it again in the sheet and check that Activities stays visible. On macOS, narrow the window from 1100 to 390 points with Activities selected, choose Map in the sheet and widen it again. The column showed the map and its Location row. These observations cover a choice with one selected value. A tab whose second press performs an action still needs that press.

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

### R22. The accent can stop at a navigation boundary

The grouped list supplied a tint while the symbol renderer read the label colour. Giving the symbol its platform colour exposed a second loss. Resolving the default accent to a literal produced blue even inside a purple view. Keeping the accent live repaired an ordinary list. In a split route both the image and its parent still reported blue. The route content view sits outside the ancestor that supplied the accent. LLP 1263.004 D7 carries that accent across the controller boundary.

On the Duo simulator with iOS 27.1, the most frequent saturated icon colour in Landmarks was RGB (97, 85, 245) in the reference and the repaired build, folded, expanded and folded again. The intermediate literal colour was (0, 136, 255). The glyphs still cover less area in the repaired build. The expanded primary column also retains a grouped card, separators and disclosures. Compare those independently of colour.

### R23. A correctly measured row can shrink the leading symbol

On the Duo simulator with iOS 27.1 a standard UIKit cell and a sidebar cell both supplied a large body symbol configuration. The compact title started at 80 points and the sidebar title at 74. The images had different intrinsic widths but shared a center within each layout. Fitting each image to the reserved layout slot shrank all three symbols.

With LLP 1263.004 D8, the visible building, map and book in the compact list measured 23⅓ by 22⅔, 22 by 21 and 18 by 23 points. The reference measured 24 by 22⅔, 22 by 21 and 18 by 23. The open sidebar retained those dimensions but centered the symbols two points left of the reference. The app’s explicit 12-point gap adds four points to the grouped default. Treat alignment and the expanded presentation as separate checks.

### R24. A sidebar can precede the first detail

On the Duo simulator with iOS 27.1 the home route expanded from 466 to 951 points with a 320-point primary column. Its navigation controller remained a direct child of the screen. Selecting a detail at the same width installed the split controller and made the sidebar button appear. The reference offered that button before selection.

With LLP 1263.001 D1 the expanded root and selected detail use the same native split arrangement. The primary page reported 82 points of top and bottom clearance. The secondary stack reported 320 points on the left and 84 on the right. Folding returned the primary page to the screen with 24 points above and 34 below. Check controller identity across selection and clearing, a one-point gap and disappearance of the second frame. A secondary stack with zero pages exposed Hide Sidebar but lost Show Sidebar after the first tap. A blank native page gave UIKit the missing navigation item. In both the reference and the revised host the two controls measured 40 by 40 points at (256, 28) and (24, 28). After reopening and selecting the first destination, the Asia strip began at (320, 377⅔) in both. The section name had the same frame but appeared as static text in the reference and a generic element in the revised host. Check accessibility and sidebar row style separately.

### R25. A heading can have the right frame and lose its text role

The Asia section label in R24 had the header trait. A query for static text returned zero matches in the port and one in the reference. On iOS 26.5 the same difference affected both the mounted and synthesized text fixtures. A bare label did not supply the missing trait to a direct traits read. Use the two explicit traits in LLP 1263.004 D9. Keep the heading role on grouped content and verify the replacement control on reuse.

### R26. A picture link can lose its corners on first display

The first card in the Asia strip measured 196 by 140 points. Its control had a mask of zero width and height. Styling runs before mounting assigns the new bounds. This also leaves a resized link with its old mask. Use the frame from the publication that supplies the paint, as for a plain box in LLP 1263.003. Check that the mask excludes the corner and keeps the far edge on first display and after widening the link. Scrollers still need the live bounds origin.

### R27. Equal travel can hide a clipped card

On the open Duo simulator the vertical list occupied 951 points. It reserved 320 on the left and 84 on the right. The Asia strip’s 658 points of content travelled 111 points inside a 547 point reading area in both builds. The port stopped drawing at x = 867. The reference showed the next photograph to the screen edge.

A wider native viewport alone lost the start of the strip. UIKit supplied both insets for a wide scrollable child placed directly in the list. A plain group filling only the safe width yielded zero on both sides. The list’s own measured padding credit distinguishes that group from a fixed gutter. Reuse the scroll adjustment in LLP 1245.000 S3 for any remainder. The first card still starts at x = 348 and the last ends at x = 853 after a swipe. The accessible width stays 547. No card needs a new layout.

### R28. A button can lose its foreground without losing its tint

On a folded Duo simulator the prominent glass button over the photograph had black text on all five launches. It turned white after opening the device. A UIKit button in the same parent had white text, the same indigo tint and no explicit foreground. Clearing the configured label’s attributed text in a plain title update reproduced the loss. Leave the label to the configuration under LLP 1258.003 D1. All five launches then showed white text, as did four launches of the reference. The test on iOS 26.5 also checks that recycling releases the configuration.

### R29. A compact card can cover the native sidebar

The Duo simulator on iOS 27.1 placed the first row at (20, 82) in a 320-point primary column. The reference and the port agreed on the 280 by 52 point hit area. The port retained a grouped card, separators and three disclosure symbols over the column material. Clearing only the generated fills and the content backing exposed UIKit’s material without changing the scroll’s 82-point top and bottom insets.

With LLP 1263.001 D1, a fresh expanded root had no selection. The selected trait followed Landmarks, a nested landmark, Collections, Map and Landmarks again. All three link frames stayed fixed. Hiding and showing the sidebar preserved the search field and the detail strip’s position in both builds. Folding the home page brought back the card, separators and arrows. The probe checks duplicate links, a full-width visit key and a change of background ownership while attached. The check covers a grouped list in the shared native split. It leaves other split presentations and desktop sidebars open.

### R30. A gradient with the right stops can still draw nothing

On the Duo simulator with iOS 27.1 the first three photo overlays measured 196 by 140 points. Their gradient layers measured zero by zero. The UIKit style pass saw the view’s previous bounds. The route and sheet probe on iOS 26.5 reproduced the failure on first display and resize. Sharing the clip’s published size fixed both. Giving the probe a stale initial frame still fails the first check.

Compare the central 496 pixels of each of the first two Asia cards in the expanded view. Across the lower 210 rows the mean absolute channel difference from the reference fell from 28.76 to 2.56 on a scale of 0 to 255. Across the upper 210 rows it stayed at 1.33. The measurement includes the captions and does not establish exact text or image sampling parity. See LLP 1263.001 D2.

### R31. An inline photo and a promised file serve different receivers

Four unchanged scenarios read the migrated app’s drag offers. A card and a tile each provide a name and literal HTML containing a photo. Neither offers a standalone JPEG. A collection with landmarks offers JPEG files and an empty collection offers nothing. The card also supplies its ID under the app’s own type. All four passed in the authored runner and count toward the eighteen in R7.

Read the mounted source through LLP 1263.003 D1. This checks the formats before a lift. A receiver still needs a host test to prove the promised data arrives or a drop changes the collection.

### R32. The insertion can trail the clip by one turn

With a stationary drag over a horizontal AppKit strip, scroll to B, return to A and release before the run loop delivers the last scroll action. The worker window inserted at B and then displayed A. The direct window inserted at B and kept displaying B. The same window hit and the same 32-point safe edge accompanied both failures.

The scroll view already knows the new position. Send its queued report before resolving the drop (LLP 1263.003 D2). Keep the viewport offset in native coordinates. The app’s existing scroll action chooses the gap. This requires no second measurement of the cards or new display callback.

### R33. A scroll action can change the final UIKit hit

A simulator probe supplied the local drag session and a queued action on a real scroll view. Moving the content by 120 points carried a receiver out from under the pointer. Taking the hit before the action delivered to that old receiver. Sending reports first left it untouched. Returning the content to its origin at release delivered once. A repeated release and an item replacement delivered nothing more.

Keep the scroll view and window as the geometry owners (LLP 1263.003 D2). This probe isolates event ordering. It supplies the action directly and does not measure physical drag timing.

### R34. The keyboard moves more often than its policy changes

An owner report can include the keyboard even when its depth is zero. Every affected scroll view can also ask whether the keyboard changes its usable height. Looking up `interactive-widget` on each query made the default case walk the entire binding table. A 64-read check observed 64 scans. Keep the policy with the plan and each overlap with its own content view (LLP 1263.002 D2).

In a focused test with the engine crate optimized, nine batches of 100,000 lookups on 1, 128 and 512 authored rows took median times of 4.5, 188 and 760 ns per default lookup. Reading once brought each median below 1 ns, with one scan across all nine batches. An explicit `resizes-visual` also needed one scan. These figures measure policy lookup alone. Frame time includes host and layout work.

### R35. Highlighting a match must preserve the result’s name

The same result on the open dual display exposed “Alps E urope” for a search for “e” and “A lps Europe” for “a”. Each match starts a new font run. The title and continent are separate paragraphs. The scene supplies “Alps Europe” for either match to both Apple presenters (LLP 1172.023.000 R8).

The scene tests move a boundary between two letters, change the enclosing paragraph into a box, and replace a nested picture’s text with its authored label. They check hidden decoration, punctuation, a label on the whole result and the difference between live and inspected inert content.

### R36. A search can outlive its toolbar field

A sidebar search retained “e” across a fold but lost the keyboard. At the handoff the field had focus. On the next turn the same controller held another field with the same text. The old field could no longer receive input. Keeping the split mounted did not prevent UIKit from ending the edit.

Resolve the editor through the search controller after the sidebar moves (LLP 1263.002 D1). On the simulator, typing “e”, “u” and “r” across the open, folded and reopened displays produced “eur” without refocusing. The visible list measured 547 by 381, 382 by 284 and 547 by 381 points. The first row started 40⅓ points below its top each time. After a scroll dismissed the keyboard it stayed dismissed across both moves. That second run also exposed a separate change in reading position.

### R37. A second offset write can move a resting list on every fold

After typing “e” and scrolling 230 points to dismiss the keyboard, the first result moved by 116 points over three round trips. Keeping the search route fixed was insufficient. In a trace the top inset grew from 24 to 82 points. UIKit changed the offset from 206 to 148, keeping their sum at 230. A later change at another edge restored 206. When the bar shrank, UIKit added 58 again.

Keep the search route for policy and sample the result controller for geometry (LLP 1263.002 D1). Account for UIKit’s leading adjustment once when the extent changes (LLP 1245.000 S3). The simulator probe changes both leading insets while applying bottom clearance. It rejects even a temporary extra offset write. Two runs of three round trips on the foldable simulator kept the reference row 189⅔ points above the visible list origin at all twelve stops, with the keyboard dismissed.

### R38. Search is a destination in the detail column

Covering an empty detail with results left a newly opened landmark at the root of its stack. The first button in the side strip then opened Share. Place the results controller at the root instead (LLP 1263.002 D1). A landmark opened from that list has a native Back destination, even when the router has no earlier detail visit. The router retains any selection under search.

On the open foldable simulator the large title measured 196 by 34 points before the push and after Back. The list started at 82 points, fell to 24 as the title collapsed and returned to 82 for a new query. A 240-point drag moved a row 230 points on screen and 172 relative to the visible list. The first 58 points of the difference belong to the title. On a search over a selected page, closing the field restored the selection and retained the query. The probe also checks that dismissal leaves the result controller detached.

### R39. Follow a visible row through a controller change

When a list leaves its window, UIKit can withdraw 24 points of safe area or 82 points including a title. A pending owner report can supply the entire amount before the receiving controller reports. Undoing UIKit’s offset change at that instant moves the reader by the same amount. Keep the native movement through the interim contribution (LLP 1245.000 S3).

After the drag in R38, track the top of result 1011 relative to the visible list through three close and open cycles. Its top stayed at 414⅓ points at all seven readings. The native title returned on expansion, moving the list and row together. The first result stayed 131⅔ points above the list. The comparison uses settled frames. It does not measure animation smoothness.

### R40. Moving an AppKit page between windows

Moving a page from a full-size document window into a titled window changed the clip origin from (176, 320) to (204, 362). The document and its padding stayed the same. The difference matched the change in the two leading safe edges. The window callback installed the new insets without the position correction used during layout.

Use the existing correction for a primary scroll whose padding reads a safe edge (LLP 1252 D3). In the AppKit navigation inset test, the original point and a point near the trailing edges survive the round trip. Both limits follow the native range. The clip and scroller together clear each edge once, with partial credit and with zero credit. Removing the reads returns the adjustment to AppKit.

### R41. A drop belongs to the receiving window

A document behind a sheet accepted a local drag aimed at a point in the document. The hit test found a receiver at the same coordinates in the sheet. The drop code then converted the point using the document’s height. A text drop also asked the document to install the sheet’s field editor.

Use the pointer input window for both checks (LLP 1252 D3). Register its accepted types on the sheet pane. In the spring window test, a card held across navigation reaches a sheet with 17 points of left clearance and 29 points at the top. A hit 35 points across and 18 down inside the receiver reports (52, 47) in the sheet before and during the drop. An exit from the document leaves this preview alone. AppKit inserts a text drop after the existing draft in the sheet’s editor. The test supplies drag callbacks to real windows. It does not exercise system drag recognition.

### R42. A UIKit sheet moves independently of the card inside it

The simulator reported (201, 408) for a point at (52, 121) in a nested sheet. The receiver offsets were correct. Converting the window point through the presenting session included the sheet’s position in the window. Card frames begin in the sheet’s own viewport. Use that viewport for the client point and keep the shared viewport for columns mounted inside the session (LLP 1263.003 D1).

On the foldable simulator, place a receiver at the safe corner of a navigation page in a medium sheet. Sample a preview, increase the top inset and expand to large before release. Repeat in a second sheet above it. With a fixed receiver offset of (35, 18), the first sheet reported (52, 121) and (43, 161). The second reported (52, 121) and (43, 153). The same values matched UIKit with the device open and closed. Previously all eight client points differed. The probe supplied local drag callbacks and used UIKit for presentation, layout and hit testing.

### R43. Compare the drag with the current card frame

A press read the new card position after a resize, but the in-process drag handler read a zero origin. Subtracting the frame from the client point gave (52, 47) at preview and (43, 79) at release. With the same geometry refresh as native actions, the handler recovered (35, 18) both times. The receiver moved from (17, 29) to (8, 61) between the two samples (LLP 1263.003 D1).

### R44. Drag inside a presented page

In a release build on the foldable simulator, open a sheet and use XCTest to lift a link and drop it 35% across a card, halfway down. The card began at the navigation bar’s bottom edge. Compare the client point minus the card origin with the receiver offset. Both builds delivered the item once and ended the drag. Counting items alone missed the error.

| Posture | Card width | Previous error (x, y) | Corrected error (x, y) |
| --- | ---: | ---: | ---: |
| Open | 653 | (149, 276) | (0, 0) |
| Closed | 450 | (8, 280) | (0, 0) |

All measurements are in points. Each result held at hover and release with the same compiled app plan. The corrected offsets were (228⅔, 70) and (157⅔, 70). This checks recognition and delivery in a stationary sheet. R42 checks changes in presentation between callbacks.

### R45. The insertion follows the visible gap

On the open foldable simulator the first two Favorites cards began at 348 and 558 points in both builds. Lifting the first card and moving past the second card’s midpoint opened the second slot. Releasing exchanged the cards. Moving out of the strip before release closed the gap and left the original order intact.

For an item outside Favorites, add a source link for landmark 1018 to the sidebar in a test copy. Keep the row and handlers unchanged. Entering from the left opens a gap at the start. The first card moves to 558 and its midpoint moves to 656. Releasing at 593 placed the new card first. Crossing that midpoint and releasing at 685 put it between 1001 and 1021. In each case the gap predicted the resulting order. This tests a continuous native drag. The authored scenario enters directly at the destination.

### R46. An invisible collection highlight still casts a shadow

Each collection paints a highlight behind its preview while a drag is over it. The outer shadow sits beside the highlight to escape clipping. Its opacity stayed at one after the highlight disappeared. The two shadows overlapped in the space between adjacent previews.

Compare the strip from x = 594 to 606 and y = 355 to 551 points on the open foldable simulator at three pixels per point. With identical app plans, the mean red channel at rest rose from 209.88 to 255 out of 255, matching the reference. During a drop the empty collection showed its highlight and shadow, accepted one item and returned to a white margin. The same Core Animation fade now drives the face and its outer shadows (LLP 1258.003 D2).

### R47. A strip can scroll inside a wider native view

On the open foldable simulator, Favorites had a 547-point clip and 868 points of content. The native view was 951 points wide with 320 and 84 points of side clearance. Comparing the content width with 951 reported a vertical axis with zero travel. Opening an insertion gap widened the content to 1078 and changed the reporting axis. Both states scroll horizontally. Their ranges are 321 and 531 points. Use the same clip width for reporting and painting (LLP 1245.000 S3).

Scroll Favorites by 91 points and fold the device. Removing the sidebar inset before narrowing the window leaves a temporary clip of 867 points. UIKit can then limit the offset to one point. With the idle offset preserved across that change, the second card began 147 points inside the clip on both displays.

Drag a card across the bottom edge of the strip. The one-point insertion marker extended below the row, increasing the measured height from 140 to 140.65625 points. The native view narrowed from 951 to 547 points. In one diagnostic run the offset moved from 91 to 111 while the pointer was still down.

Use the row height as the upper bound on the reported document height when vertical overflow is hidden or clipped (LLP 1172.023.000 §9). With the same app plan and a test drag source in the sidebar, the view stayed 951 points wide and the offset held through 14 cancellations. Four started at zero, six at 91 and four at 321. In the release app, compare the visible strip before dragging the first card and after cancellation at offset 91. Each color channel differed by at most one level out of 255.

### R48. Landmarks in an AppKit window

At 390 by 844 points the compact route opened on Landmarks. The featured photo began at y = 52, the top of the window’s content layout area. At 900 by 700, enter “fuji” in the toolbar search field on Home. The result and Map row both received hits at their centers. Opening Map kept the editor and query. The map filled the 580-point detail pane and the badges ended 16 points above the bottom. The offscreen capture establishes map bounds only.

Scroll the gallery by 435 points, resize to 390 by 550 and return to 900 by 700. Repeat with search results scrolled by 323 points. Each content capture matched its own starting image byte for byte.

Scroll Favorites by 91 points at 900 by 700. Resize the window and return. Compare with a separate `NSScrollView` using the same document and viewport sizes. Growing the viewport first reset the offset to zero at 1250 by 960. Growing the document first preserved 91 points on five of six round trips. At 1250 by 805, only 55.5625 points of travel remained. Both views returned at 56 after display (LLP 1252 D3).

For the drop cases, supply window points and local items through AppKit’s destination callbacks. In the compact window, the center of Favorites placed 1018 between 1001 and 1021. Moving onto a collection closed the gap. Dropping 1012 at that same center moved it to the second slot. Collection 1003 gained a photo offer after receiving 1016 and refused the duplicate and an unrelated type. Dropping 1016 on the collection page also produced its tile.

At 900 by 700, keep the pointer at x = 610 over the open gap. Scroll the strip by 105 points and release. The new card takes the second slot. At 285 points it takes the third. In each case releasing in the same turn as the scroll and waiting for a displayed update gave identical images. Returning to zero just before release restored the second slot. At 900 by 420, scrolling the outer page by 160 points put the strip’s center under the toolbar at y = 4. The drop was refused and the gap closed. These observations exercise the mounted app with a test double for `NSDraggingInfo` (LLP 1263.003 D2). Physical gestures require a separate check.

### R49. The map and its controls follow different edges

On the foldable simulator, launch Map expanded, close the device and reopen it. Compare settled captures with the reference at three pixels per point. Below y = 490 pixels on the cover and below y = 270 pixels to the right of the 320-point sidebar on reopening, the mean absolute difference in each color channel was under 0.004 on a scale of 0 to 255. The sidebar differed by up to 4.04 on the same measure. These captures check framing after the transition. They cannot detect a jump during it.

Measure the active window. The default screenshot API returned the cover size rotated while the app occupied the expanded display. In the 951 by 669 window the badge button ended 50 points above the bottom, and in the 466 by 678 window it ended 48 points above it. Its right edge stayed 113 points from the window edge. Showing and hiding the badges changed the accessible label and preserved the button frame. With the badges visible, drag 108 points to the right across the exposed map. Two markers moved 98 points while the button and first badge stayed fixed (LLP 1263.000 D1).

In a 900 by 700 AppKit window, hiding and restoring the toolbar changed the map’s top safe inset from 52 to 32 points and back. The map retained its 580 by 700 frame. Its center and span changed and returned to their original values. The badge group stayed 16 points from the bottom and right. MapKit resolved 21 places. In the separate Info sheet, resizing from 900 by 700 to 390 by 620 and back changed the map width from 820 to 310 points and back. The sheet’s top inset stayed zero and the map stayed centered on the selected place. The measurements cover native geometry and annotations. Tile rendering on macOS remains unverified.

### R50. Back and Clear on the expanded display

Replay the two open-device scenarios with XCUITest in a 951 by 669 window on the iOS 27.1 simulator. The Contract runner stops at the coordinate tap syntax. Check the visible results in the release app. For the state checks, observe the exported navigation stack and the bound field value in diagnostic builds with identical app plans and bytecode.

Open Landmarks, tap card 1016 and open Info. The selected stack grew from two visits to three and then four. Tap the side strip at (903, 148) once. Info disappeared and the featured image returned. The next exported stack contained just the original Home and Landmarks visits.

On Home, type “e” in Search. Drag up 240 points from (600, 315). Result 1011 ended 105⅓ points above the list top, satisfying the upper bound of 340 points below it. Tap Clear at (227, 621). The list disappeared and the bound value became empty. Type “a”. Result 1015 began 40⅓ points below the list top for both queries, within the specified half point of 40.

### R51. A fractional change after resizing the gallery

Scroll to the end of the gallery at 900 by 420 points. Resize to 1250 by 960 and back. Growing the clip against the old document lost the last two continents. Applying growth first and contraction last (LLP 1252 D3) kept North America and South America visible.

On a display with one pixel per point, the gallery clip began at y = 1108.21875 and returned at 1108. A separate flipped AppKit document with the same 52-point top inset and sizes gave the same three origins. The document grew from 580 by 1528.21875 to 930 by 2162.21875. The clip grew from 580 by 420 to 930 by 960. The reported distance from rest includes the top inset.

In Favorites, begin at 900 by 700, scroll 91 points and repeat the resize. The horizontal offset stayed at 91. The four card images returned to their original 196 by 140 frames. Their layers retained 270 by 193 bitmaps after enlargement, up from 197 by 141. Compare positions separately from exact pixel equality. The instrumented builds produced the same final captures as the release app.

### R52. A compact phone above the default split threshold

On a 375 by 667 point phone simulator, open the mountain detail from the gallery and rotate. Width alone admitted a 320 point sidebar, leaving 347 points for the detail and removing Back. With the session’s compact horizontal trait, the detail took all 667 points. Its title began at x 26 and measured 589 points wide, matching the reference. Rotating back restored a 297 point title at x 26. Back returned to the gallery after a selection and to the root after a direct launch.

The last location row remained reachable in the sheet in both orientations. On the dual-screen simulator the open inspector’s 280 point scroll view transferred to a 374 point sheet scroll view when folded and returned to 280 on reopening. These checks cover navigation and geometry. R82 measures the picker’s touch targets and the row on a second fold.

### R53. The name and footprint of Back

In a 667 by 375 point phone simulator, Back named Landmarks after a gallery selection and Sections after direct launch. A title alone expanded the control to 138 points. Minimal display on the originating navigation item kept the 44 point square at (38, 24) for both paths. Each tap returned to the named page. The two apps matched on the dual-screen simulator as well. The vertical strip exposed a 38 point square system control with an empty automation label. Folding and reopening kept one such control. Tapping it restored the gallery. These observations establish geometry and destinations. Speech output and long-press menu contents remain unverified.

### R54. Toolbar groups on two axes

The detail header groups Favorite and Collections together, with Share and Info outside the group. Flattening all four actions placed Share 5.5 points too far right on a compact phone and Info 16 points too high on a vertical bar. Keeping the group boundaries with native fixed spaces reproduced the reference geometry on both axes without specifying widths.

On the 375 point phone simulator, the four buttons began at 149, 205, 261.5 and 319 points. Toggling Favorite preserved the frames. Rotation moved each origin 270 points to the right. On the open dual-screen simulator the vertical origins were 189, 249, 301 and 361 points. The gap inside the group was 14 points and each outer gap was 22. Folding moved each origin down 50 points and reopening restored all four. These measurements describe the tested layouts. UIKit owns the distances.

### R55. The status bar over a scrolling photo

On a 375 point phone the document initially sat below the native scroll edge and indicators. Ordering every view again during navigation raised it above both. Restoring just the document's position changed the navigation controller's preferred status bar style from dark content to light content. Rebinding the scroll view and requesting another status bar update independently left it dark.

With ordering limited to the outlet's siblings, UIKit chose light content above the photo, dark over the article and light again after returning to the top and presenting Info. The heading returned to y = 337.5. A repeated navigation layout test keeps an overlay above the outlet while preserving the sibling order inside the scroll view.

On the open 951 point dual display the reference showed light icons on the detail photo. A standalone two-column UIKit split with the same photo and a 320 point sidebar reported the default style and showed dark icons both on direct display and after a push. The port matched that split. Leave the choice to UIKit when the page declares no style. These cases do not test an explicit status bar style.

### R56. A system weight on two Apple hosts

The detail heading requests weight 700. At 28 points the emphasized system role gave “Mount Fuji” a width of 132.996 points on the phone, matching UIKit semibold. UIKit bold measured 136.650 points. On the Mac the same role picked bold. A role alone cannot express a numeric weight on both hosts.

Applying a weight trait to the system font matched the native advances for all nine named weights at 17, 28 and 44 points on each host, upright and italic. Between named weights the text engine uses the continuous Core Text trait. AppKit's system font convenience method can round to a named weight. The fallback check mixes the title with an emoji at weight 650 and keeps the title's face through resizing and a cache reset.

### R57. WebKit can change an edge without a resize

In a visible `WKWebView` with `viewport-fit=cover`, open a sheet and vary the bottom of the enclosing controller's `additionalSafeAreaInsets` from zero to 21, then 47 points. Hold the bounds fixed. The Duo simulator reported 34, 55 and 81 points in both UIKit and CSS. The SE simulator reported 0, 21 and 47. Neither delivered a window resize. A reader listening only for resize kept its first answer until a two-point width change. Observing the CSS band followed every change, including restoration (LLP 1263.000 D2).

On the open Duo simulator, a 480-point web view at the left edge reported no right inset. At the right edge the same width reported 84 points. The bottom sheet kept that right inset and the 34-point bottom inset. A centered card at 951 points reported zero local insets while the document retained both bands. On SE the large sheet began at y = 32, clearing the 20-point status area and a 12-point gap. Its local top inset was zero.

### R58. A resource can be the only safe area reader

In a fixed-size AppKit window, a text label read all four edges through `exactViewport()`. The content view reported 11, 31, 23 and 17 points in top, right, bottom, left order while the label kept four zeroes. The plan had no fit or style dependency. Selecting the view observer and delivering its ordinary inset report through the resource turn lets the label follow the view (LLP 1245.000 S1). A second test sends 34⅓ points before open. Rebuilding that value from layout units gives 34.328125 points and changes a comparison against 34.332.

In a release UIKit app, change the session fit from cover to contain and back. The open Duo simulator reported 84 points on the right and 34 at the bottom. The SE simulator reported 20 points at the top. Both cleared every edge on contain and restored the first readings on cover. The app linked the plain inset entry point without fold or keyboard tracking.

### R59. A document edge can move without a change in total clearance

Open a sheet in a visible `WKWebView` and read all four `exactViewport()` edges inside the sheet. The document field selection originally refused the top, right and left edges. With those fields admitted, move 14 points of additional clearance from right to left and then 12 from bottom to top. In a 951 × 669 Duo simulator view the document reported 11, 115, 57, 17 points in top, right, bottom, left order, then 11, 101, 57, 31 and finally 23, 101, 45, 31. The centered sheet kept zero local edges. In a 375 × 667 SE simulator view, the bottom sheet cleared the top band and kept the other three document edges.

On Duo, UIKit reported 2⅔ points at the top of the web view. CSS supplied 2.6666667461395264 pixels. Reading the laid out box returned 2.65625. Using the box to observe changes and reading the CSS input directly preserved the CSS value (LLP 1263.000 D2).

### R60. A local AppKit reader under an obstruction

In a 130-point reader with a 40-point bottom safe area, WebKit reported no obscured content and a fixed footer ended at 130. Passing the reader’s inset to WebKit moved the footer to 90 without changing the frame. Placing the frame ten points above a window edge with 50 points of clearance gave the same result. After a width change, reducing the overlap from 40 to 20 gave a 20-point difference between `100lvh` and `100svh`.

At an outer width of 800, side insets of 40 and 60 reduced the page width to 700. The same document’s media query changed its height from 312 to 145 points and back on withdrawal, in both direct and worker sessions. During a separate refused delivery, a side inset change made a queued height of 75 obsolete. Retrying it before the new 40-point measurement gave two heights for the same outer width. Cancel the stale delivery when the available width changes (LLP 1253.002 D6).

### R61. Fixed content and full bleed on iOS

With the WebView embed adapter mounted in a controller, adding 40 points of bottom clearance changed the scroll view’s adjusted inset. A fixed box still ended at 669 on the Duo simulator and 647 on the SE simulator. Supplying the local obstruction to WebKit gave heights of 635, 595 and 615 on Duo and 647, 607 and 627 on SE for additional insets of 0, 40 and 20. At the last step the large and small viewport heights still differed by 40.

Applying that obstruction to a `viewport-fit=cover` page also shrank its box and erased the CSS safe-area values. Following WebKit’s scroll adjustment restored the whole 951 by 669 viewport on Duo. CSS reported 84 on the right and 74 at the bottom with the extra 40. The scroll delegate matters when navigating at fixed size. Layout alone left the old page’s clearance until the next resize. In-place edits of the viewport declaration did not always change WebKit’s adjustment immediately, even in a plain web view. Follow the native change when it arrives (LLP 1263.000 D2).

### R62. The document can reflow at a fixed frame size

Adding 60 points of left clearance narrowed the Duo reader from 867 to 807 points and the SE reader from 375 to 315. A media query changed the document height from 910 to 1234 CSS pixels on Duo and from 810 to 1155 on SE. The synchronous snapshot kept the first height. At 1.5× zoom the Duo scroll view reported 1851 points for the 1234 pixel document. Copying its height would have changed the unit.

Across automatic, full-bleed, desktop-width, zoomed and short documents, the snapshot agreed with the rendered scroll height at 44 of 70 settled positions before following WebKit’s content size and all 70 afterward. The first desktop-width reading on SE could still arrive at 1743 before settling to 1691. Reading on the first visible frame gave 1691 directly in the repeat run. The `webview-embed` simulator probe checks both directions of reflow, document replacement and teardown (LLP 1263.000 D2).

### R63. Separate the visible scroll region from travel

In the expanded Duo detail, the title and description started at 331.7 and 367.7 points in both builds. The first dark rows of the two labels moved by one physical pixel in opposite directions. Moving the page cannot align both. A standalone UIKit split with a 320-point sidebar exposed the full 951 by 669 scroll view to accessibility. The mounted controller gave the detail 24 points of top clearance. The accessible frame in LLP 1245.000 S3 excludes that band as well as the sidebar, toolbar and home indicator.

A separate 360 by 400 list with a controller and keyboard had a visible rectangle of (24, 64, 320, 196). Content margins of −14 at the top, −9 on the right, −21 at the bottom and −5 on the left enlarged the drop target to (19, 50, 334, 231). Compensate at the covered edges while keeping the native scroll range. The simulator checks the same target with and without the document paying the full clearance through padding (LLP 1263.000 D5.1).

### R64. A heading can move under the Mac toolbar at an unchanged offset

At 50 points of top clearance and 14 points of matching padding, applying a −3-point margin preserved the logical scroll position. The clip inset shrank from 36 to 33. The header used the padding alone to find the remaining clearance and pinned at 47. In a grouped list with a −12-point margin, the first header began at document coordinate 90 when the safe edge was 102.

Keep the full clearance for visible placement while letting AppKit clamp the clip inset at zero. A nested reveal checks the row’s leading and trailing corners in the outer clip against the pane’s converted safe rectangle. The inner list gets no second copy of the band (LLP 1263.000 D5.1).

### R65. A short document can scroll on both axes

A 220 by 40 document in a 240 by 40 view has no layout overflow. Add 16 points on the left and 84 on the right. On the iOS 26.5 simulator the document reached a native horizontal offset of 64, or 80 from rest. The app saw no horizontal change. Its enclosing vertical page still reported the expected 800 points at the end.

Add 10 points at the top and bottom on AppKit. The clip had 80 points of horizontal travel and 20 of vertical travel. Inferring the axis from the document size sent the horizontal listener a maximum of 20. Switching the same port from row to column and back should report maxima of 80, 20 and 80. The native clip retains both ranges throughout.

The iOS 26.5 simulator now reports 80 points of horizontal travel in both release and development builds. The release fixture listens only for `scroll`, so it also checks that reporting works without the animation tracking used by `scrollend`. The AppKit fixture reports 80, 20 and 80 through the same mounted view.

The listener's axis is a property of its computed style and list ownership. The reachable range comes from the mounted scroll view. Publish the former even on a short document and sample the latter at delivery (LLP 1172.002 E7).

### R66. A compact strip can regain travel with both side insets at zero

In the Duo simulator, withdraw the side clearance from a strip with 40 points of travel. Widen the viewport until UIKit limits the reading position to one point. Narrow the viewport while keeping both side insets at zero. Waiting for a side inset to return left the reader at one point even when the original 21 points were reachable.

Use the adjusted native range on each resize. Keep the original distance or trailing attachment separate from the last reachable position. Check that position against UIKit before restoring again so a new scroll wins (LLP 1245.000 S3).

### R67. The pane can gain clearance without a new padding value

An 868 by 278 document starts in a 580 by 140 pane. Expand the pane to 830 by 240 under controls that occupy the last 84 points on the right and bottom. AppKit can limit both offsets to 38 before the clip receives those insets. The final limit on each axis is 122.

With the navigation refresh first, a reader at (91, 91) jumped to (122, 122). With native layout first, the reader stayed at (91, 91). The earlier refresh discarded the saved position because the document's safe area credit had stayed at zero. The temporary limit then looked like a choice to read the end.

Use the mounted view's safe area while the original position is still available. Keep an attached end through a clearance change. Growing the document by another 90 points on each axis without changing clearance must leave that reader at (122, 122). Check the native clip and the report delivered to the app (LLP 1252 D3).

### R68. A header search field already has a keyboard

On the expanded Duo simulator, typing `e` in the original Landmarks search showed a magnifying glass. The port showed an arrow, a period key and suggestions. The field already belonged to a search controller. Applying the resolved hints for a generic search input overwrote the editor's own keyboard and correction settings. An explicit request for the search keyboard and an omitted input mode resolve to the same hint. Preserve the presence of each override independently (LLP 1263.002 D1).

With the app source unchanged, the magnifying glass returned on the Duo and the compact phone. On the phone the search field and first result had the same frames as the reference. On the Duo, after a 240-point drag, Clear and a second query, the first result started 40⅓ points below the list top, as it did for the first query in both builds. The port reported 323 points of list height up to the keyboard. The reference reported 553 including the covered region. The visible rows agreed.

Back from Info returned to the gallery. Choosing Activities on one landmark and opening the next retained the selection. The 44-point control puts the list at 81 points instead of 71⅓ under the reference's 31-point control (LLP 1263.001 D1). These simulator interactions exercise the native controls. The isolated Contract test can find the shared Activities control but cannot address its native replacement.

### R69. A visible insertion point needs two scroll views

On the 390 by 844 phone simulator, open collection 1002, edit Description and rotate with the keyboard up. The keyboard finished moving while the page still had 20 points of bottom clearance. The new 208-point inset left 104 points between the navigation bar and keyboard. The field started at 244, below the keyboard at 182. Typing changed the text without bringing it into view.

Use the adjusted bounds after the owning scroll view receives its keyboard clearance. A caret alone exposed 45 points of the editor. Asking UIKit to show as much of the field as fits around the caret exposed all 104. Unchanged clearance must leave a subsequent manual scroll alone (LLP 1263.002 D2).

With seven lines, the text view scrolled but the visible lines did not change. The material had moved the native text container into its stationary content view. Remount only scene children. During rotation the backdrop moved 21 points sideways while the frame guide stayed at zero. Follow the editor's visible bounds after native layout (LLP 1053.000).

### R70. A Back identifier can outlive an edit

Open collection 1002 on a 390 by 844 phone. In Edit, drag from x = 2 and x = 123 at y = 409. Both gestures must leave the editor and its text in place. Tap Done, then repeat each drag in a fresh run. Both should return to the menu. A short drag that ends at x = 75 should cancel and leave a subsequent swipe usable.

The enabled control still had a press handler, but its whole body popped the router. Clearing the guard alone left the collection on screen. The identified item hid the system Back button. On the 375 by 667 simulator, setting the identifier on the preceding navigation item's back bar button exposed only `BackButton` to automation. Keep the identified item and let the existing gesture delegates handle the hidden system button (LLP 1172.007 E7). The edge drag, content drag, cancellation followed by retry, and a direct tap on `collection-back` each returned to the menu on the 390 point phone simulator.

### R71. A clear bar releases one edge

On a 390 by 844 phone simulator the gallery’s transparent bar gave the page the full height of the controller. The featured photo measured 398⅔ points and the badge button ended 16 points above the screen edge. Keeping the bottom safe area in the default fit gave the page 810 points. The photo measured 381⅔ points, the first card measured 162 points high and the button cleared the bottom by 50 points. The same app plan produced both sets of measurements. The map still filled all 844 points through its explicit container exclusion (LLP 1245.000 S3).

On the open Duo, keeping the safe sides restored the 547-point link at x = 320. A screenshot still showed blank bands. The scroll view clipped the photo’s background at the same edges as the link. To reproduce the gallery and detail, give each route `-exact-safe-area-ignore="container left right"` and its vertical scroll view border-box padding from the two local side insets. Keep the badge overlay inside the local right inset. The 951-point scroll view can now paint behind the sidebar and the controls while the link keeps its original frame (LLP 1263.001 D2). In landscape on the phone, check the 750-point link at x = 47 and inspect the image on both sides.

### R72. A gallery row keeps its place through a fold

On the Duo simulator, scroll the 658-point row to its end, fold the display, swipe to the end again, reopen, then fold and reopen once more. The visible width changes between 547 and 382 points. In the port the offset followed the end from 111 to 276 points and back on both cycles. The last card stayed 14 points from the trailing edge. The earlier app kept 111 points on the first fold, hiding 151 points of the last card. After the second swipe it returned to 27 points on reopening and zero on the next fold.

Repeat from 58 points inside the row without another swipe. The port held 58 points throughout. The earlier app returned to 27 on reopening. Check both cases. Always aligning to the last card would break the second one.

### R73. Height alone can change the inspector document

Open Info at 390 by 430 and scroll the map list to 144 points. Widen to 1100 by 700, shorten to 1100 by 430, then return to 390 by 430. Repeat with the two wide sizes reversed. The 270-point column kept its width while the document changed from 517.47 to 534.80 points. Counting that difference as a row edit lost the reader. Keeping the distance through both axes restored the same sheet image at 69 and 144 points in both orders. A new scroll to 20 in the short column won on return (LLP 1263.001 D1).

On a Mac without a display, sample the main thread if the probe stalls after opening Info. A place lookup waited inside text input initialization while the app worker was idle. Moving the request to an asynchronous helper still left the service call on the main thread. Using the template’s local coordinate annotations when there was no screen let six sheet runs and three column runs settle within the existing limit. These captures check the rows and their clearance. They cannot establish map tile rendering or place card behavior on a display.

### R74. Tile height sets the last scroll position in Collections

On a 390 by 844 phone simulator, the collapsed bar was 54 points high and the accessible list was 709 points high. The first card still stopped at y = 147⅔ instead of 144⅓. Each of the two grid rows used a 20⅓-point label for its name. Selecting `font="-exact-body"` for the name gave it the body style’s 22-point line. Leave the count in the callout style. This restores a 219-point tile and moves the card by 3⅓ points without changing either inset. On a 375 by 667 phone, the tile height changed from 210 to 211½ points and the card’s final y from 21½ to 18.

Check launch, the end of the list, the return to the top and Back from a collection. At the next larger text size the tile heights are 223 and 215½ points. Compare both rows as well as the title and list. A fixed correction to the scroll offset would leave the second row in the wrong place.

### R75. A safe frame can hide a clipped photo

On the open 951 by 669 display, Favorites starts at x = 320 and its accessible width is 547 points. Both measurements hold even when the last visible photo stops at x = 867. Check the photo below the Add control in the remaining 84 points. Swipe to the end and check that the first card moves from x = 348 to 27 while the badge button stays at (790, 573). Open the badges and check the first earned badge too.

In a contained window let the Collections route ignore the container’s left and right edges. Apply both local safe insets to the vertical list as border-box padding. This leaves UIKit room to draw the horizontal strip through the side bands (LLP 1245.000 S3). Give the separate badge overlay its own right padding and position the button inside the padded area. With the list padding alone the button follows the window edge into the side controls.

### R76. An earned badge must fit its own glass

In a short Collections window, a bottom-aligned column can put the first badge above the page. On an 844 by 390 display the page starts at y = 78 and the first badge started at −148. Keep the toggle 16 points above the bottom of the local safe area. Let just the badges scroll between a 16 point top margin and a 20 point gap above the toggle. Give each badge its own glass so the scroll view clips the effect with its contents.

After rotation, check the first badge at y = 94. Scroll to the last at y = 212 while the toggle stays at y = 308. Rotate back and check that all five fit. On macOS check the native frame after window layout as well as the scene frame. A 76 by 76 scene box could end up 10 by 10 when AppKit fitted the effect (LLP 1253.000 D7).

### R77. Two scroll views share one transparent bar

In the gallery, open the badges and turn the phone sideways. The photo extends behind the transparent bar. Without top padding on the stationary overlay, the first badge starts at the bar’s lower edge and the glass scrolls underneath it. Reading the overlay’s local top inset preserves the 16 point margin above the list (LLP 1263.000 D1). The photo and its scroll view keep their frames.

On both 844 by 390 and 667 by 375 displays the bar ends at y = 78 and the first badge starts at y = 94. Swipe to the last badge and back. The gap above the toggle stays 20 points. On the open 951 by 669 display all five still fit, with the first at y = 117. Check both scroll limits. A stationary toggle alone cannot show whether the list clears the bar.

### R78. A screen distance is not a safe margin

On the map the button ends 16 points above the local safe bottom. Its distance from the window bottom measured 50 points in portrait and 36 in landscape on a phone with a home indicator. On a phone without one it measured 16 in both orientations. A 36 point minimum rejects the second phone and lets a misplaced button pass on the first.

Read the mounted map’s safe layout guide independently (LLP 1245.000 S3). With the window fixed, adding 31 points at the controller bottom moved the expected button bottom from y = 794 to 763 on a 390 by 844 phone. Substituting the window inset left it at 794. Check the right edge and restoration too.

### R79. Replay the compact cases on a phone

On a 390 by 844 point iOS 26.5 simulator, replay the parsed steps from the original file against the migrated app. Launch without a location for the compact case. Both `route-landmarks` and `featured` were present. Open `/collection/1002` and tap `edit-collection` by identifier. All ten layout checks passed, including both 20 point gaps in R16.

Open `/map`. All four route edges matched the app. The badge button ended 50 points above the bottom, satisfying the original 36 point minimum. The local check in R78 passed on the same phone. The map container’s UIKit safe layout guide ran from y = 101 to 810 while the window’s ran from 47 to 810. The button ended at x = 361 and y = 794, leaving 29 points at the right and 16 at the bottom.

Use accessibility frames for the route groups, which have no separate view. A second build with the same plan and bytecode checked the groups’ sizes against the scene and the controls’ frames against the mounted views. In copies of the test files, requesting a missing featured item, a 60 point screen clearance, a 26 point safe margin or a 30 point gap before the first tile failed the corresponding check. These replays cover settled geometry on one phone size. The hostless runner still reports all three cases as requiring a host.

### R80. A preview and its committed card must agree

Replay the five original iOS transfer cases on a 390 by 844 point simulator. Use the mounted target’s center in the window for each step. Supply the local item through UIKit’s destination callbacks and read committed state from the same session. A direct drop without a preceding hover must exercise the release path alone. The observed build used the same app plan, bytecode and assets as the standard build.

At (195, 273), the gap opened before 1021. Its origin was (238, 203) and it measured 196 by 140 points. After release, card 1018 occupied that rectangle between 1001 and 1021. Moving to collection 1003 instead removed the gap without changing the order. Dropping 1012 directly moved it from fourth to second in the same rectangle.

On both the phone and the 951 by 669 point open Duo simulator, collection 1003 highlighted on entry, cleared on drop and offered a JPEG after receiving 1016. A duplicate and plain text were refused and left membership unchanged. Dropping 1016 on the collection page mounted its tile. The three scenarios with a fixed size ran only on the phone. Changing one expectation in each of the five cases failed the corresponding step.

Check gesture recognition separately on the standard build. Scroll Favorites to the end, drag 1012 onto collection 1003 twice and open it. The last card ended at x = 376 on the phone and 853 on the open Duo, 14 points inside the visible edge in both cases. The reference and port each showed one tile at (26, 275) on the phone and (346, 228) on the Duo. A tile count alone cannot establish a refusal.

### R81. Keep Home reachable while search owns the editor

Replay the seven original cases that name macOS in separate AppKit windows. At 390 by 844 points the compact launch mounted Landmarks and Featured. At 900 by 700 points enter `fuji` through the Home field editor. The centers of the three ordinary rows and the matching result all hit their controls. Press Map at its center. The map route appeared with the committed query and the field both still reading `fuji`.

Use the five transfer schedules from R80. Read the committed collection order both immediately after inserting 1018 and after the data settles. The same 1001, 1018, 1021 prefix appeared both times. Leaving Favorites closed its gap. Moving 1012 put it between 1001 and 1021. Collection 1003 cleared its highlight after receiving 1016, offered a JPEG file promise and refused a duplicate. Dropping on its page mounted the tile.

All seven cases passed and each rejected one changed expectation at the intended line. The diagnostic build used the same resources as the standard build. It supplied items to the destination callbacks and read committed state. With no pasteboard server, the two text refusals used a local `NSPasteboardItem` at the host insertion boundary. Neither changed state. These checks leave system pasteboard delivery, gesture recognition and map imagery unmeasured.

### R82. A shorter inspector can hide a chosen row

On the iOS 27.2 Duo simulator, open `card-1016`, tap Info and leave Map selected. Fold the 951 by 669 point window to 466 by 678. Scroll to the end of the sheet, reopen the device and fold it again without touching the list. Measure the signed distance from the bottom of the Location row to the bottom of `info-map`. A negative value places the row’s lower edge outside the visible list. A hit test alone can report success there.

| Distance in points | First sheet | After scrolling | Open inspector | Second sheet |
|---|---:|---:|---:|---:|
| Reference at `7fdeb616b` | −50.7 | 60.7 | 46.7 | −50.7 |
| Port at `dd90767a4b` | −50.0 | 58.3 | 80.3 | 58.3 |

The reference returned to the start. The port kept the reader at the end in both presentations. To distinguish restoration from following the end, repeat with a 69 point scroll. The inspector could show 33 points of travel. Folding restored all 69. Repeat once more and scroll back 26 points in the inspector. Both the sheet and inspector then showed 7 points of travel. A new choice supersedes the saved distance (LLP 1263.001 D1).

The picker in the port measured 44 points high in both presentations, compared with 34.3 in the reference. Tap 21 points above and below the center of each segment before folding, in the sheet and after reopening. Each tap switched the visible list. These checks cover settled positions and touch targets on the simulator. They do not measure the transition on hardware.

## Confidence and exit criteria

Confidence is high for the reported diagnostics and the measured frames. Other applications and host versions need independent checks. Track each original scenario as unchanged, migrated with a stated equivalence test, or pending. A native screen can serve as an oracle while a declaration is being implemented. Remove that screen only after the same inputs drive the same observable results through Contract. Keep compiler acceptance, emitted host behavior and device evidence separate.
