# Held-out layout geometry

This test-only crate runs the layout solvers against geometry in the public
[web-platform-tests](https://github.com/web-platform-tests/wpt). The Rust converter
uses neither the browser nor executable test scripts to compute geometry. A
separate browser replay checks the admitted files against the original harness.

Set `EXACT_WPT_DIR` to a checkout at the first line of
[`manifest.txt`](manifest.txt). To populate a fresh directory, run these
commands from the workspace root.

```sh
git init "$EXACT_WPT_DIR"
git -C "$EXACT_WPT_DIR" remote add wpt https://github.com/web-platform-tests/wpt.git
git -C "$EXACT_WPT_DIR" fetch --depth=1 --filter=blob:none wpt "$(head -n 1 layout/wpt/manifest.txt)"
git -C "$EXACT_WPT_DIR" sparse-checkout set resources fonts css/support css/CSS2 \
    css/css-flexbox css/css-grid css/css-sizing css/css-position css/css-align \
    css/css-box css/css-display css/css-values
git -C "$EXACT_WPT_DIR" checkout --detach FETCH_HEAD
```

The manifest pins the Git commit and SHA-256 of every selected file. For
each file in bytewise path order, the digest reads the UTF-8 relative path,
a zero byte, the content length as an unsigned 64-bit big-endian integer,
and the file contents. The same verified bytes supply the document and
its local dependencies. The selected directories include the CSS2 layout
chapters and the shared styles and scripts they can reference.

```sh
EXACT_WPT_BROWSER=/path/to/chrome-headless-shell \
  cargo test --release -p exact-layout-wpt --test wpt -- --include-ignored --nocapture
```

Set `EXACT_WPT_BROWSER` to the headless browser executable (a relative path is
read from the workspace root) and have Bun on `PATH` to replay the harness. The
replay serves the browser only the verified bytes, on loopback, and answers 404
for any other path. It loads each admitted document at 800 by 600 CSS px and
checks the window, root client and scroll dimensions at every checker call.
It then loads the converter's reading of the document. This keeps the same
elements, attributes, text and scripts. Each `style` attribute holds the
computed style the converter handed to the engine. The reading drops author
sheets. It generates rules for supported pseudo-elements and for the grid
width change described below. For every node each checker call visits,
the browser must compute the same boxes, client and scroll sizes,
display, padding and margins in both documents, and must use every declaration
of the reading. The width and height expectations must also agree, since a
script can derive them from boxes outside the checker's visits. A file that
differs is refused as `browser reading differs`.
The browser runs sandboxed unless `CHROME_NO_SANDBOX=1` says the host cannot
start one. [`browser.tsv`](browser.tsv) records, for each file the converter
classifies, `pass` or `reading-differs`, the harness subtest count and the
checker call count, from Headless Chrome 156.0.8078.4. The Rust suite checks
the record against its admission and counts, and the hourly unit requires the
live replay to reproduce it.

Without the checkout, `cargo test -p exact-layout-wpt` runs the authored
fixtures. Set `EXACT_WPT_DETAILS=1` to print a row per selected file, including
the first mismatch or refusal. The check prints a proposed directory ledger
and fails if it differs from [`ledger.tsv`](ledger.tsv). Each matched digest
covers the full relative file names in bytewise order with zero-byte
terminators. Every directory is listed, including empty selections. The
ledger also lists each matching file by name. To record new matches after
replaying the pinned browser, set `EXACT_WPT_REFRESH=1` and run the
`suite::held_out_geometry_ledger` test with `--ignored --exact`. Both commands
refuse lost matches by name, and the ordinary replay names new matches.

## Admission

- **Documents.** Standards-mode HTML must parse without errors. The reader
  can verify three forms of HTML parser recovery by parsing a second copy.
  It can remove one redundant `<body>` start tag, make implied rows explicit
  before the first `td` in a table or row group, or move the three verified
  harness scripts from between `</head>` and `<body>` into the head.
  The second parse must be error-free and reproduce the same ordered node
  tree and document mode. The converter uses the original tree and the
  browser receives the original source.
  ASCII is admitted without an
  encoding declaration. Non-ASCII bytes require UTF-8 with a BOM or a UTF-8
  `meta charset` in the head within the first 1,024 bytes. Other declarations and
  response headers are refused. The DOM is depth-checked before conversion.
- **Elements.** The [HTML rendering rules](https://html.spec.whatwg.org/multipage/rendering.html#non-replaced-elements)
  supply block display for `html body div p section article main header footer aside nav hgroup search figure figcaption form`,
  headings `h1` through `h6`, `pre`, `hr`, `fieldset` and `legend`,
  inline display for `span a code` and the unknown HTML elements `container item`,
  a forced break for `br` in the inline contexts below,
  and no box for `head style script title meta link`.
  The body starts with 8 px margins, paragraphs with 1 em block margins, and figures
  with 1 em block and 40 px inline margins. A horizontal rule has 0.5 em
  block margins, automatic inline margins, a 1 px inset border and hidden
  overflow. The flow and section elements with HTML
  isolation defaults use `unicode-bidi:isolate`. These are user-agent defaults, so
  author CSS can override them. Headings have bold weight and level-specific
  relative sizes and margins. Preformatted blocks preserve whitespace and have
  1 em block margins. The default family on `pre` and `code` is monospace.
  The browser profile uses 16 px proportional and 13 px fixed defaults.
  The converter does not measure monospace glyphs. Lists with markers
  are outside admission. Replaced elements with verified dimensions or
  ratios use measured leaves. A matching `::before` rule stays in the browser
  reading and generates no layout child on a replaced element.
  [HTML §15.3.3–15.3.7](https://html.spec.whatwg.org/multipage/rendering.html#flow-content)
- **Replaced elements.** [The dimension reader](tests/replaced.rs) supplies
  natural sizes and ratios for supported `img`, `canvas` and `svg` elements.
  Two positive absolute SVG dimensions supply the ratio ahead of `viewBox`.
  A `viewBox` alone supplies a ratio with no natural dimensions. The layout
  solver resolves the used size from the available space and CSS constraints.
  [SVG 2 §8.12](https://www.w3.org/TR/SVG2/coords.html#IntrinsicSizing)
- **Attributes.** `id class style title data-*`, `dir=ltr|rtl`, and empty or English
  `lang` are admitted globally. `dir` supplies direction and bidi isolation.
  `html` allows the HTML namespace declaration, `a` allows `href`, and `body` allows
  `onload`. `script` allows `src type`, `style` allows `media type`, `link` allows
  `rel href media type`, and `meta` allows UTF-8 and test metadata. Links may be a
  verified stylesheet or one of the named test reference relations. A titled
  stylesheet, linked or inline, joins a named set and is refused. Other
  presentational hints, including body margin attributes, are refused. A `br`
  element admits no attributes or authored declarations.
- **Selectors.** ASCII type, universal, class, ID, attribute presence, child and
  descendant selectors, adjacent and general siblings, simple attribute
  comparisons, `:root`, first, last and only child or type selectors,
  literal and An+B nth positions, and comma lists.
  [Selectors 4 §§6, 13, 15](https://www.w3.org/TR/selectors-4/#structural-pseudos)
  CSS whitespace is space, tab, LF, CR, or form feed. A rule supplies declarations
  only when its selector matches an element. Unmodelled selectors, applicable
  declarations and inline declarations are refused by name. Before ranking
  declarations, the converter discards a literal `left` or `right` on
  `align-self` or its `-webkit-` alias. These keywords are valid on
  `justify-self`. The pinned browser also discards `position: -webkit-sticky`,
  so it cannot override `position: sticky` even with `!important`. It also
  discards an invalid single-keyword `writing-mode`
  declaration. Sideways modes, legacy SVG aliases, CSS-wide keywords and
  unsupported scripted writes still cause a refusal. The cascade applies
  importance, inline precedence, specificity and source order.
  [CSS Writing Modes 4 §3.1](https://www.w3.org/TR/css-writing-modes-4/#block-flow) ·
  [CSS Align 3 §6](https://www.w3.org/TR/css-align-3/#self-alignment) ·
  [CSS Cascade 5 §5](https://www.w3.org/TR/css-cascade-5/#filtering)
- **Viewport queries.** A top-level `@media` rule may compare physical
  `width` or `height` with `=` and a nonnegative integer length in
  `px`, `vw`, `vh`, `vmin` or `vmax`. Resolve these units against the full
  800 by 600 px viewport even with forced scrollbars. Matching rules enter
  the cascade in source order. Refuse compound queries and nested at-rules.
  [Media Queries 4 §4](https://www.w3.org/TR/mediaqueries-4/#mf-dimensions) ·
  [CSS Values 4 §6.1.2](https://www.w3.org/TR/css-values-4/#viewport-relative-lengths)
- **Properties.** [The declaration and value allowlist](tests/values.rs) covers
  horizontal sizing, box edges, display, positioning, floats, flex and grid,
  overflow, text, and the named paint-only forms. Length conversion accepts px,
  percentages, em, rem and the font-relative units below in their listed
  contexts. Additive `calc()` uses those units in length-valued box and
  grid properties, with whitespace around the operators. Terms cancel in
  double precision before the result narrows. An absolutely positioned
  box has a definite percentage basis for width and height. Keep signed
  terms in a calculation with a nonzero percentage so box sizing can
  clamp the result after resolution. Refuse other calculations that need
  a nonnegative range clamp, and refuse a zero percentage sum.
  [CSS Values 4 §10.12](https://drafts.csswg.org/css-values-4/#calc-range)
  For static width, height and logical size declarations, including their
  minimum and maximum bounds, the converter follows pinned Chrome. It drops
  `-moz-available` before the cascade and maps `-webkit-fill-available` to
  `stretch`. Scripted assignments still require the standard value.
  Only the named logical box properties map to physical properties. The root
  must have zero margin and retain normal placement in the initial containing
  block. [CSS Values 4 §10](https://www.w3.org/TR/css-values-4/#calc-notation)
- **Empty controls.** A default text `input`, `textarea` or `button` can be
  measured alone in a fixed-size, top-aligned inline block directly inside
  an unstyled body. Both sizes and their limits must use pixels or `stretch`,
  with explicit padding and borders. Checks can measure only border-box
  sizes below the body. Before the first check, the harness replaces the
  contents of `#log` or appends a new log to the body. Reserve `id="log"`
  for the harness and exclude styles that depend on later siblings.
  The only permitted edits change `box-sizing`.
  The browser uses the native control and font in both the original page
  and the converter's reading. The solver uses the button's default border
  box and the text controls' content boxes.
- **Named grid lines.** Track lists retain line names and `repeat()` in the
  browser reading. For placement, the grid solver numbers lines before
  `auto-fit` collapses empty tracks. Adjacent copies share an edge and each
  case-sensitive name counts once on that edge. A named automatic repeat
  requires a size known before child placement, either a pixel size or an
  automatic block size with a pixel limit. The grid must have a block,
  flow-root or inline-block parent. Positioned grids outside the flow, aspect
  ratios and unresolved box constraints are refused.
  A bare `span` on any edge invalidates the static placement declaration
  before the cascade. When both edges supply valid spans, the start span
  wins. Without a definite opposite line a named span covers one track.
  [CSS Grid 2 §7.2.3](https://www.w3.org/TR/css-grid-2/#repeat-notation)
  and [§8.3.1](https://www.w3.org/TR/css-grid-2/#grid-placement-errors)
- **Table sizing.** A horizontal in-flow `display:table` can be empty or
  contain block-level boxes. Those boxes share one anonymous cell, so their
  floats occupy the same formatting context. The table solver fits the
  columns to the available width. A percentage limit uses the full containing
  block even when a float narrows the space. The reader refuses inline
  margins after a float and generated content on in-flow tables.
  An absolutely positioned CSS table can have a block `::before` in its
  anonymous cell. It needs four pixel insets, two automatic sizes and no
  preferred ratio. Normal alignment fits the content. Explicit stretch
  fills the chosen axis subject to the table minimum. Overflow alignment
  can shift the table, so the reader accepts only border-box size checks
  on these pages and refuses scripted edits.
  An HTML `table` can contain unstyled `tbody` groups and `tr` rows with
  equal counts of unspanned, automatically sized `td` cells. It defaults
  to border-box sizing, 2 px border spacing and 1 px cell padding.
  One or two whole-pixel lengths set the spacing. The outer spacing
  consumes room inside the content box. Rows and groups span their cells.
  When only table widths are checked in horizontal flow, cells may
  contain fixed inline blocks if the unverified line strut cannot
  affect those widths. The reader refuses ratio tables as
  flex items and ratio transfers across padding or borders for automatic
  widths or content-box ratios. In a horizontal grid, an empty table can
  also use vertical writing. With no columns, transferring a ratio to an
  automatic inline size requires zero border spacing.
  [CSS Tables 3 §§2.2.1, 3.9–3.10](https://drafts.csswg.org/css-tables-3/)
- **Table row baselines.** A relatively positioned flex row without
  wrapping or a single auto-placed grid row can align an HTML table with
  its peers by first or last baseline. Check only direct item offsets on
  the block axis. Require automatic sizes, a common writing mode, zero
  table borders, padding and spacing, and a stable document without
  script edits. Refuse ratios, percentage edges and generated boxes.

  A row or cell can specify `vertical-align: baseline`. Each line of a
  participating cell or peer contains one fixed, empty inline block at
  zero line height. Only a `br` may separate lines. Other cells must be
  empty. An explicit pixel minimum can widen a column. A cell's minimum
  block size does not increase the row height in the pinned browser.

  Place text-only captions with a fixed block size and nonnegative pixel
  margins before or after the rows according to `caption-side`. Their
  text stays in both browser documents. Its advance cannot change the
  measured offsets. Each edge row supplies its first shared line or,
  without one, the cell content edge furthest toward block-end.
  [CSS 2 §17.5.3](https://www.w3.org/TR/CSS22/tables.html#height-layout) ·
  [CSS Align 3 §9.1](https://www.w3.org/TR/css-align-3/#baseline-rules)
- **Block margin trimming.** `margin-trim` accepts `none`, `block`, `block-start`,
  `block-end` or both block edges. The block solver follows adjoining margins
  through empty in-flow blocks. The converter refuses trim paths that reach
  generated boxes, forced breaks or a collapse that depends on layout.
  The browser reading retains the declaration and the computed margins.
  [CSS Box 4 §3.3.1](https://drafts.csswg.org/css-box-4/#margin-trim-block)
- **Scripts.** The pinned `testharness.js`, `testharnessreport.js`, and
  `check-layout-th.js` must load in that order before a check. A literal checker
  sequence can run at the end of the body, from the body's load event, or inside a
  `document.fonts.ready` callback at either site. Inline `window.onload`
  assignments and `window.addEventListener("load", …)` accept a parameterless
  function or arrow block containing the same checks. Inline scripts and
  `onload` attributes allow ASCII and the JavaScript line terminators U+2028
  and U+2029. Named handlers cannot reuse the implicit `event` or `arguments`
  bindings. Global functions must leave the checker, harness and browser
  observer bindings intact. These include built-ins such as `Array` and
  `Reflect`, the harness callbacks and the observer's
  `add_completion_callback` registration. The optional
  `setup({explicit_done:true})` must be inline after `testharness.js` and before checks.
  No line terminator may stand between an arrow function's parameters and its
  arrow. Exactly the last call in a static sequence completes the harness.
  Linked scripts, imports and handlers discovered outside these forms can
  enter the census and receive a refusal.
  [HTML §13.2.7](https://html.spec.whatwg.org/multipage/parsing.html#the-end)
- **Grid template and placement changes.** A load handler or a script after
  the grids may call helpers with literal templates, sizes, placements and
  records of expected sizes and offsets. A helper may set expectations for
  each record in its argument list and then call `checkLayout` once. Targets
  are IDs or the first element of a class. Every check reads the published
  positions after incremental layout, including named lines and collapsed
  `auto-fit` tracks. Both browser documents run the original script.
  [CSS Grid 2 §7](https://www.w3.org/TR/css-grid-2/#grid-definition)

  An initial check may precede the first edit. A helper may set
  `grid-auto-flow` on a grid container or `order` on an in-flow grid item.
  Either edit can move items even if all box sizes stay the same.
  An invalid single identifier assigned to `grid-auto-flow` leaves its last
  value intact. CSS-wide keywords and unresolved values remain unsupported.
  Clearing `grid-template-areas` or `grid-auto-flow` requires an absent
  original declaration. The entry function can call `done()` last, or a
  fonts-ready callback can call it after the function returns. Count each
  expanded write and check toward the 256-action limit. Refuse selectors
  that read attributes or depend on later siblings. Helper writes can
  change attributes and the harness can append a log before measuring.
  Each checker selector must end in a class or an ID other than `#log`
  so a later call cannot select the new log. Reserve the class prefix
  `exact-before-` in markup, class replacements and checker selectors.
  The browser reading uses those classes to apply each element's `::before` style.
  Refuse computed arguments and edits that replace an important declaration
  or change the calculation table. Auto-placement also requires that the
  page has no existing harness log.
  [CSS Grid 2 §8.5](https://www.w3.org/TR/css-grid-2/#auto-placement-algo) ·
  [CSSOM §6.6](https://drafts.csswg.org/cssom/#dom-cssstyledeclaration-setproperty)

  Changing the grid height between a length and `auto` recomputes the
  flex fraction even when the grid sits in a fixed-height block. With
  4 px minimums and no content, 1fr and 2fr rows measure 36 and 72 px at
  108 px, then 4 and 8 px at automatic height.
  [CSS Grid 2 §12.7](https://www.w3.org/TR/css-grid-2/#algo-flex-tracks)

  A named load listener can resize an item and replace one class token
  to switch between intrinsic grid widths. Recompute the cascade for both
  class lists. Only the grid's width may change, and each check must still
  select that grid alone. A counted loop over literal records can set
  sizes and offsets to check on the direct items. Require unique IDs,
  a relatively positioned horizontal grid directly under the body and
  local measurements. Plain sibling text and an initially empty harness
  log can shift the grid without changing the items' offsets from it.
  The reading applies the new width through a rule scoped to the grid's
  ID and replacement class. Removing the rule must fail browser replay.
  [CSS Grid 2 §7.2.3](https://www.w3.org/TR/css-grid-2/#repeat-notation)

  A load handler can look up the sole grid of a class, read an offset,
  replace literal row or column lists and check the same class. Require a
  horizontal grid directly under the body. Only the direct items' margins
  and padding may be checked. Sibling text can shift the grid vertically
  without changing the inline sizes of the items' grid areas. Keep the
  text in both browser documents and refuse rules that read attributes or
  later siblings, generated boxes and a preexisting harness log.

  A named load handler that waits for fonts may iterate pairs of literal
  track limits with nested `forEach` calls. The minimum list extends the
  maximum list. Entries are `auto`, `min-content`, `max-content` or
  integer lengths from 0 px to 65,535 px. The handler appends the current
  limits to each original ID, writes a single `minmax()` track on rows or
  columns, then checks each generated ID. Count all three operations per
  target toward the 256-action limit. Preserve the order of writes and
  checks and require a unique ID for every check. Refuse ID and attribute
  selectors, later-sibling dependencies and a preexisting harness log.
  Keep local names distinct and preserve the bindings of `document`,
  `checkLayout` and `done`.
- **Intrinsic flex sizes.** A script may iterate one literal class
  with `for (const item of document.querySelectorAll(".class"))` and finish
  with `checkLayout` on that class. The loop may read `offsetWidth` or
  `offsetHeight` and set the width or height of each match or its first
  element child to `max-content` or a nonnegative integer pixel length.
  Replay visits the matches in document order and flushes pending edits
  at each layout read. The optional leading body read, expanded loop and
  final check share a 256-action limit. Selectors that read the style
  attribute and inline priorities on edited elements exclude this form.
  [CSS Flexbox §9.9](https://www.w3.org/TR/css-flexbox-1/#intrinsic-sizes) ·
  [DOM §4.2.6](https://dom.spec.whatwg.org/#dom-parentnode-queryselectorall)
- **Box sizing.** A synchronous named body load handler can check the elements
  of one class, set `style.boxSizing` to a literal `border-box` or `content-box`
  in a `for…of` loop, then check the edited elements. A guard of the form
  `if (!box.hasAttribute("keep-size"))` can leave marked divs unchanged when
  the second selector ends in `:not([keep-size])`. The marker must be an empty,
  hyphenated attribute on a loop target. Each check selects by the loop class,
  `[data-expected-width]` or `[data-expected-height]`, with the guard exclusion
  on the second check if present. These selectors stay stable when the harness
  appends its log or the reading adds styles and classes for generated boxes.
  The loop class cannot start with `exact-before-`. Match the authored selectors
  in DOM order and require the first to select every loop target and the second to
  select every edited element, with no extra matches. Both sets must be
  nonempty. The two checks and each loop iteration count toward the 256-action
  limit. The pinned harness registers both checks before load completion.
  Reserve `id="log"` for the harness, which replaces the contents of an
  existing log with progress text. A new log can increase the body height,
  so require an unstyled root and body and check only border-box sizes below
  the body. Exclude stylesheet selectors that read the style attribute
  or depend on later siblings. Appending the log can
  change which boxes match a rule such as `:last-child`. Important
  declarations on the edited property also exclude this replay.
- **Viewport sizes.** A viewport check may assign the selected element's expected width or
  height from `window.innerWidth` or `window.innerHeight` immediately before
  one final checker call. It may subtract one or two copies of a single
  `offsetWidth - clientWidth` measurement on a visible scrolling block.
  Both reads use the engine's physical width even in vertical writing modes.
  Refuse attribute selectors because assigning the expectation could change
  the cascade or the checked elements. Refuse an element with `id="log"`
  because the harness replaces its contents. The harness may also append
  a log, so exclude styles that depend on later siblings. The live replay checks
  [named access on the window](https://html.spec.whatwg.org/multipage/nav-history-apis.html#named-access-on-the-window-object).
  For example, a bare `screen` reads the browser's screen even when an
  element has that ID. The resulting `NaN` expectation fails the original
  checker and excludes the page.

  Text in a block inside the probe can change its height. Leave it unshaped
  only when the probe and the target are separate horizontal blocks directly
  under the body. Require a fixed probe width without width limits or
  a preferred ratio, static positioning throughout and no floats or generated
  content. Check only the target's border-box sizes. Both browser documents
  keep the text and run the original measurement and checker call.
- **Fonts.** Only the pinned regular Ahem face supplies glyph advances.
  Measuring text requires the Ahem sheet and a checker called after
  `document.fonts.ready`. Once ready, `ch` uses the pinned face’s zero advance
  (1 em) and `ex` its x-height (0.8 em). A font-size declaration reads its
  parent’s metrics. A non-replaced in-flow inline box requires Ahem even when empty.
  [CSS Values 4 §6.1.1](https://www.w3.org/TR/css-values-4/#font-relative-lengths) ·
  [CSS Font Loading 3 §3.4](https://www.w3.org/TR/css-font-loading-3/#font-face-set-ready)

  A horizontal line containing only an image still uses the parent font’s
  [strut](https://www.w3.org/TR/css-inline-3/#inline-height). For regular
  16 px serif, the replay uses the pinned browser’s 14 px ascent, 3 px descent
  and 1 px line gap. The normal line is 18 px tall. A 1 px image with zero
  margins starts 13 px from the top. These metrics do not supply text widths.

  A literal `.style.fontSize` assignment can resize verified Ahem text between
  checks. The browser reading preserves inherited sizes and unitless line
  heights so the same script resizes descendants. The layout transaction
  updates each affected element's text style. It refuses changes that require
  restyling anonymous boxes, generated content or measured leaves, or
  recomputing other declarations fixed in the reading.

  In [normal block flow](https://www.w3.org/TR/CSS22/visuren.html#block-formatting),
  a block of text can move a sibling and its descendants together. Leave
  the text unshaped only if all expectations measure border-box sizes in
  sibling subtrees or offsets from relatively positioned ancestors inside
  those subtrees. No check may measure the text block or its ancestors.
  Allow `visible`, `auto` or `scroll` overflow and scrollbar properties on
  the root. When the root has visible overflow on both axes, the body
  may use these declarations too.
  A stable gutter on the body still requires `scrollbar-width: none`.
  Follow horizontal blocks containing block-level boxes and collapsible
  whitespace. The body may also have zero padding and plain `br` separators.
  Along the path to the text allow margins and an automatic, fixed or
  percentage width. Floats must stay inside independent formatting contexts
  below the body. A single fixed-width block after an unstyled text block
  can also contain floats in the outer context. Allow only empty unstyled blocks
  before the text, zero block margins on the group's children and no
  scripted edits. Each child must float or establish an independent
  formatting context. Check only border-box sizes inside that group.
  Exclude sticky, fixed and generated boxes. At every layout read, recheck
  the containing widths. Allow changes to width, height, a grid's flow or
  its items' order. The same size and offset restrictions apply to the
  original expectations and every assignment by an auto-placement helper.
  Both browser replays retain the text and check viewport overflow.

  A text block's own size can also be independent of its lines. Check
  one axis per document under an unstyled root and body. Require horizontal
  flow, visible overflow, normal whitespace and plain serif text in leaf
  blocks. Exclude intrinsic widths, preferred ratios, floats, generated
  boxes and rules that depend on later siblings or style attributes. Both
  browser documents retain the text and must fit the viewport.

  For width, follow the available space through blocks and single-line
  flex columns. A column item with automatic width must stretch without
  automatic inline margins. In a 240 px column, a stretched item with a
  10% left margin and `max-width:60%` is 144 px wide. Check only border-box
  widths below the body and horizontal offsets from a relatively positioned
  block parent. An existing harness log must be an empty, unstyled `div`
  directly under the body with only its ID. Allow scripts to change only
  width or height and recheck the constraints at each layout read.
  An edit to an expectation could add a check on the unmeasured axis.

  For height, allow blocks and single-line flex rows directly under the
  body and block items in those rows. Require whole pixels for heights,
  vertical padding and row widths. Align inline flex rows to the top.
  A height limit can be in whole pixels or `stretch`. A row's intrinsic
  width could change that limit through percentage margins. Check only
  border-box heights and the client heights of direct body children.
  Refuse scripted edits.
  [CSS 2 §10.3.3](https://www.w3.org/TR/CSS22/visudet.html#blockwidth) ·
  [CSS Sizing 4 stretch fit](https://drafts.csswg.org/css-sizing-4/#stretch-fit-sizing) ·
  [CSS Flexbox §9.4](https://www.w3.org/TR/css-flexbox-1/#cross-sizing)

  An unstyled `pre` directly under the body can separate relatively
  positioned blocks. Leave its text unshaped only in static documents
  without floats or out-of-flow boxes. Every checked box must be inside
  a positioned sibling. Keep the original spacing and monospace font in
  both browser documents so a long line can fail the viewport check.

  An offset inside a sibling can still depend on that sibling's font.
  For a row of fixed-size inline containers in a block directly under the
  body, require baseline alignment and the default serif font. Check the
  published layout for a single line with at least 1 em of ascent. This
  puts the baseline beyond the default font's ascent. Its descent can
  still change the row's height, so exclude that measurement. Checks
  limited to the sizes of the fixed containers and their children can
  span several lines under the spacing rules below.

  A horizontal `inline-block`, `inline-flex` or `inline-grid` directly under
  the body may contain one replaced element with pixel dimensions. Check
  the container's width and the element's size. The line strut beside an
  inline image can increase the container's height. Refuse any check of
  that height or either box's position.
  [CSS 2 §10.8](https://www.w3.org/TR/CSS22/visudet.html#line-height)

  The only out-of-flow boxes allowed here are empty, absolutely positioned
  grids directly under the body. Require automatic sizes, bounds and insets,
  default self-alignment and fixed tracks, gaps and edges. The intrinsic
  minimum equals the maximum, so moving the static position changes only
  placement. Only the border-box size can be checked.
  [CSS Position 3 §4.1](https://drafts.csswg.org/css-position-3/#abspos-auto-size)

  Anonymous flex and grid items group contiguous text across comments and elements that generate no box. A box,
  including an out-of-flow box, separates runs. Runs made entirely of document
  whitespace are suppressed.
- **Fieldset baselines.** A flex or grid item can be a `fieldset` with
  one in-flow block `legend`. Both boxes have automatic preferred sizes,
  static positioning and the container's writing mode and direction.
  The fieldset can override its inline minimum. The legend has zero
  margins. Both boxes contain only the empty inline-block lines described
  under forced breaks, with each atom aligned to the baseline. These checks
  require a stable document with no script edits.

  The fieldset defaults to a 2 px groove border, 2 px inline margins,
  0.75 em inline padding, 0.35 em and 0.625 em block padding and a
  min-content inline minimum. The legend has 2 px inline padding.
  Selectors and the checker see document order. Layout places the legend
  over the block-start border and takes both baselines from the remaining
  content. With a 20 px legend, a 10 px border and 10 px padding, the
  first line starts 30 px from the fieldset's block-start edge.
  [HTML §15.3.12](https://html.spec.whatwg.org/multipage/rendering.html#the-fieldset-and-legend-elements) ·
  [CSS Align 3 §9](https://www.w3.org/TR/css-align-3/#baseline-rules)
- **Vertical baseline alignment.** The inherited `text-orientation: sideways`
  uses the alphabetic baseline without changing the writing mode or direction.
  Verify Ahem before measuring the ascent. In a vertical grid, a missing
  horizontal baseline then comes from the bottom border edge.
  [CSS Writing Modes 4 §4.2](https://www.w3.org/TR/css-writing-modes-4/#text-baselines)

  With `text-orientation: mixed`, a vertical line with a positive, even
  integer pixel line height has a central baseline halfway across the line.
  The converter can pass that height and baseline to the solver without
  measuring the word's advance. Each line must contain a single word of
  ASCII letters or digits in regular `serif` or `monospace`, with normal
  wrapping. Only an unstyled `br` may separate words.

  The unstyled body must contain one flex or grid container with a fixed
  width and automatic height. The items must occupy a single flex line
  or a grid with only automatic and fixed tracks. All items must be
  baseline-aligned with automatic sizes. A nested flex row or grid may
  contain a single unstyled text block.
  Refuse aspect ratios, percentage edges, bounds, generated boxes and
  scripted changes. Only the direct items' horizontal offsets may be checked.

  In a vertical flex column, the items may instead share the first
  baseline of horizontal words. Require `nowrap`, a fixed or automatic
  width and the same regular monospace size and line height throughout
  the group. Only vertical offsets qualify. Subtracting the common
  ascent shifts the group's baseline and every item's baseline by the
  same amount, so each offset stays the same.

  In either writing mode a nonwrapping flex column may contain an
  orthogonal HTML table with one row and one baseline-aligned cell.
  An unstyled block in the cell supplies the words. The item shares its
  first line with its peers, including the distance from the table edge
  through the border, padding, spacing and cell edges.

  Both browser documents retain the words, line breaks and font families
  and must fit the viewport.
  [CSS Align 3 §9](https://www.w3.org/TR/css-align-3/#baseline-rules) ·
  [CSS Writing Modes 4 §4.2](https://www.w3.org/TR/css-writing-modes-4/#text-baselines)
- **Grid placement.** A stretched block can contain an unmeasured label when
  fixed tracks determine its size. The grid must be a relatively positioned
  child of the body, with fixed explicit tracks and text-only items. If either
  implicit track list can depend on content, every item must occupy one cell
  in an explicit row, with automatic column placement in source order. When
  implicit columns can depend on content, any item that might reach one must
  have a definite width. The grid solver places and sizes every box.

  Checks may read border-box sizes below the body and offsets relative to a
  positioned child of the body. Floats, out-of-flow or generated boxes,
  scripted mutations and baseline alignment exclude this case. Both browser
  documents retain the labels and must fit the viewport.
  [CSS Grid 2 §8.5](https://www.w3.org/TR/css-grid-2/#auto-placement-algo) ·
  [CSS Grid 2 §11](https://www.w3.org/TR/css-grid-2/#alignment)
- **Anonymous blocks in the body.** Text directly in the body can move a
  block-level flex or grid container without changing its internal layout.
  The solver can leave those lines unmeasured when the root and body are
  unstyled and every visible child element of the body is a relatively
  positioned block-level flex or grid container. Checks may observe border-box
  sizes below the body and offsets from ancestors within these containers.
  Floats, out-of-flow boxes, generated boxes and scripted mutations exclude
  this case. Both browser documents retain the text and must fit the viewport.
  [CSS 2 §9.2.1.1](https://www.w3.org/TR/CSS22/visuren.html#anonymous-block-level)
- **Vertical alignment.** Inline blocks, inline grids and inline flex containers
  accept `vertical-align: baseline`, `top` and `bottom`. The line solver aligns
  each box independently. Children start at the initial baseline alignment.
  [CSS 2 §10.8.1](https://www.w3.org/TR/CSS22/visudet.html#propdef-vertical-align)
- **Spacing between atomic inlines.** Measure spaces with the verified font
  whenever it is available. A space can wrap an atomic inline onto a
  new line without changing its available width. When the body mixes inline
  containers, replaced inlines or empty blocks, the solver can leave such
  spaces unmeasured if the checker observes only border-box sizes below the
  body and child offsets relative to a positioned atom. The root, body and
  empty blocks must be unstyled and use the default writing mode. Floats,
  out-of-flow boxes, generated boxes and scripted mutations exclude this case.
  For body rows of inline containers alone, a script must leave expectation
  attributes unchanged and all possible check targets must satisfy the
  same geometry limits.
  A normal block directly inside the body can also group text-free inline
  containers with fixed widths and heights. In that case every check must
  measure the border-box size of a container or its direct child. This
  excludes the block's own height, which depends on wrapping.
  Both browser documents retain the spaces and must fit the viewport.
  [CSS 2 §9.4.2](https://www.w3.org/TR/CSS22/visuren.html#inline-formatting) ·
  [CSS 2 §10.3.9–10](https://www.w3.org/TR/CSS22/visudet.html#inlineblock-width)
- **Offsets inside floated grids.** An unstyled paragraph of plain text can
  move following floats without changing their local geometry. The solver
  can leave the paragraph text unmeasured when the checker observes only
  border-box sizes on a relatively positioned grid float and its direct
  children or child offsets relative to that grid. The root and any empty
  blocks before the paragraph must be unstyled. Generated boxes and absolute
  or fixed positioning exclude this case.

  For static checks, require an unstyled body and fixed inline sizes in
  the default writing mode. For track edits, the body may set margins and
  each grid must have an automatic inline size and a fixed block size.
  The paragraph cannot change the available width or the track limits.
  Allow breaks that clear both sides. Only the grids may receive track
  edits and checks. Check all expectation attributes for locality up front.
  Both browser documents keep the paragraph and must fit the viewport.
  [CSS 2 §9.5](https://www.w3.org/TR/CSS22/visuren.html#floats) ·
  [CSSOM View §7](https://www.w3.org/TR/cssom-view-1/#extensions-to-the-htmlelement-interface)
- **Forced breaks.** An unstyled, non-clearing `br` emits a forced break
  in a block or inline-block with normal white space. In a measured text
  run, each line contains ASCII letters or digits in verified Ahem, with
  optional internal spaces. The baseline cases above need no glyph advances.
  In an atomic run, each line contains one empty, in-flow inline-block
  with the parent’s writing mode, nonnegative pixel margins, a definite
  block size of at least one parent em and no maximum block size. The
  parent has zero line height and its rounded strut contributes no
  descent. Keeping the break inline preserves both line baselines.
  Leading, trailing and consecutive breaks in these runs are refused.
- **Replaced content in flow.** Direct body text may form anonymous blocks
  between normal-flow containers of replaced elements. With an unstyled root and body, these lines can shift
  the containers vertically while leaving their client widths and the replaced
  elements' local client sizes unchanged. Only those measurements qualify.
  The converter refuses floats, positioning, generated boxes, style mutations
  and containers with automatic scrollbars in this case. Both browser documents
  retain the text and must pass the viewport checks.
  [CSS 2 §§9.2.1.1 and 9.4.1](https://www.w3.org/TR/CSS22/visuren.html#anonymous-block-level)
- **Local scroll geometry.** Text in an unstyled sibling block can move a
  scroll container without changing its size. With an unstyled root and body,
  the solver may leave that text unmeasured when every check observes a
  border-box size of a body-level scroll container, its direct child or a
  scrolling item of a body-level flex or grid container. Offsets are allowed
  only for direct children of relatively positioned body-level scroll
  containers. Floats, out-of-flow boxes, generated boxes and scripted
  mutations exclude this case. Both browser documents keep the text and
  whitespace and must fit the viewport.
  [CSS Overflow 3 §3.1](https://drafts.csswg.org/css-overflow-3/#overflow-properties)
- **Float sizes after text.** A leading text block can move a group of floats
  down without changing the width available to them. The solver can leave
  that text unmeasured when every check reads a border-box size on a float
  or its descendants. The root, body, text-only block and any earlier empty
  blocks must be unstyled and use the default writing mode. Only floats and
  breaks that clear both sides may follow in the body. Scripted changes,
  generated boxes and boxes with absolute or fixed positioning exclude this case.
  Both browser documents keep the text and must fit the viewport.
  [CSS 2 §9.5](https://www.w3.org/TR/CSS22/visuren.html#floats) ·
  [CSS 2 §10.3.5](https://www.w3.org/TR/CSS22/visudet.html#float-width)
- **Block alignment between labels.** Plain text on a separate line can move
  a fixed-size inline-block without changing a child's offset from it.
  The root must be unstyled and the body may have only margins in the
  default writing mode. Unstyled `br` elements separate label lines from rows
  of relatively positioned inline-blocks with fixed pixel dimensions.
  The same restrictions on local geometry, floats, generated boxes and
  scripts apply. The solver leaves the labels unmeasured. Both browser
  documents keep them for viewport checks.
  [CSS Align 3 §4.4](https://www.w3.org/TR/css-align-3/#overflow-values) ·
  [CSS Align 3 §6.1.1](https://www.w3.org/TR/css-align-3/#justify-block)

## Comparison

The following expressions are from the pinned `resources/check-layout-th.js`.
The assertion is `assert_equals` in `resources/testharness.js`, which checks
type and then SameValue. Empty attributes are skipped. For a nonempty numeric
attribute the checker succeeds when the difference is strictly under 1.
At exactly 1 it takes the equality path and fails. It coerces the attribute
with JavaScript `Number` rules, so whitespace-only input means zero and
a nonnumeric attribute fails against a finite CSSOM observation.

| Order | Attribute or step | Pinned expression | Observation |
| --- | --- | --- | --- |
| Before checks | Selector | `document.querySelectorAll(selectorList)` | Snapshot at the call, in document order |
| Per selected node | Visit | `checkExpectedValues(t, node.parentNode, prefix)`, then `checkSubtreeExpectedValues(t, node, prefix)` | Parent, then the selected node and descendants in preorder. A selected node whose visit holds no expectation is refused, and the visits of all calls together are bounded at 65,536 |
| Per visited node | Keys and presence | `assert_true(validData.has(name), name + " is a valid data attribute")`, then `output.checked \|= !!result` | Recognized keys, with the checker's `data-test*` exception |
| 1 | `data-expected-width` | `assert_tolerance(node.offsetWidth, expectedWidth, ...)` | Snapped border-box width |
| 2 | `data-expected-height` | `assert_tolerance(node.offsetHeight, expectedHeight, ...)` | Snapped border-box height |
| 3 | `data-offset-x` | `assert_tolerance(node.offsetLeft, expectedOffset, ...)` | Horizontal offset |
| 4 | `data-offset-y` | `assert_tolerance(node.offsetTop, expectedOffset, ...)` | Vertical offset |
| 5 | `data-expected-client-width` | `assert_tolerance(node.clientWidth, expectedWidth, ...)` | Viewport width for the root, padding-box width for other boxes |
| 6 | `data-expected-client-height` | `assert_tolerance(node.clientHeight, expectedHeight, ...)` | Viewport height for the root, padding-box height for other boxes |
| 7 | `data-expected-scroll-width` | `assert_tolerance(node.scrollWidth, expectedWidth, ...)` | Zero when there is no box. Visible scrolling areas are refused |
| 8 | `data-expected-scroll-height` | `assert_tolerance(node.scrollHeight, expectedHeight, ...)` | Zero when there is no box. Visible scrolling areas are refused |
| 9 | `data-expected-bounding-client-rect-width` | `assert_tolerance(node.getBoundingClientRect().width, expectedWidth, ...)` | Fractional border-box width |
| 10 | `data-expected-bounding-client-rect-height` | `assert_tolerance(node.getBoundingClientRect().height, expectedHeight, ...)` | Fractional border-box height |
| 11 | `data-total-x` | `var totalLeft = node.clientLeft + node.offsetLeft;` | Horizontal offset plus client-left border |
| 12 | `data-total-y` | `var totalTop = node.clientTop + node.offsetTop;` | Vertical offset plus client-top border |
| 13 | `data-expected-display` | `var actualDisplay = getComputedStyle(node).display;` | Exact computed display string |
| 14 | `data-expected-padding-top` | `actualPaddingTop = actualPaddingTop.slice(0, -2);` | Exact string after removing `px` |
| 15 | `data-expected-padding-bottom` | `actualPaddingBottom = actualPaddingBottom.slice(0, -2);` | Exact string after removing `px` |
| 16 | `data-expected-padding-left` | `actualPaddingLeft = actualPaddingLeft.slice(0, -2);` | Exact string after removing `px` |
| 17 | `data-expected-padding-right` | `actualPaddingRight = actualPaddingRight.slice(0, -2);` | Exact string after removing `px` |
| 18 | `data-expected-margin-top` | `actualMarginTop = actualMarginTop.slice(0, -2);` | Exact string after removing `px` |
| 19 | `data-expected-margin-bottom` | `actualMarginBottom = actualMarginBottom.slice(0, -2);` | Exact string after removing `px` |
| 20 | `data-expected-margin-left` | `actualMarginLeft = actualMarginLeft.slice(0, -2);` | Exact string after removing `px` |
| 21 | `data-expected-margin-right` | `actualMarginRight = actualMarginRight.slice(0, -2);` | Exact string after removing `px` |
| Numeric | Tolerance | `if (isNaN(expected) \|\| isNaN(actual) \|\| Math.abs(actual - expected) >= 1)` then `assert_equals(actual, Number(expected), message);` | JavaScript number coercion followed by the strict tolerance and equality fallback |

[CSSOM View](https://drafts.csswg.org/cssom-view/#extensions-to-the-htmlelement-interface)
defines the offset-parent walk and the padding-edge origin. The walk stops
at the body or a nearer positioned ancestor. For a static box it also stops
at an HTML table or cell. Fixed boxes use the initial
containing block and the body's own offset is zero. For the body as offset
parent, the reader uses the browser's canvas origin when it is static and its
border-box origin when it is positioned.
[Chromium's body offset handling](https://chromium.googlesource.com/chromium/src/+/9e85c2dcfd5346dc545992315b13e8cac5ce3155/third_party/blink/renderer/core/layout/layout_box_model_object.cc#1054)

The pinned browser rounds each offset size from the border box and each
client size from the padding box, independently of the box's origin. A
200.5 px scrolling block with a 3 px right border at x = 0.5 px reports
`offsetWidth` 204 and `clientWidth` 201. The measured gap is 3 px.

For absolute and fixed boxes, the converter keeps the display before
blockification for the static position (CSS 2.2 §10.3.7). The browser
reading uses that display too. A check of `data-expected-display` still
observes the computed display. Anonymous text shares the line’s bidi
context and introduces no inline box edge around words. Either an extra
isolate or a box edge can change which line holds the static position
and how much space remains for `stretch` (CSS Writing Modes 4 §2.2 and
CSS Text 3 §5.1).

For `position: sticky`, each check uses the current layout's sticky constraints
at zero scroll. The checker adds the box's shift before rounding its offset.
A descendant and its offset parent move together. The shift leaves their
relative offset, box sizes and scrollable overflow unchanged. A sticky
box's own offset can change when text moves its parent within the scrollport.
Checks of that offset require measured paragraph text before floated grids
and measured spaces between atomic inlines. Even an empty inline-block
shares its line with a strut from the parent font. Its height can move a box
beside a float or into another flex column. Checks on either axis require
those metrics and rule out treating a body `<br>` as a zero-height separator.
The converter refuses sticky root and body boxes, non-atomic inlines,
`display: contents`, automatic margins, padded scrollports and nested sticky
boxes in the same scrollport.
It also refuses percentage margins when the sticky box and its containing
block have perpendicular inline axes. The projection uses the box's own
inline basis for those margins.
[CSS Position 3 §3.4](https://www.w3.org/TR/css-position-3/#sticky-pos)

Padding and margin string checks accept integer pixel lengths. For a
visible in-flow grid item they also accept percentages that resolve to
whole pixels. Read padding from the published fragment and resolve
margins against its grid area's inline size after each layout. All four
sides use that basis, including on an orthogonal item. Compare the
resulting string exactly after removing `px`.
[CSS Grid 2 §6.4](https://www.w3.org/TR/css-grid-2/#item-margins) ·
[CSSOM §9](https://drafts.csswg.org/cssom/#resolved-values)

For `auto` margins, require a non-replaced block or flow root directly
inside another such box. The DOM, layout tree and published fragment
must agree on the parent.
Keep automatic margins in layout units until the CSSOM read. The pinned
browser converts the result to single-precision pixels before formatting
six significant digits. For example, 524288.515625 px rounds to 524288.5 px
and prints as `524288`. Compare the strings exactly and refuse exponential
notation.

- In horizontal block flow, measure a static, non-floating box from its
  parent’s content edges. A float narrows the space for placement and
  counts in the distance back to that edge. Automatic block-axis margins
  are zero. [CSS 2 §10.3.3](https://www.w3.org/TR/CSS22/visudet.html#blockwidth)
- For an absolutely positioned box, require a positioned parent. Measure
  from its padding edges after applying the insets. If the insets cross,
  keep the parent’s start inset and leave zero space between the insets.
  An automatic inset makes automatic margins on that axis zero.
  [CSS Position 3 §4.2](https://drafts.csswg.org/css-position/#abspos-margins)

Keep a viewport meta element only with `width=device-width` and
`initial-scale=1`, once each, in either order. Both documents must still
pass the viewport checks at every call.

The layout viewport is 800 by 600 CSS px. Root overflow, or body overflow
when the root is visible on both axes, propagates to the viewport. The
source box then has used overflow visible. The bounds that reach the viewport
must fit on both axes, including end margins. A percentage or `calc()` margin
is bounded by the widest box or the viewport. When the root or the body is
right-to-left, the check also covers the left edge.

An inner scroll container clips its contents at the scrollport. Its border
box and end margins still count toward viewport overflow. A live replay
checks that downward overflow in an `overflow: auto` box leaves both client
dimensions unchanged in the pinned browser. The converter refuses automatic
horizontal scrollbars and negative automatic scroll origins.
[CSS Overflow 3 §2.2](https://www.w3.org/TR/css-overflow-3/#scrollable) ·
[§3.3](https://www.w3.org/TR/css-overflow-3/#overflow-propagation)

The pinned profile reserves no space for scrollbars. On Linux, the launcher
passes `--hide-scrollbars` to reproduce the geometry of overlay scrollbars.
The live replay checks forced scrollbars on the root and the body. Even with
`scrollbar-gutter: stable both-edges` on the root, `100vw` by `100vh` remains
800 by 600 px. Thin overlay scrollbars also leave both client dimensions
unchanged. Inner scroll containers receive the computed overflow pair and
zero gutter insets. The browser reading retains the gutter policy. Stable
inner gutters with visible scrollbars remain unsupported.

Visible inline geometry requiring fragment unions and other
unavailable CSSOM values are refused. The ledger preserves the first difference
in checker order and counts expectation occurrences, including repeated visits.
Layout families are assigned in the order positioned, grid, flex, block.
