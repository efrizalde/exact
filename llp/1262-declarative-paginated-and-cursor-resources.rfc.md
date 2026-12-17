# LLP 1262: Declarative Paginated & Cursor Resources

**Type:** RFC
**Status:** In review
**Scope:** Demand-driven paginated resources for collection and search in `apps/shop` (`P1`, `P9`, `P11`, `P12`, `P13`, `P14`, `P17`, `P18`).
**Systems:** `contract/syntax/`, `contract/types/`, `contract/analyze/`, `contract/lower/`, `plan/`, `engine/core-data/`, `engine/core-engine/`, `web/`
**Related:** LLP 0000, LLP 1016.001, LLP 1017.000, LLP 1054.000.006, LLP 1161.001, LLP 1161.002, LLP 1172 (P1, P9, P11, P12, P13, P14, P17, P18), LLP 1190 C6, LLP 1248, LLP 1259.002
**Governs:** `contract/syntax/src/ast.rs`, `contract/types/src/pages.rs`, `contract/lower/src/pages.rs`, `plan/tables/format.json`, `engine/core-data/src/pages.rs`, `engine/core-plan/src/state/append.rs`, `web/src/sources.rs`, `web/src/sources-pages.js`, `apps/shop/app.contract`

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1262/demand-driven-first-page-only` | Launching or changing the compiled non-cursor query identity of a paginated resource fetches only page 0; subsequent pages are dispatched exclusively on `more <name>` when the tail is idle and `hasMore(<name>)` holds (`P1`, `P9`). | `cargo test -p exact-core-engine --test pages_engine` | holds |
| `1262/compile-time-query-identity-and-cancel` | The compiler extracts the non-cursor reactive input tuple at build time (`P18`); changing any query input or `when` becoming false increments the generation (`P14`), aborts in-flight requests where the transport supports cancellation, drops stale replies, and clears committed pages immediately (`P12`, `P14`). | `cargo test -p exact-core-engine --test pages_engine` | holds |
| `1262/exact-page-bound-and-unambiguous-cursor` | Every paginated resource yields `Page[maxPages]` bounded at build time in whole pages (`P13`, `P18`), enforces a non-optional continuation token type `C` (eliminating `Option<Option<C>>` stop-vs-initial ambiguity), and fails loudly if `next` repeats the cursor just requested (`P13`). | `cargo test -p exact-core-engine --test pages_engine` | holds |
| `1262/orthogonal-head-and-tail-status` | Existing `pending(r)`, `failed(r)`, `failure(r)`, and `current(r)` track the head lifecycle (page 0 / `refresh r`) without wiping committed pages on tail load or failure; tail loading, failure, exhaustion, and page-cap status are surfaced explicitly without conflating exhaustion and cap (`P11`, `P13`). | `cargo test -p exact-core-engine --test pages_engine` | holds |
| `1262/safe-reachend-and-explicit-retry` | `more r` advances only from a healthy idle tail (no-op while pending, failed, exhausted, or capped, making `reachend` safe against retry storms by construction); retrying a failed head or tail request uses an explicit `retry r` statement (`P13`, `P17`). | `cargo test -p exact-core-engine --test pages_engine` | holds |
| `1262/zero-cost-when-unused` | Plans without paginated resources omit the sparse `resource_pages` Format-7 extension table and link zero pagination runtime code on Web and native hosts (`0 B` of growth on `apps/hello`, `P9`). | `cargo test -p contract --test pages plain_plans_keep_their_wire_image` | holds |
| `1262/cross-host-demand` | Static Web and CoreEngine agree on the sequence of requests, aborts and rendered states for the same events and replies (P11). | `cargo test -p exact-static-web --test sources-requests paginated_requests_match_core_engine` | holds |
| `1262/keyed-append` | A virtualized feed with the projection and keys in §4 visits only the appended items and the mounted window on each new page (P1). | `cargo test -p exact-core-plan --lib page_tests` | holds |

## 1. Problem

A single-answer query provides one snapshot. A resource family can issue independent requests for a known list of keys. In a paginated catalog the next key comes from the previous reply. Declaring a chain of separate queries can fetch the entire catalog on launch. Collection and search in `apps/shop` need to request one page at a time and keep earlier results visible through a failed request.

## 2. Design

### 2.1 A bounded list of replies

A paginated resource stores each typed server reply as one page (`P12`, `P17`).

- Its value has static type `Page[maxPages]`, where `Page` is the declared `as shape Page` type (or inferred from `source`) and `maxPages` is a compile-time positive integer literal (`limit <N>`).
- This matches the exact shape convention of Contract's existing resource forms (`resource -> Page`, `resource ... for -> Page[]`, `resource ... pages -> Page[maxPages]`, `P11`, `P17`).
- Read metadata such as `totalCount`, `collection.title` or `pageInfo` from the first or most recent page with `first(r)` or `r.at(-1)`.
- Before dispatch, `more r` checks `pages.length < maxPages` (`P13`, `P18`). Each reply counts toward the limit, even if it contains no items or the view filters out every item.
- Flattening, card mapping, and cross-page deduplication remain ordinary `derive` expressions (`r.map(p => p.items).flat()`), keeping first-wins vs. last-wins deduplication as an explicit view policy (`P12`, `P17`).
- **Incremental `P1` requirement:** Both hosts retain page chunks. A direct virtualized page list or a complete `r.map(p => p.items).flat()` projection with the keys described in §4 processes the appended page in `O(|page_k|)` work plus the mounted window.

### 2.2 Authored Syntax & Unambiguous Continuation Typing

Extend `resource` with a minimal `pages` clause:

```contract
# Cursor API (apps/shop GraphQL):
resource collectionPages = shopApi.collection(
    "CollectionProducts",
    collectionProductsDocument(),
    CollectionVariables(
      handle=collectionHandle,
      first=24,
      after=cursor,
      sortKey=sortKey,
      reverse=sort == "price-desc",
    ),
  )
  pages cursor: string
  next page => collectionHasNext(page) ? collectionCursor(page) : none
  limit 16
  when collectionHandle != ""

