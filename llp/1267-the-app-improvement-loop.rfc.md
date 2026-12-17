# LLP 1267: The app improvement loop

**Type:** RFC
**Status:** Draft
**Systems:** `apps/`, `defects/`, `issues/`, `llp/`, the agent driver, `exact verify`, `exact feedback`, the merge queue, the hourly lane
**Related:** LLP 1115, LLP 1172 (§2, P9, P16), LLP 1172.010, LLP 1177.004, LLP 1177.010 (W1, W4, W9), LLP 1194 (D2), LLP 1206, LLP 1207 (D1, D7, D8), LLP 1209, LLP 1209.007, LLP 1245 (D6), LLP 1263, LLP 1264, LLP 1266
**Scope:** Can building several apps at once, of deliberately different kinds, be turned into fixes to Exact that are each shown to work, at a known cost?

## Summary

Exact improves fastest when a real app is built on it and examined. LLP 1263, LLP 1264 and LLP 1266 each did this for one app. This RFC defines a **round**: several apps are built, examined through separate lenses, and reduced to failing witnesses; the failures are fixed, some through a child RFC; and each fix is accepted only when someone other than its implementer shows that it fails before, passes after, and that the app no longer needs its workaround.

**This RFC approves one round, Round 0, as a feasibility run** (§10). It makes no claim that rounds beat single-app ports, because those ports recorded no cost to compare with. Round 0 measures one outcome, the total cost for each distinct failure shown fixed, and the quantities a larger program would need. Whether rounds continue, their size and their stopping rule are written afterwards as LLP 1267.000.

Three rules carry the method:

1. **A finding is a failing witness.** Nothing is ranked until it fails on unmodified Exact by a command (§4.3).
2. **One acceptance procedure for every change,** run by someone who did not write it, on the tree that lands (§7).
3. **Examiners are measured before they are believed,** on planted defects and on pairs with no difference (§4.4).

## 1. A round

| Stage | Output | Done when |
|---|---|---|
| 0. Preflight | A list of what can run | Each platform has a working `exact` install, a device, a reference where one is needed, and the families the roles require; the workload is priced against the ceilings |
| 1. Slate | Briefs, frozen | Each brief names its kind, platforms, journeys and reference |
| 2. Build | Apps and build notes | Each journey is recorded as completed or blocked, with the reason |
| 3. Examine | Leads, then witnessed findings | Each lens has run with a complete receipt |
| 4. Catalog | One research LLP | Every finding has a severity, a standing and an owner, or is rejected with a reason |
| 5. Design | Child RFCs, for the clusters the owner selects | Each states its bars, withdrawal line and cost ceiling |
| 6. Review | Panel decisions; the owner's approval | Each RFC is approved, sent back or struck |
| 7. Implement | Branches | Each passes the gate with its witnesses |
| 8. Accept | A verdict for each change | §7's procedure has run |
| 9. Land | Commits on `main` | The witnesses pass on the landed commit |

A round examines one pinned revision of `main`. A later round's pin is taken only after the earlier round's changes have landed.

## 2. Roles

Each role is a separate agent session. A **family** is a model vendor.

| Role | Does | May not be |
|---|---|---|
| Conductor | Schedules the round, writes the catalog, brings decisions to the owner | Any other role in the round |
| Builder | Builds one app from its brief | An examiner of that app |
| Examiner | Runs one lens on one app | That app's builder, or of the builder's family |
| Author | Writes one RFC | Its verifier |
| Panel | Reviews the catalog and the RFCs, seats mutually blind | An author of what it reviews |
| Implementer | Implements one change on its own branch and worktree | Its reviewer or verifier |
| Reviewer | Reads the implementation; two reviewers, mutually blind, at least one of another family than the implementer | The implementer's session |
| Verifier | Runs the acceptance procedure | The change's author or implementer, or of the implementer's family |

Two families are enough to fill every role; three let the builders vary. The research LLP records which family held each role by opaque label. Which model a label names, and which machine a stage runs on, are operating notes kept outside this repository.

The conductor's judgment is the least checked here, so little rests on it. Counts are of witnesses, not of the clusters the conductor draws. The panel's first pass audits severity and whether each finding is new. The conductor decides no verdict: §7's table does.

## 3. The apps

### 3.1 Three kinds

Many ordinary apps and a few extreme ones find different things, and a slate needs both.

| Kind | What it is | What it tends to find | Its risk |
|---|---|---|---|
| **Ordinary** | An app of a common shape: lists, detail, forms, sign-in, settings | What most authors meet first: wrong guides, missing everyday features, tells in stock controls | The fifth one finds what the second did |
| **Stress** | One mechanism the beta's apps use, pushed along one axis to a stated multiple of their use | Cliffs: where time, memory or correctness stops scaling, and the design limits behind them | Findings no real app reaches |
| **Combination** | Mechanisms the beta's apps use, composed in ways they do not: a game in a list row, an editor in a sheet over a map, a form inside a pager | Ownership faults between subsystems, which single-mechanism tests pass by construction | Findings outside scope |

