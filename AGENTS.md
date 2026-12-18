# Agent instructions

Building for the web? Start with the [website guide](web/AUTHORING.md).
Testing Windows remotely? [Reuse one SSH connection](llp/1197.001-reusing-ssh-for-windows-tests.research.md) for the batch.
Cutting a major Exact version? Follow the [docs cutover playbook](docs/site/CUTOVER.md).

## Read

1. [`rules/RULES.md`](rules/RULES.md) and [`rules/DEFERRED.md`](rules/DEFERRED.md). They bind, and `rules/RULES.md` makes [`TESTING.md`](TESTING.md) and this file's [writing guidelines](#writing) bind too; the rest of this file does not.
2. The `AGENTS.md` nearest the files you change. Each is scoped to its directory and budgeted. Read only those on your path.
3. The design that governs your paths. [`llp/0000-exact3.explainer.md`](llp/0000-exact3.explainer.md) maps the LLPs by number. From M0, `exact governs <path>` lists the properties, decisions and checks that govern a path.

Do not read the LLPs front to back. Look up the property or step a change touches.

## The gate

The gate is `scripts/gate`. It runs the units a change selects. A unit is a declared command, run as written in the working tree (`loop/tables/units.toml`, and each table with a `check` in `copied/*.toml`), and a changed path selects the units that name it; a path no unit names selects every blocking unit. A unit that passed on this exact tree is not run again, on any worktree of this machine. It finishes within 30 s and returns one JSON verdict with every failure. Run it before you hand a change to the queue. It builds offline, so run `cargo fetch --locked` once in a fresh clone. `scripts/gate --all --budget-ms 3600000` runs every blocking unit (`loop/README.md`).

Everything else (device runs, long suites, cross-platform builds) runs about hourly (`scripts/hourly`), and a failure there is attributed to its commit. Do not run the slow suites before landing; the gate decides what blocks.

## How a change lands

A merge queue is the only writer to `main`. Do not push to `main`.

