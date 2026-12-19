# LLP 1211: Terminal host and TUI applications over `CoreEngine`, `exact-scene`, and the unified data layer

**Type:** RFC
**Status:** Implemented (r3), 2026-12-05 (owner waiver under `rules/DEFERRED.md` and LLP 1207 D8 for adding the terminal host and its four in-tree consumers while holding zero byte and symbol impact on web, iOS, and Android builds)
**Scope:** Native terminal host (`host/terminal`) presenting `CoreEngine` + `exact-scene` into character cells in full-screen and inline scrollback modes via a separately linked revision-stamped companion snapshot, terminal `Links.layout` factory, `Calls` / `Reply::Called` door, and stateless `ibex3` `RealmTemplate` execution; shipping four in-tree consumers in W4 vertical slices: `apps/notes` (`terminal.contract`), `apps/llp` (Markdown/LLP corpus reader over `exact3/markdown`), `apps/vim` (modal editor with TypeScript reducer on `ibex3` + crash-safe Rust document store), and `apps/harness` (inline scrollback coding-agent harness); implementer: terminal/runtime lane; target date: 2026-12-19
**Governs:** `host/terminal/`, `engine/core-data/src/terminal_surface.rs`, `engine/core-layout/src/terminal.rs`, `engine/core-engine/src/terminal_companion.rs`, `engine/core-engine/src/terminal_companion/tests/`, `engine/core-plan/src/terminal.rs`, `apps/notes/terminal.contract`, `apps/llp/`, `apps/vim/`, `apps/harness/`
**Systems:** `host/terminal/`, `engine/api/`, `engine/core/`, `engine/core-data/`, `engine/core-plan/`, `engine/core-link/`, `engine/core-layout/`, `engine/core-engine/`, `scene/`, `markdown/`, `apps/notes/`, `apps/llp/`, `apps/vim/`, `apps/harness/`, `apps/tui-monitor/`, `apps/tui-kanban/`, `apps/tui-git/`, `apps/tui-log/`, `apps/tui-fire/`, `apps/unbridled/`, `rules/DEFERRED.md`
**Related:** LLP 0000, LLP 1045 (Markdown), LLP 1101 (terminal apps), LLP 1172 (P1, P2, P3, P9, P11, P12, P14, P15, P16, P18), LLP 1172.001 (presenters and the scene), LLP 1172.005 (the engine and its shell), LLP 1172.023.000 (the scene), LLP 1172.026 (data at full speed), LLP 1177.010 (W1–W9), LLP 1177.024 (focus from the applied revision), LLP 1186 (layout and text), LLP 1190 (`engine/core`), LLP 1206 (Exact 3 values), LLP 1207 (D5, D8), LLP 1208 (`ibex3`), LLP 1210.000, LLP 1210.003

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1211/zero-mobile-web-cost` | Adding `host/terminal` and its terminal companion/layout extensions leaves `scene/tables/scene.json` untouched for shipping hosts and adds zero bytes and zero symbols to non-terminal web, iOS, and Android `hello` builds (P9). | `cargo test -p exact-terminal --test zero_cost non_terminal_links_refuse_terminal_surface_and_surface_sample && cargo test -p exact-core-products --test selection` | holds |
| `1211/single-engine-and-cell-layout` | Terminal plans admit `surface = "terminal"`, parse `ch`/`lh` lengths across `StyleCodec`, and solve layout once via `layout/` through a terminal-only `Links.layout` factory with injected `CellPlatform: StyledPlatform` (P11). | `cargo test -p exact-terminal --lib && cargo test -p exact-terminal --test notes` | holds |
| `1211/revision-atomic-presentation` | `host/terminal` paints and dispatches input strictly from an acknowledged `exact_scene::Snapshot` paired with a revision-stamped terminal companion snapshot, activating hit maps and acknowledging the revision only after the frame is written (P12). | `cargo test -p exact-terminal --test zero_cost seeded_post_flush_arming_blocks_unshown_shortcut_press` | holds |
| `1211/engine-key-and-command-door` | Keyboard input, `aria-keyshortcuts`, modal `cancel`, host commands (`close`, `openURL`, `scrollIntoView`, `scrollBy`, `focus`), and synchronous surface samples execute through `CoreEngine` and are verified hostlessly (P14, P16). | `cargo test -p llp-terminal && cargo test -p harness-terminal` | holds |
| `1211/native-call-door-and-stateless-ibex` | Rust app modules (`apps/llp`, `apps/harness`) and TypeScript modules (`apps/vim` on stateless `ibex3` `RealmTemplate`) deliver answers solely through `Calls::take_calls` → `Engine::deliver(..., Reply::Called)` without reviving legacy `runner/` traits or storing authoritative user buffers in an ephemeral VM heap (P11, P14). | `cargo test -p exact-vim --test vim` | holds |
| `1211/vt100-screen-contract` | Full-screen and inline terminal output verified through an in-memory `vt100` emulator satisfies cell tiling, modal hit-scoping, typed-ahead arming, resize safety, and timer-free settled scrollback retirement (P16). | `cargo test -p harness-terminal --test harness` | holds |
| `1211/four-shipping-consumers` | `apps/notes` (`terminal.contract`), `apps/llp`, `apps/vim`, and `apps/harness` compile under `Profile::Terminal`, boot on `host/terminal`, and pass end-to-end headless `vt100` interaction tests. | `cargo test -p exact-terminal -p llp-terminal -p exact-vim -p harness-terminal` | holds |

## Summary

Exact 3 already carries the compiler, schema, plan, and style foundations for terminal applications: `Profile::Terminal` in `contract/lower`, per-row `"terminal": "cell" | "admit" | "quantize"` admission in `scene/tables/schema.json`, `Plan::decode_terminal` in `plan/`, and `8×16` `ch`/`lh` cell units in `engine/style/api/src/css/cells.rs`. Now that the `LLP 1210` cutover has retired `engine/interim`, `runner/`, `kernel/`, `textflow/`, and `vendor/taffy/`, Exact 3 has one engine (`CoreEngine`), one layout solver (`layout/`), one retained scene (`exact-scene`), one native JS/TS carrier (`ibex3`), and one zero-dependency pure Markdown parser (`markdown/`).

This RFC specifies a self-contained terminal host (`host/terminal`, crate `exact-terminal`) built cleanly on Exact 3's shipping seams with strict compile-time zero-cost isolation on mobile/web builds:

- **Zero modification to shipping `scene/tables/scene.json`:** Terminal-specific presentation facts travel in a separately linked, revision-stamped companion snapshot locked to `exact_scene::Revision`'s sequence and acknowledged only *after* frame bytes are flushed.
- **Zero forked layout engine or inline-formatting rewrite:** Terminal plans select a dedicated `Links.layout` driver factory (a function pointer costing `0 B` when unlinked) that snaps borders and cell spaces before `layout/` runs, while wrapped Markdown prose uses Contract's existing `text markup="markdown"` styled at paint time via `exact3/markdown` and unwrapped highlighted lines compose as ordinary `row`s of closed-variant `text` leaves.
- **Zero legacy `runner/` traits or ephemeral JS data loss:** App modules run through `CoreEngine`'s native `Calls::take_calls` → `Reply::Called` door, and `apps/vim` keeps `ibex3` strictly stateless (`RealmTemplate`, ~33 µs reset) as a pure modal grammar/command reducer over a crash-safe Rust document store.

Four in-tree consumers ship in strict W4 vertical slices: `apps/notes` (`terminal.contract`), `apps/llp` (Markdown/LLP reader), `apps/vim` (TypeScript + `ibex3` modal editor), and `apps/harness` (inline scrollback coding-agent harness).

---

## 1. Governance and Guardrails

Under `rules/DEFERRED.md` and LLP 1207 D8, public beta targets Web, iOS, and Android. This RFC proceeds under an explicit project-owner waiver with four hard guardrails:

1. **Compile-time zero cost to non-terminal targets (P9):** `host/terminal` is an independent workspace crate; no web, iOS, or Android crate links it. `scene/tables/scene.json`'s default catalogue is not widened (each added side table costs ~3 KB on `hello`, and Android instantiates `CoreEngine` with `SELECT = u16::MAX`). No terminal hook is gated on `#[cfg(feature = "std")]`. All terminal-only layout/scene/event hooks sit behind `Links` function pointers or a dedicated `#[cfg(exact_terminal)]` boundary never enabled by mobile/web builds.
2. **Revision-atomic, post-flush presentation (P12):** Every fact the painter or input hit-tester reads comes from an acknowledged `exact_scene::Snapshot` paired with its same-revision terminal companion snapshot. The host stages the painted grid and hit map, writes the frame bytes, and only *then* activates the hit map and acknowledges the revision — preventing typed-ahead input from arming against an unshown dialog.
3. **One semantics, one door (P11, P14):** One engine (`CoreEngine`), one layout solver (`layout/`), one Markdown parser (`markdown/`), one computation door (`Calls::take_calls` → `Reply::Called`), and strictly stateless `ibex3` `RealmTemplate` (`LLP 1208` D3).
4. **True W4 vertical slicing (`RULES.md`):** Slice 1 boots `apps/notes/terminal.contract` end-to-end on full-screen `host/terminal` using existing `Press`/`Text`/`Back`/`Scroll` events *before* adding key handlers, host commands, Markdown styling, `ibex3` editing, or inline scrollback.

