# LLP 1268: Shared keyboard actions

**Type:** Research
**Status:** Draft
**Systems:** Contract expansion and action composition
**Related:** LLP 1089, LLP 1243.000, LLP 1268.000

## Question

Does sharing a command between a button and a keyboard dispatcher consume
the same statement budget as adding that command's actual work?

## Observation

In one desktop mail reader, a key listener consults a command table and
dispatches a string and an argument. One target is a composer dispatcher.
Wiring one additional composer command through that dispatcher makes
`exact check --json` refuse the listener at the subsequent call to a
global shortcut handler. A separate button callback compiles. The error
names the call that crosses the limit. That call can be unchanged.

The syntax pass counts the action, each call and the statements in both
arms of every conditional. It also counts one generated local per
argument. A router with 350 one-argument calls to a one-statement helper
costs 1,050 nodes. The equivalent parameterless calls cost 700. A
parameterized helper can therefore fail well before 1,024 authored
statements. This difference is deterministic. Its incidence across
applications is unknown.

An instrumented count at local expansion records 901 authored nodes
and 115 parameter locals with the separate callback. The shared handler
has 915 and 123. The difference of 22 consumes the 8 free slots and
exceeds the cap by 14. A check charging only authored nodes succeeds
with 109 left. This establishes the specific pressure from generated
bindings. Every new command still contributes its authored body.

## Experiment

Count the generated bindings separately (LLP 1268.000). Check the same
shared command with and without the separate callback. Record the two
counts, compilation cost and whether both versions type check. Refuse a
doubling call graph early. A caller with 1,025 authored statements after
expansion must still fail. If the failing program exceeds that budget
too, this distinction alone cannot explain the failure.

## Results

Both versions of the action compile with separate budgets. Six pairs
of debug CLI checks on the same input that both compilers admit,
alternating order, gave median elapsed times of 705 and 675 ms and
median peak resident memory of 102.5 and 103.2 decimal MB. Measure
each fresh process with `/usr/bin/time -l`. The first pair took 4.51
and 3.53 seconds. The small median difference does not establish a
speed improvement. The two sets of diagnostics were identical.

One added command consumed 14 authored statements and 8 bindings.
Another seven commands of that size fit. Revisit out-of-line dispatch
if the remaining budget falls below three such commands, before the
next feature has to work around the ceiling. The next experiment
should measure emitted code size, key latency and call frame storage
on the same graph, including repeated calls with different arguments.

The four compiler instruction checks passed on both builds in six
alternating pairs in a clean checkout. For the notes fixture the median
of each run's minimum of five was 32,994,614 instructions before and
33,020,194 after, below 33,762,858. Earlier runs in a different checkout
crossed that ceiling on both builds, more often with the change.
Use the same checkout for each pair and retain the ceiling.