# Offset API (catalog):
resource productPages = fetchProducts(cursor ?? 0, category, query, sort)
  pages cursor: number
  next (page, prev) => page.hasMore ? some((prev ?? 0) + page.items.length) : none
  limit 13
  as shape ProductPage
```

Key rules (`P13`, `P17`, `P18`):

1. **Private cursor scope (`P12`):** `pages <ident>: <C>` binds `<ident>` *only* inside `source(args...)` and optionally as the second parameter of `next (page, prev) => ...`. It is **not** in scope in `when`, other resources, derives, or the view — so advancing a page never perturbs unrelated reactive graphs (`P1`).
2. **Cursor type (`P13`).** The compiler requires a non-optional scalar or record type `C`. The source argument and the second parameter of `next` receive an `option<C>`, with `none` for page zero and `some(token)` for each subsequent request. The result of `next` is also an `option<C>`. Returning `none` ends the chain.
3. **Progress guard (`P13`):** On page `k > 0`, if `next` returns `some(t)` where `t == prev` (the cursor just dispatched for page `k`), the runtime refuses to advance and marks the tail failed (`non-advancing pagination cursor`), preventing runaway loops against buggy servers.
4. **Refused combinations (`P13`):** `pages` cannot be combined with `for x in list` (`syntax-resource-pages-for`), `else` (`syntax-resource-pages-else` — an unloaded paginated resource is `[]`), `with` (`syntax-resource-pages-with` — request context is outside the query identity in LLP 1027.005), or `keep` (`syntax-resource-pages-keep`). On Web, `event_streams` cannot select a paginated resource. Each page request needs exactly one reply. A separate resource can receive live events (LLP 1016.000).

### 2.3 Compile-Time Query Identity & Dual-Generation State Machine (`P12`, `P14`, `P18`)

Because the cursor variable may appear nested inside a record constructor (such as `CollectionVariables(..., after=cursor)`), query identity cannot be defined as "source args excluding one top-level arg."

Instead, at compile time (`P18`), lowering extracts the **query-identity tuple** of every non-cursor reactive input read by `source(args...)`, `when`, and any reactive captures inside `next`. Lowering emits each distinct reactive read once, in first-use order across the request, gate and continuation. A derive contributes its value. The key has no parameters. The request reads the optional cursor as parameter 0. The continuation reads the page and the optional cursor as parameters 0 and 1. Both hosts compare the tuple structurally and distinguish positive and negative zero, since a request expression can distinguish them by division (`P11`). The cursor progress check uses ordinary Contract equality.

Each paginated resource maintains a small **dual-generation state machine**:

- `committed: { gen: u64, pages: Page[], nextCursor: Option<C> }` — the visible snapshot returned when reading `r`.
- `headOp: { gen: u64, status: Idle | Pending | Failed(Failure) }` — tracks page 0 (initial load or `refresh r`).
- `tailOp: { gen: u64, pageIndex: u32, cursor: C, status: Idle | Pending | Failed(Failure) | Exhausted | Capped }` — tracks page `k > 0` (`more r`).

Transitions:

1. **Query-identity change or `when` -> `false`:** Increment `gen`, cancel/abort any in-flight `headOp` and `tailOp` request (`P14`), clear `committed.pages` to `[]`, reset `tailOp` to `Idle`, and if `when` holds start `headOp` for page 0 with `cursor = none`. Any late reply from an older `gen` is dropped.
2. **Page 0 lands (matching `headOp.gen`):** Atomically replace `committed` with `{ gen: headOp.gen, pages: [page0], nextCursor: eval_next(page0, none) }`, set `headOp = Idle`, and set `tailOp` to `Exhausted` if `nextCursor == none`, `Capped` if `maxPages == 1`, else `Idle`.
3. **`more r` (action statement):**
   - Only acts when `when` holds, `committed.pages` is non-empty, `headOp` is `Idle`, and `tailOp` is `Idle` (with `committed.nextCursor == some(c)` and `committed.pages.len() < maxPages`).
   - Dispatches page `k = committed.pages.len()` with `cursor = some(c)` tagged with `(resource, committed.gen, k, c)` (`P14`).
   - If `headOp` or `tailOp` is `Pending`, `Failed`, `Exhausted`, or `Capped`: deterministic no-op (`P1`). Consequently, wiring `list virtualized=true reachend=loadMore:` with `more r` can **never** spin in a retry storm on a failing endpoint (`P13`).
4. **Page `k > 0` lands (matching `committed.gen` and `tailOp.pageIndex`):** Check the aggregate size, then evaluate `next(page_k, some(c))` before committing. A repeated cursor fails the tail and leaves the prefix and retry cursor intact. Otherwise append `page_k` and update `tailOp` to `Exhausted` (`none`), `Capped` (`pages.len() >= maxPages`), or `Idle`.
5. **Page `k > 0` fails:** Keep `committed.pages` (`0..k`) and `committed.nextCursor` intact; set `tailOp.status = Failed(err)`.
6. **`refresh r` (existing general resource action statement):** Re-fetches page 0 for the *same* query identity under `gen + 1` in `headOp`, **keeping `committed.pages` visible until the new page 0 lands** (preventing pull-to-refresh flicker and preserving cached pages if the refresh fails offline). In-flight `tailOp` for the old generation is cancelled, and `more r` is a no-op while `headOp` is `Pending`. When the new page 0 lands, `committed` swaps atomically.
7. **`retry r` (general resource action statement across all resource forms):**
   - On a single-shot resource, the compiler emits a `refresh` guarded by `failed(r)` so the plan requires no pagination opcodes.
   - On a paginated resource: if `headOp` is `Failed`, retries page 0 (preserving `committed` if a refresh failed); else if `tailOp` is `Failed`, retries page `k` with the same `committed.nextCursor` keeping `0..k` intact; else no-op.

### 2.4 Status Predicates (`P11`, `P17`)

- **Head predicates (unchanged semantics across all resources):**
  - `pending(r)` -> `headOp` is `Pending` (initial load or `refresh r`).
  - `failed(r)` / `failure(r)` -> `headOp` is `Failed`.
  - `current(r)` -> `committed.pages` matches the active query identity.
- **Tail predicates** use the same intrinsic name resolution as head predicates. The compiler requires a paginated resource.
  - `hasMore(r) -> bool`: true iff `committed.pages` is non-empty, `committed.nextCursor` is `some(_)`, and `committed.pages.len() < maxPages` (stays true when `tailOp` is `Failed` so retry UI knows more pages exist, and false when `Exhausted` or `Capped`).
  - `capped(r) -> bool`: true iff `tailOp` is `Capped` (`committed.pages.len() == maxPages` while `committed.nextCursor` was `some(_)`), letting UI distinguish *"reached local limit"* from *"end of server results"*.
  - `pendingMore(r) -> bool`: true iff `tailOp` is `Pending`.
  - `failedMore(r) -> bool` / `failureMore(r) -> option<Failure>`: reflects `tailOp` failure for an inline footer retry control without touching the mounted list.

### 2.5 Format-7 Plan & Host Lowering (`P9`, `P11`, `P18`)

Hello uses no page table. Its encoded plan stays at 257 bytes. The wire image test checks the format and kernel digests against their respective tables, then zeros those two fields before comparing the remaining bytes with the pinned image.

- **Format-7 (`plan/tables/format.json`):** Add one sparse optional extension table `resource_pages` (`format_extension: true`, omitted when empty -> `0 B` on `apps/hello`):
  - `resource: idx:resources`
  - `cursor_ty: idx:types`
  - `query_key_expr: code` (compiled non-cursor identity tuple bytecode)
  - `next_expr: code` (bytecode `(page, prev_cursor_opt) -> option<cursor>`)
  - `max_pages: u32`
- **Opcodes:** `Opcode::MoreResource(u32)`, `Opcode::RetryResource(u32)`, `Opcode::HasMoreResource(u32)`, `Opcode::CappedResource(u32)`, `Opcode::PendingMoreResource(u32)`, `Opcode::FailedMoreResource(u32)`, `Opcode::FailureMoreResource(u32)`.
- The plan generator packs opcode names into one string in wire order. Diagnostics use byte offsets to avoid a pointer per opcode in the device executable.
- The loader and the engine each enforce their own table mask. They share the bytecode checker when they agree on page support. Each page instruction must name a resource with a `resource_pages` row.
- The engine derives page table names from `paginated_extension` in the format schema. Only products that select pagination and link its data handler admit those tables. This keeps their metadata out of the support table shared by all products.
- **Native Engine (`engine/core-data/src/pages.rs`):** Follows `members::Family`'s pay-for-use `Box<dyn Any>` + `PAGINATED` const-generic bit so plans without paginated resources link zero pagination code (`P9`). Propagates request abort on generation bump when the host carrier supports cancellation (`P14`).
- Native HTTP and module decoders subtract the retained pages from the aggregate node and string byte limits. The HTTP reader checks the index of each list item against the declared maximum before projecting it. It reserves every selected record field, including absent optional fields. The module reader reserves the child count in each encoded container before decoding its contents. A replacement head starts with the empty chain. An oversized reply refuses settlement and keeps the previous pages available for retry.
- Both hosts check the aggregate before evaluating the continuation. A repeated cursor discards the reply before any derived list projects its rows. A step limit in that projection therefore cannot mask the cursor failure.
- **Static Web (`web/src/sources-pages.js`):** Opt-in runtime helper (0 B when unused) implementing the identical dual-generation state machine with `AbortController` cancellation and verified by a cross-host differential test against `CoreEngine` (`P11`).

## 3. Implementation

1. The compiler extracts the query key and gives the termination check the declared page bound. Plan admission checks the key against the request, gate and continuation.
2. CoreEngine stages the current reply and any change of generation in one turn. A successful append publishes a new chunk. A refused turn leaves the committed chunks intact.
3. Static Web emits the page runtime only for a plan with page resources. Its differential tests replay the same events and replies through CoreEngine and compare requests, cancellations and rendered states.

## 4. Measurement

The core keeps one chunk per committed page. A direct keyed list over pages or the complete `map(p => p.items).flat()` expression consumes just the appended chunk. The fast path accepts unique, straight-line keys that read only their own item and position. Duplicate keys take the ordinary numbering path. A reader asking for the entire list materializes it lazily, once for the draft. A refused turn discards its draft.

For a feed named `feed` and a settled projection named `rows`, the core reads `feed.length` and `rows.length` directly from staged counts in root bindings and derives. A count beside a virtualized list therefore leaves the prefix untouched. Nested region bodies and forward references that must wait for a derive use ordinary evaluation.

`engine/core-plan/src/state/list/work_tests/page_tests.rs` compares a ten-page feed with a forced full-list slice. It checks visits, key comparisons, mounted row identity and the window position, including an empty page and a refresh.

`cargo test -p exact-static-web --lib page_windows` checks Web window selection, key calls, row visits and rollback. The Web emitter selects the page helper only for plans with the extension. It records a new version on each successful landing or reset. Cache inputs observe the version without materializing the pages. A virtualized window with local keys and stateless rows publishes its new key ordinals only after the turn succeeds. Owned rows, captured keys and fragment navigation use ordinary reconciliation.

Each gate, request argument, continuation and settled root derive has its own evaluation budget. List calls and nested callbacks within one expression share 65,536 steps. HTTP and module decoders reserve space for each list item and record field against the retained pages before expanding the reply. Each occurrence of a string consumes its UTF-8 byte length, even when two fields share the same value. Both hosts check the aggregate size before running the continuation.

If a Web turn refuses an HTTP reply, the request has already spent its capability (LLP 1190 C6). Page chains and covered regions share this recovery path because either can hold a view until a reply settles. The runtime records the failure before taking the recovery snapshot, so a second refusal cannot restore a pending request. Recovery runs route guards and resource gates. A failed mutation's refreshes remain due until a turn commits. The next queued write gets a turn even if the recovery view refuses the failure.

The same rule applies to a module promise that has settled. After rollback, the Web runtime checks that the restored row still owns that request before recording a failure. A late reply for a retired key cannot fail a replacement request. For a keyed request, the family reflects the member's failure before the recovery snapshot. If the view refuses again, an immediate retry can still observe the failure. On read-only keyed pages, each member carries its source and origin. The reply decoder reads both from the member and omits the mutation lookup tables.

For `apps/hello`, `cargo test -p contract --test pages plain_plans_keep_their_wire_image` checks the 257-byte plan. It verifies the kernel schema field against the active kernel and pins the digest of the remaining bytes, including the Format-7 schema.

Build `apps/hello` with the same toolchain on both sides of the pagination change. Compare `index.html` and `404.html` from the static Web build byte for byte. For Apple, compare `executable_bytes` from `cargo run --locked -p exact-apple-tool -- build device core`. The Web files must match exactly and the Apple executable must not grow. Verify that the generated links omit data and fetch handlers. Use the link map to account for changes in segment alignment.

In `apps/shop`, two 16-page resources replace eight slots, two pagination mutations and eight action bodies. Four event handlers issue `more` or `retry`. Shop uses ordinary derives to read first-page metadata and transform the full card list. Its loading indicator sits outside the keyed rows so an append retains the previous last key. An empty page or a card that fills the previous row adds no key to trigger the next reach. If the page carries a continuation, a Load more button lets the reader advance. A collection with no products shows an empty state when the server runs out of pages. Both feeds also show an empty state after 16 empty pages. The Shop tests check these cases and traverse four catalogue pages per feed, including recovery from a failed tail.