---

## 2. Self-Contained Terminal Contract

### D1. Explicit terminal entries, cell units, and capability facts

- **Explicit entry:** A terminal UI is authored as a dedicated `.contract` entry (`terminal.contract`) compiled under `Profile::Terminal` into a Format 6 plan with `surface = "terminal"`. `Plan::decode_terminal` accepts only terminal plans; GUI hosts refuse them at decode. There is no automatic projection of pixel GUI layouts into cells.
- **One vocabulary, build-time refusal:** Terminal entries use ordinary Contract tags and CSS properties admitted by `scene/tables/schema.json`'s per-row `"terminal"` column (`admit`, `cell`, `quantize`; absent = compile refusal). Lengths use CSS cell units `ch` (1 column = `8.0` layout px) and `lh` (1 row = `16.0` layout px), percentages, `fr`, `auto`, `min-content`/`max-content`, and `0`; pixel/point/viewport units fail closed at compile time.
- **Closed-alternative style discipline (P9/P18):** Terminal entries preserve `engine/core-plan`'s closed-alternative baked-style model. Highlighting in Contract uses closed finite semantic variants (`match` over highlight kinds), never open runtime CSS strings.
- **Negotiated capabilities as web facts:** At launch the host probes `DA1`, `XTVERSION`, `DECRQM`, `OSC 11` (background luminance → `prefers-color-scheme`), kitty keyboard/graphics protocols, and window size (`TIOCGWINSZ` / `SIGWINCH`), exposing viewport size via `exactViewport()` and terminal metadata (`mode`, `images`, `colors`, `log`, `printed`, `seq`) via a synchronous host surface sample (`exactSurface("terminal")`). All capabilities are overridable via `prefer` for deterministic testing.