Ordinary apps set priority, because the frequency of a problem across them estimates how often an author will meet it. Stress and combination apps set depth: they reach the defects that later cost a redesign, and no number of ordinary apps reaches them. LLP 1263's findings came from one app that used capabilities in combination.

Two rules keep the extreme kinds useful:

- **A stress app states its axis and its multiple before it is built:** rows in a list at ten times the largest the beta's apps hold, text at the largest accessibility size in a right-to-left script, a session eight hours long, a hundred routes deep. A finding from it records the multiple at which behavior broke, its **margin**. A cliff at twice real use is urgent. A cliff at a hundred times is a note, and is not ranked above S2 on that evidence alone.
- **Both kinds are built only from mechanisms the beta consumes** (`rules/DEFERRED.md`). They push on what ships. They are not a way to reach what is deferred.

Which mix earns its cost is not known. Round 0 builds every kind and reports confirmed findings by kind and by lens (§10).

### 3.2 Briefs and references

A brief states the kind, the platforms, the journeys a user completes, the data and services involved, and the reference. It is written before building by a session that will not build it, and is frozen.

Only a **port** of a shipping app whose source builds has a full reference: the original, run through the same journeys. Paired comparison of speed, memory and appearance is made only there, and only on the platforms the original ships on. Every other app is judged without a pair: against the platform's guidelines and stock controls for fidelity (LLP 1115), against a bare app and thresholds frozen in the brief for performance, and against its source and brief for correctness.

### 3.3 Building

A builder works as an outside author does: from the public authoring guides, the CLI's help and the examples the guides name. Exact installs from a clone today, so the builder has the sources on disk; every file it reads is logged, and a read outside the guides, the help and the named examples is an authoring lead, because an outside author should not have needed it. It captures build notes with `exact feedback` as it works: each place a guide was wrong or silent, each workaround, each requirement dropped. Each journey ends as completed or blocked, and a blocked journey is the round's most direct evidence of a serious defect.

### 3.4 Where the apps live

A round's apps, references and tools live in the round's own repository at the pinned revision. The tree refers to an app by an opaque label, because a ported app's name is another product's. What enters the tree is a scrubbed fixture with its test.

## 4. Examination

### 4.1 Lenses

Each lens is one question, run by its own examiner, because an examiner given five questions answers the loudest.

| Lens | Question |
|---|---|
| Fidelity | Would someone who knows this platform notice it was not built by hand? |
| Performance | What does it cost above its reference and above a bare app, and where does it stop scaling? |
| Correctness | Does it do what its source says, through interruption? |
| Missing features | What did the brief require that Exact cannot express? |
| Authoring | Where did the guides, the diagnostics or the edit loop cost the builder? |

Presentation is judged platform by platform. Two platforms disagreeing is a finding only where the brief or a specification says the behavior is shared.

### 4.2 How each is run

**Fidelity.** Captures across the settings that change presentation: light and dark, the largest text size, right-to-left, and each size class the brief names, capped at the combinations the brief lists. For a port, a grader that does not know which capture is Exact's lists what a platform-literate person would notice. For other apps the examiner checks stock controls, metrics and the accessibility tree, read from outside the process, against the platform's own.

**Performance.** On physical devices (P16), with the harness's work separated from the app's as LLP 1172 §2 requires. That section's bars are set on one benchmark app and one phone, so they are not applied to a round's apps. A round measures overhead: the app above its reference on the platforms the original ships on, a bare Exact app above a bare platform app, and for a stress app the multiple at which a quantity stops scaling. Each comparison states in the brief, before any run, the direction that would be worse, the difference that would matter and the most pairs it will take; it is a lead when its interval lies wholly on the worse side of that difference, a finding when a second run agrees, and inconclusive when the pairs run out.

**Correctness.** Each journey driven from outside the process with real input, then again under interruption: backgrounding, termination and relaunch, rotation, a failing and reordering network, a deep link into each state. `exact verify` is run, and a check skipped on a platform in scope fails that platform's examination (LLP 1194 D2).

**Missing features.** A requirement a builder dropped shows only that one builder dropped it. The examiner reproduces it on unmodified Exact from a minimized source, tries the alternative the guides document, and names an owner: the app, a service, a guide or the framework. Only the last two are findings against Exact.

**Authoring.** The examiner repeats the builder's commands and confirms each note.

### 4.3 Leads and findings