- Hand the queue your branch (`scripts/queue submit <branch> --message-file <file>`). It merges it with `main`, runs the gate and the privacy check on the merged revision, and lands it at once if they pass. A conflict bounces; the queue resolves nothing.
- A bounce returns the command that reproduces it. Fix that and resubmit; do not rebase over someone else's landed change to make yours pass.
- Before you push a change for review, and again before it lands, its code has been simplified, its tests follow the [test optimization guidelines](TESTING.md), and its prose and commit message follow the [writing guidelines](#writing) (`rules/RULES.md`, "Readying a change"). Do this before testing; prose edited after testing needs no rerun unless it changes behavior, like a prompt or agent context.
- Each integrated revision has a qualification record: what passed, what was reused from the store and what is pending, by host and capability scope.

## Repository rules

- **Never `git stash`.** Every worktree of a checkout shares the stash, and work in it is lost silently. Commit to a branch.
- **A source file is at most 1,500 lines.** The gate checks it, after enforcing canonical formatting (`rustfmt` on `.rs`, `swift-format` on `.swift`). Never compress whitespace or pack statements onto one line to satisfy a line cap.
- **Pay for what you use** (RULES.md, P9). Hello's size, launch and web bytes are ratchets; growth fails unless it is a recorded exception. Optional Apple Swift features and acceptance hooks enter through generated `Links.swift` stubs, not new `#if` matrices or `*_ACCEPTANCE` flags in `SessionView`.
- **Edit the table, never generated code** (P15).
- **No process-wide mutable state** (P12). Everything mutable hangs off a session.
- **Keep W1 seeded failures out of production host code.** Put new seeded failures in tests, boundary doubles, or out-of-band source/input mutations; do not add runtime `seeded(...)` branches to production Swift.
- **No new unattached subsystems.** Join new crates to the root workspace; `Cargo.toml`'s `exclude` list is capped.
- **Author app logic on the `Contract → .ts → Rust` ladder** (LLP 1208, LLP 1208.000, LLP 1208.001, LLP 1229 D2). Declare UI, schemas, queries, and closed synced writes in Contract; write ordinary app logic in TypeScript (`.ts`, compiled to `.ibc` on `ibex3` for mobile hot reload and OTA, and plain ESM on the web); drop to custom Rust only when Contract declared operations and `.ts` cannot express the work well (deterministic games in `game/`, zero-GC 120 Hz sims/physics, SIMD/bit-exact codecs, OS/native bindings, or Rust crates). Native `.ibx.ts` / AOT compilation with `.ibc` fallback remains deferred post-Beta and post-`LLP 1208` S2 (`LLP 1208.000`, `LLP 1208.001`).
- **Kill only processes you started,** by the PID you recorded.
- **Writing or changing a test:** read [`TESTING.md`](TESTING.md) (reliability, waits, isolation, coverage, measuring).
- **Add no apparatus** (scripts, checks, services) unless a person asks for it.

## Writing a fresh piece

LLP 1177.010 binds a piece written fresh; its rules are W1 to W10. Before the piece has code:

- **A check that has been seen to fail** (W1): one command or named test, and for each behaviour claimed a seeded mutation it refuses, kept in the tree as a test.
- **A ceiling** (W2). Apply the [source growth rubric](llp/1177.010.000-reviewing-source-growth.principle.md) before setting or raising a limit in `pieces.toml`. Consider an installable module for independent features. A raise needs owner authorization and a `Ceiling-Reason:` in the commit message. Preserve existing `grow` entries as described in [§4](llp/1177.010-how-a-piece-is-written.principle.md#4-the-pieces-table).
- **An interface fixed first** (W3), in its own small crate, with an interim implementation so nothing waits.

Build one thin slice that runs end to end before widening it (W4). Report lines before and after, and delete what you replace (W5). Keep an instrument simpler than what it checks (W6). After three failed passes, make the piece smaller instead of patching it, without dropping what its check must establish (W9).

Copied code, the edges, trials, platform behaviour and vendored code are excepted from the rules LLP 1177.010 §3 names for each, and from no others.

## Code copied from exact2

exact2 is a reference, not a pin. A copy is its own commit, which names the exact2 commit and path it came from and the oracle it answers to (the Lean semantics, the difftest, Chrome parity, or the captured plans' behaviour). A change to a copied path runs that oracle: in the gate if it fits in 30 s, otherwise hourly. Nothing reaches exact3 by merging exact2.

Scrub each file as you copy it: comments name no people and cite LLPs by number only.

## Writing

For all prose: comments, commit messages, guides, LLPs, issues and PR text.

- Write with clarity of mind. A reader should understand it on first reading and find nothing ambiguous.
- Say what the reader needs to know about the topic and nothing more. Do not recount history or keep a diary; an alternative not chosen earns a line when it explains the choice. State a decision as the design, with its reason.
- Cite sources where they help: standard specifications, and host platform API documentation and guidelines.
- Comments should communicate information that cannot be easily inferred from the code. Judiciously omit or remove comments or parts of comments that do not clearly explain anything that is not already communicated by the code, though take care not to delete comments with meaningful marginal value.
- Do an editing pass: reread the prose you added or changed as a reader new to the work would, and hold each line to the points above.

Everything here is written as if public: name no people, compare with no other framework, link to nothing private. The privacy check runs in the queue, on each candidate revision, over the tree and the commit messages, and reports file, line and category.

## The design record

The LLPs are in [`llp/`](llp/), one text per design, kept with the code they govern and cited by number (`LLP 1172.005 E4`). A stub's public text is pending; do not rely on content it lacks. Change an LLP in the same change as the code it governs.

## The panel

Hard directional decisions and pre-implementation RFC/LLP reviews go to the global `panel` skill. An LLP itself records no reviews (`llp/AGENTS.md`); reviews saved under `llp/reviews/` follow `rules/RULES.md` §Privacy.
