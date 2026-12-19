# LLP 1270: Coverage during desktop list reversals

**Type:** Research
**Status:** Draft
**Systems:** macOS scroll reports, list virtualization
**Related:** LLP 1190, LLP 1252, LLP 1253.000, LLP 1270.000

## Question

Can a worker-backed list leave a strip uncovered during an accelerating
reversal even if it responds at every display interval? A missing
mounted row, an unpainted view and a late frame require different fixes.

## Mechanism

The host can skip reports inside a range returned by the engine.
It uses one projected step and a 0.45 viewport displacement rule.
The separate early report for a projected exit applies when the range
includes a document endpoint. For a 720 point viewport, a range from
900 to 1,100 and a previous report at 1,000, a step to 940 predicts
880. The projected displacement is only 120 points. A synthetic case
can expose that decision. Whether this range occurs and matters in
a real list must be measured.

## Method

Replay a fixed 170-row mailbox, 36 points per row, with a 728 point
clip. Include sustained travel, acceleration and reversal in both
directions. Compare hidden release windows on the same machine with
identical movements and independent data directories. Sample mounted
row intervals within the document after motion, layout and the next
callback. Check the union for holes and record CPU, wall time and peak
footprint. A fully covered interval says nothing about glyphs or
physical display latency. Keep foreground and background results apart.

## Results

On a 60 Hz M5 laptop, three independent release runs used 12 sequences.
Each recorded the initial position, 347 movements sampled three times
each and 12 end notifications. Compute coverage from visible, 36 point
row views at distinct row indices within the clipped data region.
There were zero uncovered strips among all 3,162 observations, including
1,041 immediately after layout and 1,041 one callback later. The same
observer detected missing rows before layout in a control that mounts
rows at layout. This validates the distinction between the three phases.

The sequence took about 11.3 seconds per run. Process CPU including
sampling was 2,761, 2,935 and 2,760 ms. Peak sampled physical footprint
was 66.6, 66.1 and 67.2 decimal MB. There is no observed coverage loss
for earlier reports to recover here. A visible run measuring painted
rows under display load remains a separate experiment.

## Consecutive movements before a reply

A 135-row mailbox with four points of leading padding and eight of
trailing padding exposes a different failure. In a 728 point clip,
43 rows of 36 points end at 1,552. Two immediate 600 point movements
take the visible end to 1,928. The last 376 points have no mounted rows.
The immediate bitmap differs from the settled bitmap by 59,065 pixels.

Waiting 50 ms on the main thread or forcing a paint between movements
leaves the same gap. Returning to the run loop for 50 ms lets the next
window install and closes it. Reporting sooner cannot guarantee a reply
in the same turn. With 54 rows at the opening (LLP 1270.005), all four
sequences have full coverage and identical immediate and settled images.

## Fast returns inside loaded rows

A dense AppKit list reporting each movement can spend up to 4.2
viewports outside the current clip. A directional lead of 3.2 leaves
only one viewport for a return. A 1,500 point movement of a 728 point
clip exceeds that return margin even though a step in either direction
fits the total reserve. In a 36 point list with four points of top
padding, an offset of 2,600 needs rows 72 through 92. A mounted range
from 3,352 through 7,168 can cover a position of 4,100 while missing
every row of the return.

When two forward movements exceed 3.2 viewports plus one estimated
row and two movements fit 4.2 viewports, bound the split to reserve
one movement each way. Do not change the clip, its position, the
jump test or the cap. This does not promise coverage for a larger
following step. Verify both signs and partial rows with
`mac_fast_step_can_return_to_the_previous_clip`. Verify continued
travel at pitches 30, 36 and 44 with
`mac_fast_return_preserves_two_forward_steps_when_available`.
