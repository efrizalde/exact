Seat a · 2026-12-17 · independent review · reviewer identity and numbered cross-reference omitted

LLP 1268.000, LLP 1269.000 and LLP 1270.000

## Round 1 · 2026-12-17

Packet SHA-256 `4d36debee6c9d2395cc515780c3561e84fd4b92c76cf92d40bcc26d10e0c1e4e`

**RFC Verdicts (confidence: 0–1)**
**LLP 1268.000:** Reject (0.85)
**LLP 1269.000:** Revise (0.85)
**LLP 1270.000:** Proceed, revise test harness (0.75)

**Fundamental Issues (most serious first)**

1. **LLP 1269.000: Implicit platform fallback (wrong direction).**
   *Issue:* Trying desktop admission only after portable and mobile fail infers target platform from errors.
   *Consequence:* Portable or mobile regressions using desktop features silently pass as desktop; desktop tests lacking desktop-only features run as portable or mobile; keeping the earliest error hides real desktop failures.
   *Instead:* Require an explicit target per suite or invocation (matching the static checker) and report only its diagnostics.

2. **LLP 1268.000: Bandage over monolithic router inlining (wrong problem).**
   *Issue:* Splitting generated bindings treats full per-caller inlining of central routers as binding overhead; every reachable command and repeated helper still expands into one listener budget.
   *Consequence:* Buys only a constant-factor reprieve before added commands exceed 1,024 authored statements (unverified for the mail reader), while separate callbacks keep fresh budgets.
   *Instead:* Measure the mail reader's counts first; solve shared dispatch with reusable, non-inlined action dispatch.

3. **LLP 1268.000: Fragile split recovery (broken assumption; simpler design).**
   *Issue:* Reconstructing the split in the lifted pass from leading locals and actual argument count breaks on captures, curried parameters, and nested expanded locals, while 2,048 total nodes is already accepted.
   *Consequence:* Passes can disagree on admitting the same program while adding avoidable complexity.
   *Instead:* For temporary headroom, use one 2,048-node cap (plus a call-depth limit if needed), or preserve binding provenance in the AST.

4. **LLP 1269.000: Desktop native table in a hostless runner (broken assumption).**
   *Issue:* Thirty-six blocking sites are behavioral (propagation stops, selection, waits, resize, pointer down), not inert styles; admitting the full desktop table decouples admission from hostless execution semantics.
   *Consequence:* Suites either stall on unsupported interactions or run with silent semantic divergence (e.g., ignored propagation stops), yielding false passes.
   *Instead:* Define a hostless profile per target: ignore rendering styles, and admit only behavioral features the runner faithfully simulates.

5. **LLP 1270.000: Hidden-window benchmark breaks decision gates (broken assumption).**
   *Issue:* Judging a scroll-versus-worker race and a 5% median CPU cap across three hidden-window pairs assumes hidden execution matches foreground scrolling.
   *Consequence:* Hidden windows skip display pacing, compositing, and paint contention, shrinking baseline CPU (distorting the 5% cap) and easing worker contention (risking false withdrawals).
   *Instead:* Run enough paired iterations on visible foreground windows under normal display cadence before enforcing gap and CPU gates.

## Round 2 · 2026-12-17

Packet SHA-256 `4e89a193d9a21703abb794c7fa0d91cbdfe93371b44eaac7205748f3a7809941`

**Fundamental Issues (most serious first)**

1. **LLP 1270.000 — Unverified problem already triggering withdrawal**
   - *Issue:* The proposal alters interior quiet-interval scroll reporting to prevent uncovered row strips, yet the hidden release control shows zero gaps across 3,162 samples. The motivating assumption fails, and the RFC requires less uncovered area and withdrawal when control has no relevant gap.
   - *Consequence:* Comparing against a zero-gap control cannot demonstrate a gain, while changing report triggers risks extra worker load, CPU/memory overhead, and boundary churn without a proven defect.
   - *What instead:* Withdraw LLP 1270.000 and leave scroll reporting unchanged until a real foreground workload reproduces coverage gaps.

2. **LLP 1270.000 — Wrong benchmark for visible scroll gaps**
   - *Issue:* The test replays a fixed uniform-height list in a hidden window and samples only mounted row intervals, excluding foreground display cadence, scheduling contention, late worker replies, and unpainted views.
   - *Consequence:* A zero-gap hidden replay neither proves foreground scrolling is gap-free nor distinguishes suppressed interior reports from worker latency or rendering bugs, risking a fix at the wrong layer.
   - *What instead:* Before proposing any policy change, instrument foreground scrolling with realistic rows to attribute any visible gap to suppressed reports, late replies, or unpainted frames.

3. **LLP 1268.000 — Addresses only 12% of the dispatcher ceiling**
   - *Issue:* In the failing key listener, authored statements already consume 915 of 1,024 slots (89%), while generated parameter locals are just 123 (12% of total). Wiring one shared command adds 14 authored nodes, leaving 109 slots (~7 commands) while forbidding further cap increases.
   - *Consequence:* Centralizing commands still incurs heavy per-command authored cost compared to separate callbacks, so authored overflow returns quickly and forces out-of-line calls anyway while leaving dual-budget and lifted-pass recovery complexity behind.
   - *What instead:* Treat LLP 1268.000 strictly as a narrow fix for the parameter-passing distortion (not dispatcher scaling) and begin designing out-of-line action calls or non-inlined dispatch now; skip it if authored work will soon overflow regardless.

**LLP 1269.000:** No fundamental concerns. Explicit hostless desktop plan selection preserves plain mode, capability grants, named-host refusals, and fail-fast checks on unavailable presenter effects.

**Verdicts (confidence on 0–1 scale)**
- **LLP 1268.000:** Proceed (narrow bridge only) — Confidence: 0.65
- **LLP 1269.000:** Proceed — Confidence: 0.85
- **LLP 1270.000:** Withdraw — Confidence: 0.90