### D2. Surface admission and cell box layout (`Links.layout` factory)

- **Surface admission:** Admit `surface = "terminal"` in `engine/core-plan` (lifting the blanket `surface.non-gui` refusal when terminal links are selected).
- **Complete `ch`/`lh` parsing:** Add `ch`/`lh` (`8.0`/`16.0` px) parsing to `StyleCodec::F32` in `engine/core-link/src/box_values.rs` so `row-gap`, `column-gap`, and `border-width-*` resolve identically to `Dimension` rows.
- **Cell-quantized layout via `Links.layout`:** Rather than adding `Env` branches to the shared mobile/web `CoreLayoutDriver`, wire a terminal-specific `LayoutDriverFactory` through `Links.layout` (already a function pointer — `0 B` when unlinked):
  - Any drawn border side occupies one full cell (`8` px horizontal, `16` px vertical).
  - Point padding, margin, and gap quantize to whole cells on their axis.
  - Control/field leaves report whole-cell intrinsic metrics rather than mobile pixel defaults.
  - `CellPlatform: exact_scene::text::StyledPlatform` (UAX #29 grapheme clusters, UAX #14 line breaking, East Asian wide = 2, emoji presentation = 2, ambiguous = 1) floors offered definite widths to whole columns (`floor(w / 8) * 8`) before wrapping so layout line breaks, painting, caret placement, and link hit rects agree exactly.

### D3. Revision-stamped terminal companion snapshot (zero `scene.json` bloat)

`exact_scene::Snapshot` under the default build omits or `#[cfg]`-gates `Href`, `FieldHints`, ordered `open_modals`, `border-style`, `opacity`, `text-decoration`, `whitespace`, `text-overflow`, scroll content bounds, `id`, `aria-keyshortcuts`, `role="log"`, `aria-busy`, and `markup="markdown"`. Adding those tables to `scene/tables/scene.json` would bloat every shipping mobile/web `hello` build.

Instead, `host/terminal` follows `scene/focus`'s separate-crate companion pattern:

- Leave `scene/tables/scene.json`'s default catalogue unchanged (`0 B` impact on Web, iOS, and Android).
- At revision commit, the terminal and shared CPU display hosts use the same `TerminalCompanion` extractor. Its record carries the scene revision and these facts.
  - ordered `open_modals: Vec<String>` (preserving opening order, unlike a `BTreeSet`),
  - the presence of a submit handler on a single-line field and field preferences for `inputmode`, `maxlength` in UTF-16 units and light and dark `::placeholder` colors (LLP 1197 D2). Publish a revision even when only a limit, hint or color changes.
  - per-node optional metadata (`id`, `test_id`, `href`, `aria_keyshortcuts`, `placeholder`, `secure`, `value`, `role_log`, `aria_busy`, `markup_markdown`, `image_source`),
  - per-node terminal visual decorations (`border_style`, `opacity`, `text_decoration`, `font_slant`, `white_space`, `text_overflow`, `z_index`),
  - per-scroller content bounds (`content_width`, `content_height`) for scroll clamping and scrollbar rendering.
- The terminal keeps the complete node map. A pixel display can omit an opaque passive box with no other metadata (LLP 1231 D3). Compare a later metadata-only update to the omitted defaults so changing opacity alone can publish a revision.
- `host/terminal` applies `(Revision, TerminalCompanion)` as one atomic pair, paints into `Grid` + `Painted`, flushes the ANSI bytes (or `vt100` stream), and only *after* flush activates the new `Painted` hit map and acknowledges `revision`.

When building a companion, resolve each host number and read its metadata from the same borrowed row (LLP 1190 C1). A retired number yields no row. Finish the row borrow before resolving a height handle through a second reader. Keep only the owned metadata in the companion. Skip the extra property lookups for rows with no carried properties or only a list key, position and set size. Other properties follow the full path. Missing properties keep their defaults. A painted placeholder colour still applies when the field carries no input preferences. Check busy flags, live regions, tab order and placeholder colours with `cargo test -p exact-core-engine --lib terminal_companion::tests::carried`.

After resolving a live companion handler, refresh the frames its action can read from the current scene. Use the same geometry read as native action dispatch. Skip frame collection for plans without geometry reads. A drag that spans a viewport change must compare the release point to the newly displayed frame (LLP 1263.003 D1).

### D4. Rich text without an inline-layout engine rewrite

In a monospace terminal grid, bold, italic, underline, strikethrough, and color never change glyph advance width. Therefore layout needs no multi-run inline formatting engine:

- **Wrapped Markdown prose (`apps/llp`, `apps/harness`):** Author with Contract's existing `text markup="markdown"`. Layout measures the plain text (after stripping hidden Markdown markers via `exact3/markdown::plain` / `pieces`) with `CellPlatform`; at paint time, `host/terminal` styles each character cell directly from `exact3/markdown::style(source, None)` / `pieces(source)` (one parser across Exact 3, P11). Inline links carry their cell rectangles into `Painted::runs` for click dispatch.
- **Unwrapped highlighted lines (`apps/vim` viewport, diffs, syntax-highlighted code, ANSI art):** Render each line as an ordinary `row` of closed-variant `text` leaves using Contract's existing flex layout and closed-alternative styles.

### D5. Keyboard, focus, commands, and synchronous surface samples

An editable field paints and moves by grapheme cluster. In a textarea, unhandled Up and Down stay in the field and move one displayed row at the same cell column, including across soft wraps. Both cells of a wide glyph target its leading edge. A click uses the field positions in the last flushed frame, including scrolling and password masking. After typing or pasting, the caret follows the resulting cluster even when the edit joins adjacent text. A pasted CRLF counts as one line break in a textarea and one space in a single-line field. Check with `cargo test -p exact-terminal --test regressions`.

The terminal dispatches key presses and repeats. Kitty keyboard flag replies and key releases leave focus unchanged (`kitty_replies_and_releases_do_not_move_focus`).

- **Slice 1+2 (immediate boot of `apps/notes`):** `host/terminal` owns the active focus responder and sequential `Tab`/`Shift-Tab` traversal over the acknowledged `Snapshot` + active ordered modal scope (matching `LLP 1172.023.000` §4–5 and `LLP 1177.024`), mapping Enter/Space → `Event::Press`, typing → `Event::Text`, Esc → `Event::Back`, arrows/PgUp/PgDn → `Event::Scroll`. Traversal skips a negative `tabindex`. Explicit focus and shortcuts can still reach that control. An index change that adds or removes a stop reaches the host even if all scene rows look the same.
- **Slice 3+ (`apps/llp`, `apps/vim`, `apps/harness`):**
  - Add key dispatch (`handlers.event.key`, `handlers.event.cancel`) and `aria-keyshortcuts` matching through `CoreEngine` behind `#[cfg(exact_terminal)]` (or zero-cost `Links` hooks), resolving targets against the acknowledged revision with ancestor bubbling and modal scoping, verified hostlessly.
  - Admit `command.close`, `command.openURL`, `command.scrollIntoView`, `command.scrollBy`, and `command.focus` and drain them on the host after each turn.
  - Add a synchronous host surface sample (`exactSurface("terminal")`) beside `exactViewport` that updates a resource row and triggers dependent resource re-asks **without** firing a layout resize and while keeping the prior settled resource value visible while pending (preventing live-tail flicker on inline retirement).

### D6. Terminal substrate port, rendering modes, and timer-free streaming/retirement

- **Ported from `exact2/host/terminal`** (scrubbed with commit provenance): `grid.rs`, `term.rs` + `term/unix.rs`, `keys.rs`, `color.rs`, `image.rs`, `measure.rs` (behind `CellPlatform`), and `vt.rs` (`vt100` virtual terminal emulator).
- **Written fresh for Exact 3 (W1–W9):**
  - `host.rs` — terminal event loop driving `CoreEngine` + `(Snapshot, TerminalCompanion)` + `Calls::take_calls()` → `Reply::Called` (sharing the carrier contract of `session/src/carried.rs`) + HTTP/fixture `Work::Http` delivery, with post-flush revision acknowledgement.
  - `paint.rs` — single walk of `(Snapshot, TerminalCompanion)` into `Grid` + `Painted`, including `markup="markdown"` cell styling via `exact3/markdown`.
  - `pointer.rs` — presented-frame hit-testing, ordered modal isolation, wheel routing, and inline link run dispatch.
  - `cli.rs` — headless `vt100` driver (`print`, `print --all`, `document`, `tree`, `layout`, `tap`, `type`, `key`, `wheel`, `resize`, `prefer`, `until`, `screenshot`).
- **Two modes, staged cleanly:**
  - **Full-screen (`Mode::Fullscreen`, Slice 1–4):** Alternate screen, diffing cell updates, modal dimming, scrollers, terminal caret (`DECSCUSR`).
  - **Inline scrollback (`Mode::Inline`, Slice 5):** Settled `role="log"` children (`aria-busy != true`) paint without overlays and flush once into native terminal scrollback; the live tail redraws below; open modals grow downward without erasing scrollback.
  - **Timer-free streaming & retirement:** Because each `Reply::Called` spends its capability once, background streaming updates (LLM tokens, tool progress) wake the terminal poll loop, which increments the synchronous `exactSurface("terminal")` record's `seq` (and updates `printed` after flushing settled rows) with zero layout resize. `apps/harness/terminal.contract` passes `(terminal.mode, terminal.printed, terminal.seq)` to `session(...)`, so every streaming batch and every scrollback retirement re-asks immediately without a 1 ms timer workaround while holding O(live tail) live memory (P1).

### D7. Unified data layer and honest `apps/vim` TypeScript boundary

- **Rust call modules (`apps/llp`, `apps/harness`):** Execute behind `CoreEngine`'s `Calls::take_calls` → `Reply::Called` boundary (no legacy `host_seams::DataSource`). Long/streaming calls run on a worker thread and wake the terminal poll loop.
- **Stateless TypeScript on `ibex3` (`apps/vim`):** Keep `js/ibex` strictly stateless (`RealmTemplate`, ~33 µs reset, `LLP 1208` D3) so routine containment faults (`MemoryLimitExceeded` / `TurnTimeout`) never corrupt or lose unsaved documents.
  - **TypeScript (`apps/vim/app.ts` compiled to `.ibc` via `exact-js-ibex-compile`):** Pure reducer `(ModalState, KeyChord, LineContext) -> (NextModalState, EditorIntent[])` owning the entire modal grammar — Normal/Insert/Visual/Command/Search mode transitions, numeric counts and operator-pending parser (`5j`, `3dw`, `dd`, `yy`, `r<c>`), Ex command parser (`:w [path]`, `:q`, `:q!`, `:wq`, `:e <path>`, `:<line>`), and statusline formatting — returning high-level typed intents (`Move`, `FindNext`, `DeleteRange`, `InsertText`, `ReplaceChar`, `YankRange`, `Paste`, `Undo`, `Redo`, `Save`, `Open`, `Quit`).
  - **Rust host (`apps/vim/host`):** Owns the authoritative versioned document buffer, registers, whole-file search, undo/redo log, path-scoped file I/O, optional Format 2 swap checkpoint (`store/file-host`), and executes returned `EditorIntent`s before projecting only the visible viewport rows (~24–60 lines) to `apps/vim/terminal.contract`.
- **Format 2 durable collections:** Lifting `plan/src/collection.rs:415`'s terminal refusal and wiring `StyleColumn::Terminal` in `Collecting` is tracked cleanly as a follow-up once the four slices land.

---

## 3. Four In-Tree Consumers and W4 Vertical Slice Plan

Each slice is independently built, tested, and verified against `1211/zero-mobile-web-cost` before opening the next:

1. **Slice 1 — Full-screen thin vertical slice + `apps/notes`:**
   - Admit `surface = "terminal"`, add `ch`/`lh` parsing in `engine/core-link/src/box_values.rs`, add terminal `Links.layout` factory, and build the separately linked `TerminalCompanion` snapshot extractor.
   - Port engine-agnostic substrate from `exact2/host/terminal` (`grid`, `term`, `keys`, `color`, `image`, `measure`, `vt`) and write fresh `host`, `paint`, `pointer`, `cli` over `CoreEngine` + `(Snapshot, TerminalCompanion)`.
   - Add `apps/notes/terminal.contract` + `notes-terminal` sharing `apps/notes/app.contract`'s declarative `routes nav`, `Note` shape, `Draft` enum, and HTTP/fixture replies; verify full list → detail → edit → save → back flow through `vt100` AND verify `0 B` delta on `hello`.
2. **Slice 2 — Engine keys, shortcuts, commands, and `apps/llp` (Markdown & LLP corpus reader):**
   - Add `Event::Key`, `handlers.event.{key,cancel}`, `aria-keyshortcuts`, host commands (`close`, `openURL`, `scrollIntoView`, `scrollBy`, `focus`), and `markup="markdown"` paint styling via `exact3/markdown` (extending `exact3/markdown` only for any `llp/` construct needed).
   - Port `apps/llp/data` onto `Calls` / `Reply::Called`, port `apps/llp/terminal.contract` + `llp` binary; verify on Exact 3's own `llp/` corpus via `vt100` (tree, outline, `/`/`n`/`N` find, links, cross-reference clicks, `scrollIntoView`, zero-relayout scroll).
3. **Slice 3 — `apps/vim` (Basic modal editor on stateless `ibex3`):**
   - Wire `exact-js-ibex` (`RealmTemplate`) + `exact-js-ibex-compile` into `host/terminal` and build `apps/vim/{app.ts,terminal.contract,host}` (binary `exact-vim [file]`) with the pure TS modal reducer + crash-safe Rust buffer/undo/search/swap host.
   - Measure local-edit keystroke-to-ANSI latency (`< 2 ms` median on a 2,000-line file) and document-wide operations (`/` search, `G`) separately; pass full `vt100` modal editing, undo/redo, file save, and containment-survival tests.
4. **Slice 4 — Inline scrollback mode + `apps/harness`:**
   - Add synchronous host surface sample (`exactSurface("terminal")` with `seq` + `printed`, zero layout resize, retaining prior resource value while pending) and `Mode::Inline` scrollback flush + downward modal anchoring.
   - Port `apps/harness` (`shapes.contract`, `terminal.contract` with timer-free retirement, `apps/harness/data` over `Calls` / `Reply::Called` + `exact3/markdown`, `harness` binary) and port the full `vt100` inline regression suite (typed-ahead into new dialog, `/clear` preserving prior scrollback, burst taller than screen, link-only redraw, inline wheel inside modal, resize re-anchoring, settled entry under open modal, model attribution).
5. **Slice 5 — Gate & governance:**
   - Register workspace crates in root `Cargo.toml`, `pieces.toml`, `owners.toml`, and `loop/tables/units/`; update `llp/0000-exact3.explainer.md` and `llp/1211` property rows (`holds` with concrete `cargo test` commands); pass `scripts/gate`.
