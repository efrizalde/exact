# LLP 1192: Unified stateful data actors, the collection vertical slice, storage bake-off, and JavaScript SDK readiness

**Type:** RFC
**Status:** Draft, 2026-11-25
**Systems:** `engine/api/`, `engine/wire/`, `data/actor-api/`, `store/`, `loader/`, `data/`, `js/admit/`, `web/`, `apple/`, `explore/`
**Governs:** `engine/wire/tables/actor_v2.toml`, `engine/wire/src/budget.rs`, `data/actor-api/`, `js/admit/`, `loader/src/lib.rs`
**Related:** LLP 1172 (P1, P2, P3, P5, P9, P11, P12, P13, P14, P16), LLP 1172.000, LLP 1172.003, LLP 1172.005, LLP 1172.006, LLP 1172.008, LLP 1172.009, LLP 1172.016, LLP 1172.017, LLP 1172.024, LLP 1172.026, LLP 1172.026.004, LLP 1172.026.004.000, LLP 1172.026.004.001, LLP 1177, LLP 1177.010, LLP 1177.023, LLP 1185, LLP 1185.000, LLP 1185.002, LLP 1191, LLP 1193, LLP 1194, LLP 1203, LLP 1203.000, LLP 1207

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1192/stateful-actor-wire-v2` | `data/actor-api/` and generated table `engine/wire/tables/actor_v2.toml` govern stateful data actors with stream sequencing, credit bounds, `DecodeBudget`, ordering keys, durable `op_id`/`Unknown` recovery, cancellation at `Engine::deliver`, and binary transferable framing (D1). | — | unmeasured |
| `1192/collection-vertical-slice` | Retired (`store/collection-slice/` is retired per LLP 1207 D4): effective-row overlay and durable outbox moved above the collection into `sync/` (LLP 1203 D1; in-engine versions superseded), rekey on confirmation is not needed while keys are drawn on the client (LLP 1203.000), secondary orders and counted prefixes are not owed by `store/collection` (LLP 1203 D1), and the resident bound and `Overflowed` state are deferred with no beta app consumer (D2). | — | unmeasured |
| `1192/web-storage-bakeoff-gate` | Retired (superseded by LLP 1207 D4): Exact's own byte store ships on every platform behind `store/api` (browser Format 1 on web, native Format 2 on devices), with `store/sqlite` kept only as the native measurement yardstick and power-cut rig arm (D2). | — | unmeasured |
| `1192/guarded-js-sdk-admission` | `js/admit/` enforces a total `(origin × position × guard)` table amending `LLP 1172.005 E17` (admitting granted `E14` deterministic globals under read-marking, build-refusing ungranted app nondeterminism and unknown syntax, trapping unproved `node_modules` foreign globals), paired with bounded ≤ 4 MiB streaming uploads (D3). | — | unmeasured |
| `1192/os-suspension-and-flush-safety` | iOS `ActivePrewarm=1` gates pre-UIKit work, store-owner shutdown releases all App Group SQLite `-shm`/`flock` locks cleanly before suspension, strict preconnect transmits zero HTTP bytes prior to `Store::commit(..., Durability::Strict)` returning `Ok`, and Web Locks enforce total ordering (D4). | — | unmeasured |

## Summary

Three parts of exact3's data architecture currently move on uncoordinated seams (`LLP 1185.002`):

1. **Unreconciled worker and actor contracts:** `LLP 1172.026` assumes two web workers (Worker 1 running app source code and sockets; Worker 2 running the Collection Engine and OPFS byte store), whereas `LLP 1177.023` builds a stateless serial web worker (`engine/wire/tables/call.toml` v1) refusing stateful modules and streams until its §5.1 actor contract exists — while the planned native JS carrier (`js/runtime/`, not yet in the tree; `js/` currently holds only `js/value/`) also awaits §5.1. Meanwhile, `LLP 1177.023` measured 4.6 ms of main-thread JSON argument encoding at 8.4M UTF-16 units, violating `LLP 1172.005 E7`'s 2 ms budget.
2. **Bottom-up web storage ahead of consumers:** `store/web/src/` (5,499 lines; ~7,264 lines across `store/web`, `store/web-host`, and `store/reader`; 58.8/64 KiB Brotli) implements custom OPFS LSM Format 1 with zero callers above `store/`, while off-commit-checkpoint SQLite over `opfs-sahpool` already cleared the slow Android phone commit bar and native hosts stay on SQLite (`LLP 1185.002 D2`). Three collection semantics remain unbuilt (`LLP 1185.002 D1`): pending outbox writes did not propagate into derives/counts/results, optimistic forms covered `insert` only (not `patch` or `remove`), and realistic boards drive ~40 secondary indexes (~64 key rewrites per drag).
3. **Ecosystem and OS lifecycle traps:** Pure-JS backend client SDKs routinely fail static global bans on guarded feature probes (`typeof window !== "undefined"`), uploads above 64 MiB hit eager buffering, and mobile hosts face iOS `ActivePrewarm=1`, App Group `0xdead10cc` terminations (including SQLite `-shm` locks and `data/src/lib.rs:56-72` `flock`), 30–100+ ms flash sync send latency, and Web Lock AB/BA deadlocks (`LLP 1185.002 D3–D4`).

This RFC establishes four buildable decisions (**D1–D4**), stages the Collection Engine slice cleanly (`S2a` → `S2b` → `S2c`) right behind a minimal `§5.1` actor seam + `DecodeBudget`, and fixes every wire-authority, store-owner, and suspension boundary.

## 1. Decisions (D1–D4)

### D1. Version 2 Stateful Data-Actor Contract (`engine/wire/tables/actor_v2.toml` + `data/actor-api/`)

#### Design

Keep the three execution roles strictly separated (P12 — one owner per process):
- **Stateful JS module actor (`LLP 1177.023 §5.1`):** Web Worker 1 (`trials/worker-carrier` → production worker) and the planned native JS carrier (`js/runtime/`, `LLP 1172.006`, when landed — never a blocker for S1 or S2).
- **Account-partition store/collection actor (`store/collection/`; the earlier `store/collection-slice/` crate is retired per LLP 1207 D4):** owns durable collections per `(app_handle, account_partition_id, account_partition_epoch)` (Worker 2 on web; store thread on native), with the outbox and effective-row overlay placed above the collection in `sync/` (LLP 1203 D1).
- **`engine/carrier` (`LLP 1172.005 E20`):** remains the session-scoped native subprocess answering one session's `deliver` calls and ending with the session.

Fix the shared actor contract in **`data/actor-api/`** (W3) and add a separate generated wire table **`engine/wire/tables/actor_v2.toml`** (`version = 2`, leaving `engine/wire/tables/call.toml` v1 untouched; `LLP 1177.023 §6`). S1 also defines the workspace's single **`DecodeBudget`** interface inside `engine/wire/` (reused by `LLP 1193 S4` for `game/store/` and `studio/server/`, P11) with explicit defaults: `max_bytes = 16_777_216`, `max_text = 4_096` (from `call.toml` v1), `max_alloc_bytes = 16_777_216`, `max_items = 67_108_864`, `max_depth = 64` (matching `plan/src/bytes.rs`).

1. **Identity, generation, and fencing (consuming `LLP 1191 S0` `InstanceKey`/`Owner` & `LLP 1185.000 D4.2`):**
   - Preserve distinct authorities: `carrier_generation` (transport lifetime), UI `InstanceKey` / `Owner` (`LLP 1191 S0`), `account_partition_epoch` (single writer: the account/session partition owner on sign-out, broadcast to sibling tabs via `BroadcastChannel` + persisted epoch check on web and Darwin/`NSFileCoordinator` on Apple; `LLP 1172.009 E15`), and runner-minted `DurableOpId` (`LLP 1172.005 E11` `Durable` capability class).
   - Stateless one-shot modules remain strictly isolated (fresh execution realm per call, zero imports/effects; `LLP 1177.023 §5.2`); stateful actors opt in explicitly in their declaration.
2. **Stateful wire protocol v2 (`engine/wire/tables/actor_v2.toml`):**
   - Define frames for: stream open/resume (`stream_id`, monotonic `seq: u64`, `resume_cursor`), `Credit { stream_id, delta_items, max_bytes }` backpressure (bounding queued deltas and memory independently of frame rate), `Delta { stream_id, seq, ordering_key, shape_id, bytes }`, `StreamEnd { stream_id, outcome }`, actor `Prepare { op_id, target }`, and `Ack { op_id, fate }`.
   - Enforce duplicate (`seq ≤ last_seq`) drop, gap (`seq > last_seq + 1`) refusal/resync, per-frame `VersionDisagreement` refusal on version mismatch (never retiring a healthy carrier on an unauthenticated version byte), actor restart/resume from persisted cursor, and `DecodeBudget` on every decoded frame.
3. **Two-stage strict effect issuance and indeterminate storage recovery (`store/api/src/lib.rs:168`):**
   - Every operation declares one effect class: `ReadOnly` (safe to cancel/retry), `RelaxedWrite` (applied optimistically in memory, reverted on definite failure; `LLP 1172.009 E4`), or `StrictDurable` (carrying `(DurableOpId, attempt_id)` and idempotency/recovery descriptor).
   - **Exact strict sequence (no circular gating):**
     1. Accepted engine turn releases a local journal intent (and optional preconnect intent via `Engine::take_work` → `Loader::pump` for HTTP declared sources, or actor `Prepare`, transmitting zero HTTP bytes).
     2. Partition store strictly commits the outbox record (`store/api::Store::commit(..., Durability::Strict)` returns `Ok`).
     3. Strict acknowledgement authorizes the external network/actor attempt with `(DurableOpId, attempt_id)`.
   - **Definite refusal vs. indeterminate commit:** Pre-commit refusal leaves the outbox absent and cleanly reverts optimistic state. Because `store/api::Store::commit` (`store/api/src/lib.rs:168`) permits a host failure to leave a batch wholly present or absent, any host commit failure refuses further commits on that handle, triggers reopen + reconciliation (`LLP 1172.026.004 §2`), and records fate `Unknown(op_id)` rather than blind retry or silent revert. Durable outcomes persist in the partition store independently of UI delivery (`LLP 1172.005 E11, E12`).
4. **Ordering keys, cancellation, binary framing, and door-backed Worker-1 → Worker-2 passthrough (`LLP 1172.026 §3.1`):**
   - Operations and deltas carry `ordering_key` (default serial actor queue; independent resources may declare distinct keys). Cancelling a UI owner revokes delivery at `Engine::deliver` (`StaleGeneration` / `OwnerGone`), never mid-transaction inside the store; in-flight transactions obey D4.2's store-owner shutdown protocol.
   - Replace main-thread JSON argument/reply encoding with `plan::Value` binary wire framing via zero-copy `ArrayBuffer` transfer on web and owned slices on native. Arguments above 64 KiB stay worker-born or handle-referenced so main-thread encoding stays within `LLP 1172.005 E7`'s **≤ 2 ms** budget.
   - **Door-backed passthrough (no capability leaves the engine door, `model/src/protocol.rs:88`, `LLP 1177.023 §2`):** The opaque capability stays strictly at the engine door. When an accepted intent authorizes a stream, the door registers a generated `(correlation, grant_id)` binding `(account_partition_id, account_partition_epoch, carrier_generation, permitted_shape_id, stream_id)`. Worker 1 sends only `(correlation, grant_id, stream_id, seq, shape_id, account_partition_epoch, bytes)` to Worker 2 over `MessageChannel`. Worker 2 verifies `grant_id`, current `account_partition_epoch` (fencing stale post-sign-out deltas before any store write), `DecodeBudget`, `Value::conforms`, and list-maximum bounds (`LLP 1172.024 V4`), commits, and returns a commit receipt keyed by `correlation` for capability lookup at `Engine::deliver` (`E11`/`E12`).
5. **Hostless explorer schedules:**
   - Every stateful actor passes 11 hostless `explore/` schedules: (1) refusal before issuance sends nothing, (2) crash/drop after durable write yields `Unknown`, (3) indeterminate `Store::commit` triggers reopen/reconcile, (4) read-after-write ordering per key, (5) UI owner cancellation mid-transaction preserves store integrity, (6) sign-out fences stale-epoch passthrough (commits nothing), (7) bfcache suspend/resume delivers one terminal outcome, (8) duplicate/gapped/forged-grant stream frames, (9) full credit queue backpressure, (10) actor restart + `VersionDisagreement`, and (11) an OS/OPFS handle finishing open after carrier retirement closes immediately before returning.

---

### D2. Freeze standalone `store/web` Format 1 tuning; stage the Collection Slice (`S2a–S2c`) and symmetric bake-off

#### Design

1. **Freeze standalone Format 1 micro-optimizations** until S2 and S5 report.
2. **Staged Collection Engine vertical slice (`store/collection-slice/` retired per LLP 1207 D4; `store/collection/` is the single collection crate):** The earlier `store/collection-slice/` crate is retired. Effective-row overlay and the durable outbox relocated above the collection into `sync/` (LLP 1203 D1; the in-engine versions are superseded); rekey on confirmation is not needed while keys are drawn on the client (LLP 1203.000); secondary orders and counted prefixes are not owed by `store/collection` (LLP 1203 D1: one order a collection, no many-index engine inside it); the resident bound and its `Overflowed` state are deferred with no consumer among the beta's apps (`rules/DEFERRED.md`). Atomic follower-cursor batches with ordered delta coalescing are held in `store/collection`. The original S2a–S2c breakdown is kept below for context:
   - **S2a (thin slice against in-memory reference, W4):** One windowed collection, one sort order, insert-only durable outbox, verified differentially against `LLP 1172.026`'s in-memory reference over `store/api::Store` (`store/api/src/lib.rs:157,179`).
   - **S2b (full collection semantics):** Add `patch`, `remove`, stable-identity rekey on `tx.confirm(op, row)` (effective rows `confirmed_row ⊕ ordered_outbox_ops` propagated into windows, lookups, derives, counts, and secondary indexes), counted prefixes, atomic follower-cursor commits (`LLP 1172.026 §3.2`), and explicit **`Overflowed { bound, actual }`** semantics (freezes RAM admission, preserves last complete window snapshot, reports `Overflowed` loudly in `state`, refuses unbounded resident-only scans until compacted below `bound`, and supplies `bound` automatically to `LLP 1194 D2`'s termination check).
   - **S2c (workloads & two-worker web integration):** Drive **BOTH** realistic workloads end to end across native SQLite and web Worker 1 ↔ Worker 2: (a) a **64,000-row chat transcript** and (b) a **10,000-row filtered, draggable issue board with 40 declared secondary indexes** (~64 key rewrites/drag). `r-<hash>.mjs` (`LLP 1191`) stays on document controls/router; Worker 1 + Worker 2 emit coalesced window-diff receipts through `Engine::deliver`.
3. **Pre-registered symmetric web storage bake-off on physical hardware (S5):**
   - Benchmark **`store/web` Format 1** against a **trimmed `SQLITE_OMIT_*` wasm build over `opfs-sahpool`** (omitting FTS, R-Tree, JSON1, triggers, virtual tables, `ANALYZE`, off-commit WAL checkpoint) on **both** S2c workloads on a pinned physical mid-range Android test device (recorded by model + OS build in the trial report) plus desktop Safari, Firefox, and Chrome.
   - Pre-register **six symmetric metrics with explicit thresholds (W9):**
     1. Delivered Brotli closure (Format 1: **≤ 64 KiB**; trimmed SQLite wasm: **≤ 280 KiB**, lazy-loaded ONLY for apps declaring persistent collections — 0 B for stateless/static apps),
     2. Cold worker startup & wasm compile time (**≤ 150 ms** on pinned Android device),
     3. Initial sync fill time for **250,000–1,000,000 rows** (**≤ 2.5 s** for 250k rows on pinned Android device),
     4. Catch-up window read p95 (**≤ 12 ms**) and frame-drop rate under live sync + **40-index board drags** (tolerance **±10%** for "matches"),
     5. **Two-tab coordination and tab-handoff latency (`LLP 1172.009 E7`, `LLP 1185.002 D1`, ≤ 100 ms handoff)** proving exclusive `opfs-sahpool` handles transfer cleanly without deadlock,
     6. Maintenance complexity and crash-recovery surface (source lines + 100% pass on shared `store/faults` crash suite).
   - **Decision rule:** Keep Format 1 if it passes all 6 gates without needing Format 2 under 40-index churn AND matches (within 10%) or beats trimmed SQLite on metric 4. Adopt trimmed SQLite over `opfs-sahpool` (formally superseding `LLP 1172.026.004` S1/S8/S9 and amending `LLP 1172.026 §1.3`) ONLY if it passes all 6 gates AND beats Format 1 by > 10% on metric 4 or avoids a Format 2 rewrite. If neither passes all 6 gates, adopt neither and record the blocking gap. Document browser durability boundaries explicitly (`LLP 1172.026.004.001 U6`).

---

### D3. Guarded-global JS SDK admission (amending `LLP 1172.005 E17`), streaming uploads, and mixed-app parity

#### Design

1. **Dedicated JS/TS static admission crate (`js/admit/`, amending `LLP 1172.005 E17`):**
   - Separate JS/TS bundle analysis from `contract/analyze/` (`.ct` ASTs only). Pre-bundle module-graph provenance tags every module as **app-authored (`app.ts`/project source)** or **third-party (`node_modules`)**.
   - A browser name is local only at a declaration or reference resolved to that binding in a fully parsed origin segment. Keep checking unresolved references, including uses of that name in another scope.
   - Resolve `crypto` in the complete emitted module because a dependency can declare the binding and the app can read it. Only declarations, resolved references and export names pass as local data. Apply the grant table to each free reference at its own origin.
   - Apply app rules to unmapped code. When a refusal falls inside a generated helper in the unmapped bundle prefix, report the helper name and bundle line.
   - For standalone TypeScript, skip parsed type annotations before checking runtime expressions. An array type such as `unknown[]` performs no lookup. A `number` annotation cannot prove a key is numeric at runtime.
   - Admit numeric member keys in both origins when the emitted JavaScript proves the key is a number (LLP 1192.000).
   - Refuse `import.meta` before web or native publication. App logic has no module URL. Pass the URL as an argument or use an explicit configured URL.
   - Enforce a **total classification table** aligned with `LLP 1172.005 E14` (`crypto.getRandomValues`/`randomUUID` and declared host grants work in both app and dependency code under host read-marking, `data/src/crypto.rs:156,183`):

| Origin | Position | Recognized guarded probe (`typeof x`, `"k" in globalThis`, false platform branch) | Granted `E14` deterministic global (`crypto.getRandomValues`/`randomUUID`/`subtle.digest(...)`, granted clock/timers) | Ungranted nondeterminism (`Date.now` without grant, `Math.random`, `setInterval`) or foreign host global (`window`, `document`, `process`) | Residual / dynamic (`globalThis[expr]`, indirect `eval`, builtin import, unknown syntax) |
|---|---|---|---|---|---|
| **App-authored** | Top-level | Admitted (dead-stripped) | Bridged under host read-marking (`E14`) | **Build-refused** | **Build-refused** |
| **App-authored** | Inside reachable function | Admitted (dead-stripped) | Bridged under host read-marking (`E14`) | **Build-refused** | **Build-refused** |
| **`node_modules`** | Top-level | Admitted (dead-stripped) | Bridged under declared grants (`E14`) | **Build-refused** | **Build-refused** |
| **`node_modules`** | Inside function | Admitted (dead-stripped) | Bridged under declared grants (`E14`) | **Admitted as lazy runtime trap** (`ExactForbiddenGlobalError`) | **Build-refused** |

Native app builds check the emitted module for uses of `Intl` (LLP 1172.005 E14).
The stateless app carrier has no locale catalogue. Before emitting app bytecode,
reject reads of the global and direct calls to `toLocaleString`, `toLocaleDateString`
and `toLocaleTimeString`. Name the use and point to Contract's `formatNumber` and
`formatDate`. Apply the same rule to standalone test entries. A local binding
named `Intl` and a bare `typeof Intl` probe need no catalogue. Reading
`typeof Intl.NumberFormat` evaluates `Intl` and requires it.

The `timers` grant is for stateful actors (LLP 1209.001 D1). Native builds and `exact test` reject it on a stateless app entry even if the code never calls `setTimeout`. Mobile and strict preview checks point to the grant declaration. A Contract task can schedule a delayed action with `after(ms, action)`.

A `net.fetch` grant cannot enable `fetch` in a stateless TypeScript source (LLP 1209.001 D1). Check and build warn at the `app.ts` grant declaration and direct the author to declare a Contract `source` with a `url` (LLP 1162.001). Omit the warning for a grant that covers a declared source's origin or that a native module operation in use requires.

The Ibex host also provides `crypto.subtle.digest`. A direct call (including optional chaining and static member chains, matching `crypto.randomUUID()`) under the `crypto.random` grant uses the same classification as `crypto.randomUUID()`. The grant leaves aliases of `crypto.subtle` and other methods unavailable.

2. **Hourly third-party SDK matrix:**
   - Run an offline/local-server matrix in the hourly lane verifying schema-validation libraries and representative pure-JS realtime/REST/auth client SDKs (`LLP 1172.005 E17` acceptance targets) on web workers immediately, extending to native JS carriers once `js/runtime/` lands (never blocking S1/S2).
3. **Streaming uploads lifting the 64 MiB ceiling (`loader/` + `web/src/{resource.rs,mutation.rs}`):**
   - Stream from `doc:/` file handles on native and `Blob`/`File`/`FormData` on web (with chunked range/multipart fallback where `fetch` `ReadableStream` request bodies are unsupported), enforcing **≤ 4 MiB in-flight memory** per upload (distinct from `LLP 1193`'s 4 MiB Studio JSON cap).
4. **Build-time mixed Rust+TypeScript parity:**
   - `data/src/mixed.rs:146-162` already enforces disjoint runtime ownership; emit `RUST_SOURCES` once from the build manifest into shared metadata consumed identically by native and web emitters, and gate CI with a test proving web-only builds of mixed apps never fetch or link any native JS engine archive.

---

### D4. OS launch, store-owner suspension shutdown, durability-latency overlap, and HTTP/2 pooling

#### Design

1. **Gate pre-UIKit launch work on `ActivePrewarm=1` (`LLP 1172.003 E3`, `LLP 1172.009 E3`):**
   - At statement 1 of iOS `main`, inspect `ProcessInfo.processInfo.environment["ActivePrewarm"] == "1"`. Under prewarming, run zero network requests, zero Keychain reads, zero store writes, and zero non-`prewarmSafe` native module boot hooks (`LLP 1172.008 E1`). Start route preloads and Keychain reads on scene connect or `willFinishLaunching`.
2. **Store-owner suspension shutdown (`0xdead10cc` prevention, `LLP 1172.009 E13` step 10 & Q8):**
   - One **store owner** mediates all App Group handles (closing **all** SQLite connections — releasing `-shm` locks — AND migrating the `try_lock` callers at `data/src/documents/kept.rs:211` and `data/src/secrets.rs:159` onto short-lived `NSFileCoordinator`-bounded or per-transaction locks released before suspension).
   - **Shutdown state machine:** On `sceneDidEnterBackground` (app) or `NSProcessInfo.performExpiringActivity` (app extension): (a) stop admitting new transactions, (b) finish or safely interrupt any active transaction within the granted lifetime, (c) close every SQLite connection and file descriptor through the store owner, and (d) record unresolved fate as `Unknown` for reopen reconciliation. Distinguish ordinary background, expiration deadline, and sudden process kill; tests MUST assert both **0 open App Group locks** AND **acknowledged-write survival with 0 torn commits**.
   - Propagate committed store generations across processes/tabs via Darwin notifications + `NSFileCoordinator` marker (Apple), `BroadcastChannel` + monotonic epoch (web), and `ContentProvider`/broadcast + WAL notification (Android). The M3 update store (`LLP 1193`, `LLP 1172.014`) shares this App Group lock rule.
3. **Overlap network setup with strict outbox flush (`loader::Transport::preconnect`, `LLP 1172.009 E15`):**
   - Add `Transport::preconnect(target)` to `loader/src/lib.rs` (driven by an `engine/api` preconnect intent via `Engine::take_work` → `Loader::pump` for HTTP declared sources, distinct from `actor_v2.toml`'s actor `Prepare`). On turn acceptance for a `StrictDurable` send, overlap DNS, TCP, TLS, and in-memory serialization concurrently with `store/api::Store::commit(..., Durability::Strict)` (`F_FULLFSYNC` on Apple). **Zero HTTP request bytes (headers or body)** may be written to the socket until `Store::commit(..., Durability::Strict)` returns `Ok` on every host.
4. **Deterministic Web Lock ordering & 2-pool HTTP/2 experiment:**
   - Require release-before-acquire or total lock-id ordering on all Web Locks with multi-tab `explore/` schedules.
   - Run the bounded lossy-LTE (1–2% loss, 60 ms RTT) experiment comparing 1 shared pool vs. 2 pools per origin (1 API/control + 1 media, max 2 connections); adopt 2-pool (formally amending `LLP 1172.000 E1`) only if API TTFB p95 drops > 25 ms while cold launch L2 stays within 5 ms.

## 2. Implementation order and ceilings (`LLP 1177.010`)

New directories add `pieces.toml` rows and update `**Governs:**` in the commit that creates them. Every slice begins with failing checks and seeded faults (W1/W6):

| Slice | Deliverable | Primary crates & W2 ceiling | Exit gate & W10 numeric count law |
|---|---|---|---|
| **S1** | `DecodeBudget` in `engine/wire/` (≤ 120 lines, reused by `1193 S4`) + `data/actor-api/` (≤ 350 lines, W3) + `engine/wire/tables/actor_v2.toml` + binary transferable framing + 11 hostless explorer schedules | `data/actor-api/`, `engine/wire/`, `engine/api/`, `explore/` | All 11 explorer schedules pass; W10 (8 KiB vs. 64 KiB payloads): `bytes_copied ≤ 1 × payload`, `allocs ≤ 2`; W10 (8, 64, 512 open streams): per-`Delta` map lookups ≤ 2, `queued_bytes ≤ granted_credit`, `resume_steps ≤ deltas_after_cursor`, seeded excess fails; main encode ≤ 2 ms (`E7`) |
| **S2a** | Retired (`store/collection-slice/` retired per LLP 1207 D4): single-order windowed collections live in `store/collection/`; durable outbox moved above the collection into `sync/` (LLP 1203 D1) | — (retired) | Superseded by `store/collection/` and `sync/` checks |
| **S2b** | Retired (`store/collection-slice/` retired per LLP 1207 D4): outbox and effective-row overlay moved into `sync/` (LLP 1203 D1; in-engine versions superseded); rekey unneeded with client-drawn keys (LLP 1203.000); secondary orders and counted prefixes not owed by `store/collection` (LLP 1203 D1); resident bound and `Overflowed` deferred (`rules/DEFERRED.md`); atomic follower-cursor coalescing held in `store/collection/` | — (retired) | Atomic follower-cursor coalescing checked in `store/collection/tests/`; remaining behaviours relocated or deferred |
| **S2c** | Worker-1 ↔ Worker-2 door-backed channel + 64k-row chat AND 10k-row 40-index board workloads on pinned Android phone + desktop (`store/collection-slice/` retired per LLP 1207 D4; 40-index secondary orders are not owed by `store/collection/` per LLP 1203 D1) | `web/` (`store/collection-slice/` retired) | Stale-epoch/forged-grant passthrough commits 0 rows; 60 fps scroll during catch-up on pinned Android phone |
| **S3** | OS lifecycle & durability hardening (`ActivePrewarm=1`, store-owner shutdown closing SQLite `-shm` + `kept.rs`/`secrets.rs` `try_lock`, `loader::Transport::preconnect`, Web Lock ordering) | `apple/`, `store/`, `data/`, `loader/`, `explore/` | Suspension test verifies 0 open locks AND 0 torn/lost acknowledged commits; preconnect fault seed fails `Store::commit` and asserts 0 HTTP bytes written on every host; `ActivePrewarm=1` makes 0 network/Keychain calls |
| **S4** | `js/admit/` (≤ 500 lines, total `E17` table) + hourly web SDK matrix + ≤ 4 MiB streaming uploads (`loader/`, `web/src/{resource.rs,mutation.rs}`) + `RUST_SOURCES` manifest parity | `js/admit/`, `loader/`, `web/`, `data/` | `E17` SDK targets admit & run deterministically on web worker; 128 MiB upload holds ≤ 4 MiB RAM; web build of mixed app pulls 0 native JS archive |
| **S5** | Symmetric physical-device bake-off (`store/web` Format 1 vs. trimmed `SQLITE_OMIT_*` wasm over `opfs-sahpool` with two-tab `E7` check) + 2-pool HTTP/2 reading | `trials/`, `store/web/` | Pre-registered 6-metric table with explicit thresholds recorded; decisive keep, retire, or block ruling |

## 3. Amendments and cross-RFC couplings

- **Relationship to `LLP 1185.002`:** Turns `LLP 1185.002` D1–D4 into buildable staged contracts with symmetric bake-off gates.
- **Sibling amendments (landed with each governing slice):**
  - `LLP 1177.023 §6`: adds generated `engine/wire/tables/actor_v2.toml` without mutating v1 `call.toml`.
  - `LLP 1172.005 E17`: amends admission with the total `(origin × position × guard)` table (admitting lazy runtime traps inside `node_modules` functions while refusing unknown syntax and ungranted app nondeterminism).
  - `LLP 1172.009 E13` step 10 & Q8: closes App Group locking via store-owner shutdown + cross-process epoch notifications.
  - `LLP 1172.026 §1.3` & `LLP 1172.026.004` (`S1`/`S8`/`S9`): conditionally superseded ONLY if S5's symmetric decision rule selects trimmed SQLite wasm.
  - `LLP 1172.000 E1`: conditionally amended ONLY if S5's lossy-LTE experiment clears the 2-pool bar.
- **Cross-RFC couplings:**
  - `LLP 1191 S0, D2`: consumes `InstanceKey`/`Owner`; separates `r-<hash>.mjs` from Worker 1/Worker 2; preserves `LLP 1177.023 §5.6` `worker-src blob:` + conditional `'wasm-unsafe-eval'`.
  - `LLP 1193 D1, D3–D4`: exports `DecodeBudget` from `engine/wire/` to `1193 S4`; M3 update store shares D4.2's App Group lock rule; publication generations coordinate persisted collection compatibility (`LLP 1172.014 E4`).
  - `LLP 1194 D2`: declared `resident` row bounds supply static loop bounds to `verify` (`LLP 1172.024 V4`).

## 4. Not proposed

- Moving native hosts off SQLite onto a custom LSM (`LLP 1185.002 D2`).
- Building a server sync engine or CRDT conflict resolver inside Exact's runner (`LLP 1172.009 E10`, `LLP 1172.026 §8`).
- Continuing standalone Format 1 micro-optimizations before S2 and S5 report.
- Allowing ungranted nondeterministic globals (`Date.now` without grant, `Math.random`, `setInterval`) in app-authored `app.ts` functions.
- Folding `engine/carrier` (E20's session subprocess) into the account-partition store actor, or passing opaque engine capabilities across worker channels.
- Deciding native JS engine selection (Hermes per `LLP 1172.005 E14` vs. a size-profile alternative) before `js/runtime/` exists in the tree and runs the physical-device SDK matrix.

## 5. Open questions

1. **Native JS engine evaluation trigger:** Once `js/runtime/` lands (`LLP 1172.006` step 13), should S4's hourly SDK matrix automatically trigger the physical iPhone 12 + mid-range Android size/startup/memory comparison between Thin Hermes and a size-profile alternative before M3?
2. **Web repeat-journey cache split (`LLP 1172.000` step 18):** Confirm moving the split between strict RFC 9111 protocol-conforming API caching and app-declared immutable/SWR media caching into an explicit amendment of `LLP 1172.000`.
