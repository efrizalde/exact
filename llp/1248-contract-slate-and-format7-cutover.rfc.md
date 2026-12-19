# LLP 1248: Contract Slate v1 and Format-7 sparse-directory cutover

**Type:** RFC
**Status:** Accepted (r3; owner waiver recorded in `rules/DEFERRED.md`), 2026-12-10
**Scope:** End-to-end pre-1.0 cutover of Exact 3 onto a single authored UI syntax (**Contract Slate v1**, parsed inside `contract-syntax` from `grammar_table.rs` directly into `contract_syntax::File`) and a single compact Plan wire container (**Format-7** sparse directory + fail-closed `PlanCodec` decoders), preserving every post-fork capability on `main` (`LLP 1230`, `LLP 1234`, `LLP 1235`, `LLP 1240`, `LLP 1241`, `LLP 1243`, `LLP 1245`, `LLP 1246`), preserving Lean `semantics/` and `vm-extract` proofs, and retiring the legacy Contract lexer, parser, formatter, and Format-6 wire codec completely (`P17`, `W5`). Value-domain (`i53`/Unicode-scalar), record-literal/update expressions, and 5-step async settlement rewrites are explicitly out of scope and deferred to a dedicated post-cutover semantics RFC. Lanes: Compiler (`contract/`), Tooling & Corpus (`apps/`, `session/`, `cli/`, `semantics/difftest/`, `docs/`), Plan & Hosts (`plan/`, `engine/core-plan/`, `engine/core-link/`, `delivery/`, `apple/`, `android/`, `web/`). Shipping consumers: `apps/hello`, `apps/notes`, `apps/shop`, `apps/caltrain`, `apps/notes/release`, and every in-tree app.
**Systems:** `contract/`, `plan/`, `engine/`, `web/`, `sdui/`, `session/`, `delivery/`, `apple/`, `android/`, `apps/`, `cli/`, `studio/`, `semantics/`
**Governs:** `contract/syntax/`, `contract/cli/`, `plan/`
**Supersedes:** LLP 1223.000
**Related:** LLP 0000, LLP 1172 (P1, P9, P10, P11, P12, P13, P15, P17, P18, P19), LLP 1172.011, LLP 1172.013, LLP 1177 (D1), LLP 1177.010 (W1–W10), LLP 1206, LLP 1207 (D8), LLP 1209.008, LLP 1209.009, LLP 1217.000, LLP 1223.000, LLP 1230, LLP 1233.000, LLP 1234, LLP 1235, LLP 1240, LLP 1241, LLP 1242, LLP 1243, LLP 1243.002, LLP 1245.000, LLP 1246.000

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1248/single-table-slate-parser` | `contract-syntax` drives its Slate v1 lexer, parser, lossless CST (`Option<CstSink>`, `0` allocs when `None`), AST-verified `format_slate`, and generated TextMate/Tree-sitter editor grammars from `grammar_table.rs`, constructing `contract_syntax::File` and its `NameSpans` / `vnext` / `collections` tables directly with exact source spans and zero `exact-kernel` dependency (`P11`, `P12`, `P15`, `P19`). | `cargo test -p contract-syntax --test llp1248_slate && cargo test -p contract-lower llp1223_single_table_editor_grammar` | holds |
| `1248/app-graph-and-refusal-equivalence` | Converting a legacy app graph (including imports, `data`, `pages=`, `EXCL` collections, and `.test.contract` sidecars) to Slate v1 produces equivalent normalized ASTs, bit-identical Plan/EXCL bytes at every app root, and identical refusal diagnostic IDs on rejected fixtures, proved on `apps/hello` first (`W4`) and held as a ratchet across the full corpus (`P11`, `P13`). | `cargo test -p contract --test llp1248_wave1` | holds |
| `1248/zero-legacy-syntax` | Every in-tree `.contract` file (`apps/`, `contract/lib/`, `semantics/corpus/`, test fixtures), every inline Rust `.contract` test string, every Contract text producer/editor (`session/src/edit.rs`, `forma_contract.rs`, `cli/src/ops/fmt.rs`, `contract/cli/src/edits.rs`, `semantics/difftest/src/gen/`), `vocab/card.md`, and `web/AUTHORING.md` uses canonical Contract Slate v1, and the legacy lexer, parser, formatter, and converter are deleted (`P17`, `W5`). | `cargo test -p contract-syntax --test llp1248_slate llp1248_slate_converts_all_remaining_contract_files_in_repo && cargo test -p exact-session --lib edit::tests` | holds |
| `1248/format7-sparse-directory-and-admission` | `exact-plan` encodes and decodes Format-7 (`FORMAT_VERSION = 7`) with a `header_mask`-first prefix, `pool_mask`, `EXT_FEATURES` optional-table bitmask + per-table digests, sparse ascending `(table_id:8, row_count:24)` directory, fail-closed `decode_admitted::<ADMITTED_TABLES>` replacing `ComponentPlanLink`/`decode_from`, sparse `EXCL` body inspection in `plan/src/collection.rs`, and prebuilt host + OTA admission checking in `apple/stamp/` and `delivery/`, deleting Format-6 decode in the same wave (`P9`, `P13`, `P15`, `W5`). | `cargo test -p exact-plan --test format seeded_format7_unadmitted_tables_and_malformed_directory_fail_closed && cargo test -p exact-plan --test collection_add_id seeded_collection_body_refuses_component_and_frame_tables && cargo test -p exact-delivery --test format7_admission && cargo test -p exact-apple-stamp` | holds |
| `1248/lean-and-web-preservation` | `semantics/` (`lake build`, `0 sorry`, `contract-difftest -- gate`), `vm-extract`, `apps/notes/release` `EXCL` collections, `apps/shop` framed components, and every `web/ratchets/*.toml` ceiling pass without regression (`P9`, `P11`, `P16`). | `cargo test -p contract-difftest --test recorded_gate && cargo test -p exact-core-link --test components && cargo test -p exact-static-web --test bar` | holds |

## Summary

Pre-1.0, Exact 3 converges onto one clean authored UI syntax (**Contract Slate v1**) and one compact Plan wire container (**Format-7** sparse directory + fail-closed `PlanCodec` decoders) before the `LLP 1209.008` stability freeze:

1. **Contract Slate v1** replaces legacy `shape` / `as shape` / mixed-block syntax with one canonical indentation-structured syntax featuring TypeScript-style `type Name = { ... }`, `enum Name = A | B`, `fn f(x: T) -> R = ...`, `tag#id(props):`, `style:` with `prop = value`, `elif`, `data ... from "..."`, `pages=`, and `/-` slashdash. On the 6-core-task authoring benchmark (`48` cells per arm across `8` models), Slate achieved **43/48 (89.6%) Pass@1** and **48/48 (100%) Pass@4** versus **19/48 (39.6%) Pass@1** and **46/48** for legacy Contract while cutting reference code length by ~27%.
2. **Plan Format-7** replaces Format-6's dense all-tables wire encoding and 4-tier digest matrix with a sparse table directory (`(table_id:8, row_count:24)` for populated tables only), `header_mask`, `pool_mask`, `EXT_FEATURES` optional-table negotiation, and fail-closed product-specialized `PlanCodec` decoders (`decode_admitted::<MASK>`) over `main`'s existing `format.json` schema — shrinking every Plan on disk and keeping `LLP 1243.002`'s four framed-component tables as optional sparse tables (`0 B` when unused).

This RFC explicitly amends `LLP 1172.013` and `LLP 1209.009` D2 (per owner authorization recorded in `rules/DEFERRED.md`), supersedes `LLP 1223.000` (evolving `contract-syntax`'s shared lexer, `grammar_table.rs`, lossless CST, and AST-verified formatter onto Slate v1), and narrows `LLP 1243.002`'s Format-6 note (keeping `1243.002`'s framed-component ABI intact while upgrading only the wire container to Format-7).

---

## 1. Convergence Table (`P11`, `P17`, `W5`)

| Subsystem | Survivor | Retired / Not Built | Closure Wave |
|---|---|---|---|
| **Grammar authority (`P15`)** | `contract/syntax/src/grammar_table.rs` updated for Slate v1 (driving lexer, parser, CST, `fmt`, and `contract/lower/src/editor_grammar.rs`) | Legacy keywords (`shape`, `and`/`or`/`not` as canonical spellings) | **Wave 3** |
| **Parser & formatter** | Slate v1 parser, lossless `Option<CstSink>`, and AST-verified `format_slate` **inside `contract-syntax`** (zero Cargo cycle, full `pub(crate)` access to `NameSpans`/`vnext`/`collections`/`Span.expression`) | Legacy lexer, legacy parser, legacy formatter, temporary converter | **Wave 3** |
| **Compiler backend** | Existing single pipeline: `contract_syntax::File` -> `contract/types` -> `contract/analyze` -> `contract/lower` -> `exact-plan` | Any second direct-PIC emitter or string-desugar bridge | **Never built** |
| **Component Plan ABI** | `LLP 1243.002` `component_defs`, `component_uses`, `component_def_frames`, `component_use_actions`, `component_use_frames`, `component_slots` as optional sparse Format-7 tables (`0 B` unused) | Def-local `pic_defs`/`def_imports` and pre-order `view` stream | **Never built** |
| **Plan wire container & decoder** | Format-7 (`FORMAT_VERSION = 7`) sparse directory + `decode_admitted::<MASK>` + sparse `EXCL` body walker + host/OTA table-set admission | Format-6 dense encoding, 4-tier digest matrix, `ComponentPlanLink` / `decode_from::<bool>` | **Wave 4** (deleted same wave) |
| **Value domain & async runtime** | Lean-proved `Value::Number(f64)`, UTF-16 strings, `CoreEngine`, `web/src/tx_opt.rs` | Dual `Int`/`Float`, Unicode-scalar switch, 5-step dual async runtime, `with { ... }` record update / record literals | **Deferred** to a dedicated semantics RFC |

---

## 2. Normative Specification (D1–D5)

### D1. Contract Slate v1 Surface Syntax (Driven by `contract/syntax/src/grammar_table.rs`)

Slate v1 is strictly a **syntax cutover** over the existing `contract_syntax::File` AST semantics — every existing construct in `contract_syntax::File` (and **only** constructs already owned by `contract_syntax::File`, never moving `app.json` manifest items like `widget`/`activity`/`watch` into `.contract`) has one canonical Slate v1 spelling:

Migration reads each template interpolation as an expression. A state named `open` or `tap` can be an operand there. Literal template text and property assertions such as `expect state open == not old` keep their spelling. The type parser identifies where `T?` can replace `option<T>`. In expressions, a variable named `option` keeps its comparison operators.

Migration and the lexer share the test for an attribute assignment. Preserve a custom property such as `--window-top="var(--exact-safe-area-inset-top, 0px)"` on its original element, including on continuation lines. The first character after `--` must be an ASCII letter. Equality and arithmetic expressions keep their existing grammar. Parsing the declaration grants no new binding at lowering (LLP 1245.000 S3).

A block colon ends the element header, even when indented attributes follow it. Keep the colon on the header line. An attribute continuation cannot open a block.

1. **Block & indentation rules:**
   - Strictly `+2` ASCII spaces per indent level; trailing `:` opens an indented block (`component App:`, `view:`, `style Card:`, `routes nav:`, `if cond:`, `elif cond:`, `else:`, `for x in xs key=k:`, `row(...):`).
   - Inside `(...)`, `[...]`, and `{...}`, newlines and indentation are insignificant.
   - `/-` slashdash discards one declaration, attribute, or view subtree. Comments use `//`.
2. **Type, enum, function, data, and route declarations:**
   - Record types (lowering to `ShapeDecl`): `type Ticket = { id: string, customer: string, totalCents: number }` (single-line or multi-line; optional trailing comma; `where` refinements supported).
   - Enums (lowering to `EnumDecl`): `enum Draft = Clean | Editing(noteId: Id<Note, string>, text: string)` (inline or indented `|` variants).
   - Pure functions (lowering to `FnDecl`): `fn nextStatus(s: string) -> string = ...` (and indented multi-line `fn name(...) -> T:` bodies with `let`).
   - Built-in scalar types: `number`, `string`, `bool`, `unit`, `T?` (`option<T>`), `T[]`, `T[N]`, `Id<T, string | number>`.
   - Static data (`LLP 1234`): `data seed: WorkspaceData from "./data.json"`.
   - Routes (`LLP 1235` + `LLP 1212`): `routes nav:` with indented `home "/" HomePage render=build`, `location "/locations/:slug" render=build pages=expr`, `tab ...`, `redirect ... -> ...`, `notfound ...`.
   - Sources & APIs: `source name(params) -> ReturnType:` (and `api name:` groups, `as remote X3RS`).
   - Collections: `collection name: RowType key field [origin]:` (`order(...)`, `partition account [keep-sealed]`, etc.).
   - Styles & tokens: `style Name:`, `style Child = Base with:`, `style name(p: T):` with `prop = value`, `when env.reducedMotion:`, `&:hover:`, and `#hex` color literals in style/color value positions.
   - Components: `component Name(prop: T = default, onPick: action(string)):` with `state`, `derive`, `resource`, `mutation`, `task`, `provide:`, `inject:`, `chrome:`, `action name(params):`, `fragment name(params):`, `view:` (`tag#id(attrs):`, positional content `text "Hi"` or `text("Hi", font-size=14)`, `if ...: / elif ...: / else:`, `for x in xs key=k: / empty:`, `match expr:` with `Pattern: ...` arms, `let x = expr`, `with style(...):`, `slot`, `@section:`, `outlet`, component calls `Card(a=1):`).
   - Existing top-level forms on `main` (`use`, `app`, `assert`, `preview`, `tokens`, `operation`, `test`, `always`/`never`/`after`, `font`, `keyframes`, `decoration`, `atom`, `parts`, `theme`, `color-profile`) take uniform trailing-`:` Slate block syntax.
   - Boolean operators standardize on `&&`, `||`, `!` alongside `?.`, `??`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `? :`, template strings, and lambdas `x => expr`.
   - **Deferred out of D1:** record literals `{ a: 1 }` and record update `x with { a: 2 }` (which have no `contract_syntax::Expr` variant or Lean semantics row today) remain deferred to the follow-up semantics RFC; record construction continues to use `Ticket(t, status=...)` / `Ticket(id=..., ...)`.
3. **Single grammar authority (`P15`):**
   - `contract/syntax/src/grammar_table.rs` is updated to be the sole source of Slate keywords (`type`, `elif`, etc.), operators, units, and top-level recovery words; `contract/lower/src/editor_grammar.rs` regenerates TextMate and Tree-sitter rules directly from it.

### D2. Inside `contract-syntax`: Direct AST Construction, Lossless CST, Formatter, and Tooling Continuity (`P11`, `P12`, `P19`)

- **No separate `contract-slate` crate cycle:** The Slate lexer, parser, CST builder, canonical formatter (`format_slate`), and temporary `legacy_to_slate` converter live inside `contract-syntax` (`contract/syntax/src/slate/`), directly constructing `contract_syntax::File`, `NameSpans` (`expressions`, `collections`, `vnext`), and `Span.expression` via crate-internal APIs with zero Cargo cycles and zero `exact-kernel` dependency (`LLP 1233.000` D2.2).
- **Explicit transitional dispatch (Waves 1–2 only, deleted in Wave 3):**
  - While Waves 1–2 convert the corpus incrementally, `contract_syntax::parse_source*` dispatches per file cleanly on unambiguous Slate markers (`// slate` pragma, top-level `type Name =`, `enum Name =`, `fn ... ->`, or column-0 declaration header ending in `:`) so mixed-wave product builds (`engine/core-products/build.rs`, `contract/lib/{motion,content}.contract` alongside unconverted test fixtures) compile cleanly without needing a manifest field.
  - Wave 3 deletes the legacy lexer, legacy parser, legacy formatter, and the dispatch branch; every `.contract` input parses exclusively as Slate v1, and legacy syntax (`shape Name`, un-coloned `component App`, `and`/`or`/`not`) is refused with a 1-turn actionable diagnostic (`P13`).
- **All Contract text producers & editors updated before legacy deletion (Wave 2):**
  - `contract/lib/motion.contract` and `contract/lib/content.contract` (compiled into every app via `include_str!`).
  - `session/src/edit.rs` (checked source edits inserting attributes into Slate `tag(...)` / `tag(...):` headers using `names.expressions` and `extents`).
  - `contract/cli/src/forma_contract.rs` (emitting Slate `style` blocks via `format_slate`).
  - `cli/src/ops/fmt.rs` (`exact fmt` wired to `format_slate`).
  - `contract/cli/src/edits.rs` and P13 fix prose in `contract/types`, `contract/analyze`, `contract/lower`.
  - `semantics/difftest/src/gen/*` (random/types/lowering/quick Contract generator emitting canonical Slate v1, verified against the converter before legacy deletion).
  - `cli` app templates (`exact new`), `contract/cli/src/vocab/card.md` (`<= 12 KB`), and `web/AUTHORING.md`.

### D3. Explicit Equivalence & Refusal Gates (`W1`, `W4`, `P11`, `P13`)

When a style needs module scope, both formatting commands resolve imports before and after rewriting. They compare the authored syntax trees without expanding the imported declarations into the file. A missing or private style stops the rewrite.

Every conversion is verified against the pre-cutover legacy parser **before** the legacy parser is deleted:

1. **Thin slice first (`W4`):** Wave 1 lands `apps/hello` end-to-end through the Slate parser, formatter, `contract::compile`, `exact-static-web` (`286 B raw / 118 B Br / 0 JS`), and native `hello_core` before widening across construct families.
2. **Three-part differential oracle (with W1 seeded fault tests):**
   - **Per-file semantic AST equivalence:** Normalize `contract_syntax::File` by mapping `Span`-keyed side tables (`NameSpans.expressions`, `collections`, `vnext`, `Span.expression`) into structural node-ordinal order alongside span-erased AST trees, asserting `canonical_ast(parse_slate(convert(src))) == canonical_ast(parse_legacy(src))` for every valid `.contract` file (including module-only files like `apps/shop/shapes.contract` and `.test.contract` sidecars like `apps/notes/app.test.contract`). Seeded mutations (dropping a field, flipping a flag, dropping a `vnext` `data`/`pages=` entry) must fail this check.
   - **App-root artifact identity:** For every complete app entry point (all `apps/*` entry roots with their full converted import graphs and static `data` files), assert bit-identical encoded `Plan` bytes (`compile_path(slate_graph) == compile_path(legacy_graph)`) and bit-identical `EXCL` collection envelopes (`apps/notes/release`). Run `.test.contract` sidecars against their owning apps.
   - **Refusal diagnostic identity:** For rejected corpus files (`semantics/corpus/refused-*.contract`, `diag/fixtures/`, and the `245` rejection cases in `copied/contract.toml`), assert that converting valid-syntax-but-semantically-refused programs produces the **identical refusal diagnostic ID** (`P13`), and replace legacy syntax-error fixtures with Slate syntax-error fixtures covering every diagnostic ID.
   - **Formatter idempotence & AST gate:** `format_slate(s) == s` on every converted file, with span-erased AST verification (`E_FMT_AST_DRIFT`).

A migration refusal for invalid syntax or conflicting press paints points to the authored range. Preserve positions through token replacements, inserted block delimiters, compacted enum variants and repairs earlier on the same line.

A multiline match expression can close on its last case line or on a separate line. Migration preserves nested matches and resumes rewriting declarations after the closing brace.

For an element-local CSS property from an older app, `contract migrate` substitutes the declared literal into style values on that element and its descendants. The element resolves its declarations together, including forward references. A child can shadow a name. An inherited alias keeps the value at its declaration. Substitution preserves CSS token boundaries and leaves text and accessibility labels intact. A cycle, a computed value, or an inherited read that could cross a component, slot or reusable style requires an explicit edit. A refusal leaves the file intact. The project migration checklist uses the same conversion.

A child can have less safe-area overlap than its parent (LLP 1263.000 D1). When an alias reads a local safe-area inset, refuse migration at the declaration. Show padding for that edge on the declaring box and distinguish the window inset read by `env()`.

### D4. Format-7 Sparse Directory, Fail-Closed `PlanCodec`, `EXCL`, and OTA Admission (`plan/`, `delivery/`, `apple/`, `P9`, `P13`, `P15`, `W5`)

Format-7 upgrades `plan/` in Wave 4 as a **pure container + decoder upgrade** over `main`'s existing 58-table `format.json` schema (`FORMAT_VERSION = 7`, deleting Format-6 in the same wave):

1. **Unambiguous wire layout (`header_mask` precedes every conditional payload):**
   - Fixed 24-byte prefix: `MAGIC` (4 B) + `FORMAT_VERSION = 7` (4 B) + `FORMAT_DIGEST` (8 B, single core ABI digest) + `kernel_schema_digest` (8 B).
   - `app_id: string` (always present).
   - `header_mask: u8` — bits `0..=5` for optional header fields (`router`, `locale`, `format`, `snapshot_entry`, `surface`, `snapshot_refresh`, with absent fields explicitly decoding to canonical empty/`None` defaults), bit `6` (`0x40`, `HEADER_EXT_FEATURES`) signaling the optional `EXT_FEATURES` block, and bit `7` (`0x80`, `HEADER_COMPILER_IDENTITY`) signaling a non-zero `compiler_identity: u64`.
   - Conditional header payloads strictly in ascending `header_mask` bit order (`0 B` when absent).
   - Optional `EXT_FEATURES` block (present iff `HEADER_EXT_FEATURES` set): `req_tables: u128` bitmask of populated optional tables + `count: u8` + `(table_id: u8, table_digest: u64)` pairs in ascending `table_id` order (`0 B` when no optional tables are populated).
   - `mutation_failures` maps a mutation to its private action taking one `Failure` record (LLP 1172.013 E11). Entries are strictly increasing by mutation index. An unused arm costs zero wire bytes and leaves the core `mutations` row and `FORMAT_DIGEST` unchanged.
   - `pool_mask: u8` (bits 0..2: `strings`, `code`, `data`; `0 B` for empty pools), followed by present pools.
   - Sparse ascending table directory: `table_count: u8`, then `table_count` entries of `u32` packing `(table_id: 8, row_count: 24)` (`MAX_TABLE_ROWS = 0x00ff_ffff`, strictly ascending `table_id < table_id::COUNT`, `row_count > 0`), followed by fixed-width rows for present tables only.
   - Argument and parameter ranges can share storage. The builder compares the rows in order before reusing a range. A hash match alone cannot select a range. Each caller keeps its own start and length, and the decoder checks the bounds of every range (`plan/tests/shared_runs.rs`).
2. **Fail-closed `decode_admitted::<const ADMITTED_TABLES: u128>` (replacing `ComponentPlanLink` / `decode_from::<bool>`, `P11`, `P13`):**
   - `plan/build/codec.rs` generates `table_id::{COUNT, BASE_MASK, COMPONENT_MASK, FRAMES_MASK, CORE_MASK, OPTIONAL_MASK, ALL_MASK, name, table_digest}` and `Plan::decode_admitted::<const ADMITTED_TABLES: u128>(bytes)`.
   - **Strict fail-closed admission (never skip unknown/unadmitted tables):** If any directory `table_id` is `>= table_id::COUNT`, out of order, duplicate, has `(ADMITTED_TABLES & (1u128 << tid)) == 0`, or fails its `EXT_FEATURES` per-table digest check, `decode_admitted` **immediately refuses** with a typed `PlanError::UnadmittedTable { table }` / `TableDigestMismatch`. Product profiles (`hello_core`, `engine/core-plan`, `engine/core-link`, `apple/`, `android/`) pass their exact admitted mask (`BASE_MASK` for base products, `BASE_MASK | COMPONENT_MASK | FRAMES_MASK` for component-linked products, `ALL_MASK` for tooling/hostless).
   - Owned tables size their allocations from the declared rows that fit in the remaining bytes. The owned string pool sums the length prefixes before allocating its text. Static plans keep borrowing the encoded pool.
   - `PlanInput::decode_mapped` borrows node rows from the permanent mapping alongside strings, bytecode and data. It checks the same references and ranges as owned decoding. Editing nodes materializes the rows. Bindings keep the owned decoder’s dictionary, and other fixed-width tables remain vectors so owned products link no additional readers.
   - For 4,096 or more owned bindings, the decoder stores one 16-bit index per wire row and shares equal rows. It checks each distinct row at its first wire position so refusals keep the original row number. It uses a flat table if the dictionary exceeds half the row count or 65,535 entries, or a lookup exceeds 32 probes. The first edit materializes all rows. With 541,244 bindings and 59,185 distinct rows, the index and dictionary occupy 1,792,708 bytes instead of 6,494,928. The allocation and round-trip checks are in `plan/tests/collection_allocation.rs`.
   - `Plan::decode_schema` returns `strings`, `types`, `fields`, `sources` and `source_params`. It checks the format and optional table digests, directory, payload lengths, references in these tables and type cycles. Store hosts can bind source signatures and marshal values without copying code, data or other tables. Loading a plan for execution still requires full validation.
   - **Seeded `W1` tests:** Assert a plan containing an unadmitted optional table (e.g. `component_def_frames` passed to a `BASE_MASK`-only decoder) is refused fail-closed, never silently skipped.
3. **Generated sparse `EXCL` collection body reader (`plan/src/collection.rs`):**
   - Replace `plan/src/collection.rs`'s hand-coded Format-6 dense walker (`Body::read`) with a generated sparse-directory walker reading `FORMAT_VERSION = 7` + `header_mask` + `pool_mask` + sparse directory to locate `REGIONS` for region-kind validation/rewriting, explicitly refusing component and frame tables in collection bodies (`COMPONENT_MASK | FRAMES_MASK`) and verifying `apps/notes/release` end-to-end.
4. **Prebuilt host manifest (`apple/stamp/src/host_manifest.rs`) & OTA delivery admission (`delivery/src/lib.rs`):**
   - Replace `PlanFormatDigests { standard, extended, components }` with `PlanFormatContract { format_version: 7, core_digest, admitted_tables_mask, optional_table_digests }` in `apple/manifest.json` (`LLP 1242`) and `delivery/` OTA admission so a signed OTA update requiring an unlinked optional table or mismatched table digest is **refused before activation** while the prior release remains bootable (`W1` seeded test in `delivery/`).
5. **Empirical size ratchets & Format-6 deletion (`W5`, `P9`):**
   - Delete Format-6 encode/decode, the 4-tier digest constants (`EXTENDED_FORMAT_DIGEST`, `COMPONENTS_FORMAT_DIGEST`, `FRAMES_FORMAT_DIGEST`), and `ComponentPlanLink` in Wave 4.
   - Measure and lock the exact new `apps/hello.plan` byte size: **`257 B`** (`-185 B`, `-41.9%` vs `442 B` on Format-6; `apps/notes.plan` `5,131 B -> 4,986 B`, `origin-collection.exl` `2,574 B -> 2,429 B`, `apps/hello` static web unchanged at `286 B raw / 118 B Br / 0 JS`, `hello_core` release example `2,068,656 B`).

### D5. Explicit Governance & Scope Waiver (`RULES.md` §Scope, `DEFERRED.md`)

Wave 1 records an explicit owner waiver in `rules/DEFERRED.md` (dated 2026-12-10) covering:
1. Authoring-surface cutover from legacy Contract syntax to Contract Slate v1 (amending `LLP 1172.013` §6 Q6 and `LLP 1209.009` D2 and superseding `LLP 1223.000`, so Beta ships strictly one syntax — Contract Slate v1 — before the `LLP 1209.008` RC1 freeze).
2. Format-7 sparse-directory container upgrade (superseding the Format-6 bit-identical-digest note in `LLP 1234`/`1235` and narrowing `LLP 1243.002`'s "no Format-7 rewrite" note to preserve `1243.002`'s framed component ABI while upgrading only the wire container).

---

## 3. Four-Wave Execution Plan (Each Wave Lands Green Through `scripts/gate`)

| Wave | Scope | Blocking Verification Gate |
|---|---|---|
| **Wave 1: Slate v1 Parser, CST, Formatter & Converter (`contract-syntax`)** | Update `grammar_table.rs` + `contract/lower/src/editor_grammar.rs`; add `contract/syntax/src/slate/` (lexer, parser, `Option<CstSink>`, AST-verified `format_slate`, `SlateFix`, direct `File` AST construction, `data`/`pages=`) + temporary `legacy_to_slate` converter; land `apps/hello` thin slice (`W4`) first, then widen across all `main` AST constructs; record `DEFERRED.md` waiver. | `apps/hello` compiles end-to-end (`web` 286/118 B, native `hello_core` passes); per-file canonical AST equality, app-root Plan/EXCL byte identity, and refusal-ID equivalence pass on `apps/` and `semantics/corpus/` (`W1` seeded checks); `scripts/gate` green. |
| **Wave 2: Tooling Continuity + `apps/`, `contract/lib/`, `semantics/corpus/`, Docs Cutover** | Port `session/src/edit.rs`, `forma_contract.rs`, `cli/src/ops/fmt.rs`, `contract/cli/src/edits.rs`, `semantics/difftest/src/gen/*`, `cli` templates, `vocab/card.md`, `web/AUTHORING.md`; convert `contract/lib/*.contract`, all `121` `apps/**/*.contract`, and all `304` `semantics/corpus/**/*.contract` to canonical formatted Slate v1. | Bit-identical Plans & `EXCL` envelopes vs pre-Wave-2 baselines; `web/ratchets/*.toml` 100% green; `cd semantics && lake build` (`0 sorry`); `contract-difftest -- gate` & `quick` green; `session/edit` + `forma` + `apps/shop` + `apps/notes/release` green; `scripts/gate` green. |
| **Wave 3: Remaining Fixtures, Inline Tests & Complete Legacy Syntax Deletion (`P17`, `W5`)** | Convert remaining `.contract` test files (`web/tests/`, `apple/tool/`, `contract/`, `diag/fixtures/`, `session/`, `engine/`, `painted/`, `explore-engine/`, etc.) and inline Rust `.contract` test strings to Slate v1; update `copied/contract.toml` rejection fixtures; **delete** legacy lexer, legacy parser, legacy formatter, transitional dispatch, and converter. | Zero legacy parser/formatter code remains; legacy syntax refused with actionable diagnostic; full workspace tests (`contract`, `web`, `engine`, `session`, `apple`, `android`, `sdui`, `semantics/difftest`) green; `scripts/gate` green. |
| **Wave 4: Format-7 Sparse Directory, `PlanCodec`, `EXCL` & OTA Admission (`P9`, `W5`)** | Upgrade `plan/build.rs`, `plan/build/codec.rs`, `plan/src/collection.rs`, `engine/core-plan/`, `engine/core-link/`, `apple/stamp/`, `delivery/`, `android/`, `sdui/`, `web/` to Format-7 (`FORMAT_VERSION = 7`, `header_mask`-first layout, sparse directory, `EXT_FEATURES`, fail-closed `decode_admitted::<MASK>`); **delete** Format-6 decode, 4-tier digests, and `ComponentPlanLink` in the same wave; lock empirical `apps/hello.plan` ratchet. | `decode(encode(p)) == p` across all apps; `W1` seeded unadmitted-table refusal in `plan` and `delivery`; `apps/notes/release` `EXCL` + `apps/shop` frames + `apple/stamp` + `web/ratchets` + `semantics/difftest` green; `scripts/gate --all` green. |
