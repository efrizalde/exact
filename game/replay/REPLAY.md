<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Replay and rollback

This page describes `exact-game-replay` for hosts and engine work: how a
recording is kept, the capsule format, and each refusal. To record and replay
a game from its tests, see
[Saves, checkpoints, and replays](../GUIDE.md#12-saves-checkpoints-and-replays).

## Frames

A frame belongs to an enqueue tick and either arguments, messages, or one player.
Its events retain their order and target ticks. Its ordinal within the enqueue
tick orders it across all kinds and players. A retransmitted frame is identical when its
canonical bytes match. A different frame with the same key is refused.

Every frame contains `InputEvent`s. Admission and validation use `Sim::input`.
An event's frame is a direct match of its kind: `Arguments`, `Message`, or its
player's. The text codec maps the declared input names to the same categories, and
a test holds the match to them over every declared variant, so a core variant the
names put in another category fails that test until the match names it.
The core admits message events through the same input boundary.

`Rollback::advance` advances one tick. `receive` accepts a past or present frame;
a past frame restores its pre-tick checkpoint and runs forward again. A frame
for a confirmed tick or a released checkpoint is refused, including duplicates.
`confirm` releases the prefix. `sim` borrows shared state; `deliver` is the output
door. `advance` and `receive` each return a `RollbackReport` with deltas of the
core's page and byte counters.

A driver holds at most `window` tick frames and `window + 1` boundary checkpoints.
The default window is eight. `Rollback::recording` records only on confirmation,
using each tick's retained post-tick state. A full recording window refuses an
advance until confirmation; `into_capsule` requires every tick to be confirmed,
or finishes at the last tick a confirmation recorded where the next was refused
for the byte limit.
A driver without recording may discard an expired speculative checkpoint.

Outside a driver, start a `Recorder` before queueing new frames and call `observe`
after each confirmed tick. Pending input at start stays in the starting save.
The recorder preserves queue order across kinds, including future-target events.
Observation refuses a different history, skipped ticks and speculation.

A recording holds at most `MAX_CAPSULE_BYTES`. The recorder measures what each tick
adds (its record, frames, boundary facts and optional save) before keeping it, and
refuses the tick that would carry the capsule over (`E0957`), and every tick after:
what it holds encodes, decodes and replays. A recording under `Policy::History` is
not measured each tick; what it exports is measured instead (`E0900`).
`Recorder::start` refuses a starting
save whose capsule is over the limit (`E0958`), and a scenario reports that refusal as
its outcome. A rollback measures every tick a confirmation records before the simulation confirms any.

Input tracing has one owner. `Recorder::start` acquires a core recording guard;
finishing or dropping the recorder clears the live trace and disables logging.
A simulation without that guard retains no admitted input events. Checkpoints
share the exact log they captured. Restoring replaces that log, retaining only
the current recording's unconsumed prefix. Opaque cursors identify occurrences;
a cursor discarded by restore or consumption returns a refusal to restart at
zero. Observation handles this refusal by reading from the log's beginning.
Confirmation releases consumed input from both the driver and its checkpoints.
The development counter reports event references and canonical enqueue/event
bytes; counting shared snapshots separately is a conservative retention count.

A replay checks the caller's running identity, registration schema, input shapes,
chance id and rate. The input contract is the declared inputs' shapes in their
declared order, each variant by its tag in declared order, and each variant by its
fingerprint: FNV-1a of its enum's and its own declared names, which the derive
computes as a constant (`Printed`), so a delivery, which holds no names, keeps it. A
variant renamed, or two of one shape exchanged, keep their tags and change their
fingerprints. A name is compared only where both sides hold one, so a capsule
recorded natively opens in a delivery and one recorded there opens natively. A
contract that differs names its first differing input by name and id where this
build holds the name (`E0985`), and otherwise by id alone (`E0505`). A variant
tag that this build lacks names the variant by the capsule's recorded name and
id when the capsule holds one (`E0986`), and otherwise by id alone (`E0506`). A
fingerprint that differs names the recorded input by fingerprint and tag, and by name where
either side holds it (`E0508`, `E0509` where neither does). A capsule written before
fingerprints opens only where both it and the build hold every name, and is otherwise
refused naming the re-record (`E0510`). Events are checked through core admission
before playback.
Registration inspection runs neither setup nor capability constructors.
A hash mismatch latches its refusal. A callback panic first replaces the poisoned
simulation by opening its last validated checkpoint, then latches its refusal.
Further stepping, delivery and takeover return the same refusal. Seek clears it
only after opening a validated checkpoint; recorded saves are checked against
their boundary hash and emitted digest before installation.

Backward seeks and successful takeovers create new histories. Their checkpoints
retain undelivered messages and cues: a new `Delivery` receives those once,
including output captured before the new boundary. The old delivery is refused.
`take_over` returns a result because halted playback cannot be taken over.

## A history and the recording rule

A host records through `Recorder::under(sim, policy)`, one tick a call: each event
through `input`, then `before` and `observe` around each tick. A
session runs several ticks a call and hands each to its tape (`Session::tape`), so
the capsule is the same as one tick a call. Every policy hashes each 64 ticks, and
refuses a content edit at the door before the world queues it (`E0965`, or `E0512`
under a claim): a capsule cannot record content edits yet.

- `Policy::History` keeps every frame from a starting save.
- `Policy::claim::<G>(pause)` keeps the whole run from tick zero with no starting save,
  and refuses a content frame (`E0512`) and arguments that change more than the pause
  field (`E0513`) at the door, before the world queues them; a recorder started past
  tick zero, or on a world that holds or queues input, is refused (`E0511`).
- `Policy::Rolling { every }` keeps two saves `every` ticks apart, the frames since the
  older, which is its start, and the saved checkpoints after it. `every` must be a
  nonzero multiple of 64.

A pointer's rule is the session's, taped or not: it admits each contact's down, up and
cancel, and before a tick runs, its latest move and, before that, its farthest from
where the contact went down when that is farther; a down, up or cancel follows its own
contact's held move and no other's; a paused session holds the moves. The device rules
make no move outside a contact; one a host queues itself is queued, and no tick
admits it. The recorder applies no rule of its own: what it stores is what the world
queued, so it is what the tick admitted. A starting save holds what the world
had queued, so input given before a recorder starts is in its capsule. `before` takes
the queued events, so a panic in the tick leaves them recorded. `detach` releases the
world's input log, after which the recorder refuses to record (`E0514`) and exports
what it holds; a session detaches a tape it replaces or takes away. `Supply` is a
capsule supplying a world's inputs: it queues each tick's recorded frames, checks each
recorded hash, and refuses every live event (`E0518`); a session it supplies admits and
reconciles nothing of its devices until it is taken away.

`History` is a recorder under `Policy::History` with a keeper of checkpoints, the one
`Replay` keeps with another cap: one each 64 ticks, at most `HISTORY_CAP` (256),
thinned by halves at the bound. `at(tick)` opens the nearest checkpoint at or before the tick
and, while every checkpoint is kept, steps at most one spacing. The input archive past `SPILL_BYTES` (1 MiB) is written to a
`Sink` the host supplies and read back by `at` and `capsule`; a history with no sink
refuses the spill (`E0515`), and a sink that fails a write refuses that tick and every
one after (`E0516`), leaving what the history holds to replay. Each chunk is kept with
its digest: a read that fills less than its chunk, or bytes that are not the ones
written, are refused (`E0517`); a chunk is decoded to its last byte (`E0901`). `held` reports the
checkpoints, the archive in memory and in the sink, and in a development build the
bytes of pages the world copied because a checkpoint shared them (each then held by a
checkpoint alone) and the input log the newest checkpoint holds. It cannot report the
pages two checkpoints share, the queues and outbox a capture clones, or a capability's
snapshot. A checkpoint that alone held more than `CHECKPOINT_BYTES` (64 MiB), by that
count, leaves the history its first checkpoint alone (`held().over`). After a panic in
a tick, `crashed` makes a capsule from the last checkpoint kept to the last tick that
finished, carrying the events queued for the tick that panicked; `Replay::step_pending`
plays them and reaches the panic (`E0980`). It reads nothing of the panicked world.
`capsule`, `crashed` and `Recorder::crashed` measure the whole of what they export and
refuse a capsule over `MAX_CAPSULE_BYTES` (`E0900`). Nothing is exported; record or
export a shorter span.

## Binary and text format

Version 4 starts with `EX3CAP04`. Every part is a little-endian u16 tag, a boolean
required flag, a u32 byte length and that many bytes. An unknown required tag is
refused. Unknown optional parts are preserved byte-for-byte in their position.

| Tags | Facts |
| --- | --- |
| 1–11 | Identity, schema, input shapes, rate, seed, chance id, arguments, start boundary, end boundary, hash interval, checkpoint spacing |
| 12 | Optional starting save, required whenever present |
| 13 | Chain version |
| 20 | Enqueue tick introducing a nonempty frame record or interval boundary |
| 21, 22 | Argument or message events, each with its target tick |
| 23–25 | Boundary world hash, emitted digest and cumulative chain |
| 30 | Optional saved checkpoint; its tick comes from the core save reader |
| 40 | Optional events queued for the end tick; only after tag 41 |
| 41 | Required, empty: the end tick panicked where it was recorded, so a reader that does not know it refuses the capsule rather than play it as a clean one |
| 256–511 | Player frame, player id equal to tag minus 256 |
| 255 | End digest, required and last |

Every frame starts with its u64 queue ordinal within the enqueue tick, then its
ordered events. Ordinals are unique across kinds; a kind may recur later in the
tick. Recorders coalesce adjacent events of the same kind/player. Replay and
rollback queue frames by ordinal, including events targeting later ticks.

Input shapes are a marker byte (`0x80`, which no shape's kind is), the canonical
shape, and each enum's variants' tags, fingerprints and names. Fingerprints add eight
bytes a variant: 89 bytes for the core's input event, marker included, in a default
build. Event payloads
use the core's explicit variant and field tags. There is no record for an empty
tick between boundaries, and no intermediate chain is serialized. Chain version
1 folds the previous chain, tick, ordered frame tags/payloads and optional
hash/emitted pair. Its initial value is zero. Decode verifies boundary chains by
folding the implied gaps. The end digest covers every preceding byte, including
unknown optional parts. Equality has the collision limits of the core hash.

Checkpoint saves are off by default. `Recorder::checkpoints_every(N)` opts in;
N must be zero or a multiple of the hash interval. Missing optional saves remain
valid. Playback independently keeps validated checkpoints at the boundaries on its
spacing, at most `CHECKPOINT_CAP` (64) of them. The spacing starts at the first
multiple of the hash interval at or above 64 ticks: 64 for an interval of 1, 2, 4,
8, 16, 32 or 64; 126 for 63; always under 128. When playback would keep one more,
the spacing doubles and each checkpoint off a multiple of it is released, the
start's always kept; a saved checkpoint a seek loads is kept only on the spacing.
So memory is bounded however long playback runs, and for an interval I and T ticks
played, no two kept checkpoints are further apart than the larger of the first
spacing and T/32, and a backward seek plays fewer ticks than that.

A capsule may come from a network, damaged or wrong. One over `MAX_CAPSULE_BYTES`
(16 MiB) is refused before any of it is read. Every count read from its bytes is
bounded by the bytes left (`E0929`) and a count of values that hold nothing is
refused (`E0956`), before any value is read or anything allocated for them; a frame's
events each take 17 bytes at least. Opening a replay admits each record's events
alone, as if queued at the start, in one probe restored after each record.

Text is a development and native form: it names events by their declared names,
which a delivery build and the capsules it records do not hold, so either refuses
it (`E0938`). A text over `MAX_CAPSULE_TEXT` (64 MiB, four times the binary limit) is
refused before any of it is parsed (`E0959`): the text form writes no part in more
than four characters a byte (a hexadecimal payload in two, a number of eight bytes
in at most twenty digits beside a tick of as many, an event's values in fewer), and
`to_text` refuses to write a longer one. A part that would carry the capsule over
the binary limit is refused before it is decoded (`E0900`). A count is 32 bits on
every target, and is checked against its values and the words left before anything
is written for it.

Text starts with `exact3-capsule-4` and has one line per part. A tick part starts
with its enqueue tick; a frame kind is followed by `#ordinal`; an event starts with `@target:player` and its header name.
Strings escape non-token bytes with `%hh`; `%` is the empty string. Scalars are
written as numbers; event byte sequences use `0x` hexadecimal, while top-level
binary parts use plain hexadecimal. Nested records and fixed
arrays follow their shapes, sequences carry a count and options use `some` or
`none`. The end line carries the binary end digest. Binary/text round trips keep
exact bytes, including unknown optional parts. Earlier versions are refused.

## Refusals

Every refusal is a code and plain arguments, declared once in `src/refusal.rs`
(`E0900`–`E0999`, and from `E0500`), whose sentence a development build formats and a wasm delivery
leaves to the table the page build writes beside it. A refusal of the core or the
codec beneath the replay travels nested, under its own row of the session's table;
`tests/refusals.rs` renders each kind from the tables and compares it with the
development sentence. The standard library's integer refusals are a row for each
kind, so no sentence of its travels as an argument. `Error::refusal` is what a host writes as a receipt.

## Search work

Both search functions take the running identity. `Probe` supplies the tick range,
hash interval, chain version, boundary chain, one-tick fold, save, frames and
cumulative playback/fold counters. Incompatible ranges, intervals or versions
are refused before bisection or save probes.

Search compares starting saves, then bisects boundary chains and folds within
one interval, including a partial final interval. It compares saves immediately
after the first differing tick; equal saves return only the differing frames.
For B boundaries and interval I, there are at most 1 + ceil(log2(B)) boundary
comparisons and 2I ticks folded across both runs. No simulation is used to fold.
Each side replays only the distance from its nearest available checkpoint.
Complete saves every 64 ticks bound playback by 128 ticks across both sides;
without saves, the full distance from the starting or retained checkpoint counts.
Opening inspects metadata and validates input linearly in recorded events;
decoding validates chains across all ticks. Neither is claimed logarithmic.

Acceptance uses 1,000 schedules with two or three peers, three players, delays
through seven ticks, partial confirmation and delivery between speculation and
rollback. Every schedule includes an expired, unconfirmed frame and a confirmed
frame refusal. Confirmed hashes and output match the on-time run after refusals.
Separate recorded schedules measure input retention at 1,000 and 16,000 ticks.

A rollback report's `paused_behind` names the requested frontier when a pause
stops resimulation. The driver returns on a step that makes no tick progress,
retains frames through that frontier, and retries when a resume frame arrives.