An examiner first produces **leads**: observations with a capture or a measurement, each with a provisional severity. Leads stay in the round's repository and are not ranked. Reducing a lead to a witness is the dearest step of examination, so it is spent on leads at provisional S3 and above, up to the round's cap; the rest are listed with their captures.

A lead becomes a **finding** when it has a **witness** that fails on the pinned revision by a command: a test over a minimal fixture for correctness; a statement about geometry, the accessibility tree or pixels for fidelity; a named metric with its threshold over the shortest journey that shows it for performance; a guide or diagnostic fixture for authoring. The finding also keeps the original journey it came from, because a fixture can pass while the app still needs its workaround. A finding at S3 or above counts once an examiner of another family has reproduced it.

### 4.4 Calibration

One calibration app with its reference is kept in the round's repository, and defects are planted in copies of it, never in an app being measured. The planted set is written, by a session that does not examine, as mutations in the classes of `defects/defects.toml` (LLP 1207 D7) and of the defects `issues/closed/` records. An examiner receives planted builds unlabeled among real ones and never their source, which would be the answer key. Examiners also receive **null pairs**: the reference against itself, and one build timed against itself.

The round reports, for each lens and family, recall as found over planted with its 95% interval, and false alarms over null pairs with theirs. The sizes are stated with the result, and they bound what can be claimed: twenty planted defects show recall above 60% only if seventeen are found, and thirty clean null pairs are needed to bound false alarms below 10%. An examiner is replaced for failing calibration, never for finding little.

## 5. The catalog

The catalog is the round's research LLP: the journeys attempted, completed and blocked; the findings; the family labels; the calibration results; and the cost table.

| | Severity |
|---|---|
| S5 | Data loss, a crash, or a security or privacy fault |
| S4 | A journey cannot be completed, or a requirement of the brief cannot be built |
| S3 | A tell or a slowdown a user would notice in ordinary use; a feature met only by a workaround |
| S2 | Noticeable only under a particular setting, device or sequence; a stress cliff far beyond real use |
| S1 | Cosmetic, or measurable but not perceptible |

Findings that share a cause form a cluster, and every distinct trigger stays in it as its own obligation (LLP 1245). Whether a finding is new is decided against the pinned `defects/`, `issues/` and awaited tables by rules written before examination.

| Standing | Meaning |
|---|---|
| `fix` | A defect with one evident repair that changes no table and nothing an author writes |
| `rfc` | The repair needs a design choice, a new mechanism or a change to what an author writes |
| `deferred` | `rules/DEFERRED.md` defers it; recorded with its count |
| `platform` | The platform's own behavior |
| `fixed-on-main` | Its witness fails on the pin and passes on current `main` |
| `rejected` | Not reproduced, wrongly expected, or owned by the app or a service |

Most findings should be `fix`. `main` moves by hundreds of commits a day, so each witness is run again on current `main` before any work on it starts. The owner selects which `rfc` clusters proceed, up to the round's cap, before any RFC is written.

## 6. Design and review

A child RFC states, before review: the findings it closes; its bars, each a measurement an acceptance run can make without asking what was meant; its withdrawal line; its cost ceiling in source lines, bytes added to an app that does not use it (zero, by P9) and any check it adds; and the seeded mutations its checks must refuse (W1). Every change, on either path, names its implementer, the beta app or game that consumes it, and a date (`rules/RULES.md`, Scope).

The panel reads the catalog first, for the witnesses, severities, standings and novelty, then the RFCs together, each seat blind to the others. A concern one seat raises alone goes to a second seat. An RFC gets at most three review rounds and then goes to the owner as a decision. The conductor brings the round to the owner as one brief; a line that builds outside the beta's scope is approved as a named trade or waiver.

## 7. Acceptance

Every change, a one-line fix or an RFC, is implemented on its own branch as a thin slice first (W4), with its witness seen to fail before the repair (W1), read by two reviewers working apart, at least one of another family, and then accepted by a verifier. A fix loop gets three rounds; after that the piece is made smaller with its obligations kept (W9).

The verifier works in two parts, because measurement needs blinding and verification needs the source.

**Measured, with build labels randomized:** the two builds are current `main` and the branch merged onto it.

1. Every trigger of the cluster fails on the base and passes on the candidate.
2. The original journey completes on the candidate with the app's workaround removed.
3. For an RFC, each bar, by the method of §4.2.

**Verified, with the source:**

4. Each seeded mutation makes its check fail.
5. The selected gate passes and the ratchets on hello's size, launch and web bytes hold.
6. Cost is within the ceiling.

| Verdict | When |
|---|---|
| **Keep** | Every step passes on every platform the change names |
| **Revise** | A step fails and the verifier names the change that would fix it; at most twice |
| **Withdraw** | The withdrawal line is crossed, the cost exceeds the ceiling, or the finding proved wrong |
| **Unresolved** | A step could not be run, or stayed inconclusive, after two retries |

