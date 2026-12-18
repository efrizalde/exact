# LLP 1269: Desktop tests stopped before input

**Type:** Research
**Status:** Draft
**Systems:** Authored Contract tests, engine development sessions
**Related:** LLP 1191, LLP 1248, LLP 1258.003, LLP 1269.000

## What runs

A desktop mail app passes `exact check macos app.contract --json`. In
three authored suites, 6 root, 21 composer and 17 conversation cases
each have zero inputs, zero carrier requests and no checkpoint. All
44 stop before execution. Of these, 21 fail plan admission (6, 7 and
8 respectively). The other 23 require a presenter by declaration, 21
for macOS and 2 for Linux. A hostless run cannot satisfy them.

## Why

The test engine tries portable styles and then a mobile native table.
The desktop plan uses text selection (9 sites), propagation stops (15),
pointer down (2), caret color (23), resize (4), two-argument waits (6)
and outline style values (37). The AppKit host has its own admission
rules. Removing these uses just for tests changes the program.

## Measurement

Classify every case at its first barrier. Count plan admission, session
startup, first input or successful assertion, and terminal verdict
separately. Count a reachable failing assertion as evidence about
coverage only. Keep synthetic controls for a wrong expected value and
a capability outside the selected table. A hostless runner cannot
establish physical selection, timing, focus rings or pixel output.

## Results

All 21 eligible cases passed plan admission in explicit desktop mode.
Each produced a checkpoint with an open, eight deliveries and a clock
step. All stopped at the first key step. One case also caught a false
readiness value. Zero of the original 44 cases passed.

The data replies exposed a separate limitation. A symlink and its
canonical checkout can produce duplicate path dependencies in the
generated carrier. With canonical paths the builder still constructs
a unit struct. A store with fields needs an instance, an isolated
storage directory, activation and asynchronous answers. Calling only
its synchronous query would read placeholders. Constructor support
alone would leave the test misleading.

A separate offline case on the same app injected ten unavailable
replies, with zero actual carrier requests. It verified the account
scope, typed a query into the search field, read it from state and
the field, cleared it and checked the scope again. A wrong label
failed at the assertion. A press requesting native text selection
failed even with a following assertion true at startup.

## Testing a desktop plan with real data

With an isolated store and logical keyboard dispatch, 12 of the 21
eligible cases in the original sample pass. Four of six root cases,
all eight conversation cases and none of seven composer cases pass.
Across 15 suites the experiment passes 29 of 59 eligible cases.
Count each case once, including a case that names several hosts.

| Outcome | Cases |
|---|---:|
| Passed | 29 |
| Source failure directive rejected | 10 |
| Key refused | 9 |
| Text selection needs a presenter | 6 |
| Typing refused | 4 |
| Pending write count differed | 1 |
| Named host required | 68 |

A bound shortcut loads 170 rows. The same test expecting 171 fails.
An unbound shortcut leaves the store empty. Reload keeps the rows
and a new case starts empty. Treating an unsupported delayed request
as an ordinary source error can falsely pass a fallback assertion.
Fail the test at the unsupported request even if the app handles the
error. Injected failures must still exercise the fallback.

The driver needs the active visit and the measured scrollport.
Move down 30 rows and back five at a width of 1,180 points. The
selected row starts at 956 in the document. At heights of 640, 760
and 900 its measured top in the window is 352, 472 and 612. The
desktop plan agrees with the packaged window at all three heights.
Using document coordinates fails the original assertion.

## What only the presenter caught

A wheel test passes even when ending the gesture moves the reader.
Use 307 rows of 36 points in pages of 200 with 100 rows of overlap.
At 6,000 points, advancing the page moves the same row to 2,400.
An explicit reveal restores it. At release the host applies the old
anchor adjustment of −3,600 again. Clamping to zero triggers another
page change. On reversal the viewport reaches 3,600 before release
and returns to the start afterward.

Compare the list pixels with the expected position in a separate
window at 1,180 by 760. A one-point offset changes the result.
Discarding the superseded adjustment corrects all eight transitions
without changing nine controls. In a second test, travel through two
page boundaries and back. Releasing after each step and keeping the
gesture live give identical results at all four checkpoints. These
checks establish settled placement (LLP 1252 D3). They cannot detect
a frame that went blank in transit.
