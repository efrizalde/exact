# Rules

These rules bind every change: P1 to P3 and P9 to P19 of [LLP 1172](../llp/1172-exact-at-full-speed.rfc.md), each with its check, the three rules of scope, and the rules for privacy and for readying a change below. Until a check exists, a reviewer applies its rule.

## Scope

[`DEFERRED.md`](DEFERRED.md) names what the beta does not do, and binds as this file does. Building what it defers takes a trade or a waiver, said in the commit message ([LLP 1207](../llp/1207-refocusing-exact3-around-shipped-apps.rfc.md) D8).

A specification (`Type: Spec`) or code commit names its implementer, the shipping app that consumes it, and a date, or it is not written. High-level program RFCs (`Type: RFC`) may reserve cross-program seams and sequence post-beta milestones ahead of implementation while naming lanes, consumers, and waves for every beta slice ([LLP 1209](../llp/1209-substantive-apps-production-program.rfc.md) D1).

No second slice of a fresh substrate opens until a shipping product links the first and it has been measured on hardware. Under `game/` and `gpu/` the product is an in-tree game (LLP 1207 D9).

*Checked by:* review.

## P1. Work is proportional to change

A frame or call that changes nothing costs nothing.

*Checked by:* a hostless test that a no-op call produces no wake and no revision.

## P2. Main never waits on the engine

Every call from main is posted, except a closed synchronous set.

*Checked by:* a synchronous call compiles only through the generated closed enum.

## P3. Boundaries carry typed records

What crosses a boundary is a record generated from the schema.

*Checked by:* no hand-written op or style name on any host.

## P9. Pay for what you use

A feature an app does not use costs it no bytes, launch time or runtime work. An optional subsystem is its own link unit, reached only from the generated registry: no cargo features on core crates, no constructor-time registries, and on Apple Swift no new `#if` feature or acceptance matrices inside `SessionView` (route optional hooks through generated `Links.swift` stubs). An always-on feature is a recorded exception, with both reasons.

Use the [source growth rubric](../llp/1177.010.000-reviewing-source-growth.principle.md) to review shared and optional code separately.

*Checked by:* ratchets on hello's size, launch and web bytes (LLP 1172.006 E9); an unused package's cost, gated at zero (E12); Swift preprocessor and formatting checks in `apple/tests/source_contract.rs`.

## P10. Every navigable state is a URL

The router's value is the URL; a host keeps no navigation state. A URL opens the same state on every host and after a relaunch, and a published URL keeps working.

*Checked by:* the routes table's tests; a removed route without a redirect fails the build (LLP 1172.007 E10).

## P11. One semantics, one implementation

A rule needed in several places is implemented once, generated from one source, or checked against it on every commit.

*Checked by:* the difftest against the Lean semantics; Chrome layout parity; review refuses an unchecked second implementation.

## P12. One owner per state

No host keeps or recomputes what the engine, the scene or the platform holds. Each fact has one writer, its allowed projections, a revision rule and any temporary platform ownership. No mutable state is process-wide: everything hangs off a session.

*Checked by:* each fact's ownership tested with stale revisions, cancellation and composition; process-wide mutable state, counted and held at zero; two hellos in one page and one process.

## P13. Check before acting, fail loudly

Nothing is committed before the step that can refuse it. No default body, flag default or exit status hides a failure. A refusal carries its fix.

*Checked by:* a fixture and fix per diagnostic id (LLP 1172.025 A5); no default bodies in protocol traits.

## P14. Asynchronous work carries its identity

Every completion enters through one `deliver(capability, completion)`. Only the runner mints a capability, with its session, generation, owner and class.

*Checked by:* the type system; conformance cases from the completion inventory; the hostless explorer (LLP 1172.000 E19).

## P15. Rules derived from one table

Lists of fields, inputs, ops and admission rows are generated from one table. Edit the table, never generated code.

*Checked by:* the gate regenerates each table's output and fails on a difference.

## P16. Verified where people are

Behaviour is verified outside the process, with real input, on presented frames, against a network that delays, reorders, fails and drops, on the oldest supported device.

*Checked by:* seeded explorer schedules, each failure kept as a test; accessibility read from outside the process (LLP 1172.015 E4).

## P17. General forms, one way to say each thing

A Contract form, vocabulary entry or CLI verb enters only through its table.

*Checked by:* the CLI generated from the operation table (LLP 1172.025 A4); Contract's census and budgets (LLP 1172.013).

## P18. Decide at build

What the build can know is computed there. No author's machine compiles Exact.

*Checked by:* the build's generated tables; the empty-machine bar (LLP 1172.025 A1).

## P19. Every fact carries where it came from

Every node, style value, write and refusal carries the source range that made it, in a table only development builds link.

*Checked by:* provenance coverage over the app corpus; the size ratchet.

## Privacy

Everything here is written as if public: no people's names, no other framework, nothing private.

*Checked by:* the merge queue's privacy check (LLP 1177 §6).

## Readying a change

Before a change is pushed for review, and again on its final diff before it lands, its code is simplified, its tests follow [`TESTING.md`](../TESTING.md), and its prose follows the [writing guidelines](../AGENTS.md#writing).

*Checked by:* review.