Only Keep lands. Votes do not turn an inconclusive measurement into a Keep. A withdrawn or unresolved change is not landed, spending on it stops, and its record keeps what was measured; its findings stay open.

A kept change goes to the merge queue with `scripts/queue submit`. The queue merges with whatever `main` then is, so Keep is provisional until steps 1 and 2 pass again on the landed commit. If they do not, the finding reopens and the change is fixed forward by the session that landed it. The round's apps are outside the hourly lane's sight, so the round re-drives the affected journeys itself after landing.

A claim that a change made building easier is not accepted from one builder's notes. It is measured by the agent benchmark's method, matched sessions on a fixed model and fixed prompts (LLP 1172 §2; LLP 1177.004), and Round 0 makes no such claim.

## 8. Scope and cost

- **`rules/DEFERRED.md` binds every change a round produces.** A round app is not a consuming product and widens no scope.
- **A round has ceilings set before it starts,** and reaching any one of them at any stage stops spending and goes to the owner.
- **The round's device runs take no slot** from the lanes that qualify the beta's apps and games.
- **The round's tools stay in its repository:** the blind grader and its pairs, the paired timing harness, the calibration app and its planted variants, and the cost table. One that should become part of Exact is proposed by its own RFC.
- **Measurements name their conditions:** device, OS version, build flavor and revision.

## 9. What is not decided here

The size of a slate, the mix of kinds, the number of rounds and the stopping rule belong to LLP 1267.000, written from Round 0's readings. Two constraints on that rule are fixed now. It ends optional exploration only and closes no open obligation. And it counts new confirmed witnesses on a revision that contains every earlier landing, with attempted, completed and blocked journeys reported apart, since the journeys a serious defect blocks are the ones a completion count would hide.

## 10. Round 0

**Order.** One journey of one app on one platform goes through every stage, calibration included, before anything widens. What that first pass costs sets the plan for the rest.

**Size.** Four apps: two ordinary ports whose source builds, a stress app and a combination app. The web, iOS and Android, as preflight finds them runnable. At most three journeys an app and four setting combinations a journey.

**Ceilings.** Ten working days. Two child RFCs. Ten fixes. Thirty witnesses. Forty device hours. A model spend the owner sets when approving this document; the round does not start without it.

**The outcome it reports.** Total cost, with tools, calibration, retries and withdrawn work all charged, for each distinct failure in the beta's scope that was new to the record, kept under §7, and still passing on the landed commit.

**What else it records.**

- Cost by stage, with one-time tooling separated from per-round spend.
- Leads, findings and confirmed findings by lens, by platform and by kind of app.
- Recall and false alarms by lens and family, with their intervals and sizes.
- Journeys attempted, completed and blocked.
- Verdicts by path, and every case where the landed commit disagreed with the accepted one.

**No waivers.** Round 0 lands nothing outside the beta's scope; such findings are recorded `deferred`.

**When it stops early.** Preflight finds no platform with a working install, a device and two families. Or the first journey's pass through every stage costs more than a fifth of any ceiling. Either way the round reports what it measured and LLP 1267.000 is written from that.

**What would count against continuing.** No kept change. Or every confirmed finding already in the record. Or examiners whose false alarms on null pairs exceed their findings on the apps. These are for the owner to weigh with the cost; Round 0 is too small to set a threshold on any of them.

## 11. Decisions

| | Question | Decision | Reason |
|---|---|---|---|
| D1 | Is a round app the consuming product `rules/RULES.md` requires? | No. A change names a beta app or game, or carries an approved trade or waiver. | Treating an experiment as a consumer would let any round widen scope. |
| D2 | Where do a round's apps live? | In the round's repository; only scrubbed fixtures enter the tree. | The tree and the hourly lane do not grow with every round, and other products' names stay out. |
| D3 | When is a change accepted? | Before landing, as the branch merged onto current `main`, and confirmed on the landed commit. | A withdrawal is a deleted branch, and the verdict describes what landed. |
| D4 | Which platforms? | The web, iOS and Android. | The beta's platforms. |
| D5 | Which apps are ported? | The owner picks, from originals whose source builds. | A binary cannot be measured against. |
| D6 | How much may a round spend? | Ceilings set before it starts (§8, §10). | A share of lanes cannot be checked and leaves the total unbounded. |
| D7 | How many rounds does this approve? | One, as a feasibility run. | Every number for later rounds is unmeasured. |
| D8 | Ordinary apps or extreme ones? | Both, as three kinds (§3.1); the mix is set from Round 0's yield by kind. | They find different defects, and which earns its cost is not yet known. |
