# Contract grammar and vocabulary reference

This is a descriptive reference for the compiler on `main`, not a proposal for
new syntax. The [human guide](contract-for-humans.md) teaches the
language; the [agent guide](contract-for-agents.md) gives the implementation loop.
The parser, type checker, and lowering rules are authoritative when this summary
and implementation disagree.

The grammar below describes authored forms. Context-sensitive restrictions are
listed separately: parsing a construct does not imply it types, lowers, bakes,
or runs on every host. `IDENT`, `FIELD`, and `TAG` are identifier tokens accepted
in their respective contexts; reserved-word handling differs by context.

## Contents

- [Lexical rules](#lexical-rules)
- [Declarations](#declarations)
- [Components and actions](#components-and-actions)
- [Views](#views)
- [Expressions and types](#expressions-and-types)
- [Authored tests](#authored-tests)
- [Test sessions, fixtures, and answers](#test-sessions-fixtures-and-answers)
- [Standard functions and intrinsics](#standard-functions-and-intrinsics)
- [Built-in tags](#built-in-tags)
- [Events](#events)
- [Pointer](#pointer)
- [Clipboard](#clipboard)
- [Keys](#keys)
- [Host commands](#host-commands)
- [Files, scrolling, popovers, and media commands](#files-scrolling-popovers-and-media-commands)
- [Popover `position-area`](#popover-position-area)
- [Semantic restrictions](#semantic-restrictions)

## Lexical rules

The notation uses `=` for a production, `|` for alternatives, `[ … ]` for optional
syntax, `{ … }` for repetition, and quoted text for literal tokens. `NL`, `INDENT`,
and `DEDENT` describe logical line boundaries. `block(X)` means an indented run of
`X` entries, `NL [ INDENT { X } DEDENT ]`; blank and comment-only lines do not
count as entries. Most bodies may be empty (a shape, a style, `props`, an action,
a `for` body, an option `match`'s `case` arm, a statement value `match`'s
`case` arm, a test). The bodies of `if`/`else`, a value `match`'s `else`,
a view value or platform `match`'s `case` arm, a `keyframes` or `font` block,
and a component need at least one entry.

- A UTF-8 file may begin with one byte order mark (U+FEFF). Formatting preserves
  it; source spans count its three bytes in the first line's columns.
- A name starts with `[A-Za-z_]`, followed by ASCII alphanumerics/underscores or
  a hyphen immediately followed by an ASCII letter. Thus `font-size` is a name,
  `a-b` is a name, and `a - b` is subtraction.
- Number tokens begin with a digit. A dot is part of the number only when a
  digit follows (`12`, `12.5`), so `rows.0.steps` is a list index and then a
  field. An exponent is part of the number only when digits follow its `e` or
  `E` and optional sign (`1e300`, `2.5E-3`, `4e+2`), so `2em` is a number and a
  unit; one past the largest double is refused. A number right after `.` is a
  list index, digits only, so `rows.1.0` is two indexes. Numeric parsing
  rejects invalid spellings. Negative values are unary minus applied to a number; as an
  attribute's whole value (`min=-40`, `step=-0.5`, `margin-top=-8`,
  `min=-1e300`) it is the negative literal, the number it is, as `40` is, and
  a text field's `min`, `max` and `step` take a number of either sign as a
  range's do. Separators, leading-dot numbers, and a trailing dot are not
  supported forms. Units belong in quoted strings.
- Strings use `"…"`. Their escapes are `\n`, `\t`, `\"`, `\\`, ``\` ``, `\$`,
  and a Unicode code point in hex, as JavaScript and Swift write it: `\u{2011}`
  (one to six digits; `\u{1F600}`, never a surrogate pair) or `\u2011` (four).
  Any other is refused, naming these. Single quotes are not delimiters.
- Templates use backticks and `${expression}`. Spaces around the expression are
  optional: `${ a }` and `${a}` mean the same. Interpolation scanning balances
  nested braces, strings, and templates. A template is one physical source line.
  An attribute template made of literal strings and constant numbers is checked as
  the resulting string. Write `line-height=(28 / 17)` for a multiplier. For a
  length, write `width=n` in pixels or give the template a unit, as in
  `` width=`${n}rem` ``. A template containing only number holes still produces text.
  Template text takes a string's escapes (`` `${a}\t${b}` `` is a tab), and
  `\${` is literal text, not an interpolation.
- A hex color may be written bare, as CSS writes it: `#` and 3, 4, 6 or 8 hex
  digits (`color=#1f9d62`, a keyframe's `background-color=#1f9d6244`) is the
  string `"#1f9d62"`, and the formatter prints it quoted. Any other `#` is
  refused, saying so.
- `//` starts a line comment outside a string/template. No block comments;
  `#` is not a comment.
- Indentation uses spaces; a tab in indentation is refused. At bracket depth zero, indentation emits
  block tokens. Inside `()`, `[]`, and `{}`, newlines and indentation continue
  the logical expression instead.
- No statement semicolons, single-quoted literals, JSX, or arbitrary braces for
  value interpolation. `{}` belongs to inline option-match syntax, not objects.

The lexer reserves no separate keyword token kind. Sixteen words are reserved,
and only where a name is bound ([`names.rs`](../contract/syntax/src/parser/names.rs),
LLP 1088 D5): `when`, `if`, `else`, `for`, `in`, `match`, `case`, `as`, `fn`,
`and`, `or`, `not`, `true`, `false`, `none`, `some`. A binder is a component's
props, injects and provided names; states, derives, resources, mutations and actions; action and
`fn` parameters and `fn` names; `let`, a `for` item and index, `case some(x)`,
an arrow parameter; and a shape name (a shape name builds the shape, so
`shape none` is refused). There a reserved word is refused as "`in` is reserved
in Contract (it shapes an expression); choose another name", and is never a value.

Every other keyword is contextual: a keyword only where its construct starts, a
name at every binder and in every expression. They are `component`, `font`,
`shape`, `style`, `from`, `state`, `derive`, `resource`, `mutation`, `action`,
`task`, `mount`, `view`, `props`, `provide`, `inject`, `slot`, `children`, `key`,
`queue`, `refresh`, `writes`, `test` and `expect`. `refresh`, like `send` and `let`, begins
a statement only before a name, so `action refresh`, `press=refresh` and
`refresh feed` each have one parse. Shape fields, named arguments
(`Flags(none=1)`), members after `.` and attribute names (SVG's `in`) admit every
word.

## Declarations

```ebnf
file          = { declaration } ;
declaration   = use | shape | enum-decl | function | source | style | decoration | atom | keyframes
              | font | sound | theme | timeline | color-profile | routes | component
              | members-block | test ;
use           = "use" use-name { "," use-name } "from" STRING NL ;
use-name      = IDENT [ "as" IDENT ] ;
shape         = "shape" IDENT block(field) ;
enum-decl     = "enum" IDENT block(STRING NL) ;
field         = FIELD ":" type NL ;
function      = "fn" IDENT "(" [ typed-params ] ")" ":" type "="
                ( expr NL | NL INDENT expr NL DEDENT ) ;
typed-params  = typed-param { "," typed-param } [ "," ] ;
typed-param   = IDENT ":" type ;
source        = "source" IDENT "(" [ typed-params ] ")" "as" "shape" type
                block(source-line) ;              (* the root file's; LLP 1162.001 *)
source-line   = ( "url" STRING | "method" STRING | "header" STRING STRING
                | "body" "json" | "graphql" STRING | "pointer" STRING ) NL ;
style         = "style" IDENT block(style-line | part) ;
decoration    = "decoration" IDENT ( style-line | block(style-line) ) ;
atom          = "atom" IDENT style-line [ block(style-line | state) ] ;
style-line    = { FIELD "=" style-literal } NL ;
part          = "::" ( "placeholder" | "backdrop" | "view-transition-new"
                     | "view-transition-old" ) NL block(style-line) ;
style-literal = STRING | NUMBER | "-" NUMBER | "true" | "false" ;
keyframes     = "keyframes" IDENT block(keyframe-line) ;
keyframe-line = selector { "," selector } { FIELD "=" frame-value } NL ;
selector      = "from" | "to" | NUMBER "%" ;
frame-value   = STRING | NUMBER | "-" NUMBER | constant-call ;
constant-call = IDENT "(" [ arguments ] ")" ;
theme         = "theme" block(IDENT "=" STRING NL) ;   (* the root file's; LLP 1095 D4 *)
timeline      = "timeline" IDENT NL ;                 (* a clock timeline `animation-timeline` names *)
color-profile = "color-profile" "--" IDENT style-line ;  (* CSS's @color-profile: --brand src="…" *)
font          = "font" STRING ( "=" STRING NL | block(font-face) ) ;
font-face     = NUMBER [ NUMBER ] [ "italic" ] "=" STRING NL ;  (* a weight, or a variable face's range *)
sound         = "sound" STRING NL ;
routes        = "routes" IDENT { attribute } block(route-row) ;  (* external=, fallback=, launch=(…) *)
route-row     = [ "tab" ] IDENT STRING { attribute } NL [ route-children ]
              | "notfound" { attribute } NL ;
route-children = INDENT route-row { route-row } DEDENT ;
```

`routes` and its rows accept optional bare-word external-entry policy attributes
(`external=link` or `external=none`, default `link`; `fallback=<route>` naming a
parameterless `external=link` route in the same table; LLP 1038 D2/D8). External
entries (universal links, App Links, custom schemes, push taps, shortcuts,
external launch URLs) targeting an `external=none` route are refused or
redirected to `fallback=` once in the router, while normal app launch and
internal navigation are unaffected. Route admission reduces blast radius and is
not an authorization boundary; sensitive screens must still authorize actions in
place.

`routes <slot> launch=(<expression>)` names where a launch that no link, page or
window named opens: a location string, such as `path("thread", selected)`, or
`""` for the start (`start_url`, else `/`; LLP 1038 D5). It is read once, before
the router is filled, from the root's states alone, each as it boots (its stored
value, else its initializer's): a derive, a resource, the router, or a state
whose initializer reads the router is refused (`type-initializer-scope`), as is
a value that is not a string (`type-route-launch`). A link, a notification, a
reload's carried router, a window other than the first and a web page keep
their own location. A value no route but `notfound` matches, or one that
fails, opens the start and journals one line. The place opens as a link's
does: a folded split shows it, not the list. A state whose meaning a new
version changed is migrated in the expression, which reads the states the
installed version stored.

A `source` is one HTTP request the runner makes for a `resource` or a `send`
of its name ([Declared sources](contract-for-agents.md#declared-sources)): `url`
is required, each other line at most once but `header`, and `graphql` takes no
`method` or `body` beside it. A call passes the declared parameters and
declares the same shape (`type-source-declared`).

A font face's weight is a whole number in 1–1000. Keyframe percentages are in
0–100; `from` and `to` are 0% and 100%. Blocks at one offset whose timing
functions are equal (a block with none takes the animation's) are one keyframe,
and the later value wins. Where they differ, the animation ends on the last
block at 100%, as in Chrome. Lowering checks whether keyframe properties
are animatable and constant-call values can be evaluated at compilation. A
keyframe takes every property `transition` names but `height`, `d` and
`filter` (`lower-keyframe-property`); `transform` takes CSS's 2D box grammar
(at most 32 functions, no 3D functions, no percentages in `translate`, and no
SVG three-argument `rotate`), plays on boxes and `animation-timeline`, and is
refused on a route's `::view-transition-*` part (`lower-route-part`). Keyframes
that move `clip-path` play on
a box; an SVG element (`lower-animation-target`), a route's
`::view-transition-*` part (`lower-route-part`) and an `animation-timeline`
(`lower-timeline-row`) refuse them. An SVG element and an
`animation-timeline` also refuse an `animation` whose name is computed while
any declared keyframes move `clip-path`.
Constant calls use the runtime's pure operations: list literals, `.at()`, option
`match` expressions, templates and pure built-ins such as `toFixed` and
`formatDecimal`. Only executed branches are evaluated. Reading
state, resources, props, the clock, the locale or a host capability is refused
by name; evaluation and expansion limits produce compile errors.
Styles accept literal style attributes and explicitly styleable props (currently
`backgroundMaterial`, `glassGroup` and `buttonStyle`), not arbitrary expressions
or event props. A conditional class chooses among named styles or `none` with
nested ternaries (up to 16 arms), and each prop must be set in every arm or in
no arm, unless the node supplies its own value. Each arm's literal is checked
as a direct attribute would be.

A part is CSS's pseudo-element as a block: `::placeholder`, `::backdrop`,
`::view-transition-new` or `::view-transition-old`, then its declarations
indented beneath it, in a `style` (literal) or under its element before its
children (where a value may compute, as the element's own attributes do).
`::placeholder`, under an `input` or `textarea`, admits `color` alone (CSS
`::placeholder { color }`, LLP 1104 D3); `::backdrop`, under a `dialog`, admits
`background-color` and `backdrop-filter` (CSS `::backdrop { background-color;
backdrop-filter }`, LLP 1035.001 D11: what lies over the page beneath the
modal dialog, fading in and out with it). Each colour's alpha is its own; the element's own block wins over its
class's, and without one the platform's colour or dim stays. Another property
in either is `lower-unknown-attr`; on another element `lower-attr-tag`.

On a route (an element with `navigationKey`), `::view-transition-new` is its
entrance, when a push or a full-screen presentation adds it, and
`::view-transition-old` its exit, when a pop or the dismissal removes it (CSS
View Transitions' pseudo-elements, LLP 1013.001 D1). Each admits the
`animation` shorthand alone, naming keyframes that move only `opacity`,
`translate`, `scale` and `rotate`; it must end (not `infinite` or `paused`),
and each arm of a computed value is a literal. `none` cuts, and a part left
unset keeps the platform's transition. A sheet's route, a route with a literal
`navigationSource`, and an element that is no route refuse them
(`lower-route-part`); the other `::view-transition-*` parts have nothing to
style.

`::before` and `::after` are `syntax-part` (Contract has no generated box:
write a child), as is any other part. `placeholder-color` and
`-exact-placeholder-color` are refused with the block to write.

A state part is a block of one state's rows (LLP 1121 D8): `:active`, `:hover`,
`:focus-visible`, `:disabled` or `:checked` alone on its line, then rows indented
beneath it, in a `style` (literal) or under a node before its children (where a
value may compute). One state a block, once at a place, never nested and never
combined (`syntax-state`; choose between two elements or a face child with
`if`/`else` when `:hover` or `:focus-visible` must vary by state, or use a
conditional `class=` for base, `:checked`, `:disabled`, or `:active` styles).
`:disabled` and `:checked` (when `checked`,
`aria-checked`, `aria-selected` or `aria-pressed` is true or `some(true)`) take
`background-color`, `color`, `border-color` (each side), `opacity`, `box-shadow`,
`-exact-tint-color`, and `text-decoration` (`-line`, `-style`, `-color`,
`-thickness`), and fold into the node's own rows, `:checked` under
`:disabled`.

`:active` takes `background-color`, `color`, `opacity`, `translate`,
`-exact-press-scale` and the `transition` shorthand (LLP 1061 D7). Its `opacity`
is an absolute target and its `translate` adds a 2D offset without changing
layout. The web hit area moves with the paint, while native hosts keep the
unpressed hit area.

On every host, press-in uses the `:active` list, falling back to the node's
list and then to platform timing. The node's list
times the release, so a press with a `transition` only in `:active` releases on
platform timing. A property left out of the selected list lands at once. Write
`transition="none"` on the node for an immediate release.

```text
style Press
  transition = "translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"
  :active
    translate = "0px 5px"
    transition = "translate 60ms ease-out"
```

`:hover` and `:focus-visible`
take `background-color`, `color`, `border-color`, `opacity`, `box-shadow`,
`text-decoration` (`-line`, `-style`, `-color`, `-thickness`), and `scale`
(which stands in for the node's and moves on its `transition`).
`:focus-visible` additionally takes `outline` (`<width> solid <color>` or
`none`) and `outline-offset` (LLP 1104 D6, LLP 1121 D8); writing `outline` or
`outline-offset` in any other state is refused (`lower-state-row`). Active
targets may compute or clear
with `none`; hover and focus targets are literals (`lower-state-literal`; a
token's name is one), and a hover or focus row that differs across the arms of
a conditional `class=` is refused (`lower-state-class`: give every arm the same
look, or choose between two elements with `if`/`else`). Another row is `lower-state-row`;
native buttons and list rows accept `:active` and keep their other native states,
and a `select` that is not a list's row accepts `:hover` and `:focus-visible`
(painted where the host draws the box; dropped and journaled once on a platform
select). A control whose `appearance` is a literal `"none"` at every width (its
own, or that of the `@media` block that wins there) is an author-styled box and
accepts all state parts.
A host rejects properties its projected native component cannot express, names
them in the journal and keeps the native component.
A disallowed part on a native control, a non-press part on a list's row
(whatever the row is), or (for `:active`, `:hover` and `:focus-visible`) a run
inside a paragraph is `lower-state-target`. An `:active`
row beside the same paint's `-exact-press-` row is `lower-state-press-paint`.
The node's block wins over its class's, row by row.

A width media block (`@media`, LLP 1048.003 D3) overrides static style rows at
breakpoints of the viewport's width (the window's, as `exactViewport().width`), inside a `style` declaration or under a view
element before its children (never nested, and never inside a `:state` part):
`@media (min-width: 900px)`, `@media (max-width: 899px)`, `@media (min-width: 600px) and (max-width: 1199px)`,
or Media Queries Level 4 ranges (`@media (width >= 900px)`, `@media (600px <= width < 1200px)`).
Widths are non-negative `px` (or unitless `0`). Only literal style rows (theme
tokens and `unset` included) are admitted. A length row may read a node's custom
property with `var(--name)`, as outside `@media`; a custom property declaration
(`--name="..."`) cannot be set inside `@media` (`lower-media-attr`). A non-style
attribute also raises `lower-media-attr`. An authored computed expression raises `contract-style-literal`,
and a non-literal row that reaches lowering raises `lower-media-value`. A row that
differs across the arms of a conditional `class=` raises `lower-media-class`. Use a
plain `class=Name` or move the breakpoint into the class condition. App components
read the width from `exactViewport()`. Snapshot components inject `snapshot_viewport`
and read `snapshot_viewport.width`.
A media row that collides with a computed base binding for the same style property
raises `lower-media-dynamic`. Matching blocks compose in
source order (`class=` before the node's own), over static base rows and under
`:hover`, `:focus-visible`, and `:active`. On the web JS target they emit
static `@media` CSS rules with zero hydration flash; native hosts re-evaluate
them when the viewport crosses a breakpoint.

A length attribute's string is CSS's own text, read by the kernel: a px or
other absolute length, a percentage, a viewport length, `auto`,
`env(safe-area-inset-*)`, `env(viewport-segment-* x y)`,
`env(titlebar-area-x|y|width|height)`,
`env(keyboard-inset-top|right|bottom|left|width|height)`, the safe area where the box is,
`var(--exact-safe-area-inset-*)` (LLP 1123 D9), a raw native target such as
`var(--exact-owner-safe-area-inset-*, <fallback>)` (Apple hosts, with the fallback used
elsewhere, D9 and D17), a layout region where the box is,
`var(--exact-<region>-inset-*)` (D10), or a `calc()`, `min()`, `max()`
or `clamp()` of these (`clamp(15px, env(safe-area-inset-bottom), 60px)`; LLP
1001 §2). When an ordinary length row written directly as a whole string literal
names an unknown dotted Forma token (`width="space.missing"`,
`padding="space.card"`), the compiler reports `forma-unknown-token` at that
literal; when building `app.contract` with neither `app.forma` nor an inline
`theme`, the message directs you to `app.forma`'s `theme` block, and when
building any other entry that loaded no app design, it states that no app design
was loaded for this entry. Any other invalid length, row rewritten from
`var(...)`, substituted component argument, specific authoring refusal, pre-fold
declared name (such as a colour token refused as `forma-kind`), or name under a
loaded library or unparsed package namespace keeps its own diagnostic.

Viewport lengths are quoted CSS strings (`width="100vw"`), not Contract numbers.
The ten supported spellings are `vw`, `vh`, `vmin`, `vmax`, `svw`, `svh`,
`lvw`, `lvh`, `dvw` and `dvh`. Logical-axis units (`vi`, `vb`, `svi`, `svb`,
`lvi`, `lvb`, `dvi`, `dvb`) and the `s`/`l`/`d` forms of `vmin`/`vmax` are
unsupported. See the guide's [viewport and container
units](contract-for-agents.md#viewport-and-container-units) for which rows
take them, web/native behaviour and sheets;
`contract vocab viewport-and-container-units` (or `viewport-units`, `vw`, `cqw`, …)
answers at the command line.

The layout regions (LLP 1123 D10) are the platform's own spacing as the reading box
observes it, inside the safe area by default: `layout-margins` (UIKit's 16 or 20
points), `readable-content` (a comfortable reading width), and `safe-area-corners`,
`layout-margins-corners` and `readable-content-corners`, the same kept clear of
rounded corners. `padding-left="var(--exact-layout-margins-inset-left)"` puts a
header where a UIKit screen's would be. On the painted hosts (Linux, Windows,
Android) each is the box's safe-area observation; on the web each is unavailable,
so give a fallback: `var(--exact-layout-margins-inset-left, 16px)`.
Corner variants adapt where the box's frame at scroll offset 0 meets the window's
rounded corners, or a presented sheet or popover card's. Capture a corner inset
on the route to share a gutter across list rows.

The title-bar area is
[Window Controls Overlay](https://wicg.github.io/window-controls-overlay/)'s: the part
of the title bar beside the window's controls. On the Mac, under `viewport-fit="cover"`,
it is AppKit's title bar less the traffic lights and their margins (`78 0 822×32` in a
900-point window with a left-to-right title bar, `0 0 822×32` with a right-to-left one);
all zero in full screen and while the session's toolbar fills the title bar. Once
navigation history retains a toolbar, it stays (LLP 1115.000, retention as built).
In a single-location app, a root header can bring a toolbar before history retains
one; it goes away when that header hides or its route says `navigationBar="none"`.
With no stack, or before any route has shown a bar while every mounted route says
`navigationBar="none"`, navigation brings no toolbar. An authored toolbar or sidebar
can still supply one.
If the manifest's
`display_override` puts `window-controls-overlay` first, a window with no toolbar of
the session's own gets the platform's tall title row: an empty unified toolbar over
the page, whatever its `viewport-fit`. The area is that row beside the traffic lights,
and `exactViewport().displayMode` is `window-controls-overlay`.

Under a Mac title bar AppKit keeps the title bar for moving the window, less the
visible, enabled native controls that accept first responder, such as a standard
button, and less any visible `app-region="no-drag"` box (whose own clicks and
drags stay with the page, under both the overlay's row and `viewport-fit="cover"`
alone, with nested `app-region="drag"` regions staying draggable). A painted box
there without `app-region="no-drag"` stays in the window-moving region: on
macOS 27 a click or double click presses it and a drag moves the window and
presses nothing, and the Mac agent refuses a held contact's `move` from it. A
report on macOS 26.6 has a click on an unmarked painted box lost without the
overlay, so mark custom title-bar controls `app-region="no-drag"` and use the
overlay for a tall title row. The row's empty ground keeps the system's window
drag and double click.

On Windows, the manifest can enable the overlay if the first plan loaded into
the window declares an app region. The app extends into the title bar beside the native caption buttons.
Windows reports the overlay display mode after the native window negotiates it,
before the first frame. While the window is full screen, the title-bar area is
zero and `exactViewport().displayMode` reads `fullscreen`. Mark ground that moves the window with
`app-region="drag"`. A nested control can take input with
`app-region="no-drag"`. The closest declaration wins. Keep a usable drag area
on every screen that shows the overlay.

Chrome gives the same environment names to an installed app. When the area is
undefined, as in a browser tab, `env(titlebar-area-height, 0px)` takes its
fallback, and without one the row takes its initial value.

`-exact-fit="shrink"` on a `text` (CSS has no such property; LLP 1116.001 D1.4) draws
a line too wide for its content box at the scale that fits: its whole line under
`white-space="nowrap"`, else its longest word. It shrinks down to half its size, and
a display size (more than twice the root font size) down to the root size; below that
it overflows, as UIKit's `adjustsFontSizeToFitWidth` truncates. The kernel picks the
scale and every host draws at it; `"none"`, the default, never shrinks.

A `sound` names a WAV under the app's `assets/` (LLP 1096 D1): 16-bit integer
or 32-bit float PCM (or `WAVE_FORMAT_EXTENSIBLE` naming one), one or two
channels, 8–96 kHz, at most 10 s. The compiler reads its header and refuses
anything else with the file named and the conversion to run
(`lower-sound-format`, `lower-sound-long`, `lower-sound-path`,
`lower-sound-unreadable`). `sound` is a word only at the start of a top-level
line, so a `state sound` is a slot. Sounds are app-wide, as fonts are.

A `use` specifier is a relative path (`./` or `../`) to a `.contract` file that
stays inside the using file's root — the app directory, or the package it
belongs to (`contract-use-path`); an `exact:` built-in (`exact:motion`, `exact:content`;
`contract-use-builtin`); or a package name, `name[/sub]` or
`@scope/name[/sub]`, found in the nearest `node_modules` above the using file
and mapped through its `package.json` `exports` (a string, or the `contract` or
`default` condition), else `index.contract` (`contract-use-package`). When the
entry is a symlink whose real path lies outside the directory it is named in, an
app file's relative `use` resolves from its real directory and is admitted when
its real target is inside either directory; when any such `use` or `members`
path targets a file outside the named directory, non-entry files inside the
entry's real directory are named from it. A package
outside the app needs a `name` in its `package.json` (`contract-package-unnamed`):
its components' identities are named by it (LLP 1121 D15). A root file linked
into the app's tree from elsewhere (a symlink, as conform's corpus fixtures are)
that is in no named package is the app's own, named where the link sits (one in
a named package keeps the package's name); a file a `use` reaches is its
target's.
`contract sources <file>` prints every file a compile reads, as JSON. A file's
names are its own declarations and the names its `use` lines list, each
optionally renamed with `as` (LLP 1091): a component, shape, function, style,
keyframes, or timeline, declared by the used file or named by its own `use`
lines. A name another file declares and this one does not name is refused
(`contract-use-missing`): one refusal a file, naming every `use` line the file
lacks — the line it has for that file, extended, or a new one — and `contract
fmt --uses <root.contract>` writes them (`bun exact.mjs update` does too, for an
app outside this repo). A name two files declare, or one the compiler gave on a
collision (`Card__ui`), is left to the author and said. The keyframes an `animation`, `animation-name` or
`-exact-exit-animation` literal names, and a `-exact-clock(Name)` literal, resolve in the
file that writes them; a name computed at run time is matched as written. Beside
a computed value, a word is renamed when it is the name whatever the value is;
one that is the name for some values and a keyword for others (`${x} linear
1s`), when it is also keyframes another file's of its name renamed, is refused
(`contract-animation-ambiguous`): quote the name (`'linear'`).
A package's export may be its module declaration, `exact.json` (LLP 1133.001
D1): `use getCurrentPosition, GeolocationPosition from "@exact/geolocation"`
brings the module's sources and sends and its shapes. A module's source is read
by a `resource` and its send by a `send`, each `as shape` what it answers
(`contract-module-kind`, `contract-module-answers`), with keyword arguments
only: the module's options (`maximumAge=600000`), each omitted one left to the
platform, and each platform's words as dotted keywords
(`apple.desiredAccuracy="threeKilometers"`), checked against the words that
platform's implementation declares (`contract-module-positional`,
`contract-module-argument`, `call-argument-twice`). The device answers it, never
the build: its placeholder is `else empty()` (`contract-module-placeholder`).
For a package source's direct enum answer or an enum field declared in a
package's `exact.json` and reached through required fields, the implicit
placeholder uses the first member. List `unknown` first if present, otherwise
`none` if present, otherwise `prompt` if present (LLP 1133 D7).
A send that answers nothing (`"answers": null`, LLP 1133.004 D5) is a statement
in an action, as a host command is (`showNotification(title="Done", tag=t)`,
from `@exact/notifications`: [notifications](reference.md#notifications));
a `send` to one is refused (`contract-module-answers`), and so is a statement
calling a send that answers something (`contract-module-kind`). A module's
event (D6) is heard with an attribute on the root component's outermost node,
`column notificationclick=opened`, naming an action of the root that takes a
prefix of the event's arguments (an untyped parameter takes the event's type;
`contract-event-handler`); anywhere else, or a second time, it is refused
(`contract-event-root`). Each event is delivered once, in order, as its own
commit; a host raises one only once the app has drawn its first frame, so one
that starts the app is held until then.
Fonts are app-wide. A used file cannot declare routes. The root file's first
component remains the root. A name both declared and used
(`contract-use-shadows`), one name used from two declarations
(`contract-use-duplicate`), and cycles are refused.

A route pattern is an absolute path with literal or whole `:name` segments.
Indentation determines its parent. The optional fallback is `notfound` without
a path; with none, the compiler writes it and its screen (a navigation root drawing `for e in stack(nav)`). Route policy fields use attribute syntax and are validated by the
[route/document compiler](../contract/lower/src/routes.rs).

## Components and actions

```ebnf
component     = "component" IDENT block(section) ;
section       = "props" block(field)
              | "inject" block(field)
              | "provide" block(provider)
              | "slot" block(provider)
              | "state" IDENT [ ":" type ] "=" expr [ "persist" [ "window" ] ] NL
              | "derive" IDENT "=" expr NL
              | resource | mutation | action | task | sequence
              | "members" STRING NL
              | "view" block(node) ;
members-block = "members" IDENT block(member) ;
member        = "state" IDENT [ ":" type ] "=" expr [ "persist" [ "window" ] ] NL
              | "derive" IDENT "=" expr NL
              | resource | mutation | action | task | sequence ;
provider      = FIELD [ "=" expr ] NL ;
resource      = "resource" IDENT "=" source-call
                [ "for" IDENT "in" expr [ "key" "=" expr ] ]
                [ "with" expr { "," expr } ] [ "when" expr ] "as" "shape" type
                [ "else" source-call ] [ "transient" | "keep" ] NL ;
mutation      = "mutation" IDENT "as" "shape" type [ "queue" | "parallel" ]
                [ "refreshes" IDENT { "," IDENT } ]
                [ "then" IDENT ] NL ;
action        = "action" IDENT [ "(" [ action-params ] ")" ] block(statement) ;
action-params = action-param { "," action-param } [ "," ] ;
action-param  = IDENT [ ":" type ] ;
task          = "task" IDENT ( "mount" | gate ) block(schedule) ;
gate          = "when" expr [ "key" "=" expr ] | "key" "=" expr ;
schedule      = "every" "(" "frame" "," IDENT ")" NL
              | ( "every" | "after" ) "(" expr "," IDENT { "," timer-option } ")" NL
              | "change" "(" IDENT ")" NL ;
timer-option  = "wait" "=" ( "frame" | "update" | "scrollend" | "idle" )
              | ( "max" | "tolerance" ) "=" NUMBER ;  (* max needs wait=scrollend or idle; tolerance excludes wait *)
sequence      = "sequence" IDENT ( "mount" | gate ) block(play) ;
play          = "play" "(" expr { "," IDENT "=" expr } ")" NL ;
statement     = IDENT "=" expr NL
              | "let" IDENT "=" expr NL
              | "send" IDENT "=" source-call NL
              | "refresh" IDENT NL
              | "forget" IDENT NL
              | IDENT "(" [ arguments ] ")" NL
              | if
              | statement-match ;
if            = "if" expr block(statement) [ "else" ( if | block(statement) ) ] ;
statement-match = "match" expr block(statement-case) ;
statement-case  = "case" "some" "(" IDENT ")" block(statement)
                | "case" "none" block(statement)
                | "case" LITERAL block(statement) | "else" block(statement) ;
source-call   = IDENT "(" [ arguments ] ")" ;
```

A component may write some of its members in other files (LLP 1091.002), so a
large root can be split by feature under the line cap. `members
"./composer.contract"` in its body stands for the members that file declares
under `members Name`, as if they were written at that line: the program, and
the plan, are the one-file program's. The path is a relative `use` path
(`contract-use-path`). A members file holds one `members` block, named for the
component that lists it (`contract-members-owner`), listed by one line
(`contract-members-twice`, `contract-members-unlisted`); the block holds
`state`, `derive`, `resource`, `mutation`, `action`, `task` and `sequence`,
and the once-only sections and `members` lines stay in the component's own
body (`syntax-members-section`). Every file of a component sees all its
members, props and injects; a name declared in two of its files is refused
naming both (`contract-members-duplicate`). Any other name a members file
calls (a shape, a `fn`, a component) comes from its own `use` lines or is
declared in it, beside the block; another file, the root among them, names
such a declaration on a `use` line. The
component's rules hold for its members wherever they are written: a child's
members file may declare resources, mutations and tasks at bounded uses.

A `slot` section may list bindings in `provide`'s form, `name = expr` or a bare
`name`, read in the component's own scope (LLP 1006 §2). At each use, a binding
fills the same-named `inject` of the components in that use's fill, at any depth;
it is never a variable there, and it does not reach the component's own view. A
use is refused (`syntax-slot-name-taken`) when a `provide` section or another
component's slot already supplies one of its slot's names there; under a use of
the same component, the nearer use's value is read. An action a slot lists is
typed as any action is, from the component's own view and the components it
uses, and never from a fill, which is its caller's: a parameter nothing there
types must declare its type.

There is one `props`, `inject`, `provide`, `slot`, and `view` section at most in
a component. Any component may own resources, mutations and tasks (LLP 1035.005.004): each instance of a child asks for its own
resources, after the render that makes it, and lets go when the render destroys
it. Each instance sends its own mutations: its own `pending`, failure, queue and
answer, and its `then` runs in that instance, where it may call an action prop.
A child's `refreshes` names its own resources. A send in flight when the render
destroys the instance stays sent, but its answer changes nothing and its `then`
does not run, and its waiting sends are dropped. A child's resource is not a
resource over a list, and a child that owns requests or tasks is used where its instances
are bounded: outside every region, under `if` and `match`, or in a row of
`stack(nav)`, `t.stack` or `nav.tabs`, never under another `for` or in a
virtualized list (`type-child-resource`). Its state initializers do not read its
own resources, nor does a state initializer of a component it uses outside any
`if`, `match` or `for` of its own read its resources or mutations through a prop
(`type-state-reads-request`). The device's facts are sources a
component declares, the root or a child: `resource v = exactViewport() as shape
V` (or `exactPage()`), with no arguments and no `else`, opens no request, and
every instance reads the root's one answer (`EmptyState` reads
`accessibilityTextSize`). A `derive` reads the resource's field (`v.width`), never
`exactViewport().width`. A viewport shape can declare `fullscreen: bool` or
either of the screen orientation fields. The resource updates when the screen
turns or the window enters or leaves full screen.

| Field on the viewport shape | Value |
| --- | --- |
| `orientationType: string` | `portrait-primary`, `portrait-secondary`, `landscape-primary` or `landscape-secondary` |
| `orientationAngle: number` | Degrees from the screen’s natural orientation, one of 0, 90, 180 or 270 |
| `fullscreen: bool` | `true` while the session's window, or on the web the document's root element, holds the full screen `exitFullscreen()` leaves (`document.fullscreenElement === document.documentElement`); a `video` or any other element in full screen leaves it `false`. Reported on the web, macOS, Windows and desktop Linux windows; iOS, tvOS, Android, headless and DRM hosts report `false`. |

A task's body has exactly one schedule. Each child's task starts with
its instance, stops when the instance is destroyed and runs its action in that
instance's frame. A hidden tab or covered screen can remain alive: gate its
work on activity. Frame tasks are allowed, with one action per armed instance
per frame. Reload restarts timers over the carried state. A gated task (`when cond`, LLP 1092) has its
timer only while `cond` holds, armed from the commit that made it true; `key=`
re-arms it from the commit that changed the key (compared as a `for` key),
and `key=` alone is `when true key=…`. The gate is a bool (`type-task-gate`), the
key a string, number or bool (`type-task-key`), and a computed `after` delay a
number (`type-task-delay`); none reads `performanceNow()`, directly or through a
derive or a `fn` (`analyze-task-gate-clock`). The named timer action takes no
parameters. An `every` interval and a `mount` task's interval are literal whole
numbers from 1 to 4,294,967,295 (`lower-timer-literal`, `lower-timer-interval`).
`wait=` takes one of `frame`, `update`, `scrollend` or `idle`, `max=` takes a
literal whole number from 1 to 4,294,967,295 (with `scrollend` or `idle`), and
`tolerance=` takes a literal whole number from 0 to 4,294,967,295
(`lower-timer-wait`). On a task with `when` or `key=`, `after(expr, action)` may
take a computed delay, read only when the gate turns true or `key=` changes
(`key=` is how the delay is read again); a value that is not a whole number from
1 to 4,294,967,295 refuses the arming commit (`TaskInterval`). `time.epochAtZero`
is whole milliseconds on every host, while `performanceNow()` can carry a
fractional part on live clocks, so wrap a delay derived from `performanceNow()`
in `floor()` or `round()`.
A `change(action)` schedule requires `key=` and accepts no timer options. It queues
one action after the first active commit, a changed key or a reopened gate. Pending
changes coalesce, a closed gate cancels them, and a refused action waits for another
key change or activation. The host applies each preceding commit before the action
runs; the virtual clock need not move. Cycles through change actions and their
trigger inputs are refused (`analyze-change-cycle`). See how to
[finish a pending request once](recipes/pending-request.md).

A `sequence` (LLP 1125 D2) declares what should play, as a value, and the
runner plays it: the gate is a task's, and its body is exactly one
`play(tracks, bpm=, from=, countIn=, clock=, clockOut=, ended=)`
(`contract-sequence-body`).
`tracks` is a list of a shape whose fields are, in order, `beats: number`
(the track's length, which it loops at), `loops: number` (0 is forever),
`offset: number`, `output: string` and `steps: S[]`; a step's shape `S` has,
in order, `beat: number` (from the track's start, in quarter notes),
`src: string` (a declared sound, or `""`), `gain: number`, `group: string`,
`note: number`, `velocity: number`, `channel: number`, `duration: number`,
`haptic: string` (a `haptic()` kind, or `""`), then optionally
`playbackRate: number` and `pan: number` (`type-sequence-play`, which also
types the options and refuses an unknown or repeated one). `bpm=` is
required unless `clock=` is given; `from=` (default 0) is the beat at the commit that armed it, and
below 0 it is a count-in: `countIn=`'s steps play once over `[from, 0)`, their
beats counted from `from`. `ended=` names a parameterless action run when the
last finite track ends, at that time. The gate, key and arguments read no
`performanceNow()` (`analyze-task-gate-clock`, `analyze-sequence-clock`), and
only the root declares one (`type-child-resource`). The arguments are read
again after every commit that stands: an equal value changes nothing, and a
different one ends the sequence's voices that have not started (`by edit`)
and plays the new value from that commit, a new `bpm` without a jump in
phase. A step whose `note` is not −1, on a track whose `output` names a MIDI
output, is a note-on there (`velocity` 1–127, `channel` 0–15) and a note-off
`duration` beats later (on `output=""`, no output, it goes to no device and
`exactMIDI().sent` lists it with `output: ""`); a track's `offset` (within ±500 ms) moves its
samples', notes' and haptics' times, as a latency is lined up by ear.
`clockOut="<output id>"` sends Timing Clock 24 times a beat, Start before the
first tick at a beat at or after 0, and Stop at the stop or the end
([MIDI](#midi-exactmidi-sendmidi-midimessage)). `clock="<input id>"`
follows that input's MIDI clock instead (LLP 1125 D9): the sequence is
`waiting` until the input sends Start, which puts beat `from` at the next
tick; its tempo comes from the last 48 ticks' timestamps (`bpm=`, default
120, until 13 have come), its position counts ticks, and a hit not yet within
50 ms of being due that a new tempo or phase moves by more than 2 ms is taken
back (`by clock`) and played again. Stop silences it as the gate would and
leaves it `waiting` (reason `clock`); Continue resumes at the Song Position
sent since, else where Stop held it. The input is opened whether or not an
element hears it, and its Start, Continue, Stop and Song Position are still
heard as `midimessage`. A sequence that follows a clock sends none
(`clockOut=` is ignored and journaled), and a changed `clock=` restarts it,
as a changed key does. One
sequence plays at a time; leaving the foreground on iOS stops it (reason
`background`) unless `audio_session` is `playback` or `playback-mix` with `audio` in
`host.ios.backgroundModes`. `resource t = exactTransport() as shape T` reads
it: `state` (`stopped`, `waiting`, `countin`, `playing`), `reason` (`gate`,
`ended`, `background`, `bpm`, `clock`, or `""`), `bpm`, `anchorAt` and
`anchorBeat` (the beat now is `anchorBeat + (performanceNow() - anchorAt) *
bpm / 60000`) and `clock` (`internal`, or `midi` while following, when the
tempo is rounded to 0.1 and it and the anchor are said again only when they
move by 0.5 bpm or 1/48 of a beat, or the state does); it is answered by a
commit of its own after each change, as an answer's `then` runs.

### Live Activities: `startActivity`, `updateActivity`, `endActivity`

The three reserved mutation sources (LLP 1126.001 WP9) compile on every host.
They run on iOS through an ActivityKit arm loaded at first use, and on Android,
for an entry with an `android` mapping, as an ongoing notification (LLP 1126
D13; reference.md "Live Activities"); other hosts refuse the send with `… is
not linked into this artifact`.
Declare the entry in `app.json`'s `live_activities`, its state shape and slots
as in `apps/caltrain/activities.contract`. Each send answers a record whose only field is
`id: string`; the compiler refuses other result shapes:

```contract
shape DepartureState
  status: string
  at: number
shape ActivityHandle
  id: string

component App
  mutation activity as shape ActivityHandle
  action follow(state: DepartureState)
    send activity = startActivity("departure", state)
  action delay(id: string, state: DepartureState)
    send activity = updateActivity(id, state, some("Train delayed"), none)
  action finish(id: string, state: DepartureState)
    send activity = endActivity(id, state, "immediate")
  view
    text "Train"
```

`state` is a record, checked against the entry's state shape at runtime.
An update's optional third argument is `option<string>` (the alert's title,
with the default sound); its optional fourth is `option<number>` (the stale
date in Unix milliseconds). Ending takes `"default"`, `"immediate"`, or a
Unix millisecond dismissal date. A string policy must be one of those literals
or an `enum<"default", "immediate">` value; arbitrary strings are refused at compile time. Attributes plus state obey the same 4 KB
bound as the bake. Update and end validate against the generation in which
the activity started. Keep that state shape while its activities are alive; a
new shape cannot update or end an older instance with incompatible state. A
compatibility-changing binary update follows LLP 1126.001 §5 Q6’s device gate.

`resource activities = exactActivities() as shape Activities` reads a record
whose fields are `activities: Activity[]`, `frequentPushesEnabled: bool`,
`linked: bool` (the host packaged its arm), `pushToStartToken:
option<string>` and `pushToStartActivities: PushStartActivity[]`.
An activity has `id`, `kind`, `state` (a JSON string), `activityState`
(`pending`, `active`, `stale`, `ended`, `dismissed`), `token: option<string>`
and `promoted: bool`, true when Android posted its notification as a promoted
Live Update (`FLAG_PROMOTED_ONGOING`; false elsewhere).
A push-start activity has `kind`, `generation` and `shape`, all strings.
Readers may name only the fields they need. Off iOS and Android the lists are
empty; off iOS the push-to-start token is absent and frequent pushes are false.
Android lists the activities its `app.json` row maps (`android`, reference.md
"Live Activities"). A first demand
enumerates existing activities, including after a relaunch without a send;
later token, state and content updates re-answer the source. A token is absent
until ActivityKit supplies it, and exists only for an entry declaring
`push: true`. The data module sends it to its own backend. The
`remote-notification` background mode stays refused; an app with activities
registers for remote notifications only when it grants `device.push`.

Push-to-start (iOS 17.2 and later) lets the app's backend start an activity
while the app is not running (LLP 1126 D9). `pushToStartToken` is
ActivityKit's push-to-start token, read only when an entry declares
`push: true`; it is absent until ActivityKit supplies one, which it does
once Live Activities are allowed, and the source answers again when it
rotates. `pushToStartActivities` lists the entries declaring `push: true`, each
with the `generation` the app runs and its state `shape` digest; it is empty
until the app has published that generation, just after it starts. The backend
sends APNs a `start` event with `attributes-type` `ExactActivityAttributes`,
`attributes` `{"kind", "generation", "shape"}` from that list, and
`content-state` `{"shape", "state"}`, the same shape digest and a state in
the entry's declared shape
([Apple: starting a Live Activity with a push](https://developer.apple.com/documentation/activitykit/starting-and-updating-live-activities-with-activitykit-push-notifications)).
It sends the values the app last reported, since a delivered update changes
the generation; a generation from before a compatibility-changing binary
update no longer renders.

No app code runs when the start arrives. iOS may launch the app in the
background for it, and the host boots no session for that launch. The started
activity, with its update `token`, appears in `activities` the next time a
session reads `exactActivities()`: at once in a session already reading it,
otherwise at the app's next launch. Until then the backend has no update token
for the activity, so it cannot update or end it. The app can update and end
it as it does an activity it started.

### MIDI: `exactMIDI`, `sendMIDI`, `midimessage`

MIDI is Web MIDI's, by its names (LLP 1125 D6–D8), and needs the grant line
`device.midi <strings key>` on every host (`Permissions-Policy: midi` on the
web); without it `state` is `denied` and a request is refused by name.
`resource m = exactMIDI() as shape M` reads `state` (`prompt` until
`requestMIDIAccess()` asks, then `granted`, `denied`, or `unavailable` where
there is none: WebKit, tvOS, Linux and Windows), `inputs` and `outputs`, each
a list of a port shape of `id` (stable across replug), `name`,
`manufacturer` and `state` (`connected`, `disconnected`; a port seen stays
listed), and `sent`, the last 128 messages that went out, in the order they went, each
`output`, `data` and `timeStamp` (runner ms; no Timing Clock, nothing taken
back) — any other field is refused at the bake (`bake-midi-field`). It
changes by itself as ports come and go, and, when it declares `sent`, as each
message goes. `requestMIDIAccess()` takes no
arguments (`type-request-midi-access`). `sendMIDI(output, data, at=)` sends
`data`, the bytes of one or more whole MIDI 1.0 messages (no running status,
no SysEx; a literal one is checked, `type-send-midi`), to an output by `id`
at `at` on the runner's clock (the commit's time by default, and the past is
now); what is not well-formed, an output not connected, or the 1,025th
message waiting is dropped and journaled (note-offs and Stop never are).
`""` is no output: what is sent there reaches no device, needs no access, and
`sent` lists it with `output: ""` (an activity log with no device, LLP 1125 D6). The
runner keeps the queue: a host hands a message to its output 50 ms before it
is due and holds it until then, so an edit or a stop takes back what is
still held, and a note already handed still gets its note-off. A sequence's
notes and clock go through the same queue.

`midimessage=action` on an element with `midiinputs=["<input id>", …]` hears
each message from those inputs; every mounted element that declares it hears
it, in tree order, each in its own commit. Its action may take a
`MIDIMessageEvent`: `input`, `data` (`number[]`), `timeStamp` (runner
milliseconds) and `beat` (the sequence's beat then, −1 while stopped or
waiting for a clock). Control Change, pitch bend and pressure keep only their
latest value within one delivery, never across a note of the same input and
channel; notes and transport messages are never dropped or reordered; Timing
Clock and Active Sensing are not dispatched (a followed input's ticks go to
its sequence). `onMIDIMessage` and `midiInputs` are refused with
these names.

`else if c` is `else` around one nested `if c`, in an action and in a view
alike: the same tree, so the same plan. Each `else if` is a level of the 64
that an action's statements may nest (`syntax-statement-depth`); a value
`match`'s arms are not. A view refuses `when` and `each`
(`syntax-view-keyword`) and `else when` (`syntax-else-keyword`), naming the
edit.

Both option-match arms are required exactly once; a value `match`'s are as in
[Expressions and types](#expressions-and-types). Actions have no loops, returns,
or awaits. A standalone call statement `name(args)` is a host command when `name`
is one. When `name` is also an action, an `action` prop or an injected
action of the component the statement is written in, the call is refused
(`syntax-call-ambiguous`, LLP 1089 D1), inside an action of that name too:
rename the action (Caltrain's wrapper is `action chooseScheme`, which calls
the command `setScheme(s)`). When `name` is not a host command, it calls an action of the same component, an
`action` prop or an injected action (LLP 1089), never a function. A call is
expanded in place: the callee's statements run where the call stands, in the
caller's one commit, reading the state the action started with. Its arguments
complete the callee's parameters after any curried where it was bound; no event
payload is appended. A call gives no value (`type-call-value`), passes no action
as an argument (`type-call-action-arg`; an alias of an action is refused too, and a list
or option that holds an action is `type-action-held`), and never recurses, directly or through
other actions (`syntax-call-cycle`). An action whose calls would expand past
1,024 statements is `syntax-call-size`, which gives the size it would reach,
the statements it holds itself and what its calls of the three largest
callees hold, the rest summed; an action that reaches a call back to one
on the way is told the cycle instead. `let` is recognized as the
local-declaration statement when followed by a name; a writable slot named `let`
can still appear in an ordinary assignment.

A resource's optional `with` supplies one or more request context expressions,
after its call arguments and before `as shape`. The source receives both lists
in order. A change to either ordinarily asks again. An upload in flight
keeps the arguments it was asked at when only `with` changes. After it ends,
the newer context shows its final answer if it reached the network and asks
again otherwise. If the source returns the same single request
it has in flight, its reply is parsed with the newest arguments. Any change
to `with`, including one alongside a changed call argument, earns one ordinary
follow-up when a kept plain HTTP read lands or fails. A change confined to call
arguments earns none. Streams follow their existing rules. Admission of an
eligible persisted answer at boot (LLP 1027.005) and `current` (below) compare
the call arguments alone. The call may be empty. `with` requires at least one
expression. `else` follows the shape. A clause written after its place is
refused with `syntax-resource-clause-order`, which names the order: `with`,
`when`, `as shape`, `else`, then `transient` or `keep`.

A resource's optional `when cond`, before `as shape`, asks it only while `cond`, a
`bool`, holds (LLP 1161.002; `type-when-not-bool`). While it is false the resource
is idle: nothing is asked, a request in flight is let go (an upload's goes on),
`pending` and `failed` are false and `failure` is `none`, and `refresh` asks
nothing. It keeps the value it showed, which is no longer an answer: `current` is
false. When `cond` turns true the resource is asked again, forced, even at the
arguments it had, and is current once that answer lands. A resource idle at boot
shows its placeholder, or an answer the boot starts with: a rendered page's for it,
or one a native host kept; `current` is false either way. A resource over a list
takes no `when` (`syntax-resource-for-when`).

A resource over a list, `resource r = source(x) for x in list as shape S`,
asks its source once for each element (LLP 1017.000 P4c, amended
2026-11-04). Each request is keyed as a `for` row is: by `key=`, or, without
it, by the element, which must then be a string, number or bool
(`type-resource-for-key`). The arguments and the key read the element. An
element that joins starts its request, one that leaves lets only its own
request go, and the others go on. When its source or a topic it watches
changes, an element whose ordinary request (not a stream) is in flight lets
that request finish and is asked again once it lands or fails. It is asked at
once instead, replacing the request, when the same commit changes the request
its arguments make or writes the store it reads. Other affected elements are
asked at once, except an upload, which is asked once for its arguments.
`r` reads as `S[]` in the list's order,
each element its shape's zero until its answer; an element whose key
repeats an earlier one's reads that one's answer. `pending(r)` and
`failed(r)` are true when any element's request is pending or has failed,
`current(r)` when every element's is, and `failure(r)` is the first failure. It takes no `with` or `else`
(`syntax-resource-for-with`, `syntax-resource-for-else`), and asks a data
source, not one the runner answers (`lower-resource-for-source`). A
mutation's `refreshes r` shows the source's overlay over each element from
the send, and asks every element again when the reply lands. Each element
retires the write independently once its answer was asked after the landing,
unless its overlay keeps it; leaving the list also retires it.

A resource's `else` is a placeholder. `else empty()` is the resource type's zero,
with `field=constant` overrides for a record. `else source(values…)` names a source
whose arguments are plain values, not state; a pure one is answered once at build,
while one that draws entropy or reads a device fact is evaluated on the host.
The view shows the type's zero while the source loads or its worker takes the
turn. The source must answer in that turn.
`transient`, last on the line, keeps the answer out of the device's storage: no
launch shows it before the source answers, and an answer kept before is
forgotten (LLP 1156.005 D4). A stream's answer is not kept either: once the
host holds a resource's stream, none of its answers is kept, and the answer kept
for it before is forgotten (LLP 1016.000 D1). `keep`, in the same place, marks
an answer to keep: a stream's, an `exactSurface` reader's record (LLP 1156.005
D5) and, in an app whose grants otherwise keep no answers (Health, contacts, a
calendar, the photo library), a data source's answer or that of a module source
declared `kept` (LLP 1069.008.000 D7). It is refused beside `transient`, over a
list, and on a source declared in Contract, a runner fact or any other native
module source (`lower-resource-keep`).
A mutation's `then` names an action and follows `refreshes` when both are
present. The action may take one parameter of the mutation's answer type
(`T` for `as shape T`) or take no parameters and read the slot. An unannotated
reply parameter gets its type from the mutation. The runner captures the
admitted reply even if the slot changes. When several replies land before
the handler runs, it receives the last one.
`queue`, right after the shape, makes every send of the
mutation wait its turn (LLP 1092): one request in flight, later sends asked in
order, each after the reply before it and its `then`. `parallel`, in the same
place, asks every send when it is made (LLP 1161.000): each is its own request
in flight, at most 64 at once (the 65th refuses its action, `QueueFull`), and its
reply lands whatever else is out. A reply lands in the slot unless a later send
has already concluded (answered or failed), `pending(m)` is true while any send
is out, and an assignment forgets no request. A `parallel` mutation takes no
`then` (`type-parallel-then`): its replies land in any order. Its source is
called once per send and may have several calls outstanding; a source that reads
local storage, changes it and writes it back orders its own work or is `queue`.
With neither, a send forgets the one in flight: the newest wins. The clauses after the shape
may continue onto deeper-indented lines, each starting with its keyword, in the
same order (`mutation edited as shape Jump refreshes page`, then `then followEdit`
indented under it). Action effects are inferred: `writes` clauses are refused.
Component `contract` sections are also refused.

## Views

```ebnf
node          = element | component-use | view-if | for | view-match | children ;
element       = TAG { attribute | expr | special-word } NL [ element-body ] ;
attribute     = FIELD "=" expr | "autofocus" ;
element-body  = INDENT { continuation | element-part } { node } DEDENT ;
continuation  = FIELD "=" expr { attribute } NL ;
element-part  = "::" "placeholder" NL block(continuation) ;
component-use = CAPITALIZED_IDENT "(" [ named-args ] ")" NL [ node-children ] ;
named-args    = FIELD "=" expr { "," FIELD "=" expr } [ "," ] ;
node-children = INDENT node { node } DEDENT ;
view-if       = "if" expr block(node) [ "else" ( view-if | block(node) ) ] ;
for           = "for" IDENT [ "," IDENT ] "in" expr "key" "=" expr block(node) ;
view-match    = "match" expr block(view-case) ;
view-case     = "case" "some" "(" IDENT ")" block(node)
              | "case" "none" block(node) | "case" LITERAL block(node)
              | "else" block(node) ;
children      = "children" NL ;
special-word  = "document" | "switch" | "multiple" ;
```

`special-word` is contextual: `scroll document`, and the admitted input forms,
not three universal positional flags. The lowering pass restricts an element's
positional values, children, and properties. `button "Label"` inserts a text
child. `autofocus` is the bare boolean convenience spelling.

A deeper element line is treated as an attribute continuation only when it starts
with `name=`; once child nodes begin, later lines are children, not continuations.
Continuations may sit deeper than the children that follow them; `fmt` moves them
to the children's level.
A repeated attribute on one element is refused. A component use takes named
arguments; its name starts uppercase to distinguish it from an element.

A `for` key is a string, finite number, or boolean, with unique stable values required
for useful row identity. Its optional second binding is the numeric row index.
`if` conditions are boolean. Match an option with `case some(value)` and
`case none`. Match `page.platform` with a quoted host name per case. Root regions are
refused: wrap them in an element. `children` requires a declared slot.

## Expressions and types

```ebnf
type          = type-atom { "[" "]" } ;               (* string[] is a list of strings *)
type-atom     = "number" | "string" | "bool" | "unit" | IDENT | "action"
              | "option" "<" type ">"
              | "enum" "<" STRING { "," STRING } ">" ;
expr          = ternary ;
ternary       = binary [ "?" expr ":" expr ] ;
binary        = unary { binary-op unary } ;
unary         = ( "-" | "not" | "!" ) unary | postfix ;
postfix       = primary { "." FIELD [ "(" [ arguments ] ")" ] } ;
primary       = NUMBER | STRING | TEMPLATE | "true" | "false" | "none"
              | "some" "(" expr ")" | list | IDENT
              | IDENT "(" [ arguments ] ")"
              | "(" expr ")" | inline-match ;
list          = "[" [ expr { "," expr } [ "," ] ] "]" ;
arguments     = argument { "," argument } [ "," ] ;
argument      = expr | arrow | FIELD { "." FIELD } "=" expr ;
arrow         = ( IDENT | "(" [ IDENT { "," IDENT } ] ")" ) "=>" expr ;
inline-match  = "match" expr "{" "case" "some" "(" IDENT ")" "=>" expr
                "," "case" "none" "=>" expr [ "," ] "}"
              | "match" expr "{" "case" LITERAL "=>" expr
                { "," "case" LITERAL "=>" expr } [ "," "else" "=>" expr ] [ "," ] "}" ;
LITERAL       = STRING | [ "-" ] NUMBER | "true" | "false" ;
```

A `match` takes an option apart (`case some(x)`, `case none`) or chooses by a
value (LLP 1035.005.005); its first arm says which. A value `match`'s subject is
a `string`, `number`, `bool` or `enum<…>`, and each `case` one literal of that
type, written once; the first arm whose literal `==` the subject is chosen, and
`else` is last. Over an `enum` or a `bool`, a `match` without `else` must have
a case for every value (`type-match-missing` names those it lacks), so a member
added to an enum is refused where it is not handled. Over a `string` or
`number`, an expression `match` needs `else`; a view or action `match` does
not, and with no arm matching shows or does nothing. In an action, a `case`
arm may be empty (doing nothing for that value while counting toward
exhaustiveness); `else` and a view value `match`'s `case` arms need a
body. The subject is evaluated once. `case _` is refused with `else`.

```contract
fn workflowName(status: string): string = match status {
  case "triage" => "Triage",
  case "in_progress" => "In Progress",
  else => "Done"
}

component App
  state status = "triage"
  view
    text workflowName(status)
```

The `binary` production is precedence-resolved, not a claim that all operators
have the same precedence. From weakest to strongest:

| Level | Operators | Associativity |
| --- | --- | --- |
| Conditional | `? :` | Nested arms parse as expressions |
| Or | `or`, `||` | Left |
| And | `and`, `&&` | Left |
| Equality | `==`, `!=` | Left |
| Comparison | `<`, `<=`, `>`, `>=` | Left |
| Additive | `+`, `-` | Left |
| Multiplicative | `*`, `/`, `%` | Left |
| Prefix | `-`, `not`, `!` | Right |
| Postfix | `.` | Left |

Parentheses override precedence. Comparisons do not create Python-style chained
comparison semantics. Logical operators short-circuit; ternary/match evaluates
only its selected arm. Conditions require booleans.

Named arguments are accepted only by the corresponding constructs: component
uses, a native module's sources and sends (including dotted names such as
`apple.desiredAccuracy=`), record construction/copy, localization (`t`), placeholders (`empty`),
canvas `surface=` bindings, `dataTransfer=DataTransfer(…)` (LLP 1094.000),
and specialized host commands such as `share`, `scrollIntoView` and the three document pickers (which take `apple.message=`). Ordinary function calls are positional. Arrow expressions are admitted
as the callbacks to `map` and `filter`, with at most item and index parameters;
they are not first-class values or event handlers.

In a GPU surface call, a complete positional or named argument may be
`color("token.name")`. The operand must be one literal string naming a
Forma colour token. This position reserves `color`. If the app also declares a
function named `color`, the surface call reports the collision. The function
can still be called elsewhere. The token constructor requires a surface argument.

An app-declared shape's call constructs a record: either all named fields, or one
positional base followed by zero or more replacements. A `list` literal is
a list of its items, left to right; their types meet as a ternary's arms do (`type-list-item` when they do
not), and a trailing comma is kept. There is no spread (`[...xs, x]` is
refused), object literal, bracket indexing, assignment
expression, `??`, `?.`, or `===`.

A call on a value, `e.f(args)`, is the roster function `f` with `e` as its first
argument, for the functions the table below writes that way: the web's string
and array methods of that name and meaning (`s.trim()`, `xs.filter(x => …)`,
`n.toFixed(2)`). `e.length` is the count of a list or text, or, when `e` is a
record whose shape declares a field named `length`, that field, as in
TypeScript; on a record without one it is refused. The free spelling (`trim(s)`,
`length(xs)`) is refused with the edit (`syntax-method-form`), and so is any
other method (`xs.reduce(…)`: `syntax-method-call`); the rest of the roster is
called as a function (`first(xs)`, `round(n)`).

A list type is `T[]`, as in TypeScript (`Item[]`, `option<number>[]`); `list<T>`
is refused with the edit (`syntax-list-type`). A `state` may declare its type
(`state picked: option<Item> = none`), which is otherwise inferred; a `derive`'s
type is its expression's and takes no annotation. `any` in an internal roster signature describes
special typing; it is not a source-language type annotation.

## Authored tests

```ebnf
test-file     = { launch | test | property } ;        (* a top-level launch line: every test's *)
test          = "test" STRING [ "on" HOST { "," HOST } ] block( { launch } { step } ) ;
HOST          = "web" | "macos" | "ios" | "tvos" | "linux" | "windows" | "android" ;
launch        = "size" NUMBER "x" NUMBER NL          (* written 1200x800 *)
              | "epoch" ( STRING | NUMBER | "now" ) NL (* "2026-09-21T12:00:00Z", Unix ms, or now *)
              | "time-zone" STRING NL                (* an IANA zone, "America/New_York" *)
              | "at" STRING NL                       (* the location it opens at, "/item/7#moves" *)
              | "locale" STRING NL                   (* a BCP 47 tag, "fr-FR" *)
              | "seed" NUMBER NL                     (* 0 through 2^32 - 1 *)
              | "stored" IDENT json NL                (* initial JSON for a persisted state in this test *)
              | "fresh" [ STRING ] NL                (* the Snapback dev server emptied first, seeded from the file *)
              | "before" "data" NL                   (* the first step does not wait for data *)
              | "prefer" IDENT { "." IDENT } ( IDENT | STRING ) NL
                                                     (* media feature, page fact, or permission.<module>; before observations *)
              | extension-preference NL               (* available at boot *)
              | "answer" "source" IDENT "with" json NL (* what a source answers under verify *)
              | "fail" "fetch" STRING [ "times" NUMBER ] NL ; (* armed before the first data load *)
extension-preference = "prefer" "extension" extension-key "=" ( json | "clear" ) ;
extension-key = ? a drive key of the form extension.name or extension.name#import-path ? ;
step          = "tap" "midi" STRING ( HEX { HEX } | "clock" NUMBER NUMBER ) NL
                                                     (* bytes into an input; or clock ticks: bpm, ms *)
              | "tap" STRING ( IDENT | STRING ) NL   (* when target starts with `@`: answer a held ticket by capability or target, e.g. `tap "@browser" dismissed` *)
              | "tap" "listed" IDENT STRING [ "kind" ( IDENT | STRING ) ] [ IDENT | STRING ] NL
              | "tap" STRING [ "dblclick" | "contextmenu" ] [ tap-point ] NL
              | "tap" STRING ( "hover" | "dblclick" "touch"
                  | "pinch" NUMBER [ "at" NUMBER NUMBER ]
                  | "swipe" ( "left" | "right" | "up" | "down" ) [ "at" NUMBER NUMBER ]
                  | "wheel" [ "-" ] NUMBER [ "-" ] NUMBER
                  | "history" [ "-" ] NUMBER
                  | "into" STRING
                  | "modifiers" STRING | "mediasession" STRING [ NUMBER ]
                  | "drop" ( ( "file" | "text" | "url" ) STRING | "item" STRING STRING )
                      { ( "file" | "text" | "url" ) STRING | "item" STRING STRING } [ "refused" ]
                  | "dragenter" ( ( "file" | "text" | "url" ) STRING | "item" STRING STRING )
                      { ( "file" | "text" | "url" ) STRING | "item" STRING STRING } ) NL
              | "tap" STRING "drag" ( "to" STRING [ "at" NUMBER NUMBER ]
                  | [ "-" ] NUMBER [ "-" ] NUMBER )
                  { ( "press" | "over" | "hold" ) NUMBER | "modifiers" STRING
                  | "from" NUMBER NUMBER | "mouse" | "into" "keyboard" | "during" STRING { STRING } }
                  { "then" [ "-" ] NUMBER [ "-" ] NUMBER
                    { ( "over" | "hold" ) NUMBER | "during" STRING { STRING } } } NL
              | "type" STRING STRING NL                (* when target starts with `@`: type text into a held ticket, e.g. `type "@date" "2026-10-10"` *)
              | "type" STRING ( STRING [ "append" ]
                  | "key" STRING [ "down" | "up" | "for" NUMBER ]
                  | "copy" | "cut" | "paste" STRING ) NL
              | "pick" STRING ( STRING { STRING } | "cancel" ) NL
              | "authorize" [ "cancel" ] NL           (* the held sign-in, against the app's server (oauth recipe) *)
              | "presence" ( "allow" | "cancel" | "fail" | "lockout" | "invalidated" ) NL
                                                     (* answer the pending user-presence prompt, as tap @presence *)
              | "rotate" ( "portrait" | "portraitUpsideDown" | "landscapeLeft" | "landscapeRight" ) NL
              | "fold" NUMBER NL        (* hinge angle from 0 through 180 degrees on an iOS simulator with a hinge *)
              | "background" NUMBER NL  (* whole milliseconds on iOS *)
              | "session" ( IDENT | STRING ) NL
                                                     (* the later steps go to that window: main, a link's target, window-<n> *)
              | "clock" ( "settle" | "data" | "+" NUMBER [ "real" ] | NUMBER ) NL
              | "clock" "held" { IDENT } [ NUMBER ( "s" | "ms" ) ] NL
                                                     (* real time, the clock frozen, until held requests reply *)
              | "clock" "until" "state" [ "." ] state-path
                  "==" ( scalar | "[" [ scalar { "," scalar } ] "]" ) "within" NUMBER NL
                                                     (* real time, the clock frozen, until it holds *)
              | "resize" NUMBER "x" NUMBER NL        (* the window, mid-test: 800x600 *)
              | "prefer" IDENT { "." IDENT } ( IDENT | STRING ) NL
                                                     (* change a media preference, page fact or module permission now *)
              | extension-preference NL               (* subsequent calls see the value *)
              | "prefer" midi-fact { midi-fact } NL  (* each fact at most once *)
              | "reload" NL
              | "fail" "fetch" STRING [ "times" NUMBER ] NL (* later fetches that match the URL prefix fail *)
              | "pass" "fetch" STRING NL             (* it stops failing *)
              | "answer" "source" IDENT "with" json NL (* the source answers anew; its readers ask again *)
              | "drop" "stream" STRING NL           (* ends open streams that match the URL prefix *)
              | "prefer" IDENT STRING NL             (* quoted media preference or root-font-size *)
              | "request" METHOD STRING [ json ] [ "as" ( IDENT | STRING ) ] [ "expect" NUMBER ] NL
                                                     (* the driver writes through the app's server *)
              | "close" NL                           (* the window's close button *)
              | "back" NL                            (* the platform's Back *)
              | "screenshot" STRING NL
              | "perf" NL block( step { step } )       (* counts its steps' work; no launch line, `session`, `perf` or `expect perf` in it, nor a step that waits on the wall clock: `clock … real`, `clock held`, `clock until`, `rotate`, `fold`, `background`, `await keyboard` *)
              | "expect" "perf" ( "query" IDENT | ( "built" | "evaluated" ) STRING ) ( "==" | "<=" ) NUMBER NL
                                                     (* a count of the last `perf` block *)
              | "expect" "no" "failures" NL           (* nothing failed that the test did not arrange *)
              | "expect" "tree" ( "has" | "missing" ) STRING NL
              | "expect" ( "disabled" | "enabled" ) STRING NL  (* a control's `disabled` (LLP 1116.010 D3) *)
              | "expect" ( "open" | "closed" ) STRING NL       (* whether a `popover` or `dialog` is open *)
              | "expect" "focused" STRING NL         (* the node that holds the keyboard focus *)
              | "expect" "sample" STRING "at" NUMBER NUMBER "==" STRING [ "within" NUMBER ] NL
              | "expect" "screenshot" STRING "matches" STRING NL
              | "expect" "layout" STRING measure ( "==" | "<=" | ">=" ) ( [ "-" ] NUMBER | "layout" STRING measure [ ( "+" | "-" ) NUMBER ] ) [ "within" NUMBER ] NL
                                                     (* the border box, in viewport points *)
              | "expect" "refusal" STRING NL          (* one observed refusal of the named mutation slot *)
              | "expect" "text" STRING "==" STRING NL
              | "expect" "name" STRING "==" STRING NL
              | "expect" "state" state-path
                  ( ( "==" | "!=" ) ( state-literal | "state" state-path )
                  | ( ">=" | "<=" ) ( [ "-" ] NUMBER | "state" state-path )
                  | "in" ( state-literal { state-literal } | "state" state-path ) ) NL
              | "expect" "state" "." state-path
                  ( ( "==" | "!=" ) state-literal
                  | ( ">=" | "<=" ) [ "-" ] NUMBER
                  | "in" state-literal { state-literal } ) NL
              | "expect" "sent" ( IDENT [ "." IDENT ] | STRING )
                  ( "times" | { "." ( IDENT | NUMBER ) } )
                  ( ( "==" | "!=" ) ( state-literal | "state" state-path )
                  | ( ">=" | "<=" ) ( [ "-" ] NUMBER | "state" state-path )
                  | "in" ( state-literal { state-literal } | "state" state-path ) ) NL
              | "expect" "sound" ( "has" | "missing" ) STRING
                  [ "at" NUMBER ] [ "gain" NUMBER ] [ "ends" NUMBER ]
                  [ "playbackRate" NUMBER ] [ "pan" [ "-" ] NUMBER ] [ "by" IDENT ] NL
              | "expect" "wakelock" ( "held" | "released" ) NL
              | "expect" "drag" STRING ( "none" | "has" STRING [ "==" STRING ] [ "name" STRING ] | "missing" STRING ) NL
                                                     (* what the node's drag carries, as `tree` shows it (LLP 1094.000) *)
              | "expect" "midi" ( "sent" | "missing" ) STRING HEX { HEX } [ "at" NUMBER ] NL
              | "expect" "mediasession" ( IDENT "==" ( STRING | "none" )
                  | ( "has" | "missing" ) STRING ) NL ;
tap-point     = "at" [ "-" ] NUMBER [ "-" ] NUMBER ;
measure       = "width" | "height" | "x" | "y" | "left" | "right" | "top" | "bottom" | "centerX" | "centerY" | "baseline" ;
midi-fact     = "midi.state" ( "prompt" | "granted" | "denied" | "unavailable" )
              | ( "midi.inputs" | "midi.outputs" ) STRING ;  (* names, comma-separated *)
HEX           = HEXDIGIT HEXDIGIT ;                  (* one byte, as in 90 3c 64 *)
state-path    = IDENT { "." ( IDENT | NUMBER ) } ;   (* indexes are whole numbers from 0 *)
state-literal = [ "-" ] NUMBER | STRING | "true" | "false" | "none"
              | "some" "(" state-literal ")"
              | "[" [ state-literal { "," state-literal } [ "," ] ] "]"
              | IDENT "(" [ IDENT "=" state-literal { "," IDENT "=" state-literal } [ "," ] ] ")" ;
test-value    = [ "-" ] NUMBER | STRING | "true" | "false" | "none" | "[" "]" ;
scalar        = [ "-" ] NUMBER | STRING | "true" | "false" | "null" ;
METHOD        = "GET" | "POST" | "PUT" | "PATCH" | "DELETE" ;
json          = "{" [ STRING ":" json { "," STRING ":" json } ] "}"   (* strict JSON: quoted keys, no *)
              | "[" [ json { "," json } ] "]"                         (* trailing comma; brackets may *)
              | STRING | [ "-" ] NUMBER | "true" | "false" | "null" ; (* span lines *)
```

`on web` runs a test on the hosts it names and skips it on the others, saying so (LLP 1146 D7):
a test of something only one host has, such as the browser's history after a reload. A test
skipped on a host has none of its steps read there, so a fetch fault only another host can
resolve does not stop the run.

`perf` runs its indented steps and counts the work they did (LLP 1146 D3), for the `expect
perf` lines after it. `query channelList` is how often the resource's data source was asked;
`built "MemberList"` the views created and virtual rows constructed at that component's plan
sites (a component the plan declares and never built counts 0), else under the view with that
`testId`; `evaluated` the bindings evaluated there. The counts repeat when the steps and the
answers are the test's, on the agent's clock, so `clock … real` is refused in a block and the
block in a run under platform timing. `query` and `built` read the same on every host;
`evaluated` is each runtime's own, so a test that compares it names one host. The development
source map names components; a host without one says so. A `perf` read lists at most 500 plan
sites, the lowest-numbered, and walks at most 20,000 views (LLP 1079 D2). On a page past the
site bound `query` still counts, and `built` and `evaluated` are refused for a component and
count under a `testId` whose view is within the bounds. Past the walk bound alone, a read of the
whole page still lists every site with work, so its counts hold; a read under a `testId` can
leave out a view placed there past the walk (a portal, a moved view), so a count there is
refused. A drive's
`perf <target> during "…"` shows the same counts while a test is being written.

`tap "@<target>" <choice>` and `type "@<target>" "<text>"` wait as `clock data` does,
with the virtual clock frozen, then answer the held device or package ticket named by
capability or target (for example `tap "@browser" dismissed` or `type "@date" "2026-10-10"`).
Numeric ticket ids (`"@1"`) are refused in authored tests because ticket numbers vary across
runs. For a package `choose` ticket declared by the app, the compiler checks the choice
against the package's declared choices (plus `cancel`) and refuses typed text when the
ticket takes choices only. For file pickers, use `pick` so paths resolve from the test file.
Run `clock data` after the answer before checking the resulting state.

`tap listed <state> "<key>" [kind <kind>] [<choice>]` resolves a live entry listed
by a package's `substitute.list` (for example `globalShortcuts`, `notifications`,
`alarms`, `geofences`, `backgroundSync`, or `calls`) from `state.<state>` by its
declared key (and optional `kind` when a list holds multiple kinds), then taps its
runtime `@ref` with the optional choice or edge (for example `tap listed
globalShortcuts "capture"`, `tap listed globalShortcuts "capture" down`,
`tap listed alarms "wake" stop`, or `tap listed backgroundSync "upload" kind sync`).
The compiler validates `<state>`, `<kind>`, and `<choice>` against the app's linked
packages; at runtime the step fails if no matching entry is listed or if multiple
entries match without `kind`.

`presence <answer>` waits as `clock data` does, with the virtual clock frozen, then
answers the pending user-presence prompt through the driver's `tap @presence`.
It fails if no prompt is pending, several match, or the data wait expires.
It answers both a presence secret's unlock and `@exact/local-auth`'s `authenticate`;
`invalidated` applies only to unlock. Use `prefer permission.local-auth granted`
to handle the separate permission prompt, and `clock data` after the answer before
checking its result. Scope tests with `on` to hosts that support the operation.

`expect no failures` fails when, since the test launched or its last `expect no failures`, a
resource was refused while no `fail fetch` fired, a send failed that no `expect refusal` names,
or the runner said a resource was asked again and again (LLP 1146 D4). A failure `hold source`
kept is refused when `release source` publishes it, and is the test's only when a fault failed
the ask it ended: `fail source` failed the ask, or a `fail fetch`, a failing `answer fetch` or a
`hold fetch` timeout failed one of its requests. A fault that failed something else meanwhile
does not count. Without it, a test still prints those as `unarranged:` notes, and verify counts
them as findings.

A step that can run an action, a timer, a `then` or a navigation (`tap`, `type`, including
`type "<id>" key "<name>"`, `clock`, `back`, `reload` and the like) fails the test there when
the journal shows a refused commit or a poisoned runner that no earlier check reported; a
refusal while the app loads fails it before the first step. Once the window has closed, no
step checks. An event with no handler or an unknown view does not count.

Properties live beside the scripts in a test file; a file declaring a component
cannot declare a property. They compile to nothing an app runs. `contract verify`
checks them against each script's observations on the runner and Lean.

```
always "the phone is on one of its five screens"
  expect state screen in "lock" "home" "settings" "display" "messages"

always "the counter is a whole number of at least one"
  expect state counter whole
  expect state counter >= 1

always "a probe's result is absent or an answer"
  expect state tsResult in none some

always "once the photo has loaded it stays loaded"
  expect state ready stays true

after "increment" "increment adds one"
  expect state counter == old + 1

after "reset" "reset puts the turns back and counts itself"
  expect state turns == 0
  expect state resets == old + 1

after "rotate" "rotating touches nothing but the turns"
  only writes turns

after "done" "done writes nothing and focuses the button"
  writes none
  command focus "done"

after clock "the probe never touches what the user set"
  only writes tsResult rustResult rustExecutorResult

never refuses "reset"
```

```ebnf
property      = "always" STRING block( { hold } )
              | "after" ( STRING | "clock" ) STRING block( { hold | frame } )
              | "never" "refuses" STRING NL ;
hold          = "expect" "state" IDENT ( "==" ( test-value | "old" [ ( "+" | "-" ) NUMBER ] | "not" "old" )
                                      | "in" { test-value | "none" | "some" }
                                      | ( ">=" | "<=" ) [ "-" ] NUMBER
                                      | "whole"
                                      | "stays" test-value ) NL ;
frame         = "only" "writes" { IDENT } NL          (* no other root slot changes *)
              | "writes" "none" NL
              | "command" IDENT { test-value } NL ;    (* the commit issued this host command *)
```

`old` is admitted only in `after`, `stays` only in `always`, and frame lines only in
`after`. The braces in the EBNF mean repetition, not written braces. A read names a
whole root state or derive by its bare identifier; fields and indices are stage 2.
Before any script runs, verify rejects a derive whose body, dependencies or called
functions reach a mutation status, clock or geometry read, or, outside `always`, a
resource. An `always` line checks each printed configuration, where the runner and
Lean print the same oracle answer; an `after` pair could see a resource change on a
step that commits nothing. A mutation's result slot is a state and may be named.

`always` checks every printed configuration, including boot. `stays v` means that a
previous observation equal to `v` must remain `v`. The work due when an input
arrives (a change action, a timer due exactly then, an armed `then` or queued send)
runs before its handler; when it runs any commit, it is observed as a `due` step of
its own, before the input. `after "action"` reads the value before an input and after
its following `land`, so `old` is the configuration the handler met; the input must
have only that successful handler commit, and its landing only `then` and `queue`
commits. Other commits, including a commit omitted from the trace, make the pair
counted only. `after clock` checks clock advances, `due` steps and landings not
paired with inputs, over all their commits. `only writes` compares every root slot, including queue results.
`never refuses` reads the action on each commit line; an action never run is
reported as not exercised. Poisoned configurations are counted, not checked.
Numbers use binary64 arithmetic and IEEE comparisons; other values compare by
their whole printed text. These checks cover observed steps, not every commit
inside a step, and are not proofs.

`after` and `never refuses` accept a root action name or a qualified name such
as `"Palette.typed"`. A qualified name covers every instance of that component.
Both `contract test` and `contract verify` check the name before running scripts.
If only a child declares a bare name, the diagnostic gives its qualified form.
If a component has no action with the given name, the diagnostic lists its
actions. An unknown bare name stays unexercised. Verification receipts use the
spelling in the test file. Suggested properties use the same component names.

`contract test <file>` emits an object with `tests` and `properties` arrays. Each
property carries `kind`, `name`, its declaration `line` and parsed `lines`; each
line has its source `line` and an `op` (`expect-state`, `only-writes`, `command`).
Values carry a `kind` and, for numbers, strings and bools, a `value`. A device
drive checks each `always` line at boot and after each `tap`, `type`, `key`,
`presence`, `ticket`, `fold`, `rotate`, `session`, `clock`, `reload` and
`release source` step; it does not check `after` or `never refuses`.

`expect refusal "saved"` names a mutation slot or a resource, after `clock data` or
`clock settle` lands its send or request. It asserts one observed refusal since the previous such assertion for
that slot or resource. Verify accepts that observed failure; other refusals remain findings. A refused
send keeps the slot's prior value and skips its `then`; assert the rendered failure code
or message as well.

Targets are driver test ids. A `testId` may hold `/`; `tap` reads `<node>/<part>` only when
no live node carries the whole text as its `testId` or view id. `expect disabled "send"`
(`enabled`) reads the control's `disabled`, which every host's tree carries (LLP 1116.010 D3).
A `tap` on a disabled control does nothing, and fails its step on every host, `send is disabled`:
say what the app refuses with `expect disabled`, then `expect enabled` once what enables it has
happened. `expect open "menu"` (`closed`) reads the open state of a `popover` or `dialog` node
from each host's tree (`[open]` / `[closed]` in `agent <host> tree`), so tests can assert that
`showPopover`, `hidePopover`, light dismiss, `showModal` or `close` opened or closed a top-layer
element even though the node stays mounted. Target the `popover` or `dialog` element itself.
`expect focused "picker"` passes when that node holds the keyboard focus, as every
host's tree marks it (`[focused]` in `agent <host> tree`): after a key moves the focus, or a
dialog returns it.

`expect sample "badge" at 4 5 == "#1280e0" within 2` reads a painted pixel
four points from the left and five from the top of the badge. The point must
lie inside its border box. To check a shadow outside the box, use
`expect sample screen at 22 45.5 == "#ddd2fa"`. This measures from the
top-left of the visible viewport in points, even where no node covers the
pixel. The point must lie inside the viewport. Quoted `"screen"` still
names a node with that testId.

Colors are
sRGB `#rrggbb` (opaque) or `#rrggbbaa`. The optional tolerance is the
largest allowed difference in each 8-bit channel, from 0 through 255.
On Apple this includes the last frame of a GPU canvas and hosted `iframe`
snapshots, clipped and blended with the views around them: an unpartitioned
`iframe` reads the node behind its transparent pixels. If the point depends on a live camera preview,
a video frame the player withholds or a hosted layer without a readable
picture, the assertion names the node and the reason.

`expect screenshot "badge" matches "refs/badge.png"` compares the visible
border box with a PNG relative to the test file. The full box must be in
the viewport. It uses the driver's screenshot comparison on a one-point
grid, with the same tolerance for anti-aliasing. A mismatch reports the
first differing point relative to the box.

`expect layout "status-mark" height <= 24` bounds a node's laid-out `width` or `height` with
`==`, `<=` or `>=`. The size is that of the box `agent <host> layout <target>` prints as `space
viewport`: points (CSS pixels on the web) at two decimals, with a presentation transform folded
in (LLP 1012): a box a running `animation` moves is read where the test clock shows it, on every
host, and `expect sample` reads its pixels the same way. A failure names the size and the box,
so an image a column stretched to its own width fails its test:
`height of "status-mark" is 310, expected <= 24 (its box is 420×310)`.
A size that comes from text, a platform control or the window differs by host: bound it, and
keep `==` for a size the app sets.
The same step reads `x` or `left`, `y` or `top`, `right`, `bottom`, `centerX`, and
`centerY` in viewport coordinates. Compare two boxes with
`expect layout "icon" centerY == layout "label" centerY within 0.5`.
A right-hand box measure can take a single `+ <points>` or `- <points>`,
where the distance is a bare number of zero or more. For example,
`expect layout "row" top >= layout "row-at" top + 2` checks for a gap of at least
2 points. The optional `within` tolerance is in points, defaults to zero, and
applies to the shifted value. An `expect layout` step after a drag samples after
the lift. On graphical hosts, `baseline`
reads the first rendered text baseline in viewport points. A box without a reported
text baseline fails the assertion.

`display="none"` keeps a node in the test tree. Assert a hidden pane with
`expect layout "list-pane" width == 0` and a shown one with a positive width;
`expect tree missing "list-pane"` asserts that the node was removed.

`size` leads a test's steps, as the launch lines below do. A file that does not
parse runs no tests; read file-level errors as well as pass/fail totals. Give each initial
width its own test. To check that a draft survives a width change in one session,
use `resize` and scope the test to hosts that can perform it:

```contract-test
test "a draft survives a window resize" on web, macos, linux
  size 1000x700
  type "draft" "Eggs"
  resize 390x844
  expect text "draft" == "Eggs"
```

`session settings` sends the later steps to another window of the app, by its name:
`main`, a link's `target`, or `window-<n>` for a window with no name, which is quoted
(`session "window-2"`). A test starts in the app's first window, `main`. Each window has its own clock and journal, so `clock settle` settles the window
the test is in, and `expect no failures` reads every window the test visited. The Mac
routes by name, as the sample hosts route by their sessions' labels. A host with one
window takes only `main`, the web driver reads one tab and refuses the step, and a `perf`
block measures one window, so `session` goes before it. A label no window has fails the
step, naming the windows there are.

The drivers that perform `resize` are web, macOS and Linux; iOS refuses a
mid-test `resize`. Initial `size` sets the launch viewport. Live iPad window resizing
requires resizing the running window. Use `rotate landscapeLeft` on an iOS simulator. It waits for
the app's scene to report that interface orientation in `layout` at `screen.orientation`.
On a Duo the driver turns the hinge helper's simulated device. Other simulators use
CoreDevice, or XCTest when CoreDevice is unavailable. If a lock keeps the scene in
portrait, the step fails and names the observed device and scene orientations.
The driver logs up to two reissues after a fold. On the iOS 27.1 Duo, one of
100 turns immediately after closing still missed and all 100 after reopening succeeded.
The Android APK runs at the device's size and skips tests with `size`. Its
`--headless` mode accepts an initial size. The APK also accepts `rotate` and
`background`. A turn waits for the app's display orientation and fails if
a lock keeps it in another orientation. The driver restores the previous
user rotation when it closes. `background 500` presses Home, waits 500 ms
from the activity's stop and resumes the same app.

To assert that a route stays locked through a turn, use a scripted drive. Catch
the rejection from `session.rotate("landscapeLeft")`, check that its message
reports `device turned landscapeRight, scene stayed portrait` on an ordinary
iPhone, then check `(await session.layout()).screen.orientation === "portrait"`.

## Test sessions, fixtures, and answers

Each test is a session of its own, opened with its
launch lines: `size 1200x800`, `epoch "2026-09-21T12:00:00Z"`, `time-zone
"America/New_York"`, `locale "fr-FR"` and `seed 7` are the driver's `--size`,
`--epoch`, `--time-zone`, `--locale` and `--seed`, so they lead the test's steps,
each once; `at "/item/7#moves"` opens the app at that location, fragment included,
as `--url` with a path does. `prefer platform <name>` is also launch-only: it
accepts one of `exactPage().platform`'s ten values (`android`, `ios`, `linux`,
`macos`, `terminal`, `tvos`, `web`, `windows`, `watchos`, `headless`), survives
`reload`, overrides `exactPage().platform` and `formatShortcut()`'s keyboard
notation (keeping the reader's keyboard for `web`) in both host drives and
`contract verify`, and leaves layout, chrome, controls, grants and real key
dispatch on the running host; a branch that mounts a native view or hatch the
running host lacks fails at the `prefer platform` line. Written at the top of the file they apply to every test that does not
name its own; either way they override the drive's flags. Media preferences
(`prefer prefers-color-scheme dark`), text size (`prefer root-font-size "24"`) and
a module's permission (`prefer permission.notifications granted`, `denied` or
`prompt`) also lead a test or the file, and may change between steps. Other
single-value page facts, such as `prefer online false`, use the drive's parser
and aliases; quote numeric values. On the Chromium web host, `prefer safe-area "47 0 34 0"`
sets the top, right, bottom and left safe-area insets for CSS `env()` and
`exactViewport()`, even at the same viewport size. Each inset is a whole number
from 0 to 10,000 CSS pixels. Starting a fresh session clears the override.
Native hosts use the device's insets. Folds (`posture`, `segments`, `gap`) and mode
pins require a drive. `keyboard height <points>` sets a synthetic resting keyboard overlap
in logical points (0 up) and commits it through `exactViewport().keyboardHeight` before
delivering `keyboardgeometrychange` if it changed; `keyboard height clear` restores the
host's own keyboard geometry. `await keyboard overlap` and `await keyboard no overlap` wait
on iOS Simulator and Android API 31+ for the current generation's resting overlap to be
above zero or zero (5 s bound, refused inside `perf` blocks, and failing immediately naming
`keyboard height` on hosts with no resting samples). Defaults
merge by resolved fact name, so aliases override each other; duplicate leading
lines for one fact are errors. A bad name or value fails that test at its line.
A package substitute uses the drive's key `<extension>.<name>[#<import-path>]`.
Both parts take ASCII letters, digits and underscores. The extension can also
contain hyphens. For example,
`prefer extension store.outcome="cancel"`. The compiler checks the package,
the substitute name and each JSON value where it is written, including file
defaults that a test overrides. A record supplies its required fields unless
the declaration fills them or accepts a partial value. Omit each status field
that the package assigns to a permission on the test's host. The host supplies
its declared status on an unavailable target. Otherwise it supplies the
permission state, which a test can set with
`prefer permission.<name> granted|denied|prompt`.
`prefer extension store.outcome=clear`
restores the package default. A leading line supplies the value before the
app's first call. A later line changes subsequent calls. A package that reads
its value once at startup sees a mid-test change on the next launch.
Each test and each replay starts from package defaults and runs its lines in
order. A reload or verify relaunch receives the current substitutes together,
including a tag list and the tag in the field.

The latest values survive `reload` and verify's relaunch. A file whose
assertions depend on the date says so in the file. `epoch now` is the machine's
clock, read once as each test launches, for a test whose app talks to a live
backend on real time (`snapback4 dev`); its dates differ run to run, so its
expects do not name them. `fresh` empties each `snapback4 dev` server the app
fetches (a loopback `net.fetch` grant) before the test opens, through the
server's development door `POST /dev/reset`; `fresh "seed.json"` then seeds it
with that file's `[{"table": …, "row": {…}}]` (a path from the test file). At
the top of the file it runs before every test. A server without the door (a
snapback4 older than the release that adds it answers 404) fails the test,
saying so. Before the first step, and
after a `reload`, the driver waits for the app's data as `clock data` does (its
module activated, every request in flight answered and each answer's `then`
landed, the clock unmoved); `before data` skips the wait. `fail fetch "<prefix>"`
(LLP 1103) makes every later fetch that matches the URL prefix fail as a
refused connection does, on every host: a TypeScript source's `fetch` rejects
with `FetchError` of kind `"Network"`, a Rust source's request settles
`Failed { kind: Network }`, and the request never goes out. `times N` (a
positive whole number) fails only the next N; `pass fetch "<prefix>"` stops it.
On native hosts, a path such as `"/api/"` can resolve against the selected
build's `net.fetch` grants, including grants from its Rust data crate. Use a
full URL when the grants leave the backend ambiguous. HTTP(S) and WS(S) schemes
and authorities use URL origin normalization, so host case, default ports and
equivalent IPv6 spellings identify the same prefix. Path, query and fragment
matching stays literal and case-sensitive. A prefix can also match the URL's
literal spelling, including a prefix ending inside a host or port.
Leading the steps, or at the top of the file, `fail fetch` is a launch line,
armed before the app's first data load; later it is a step. Several prefixes may
be armed; the longest matching prefix decides, and arming a prefix again
replaces it. A file's line applies to every test that does not arm the same
prefix itself. A counted fault that matched no fetch by the test's end (or
before it is armed again) fails the test at the line that armed it, and
`reload` relaunches with the table as it is then. Each HTTP attempt of a long
poll (`exactStream` with `exactLongPoll`) takes a matching fault and retries as
a network failure. Event streams, byte streams and WebSockets use
`drop stream "<prefix>"`. This step ends every open matching stream and
releases its connection. The mapper receives a terminal `error` of kind
`"Network"` (Rust receives `Failed { kind: Network }`). Frames waiting behind
an unfinished mapper are discarded. If no open stream matches, the step
fails at its line. Wait for a value that confirms the stream is open before
dropping it. Long polls use `fail fetch` on their individual HTTP attempts
because their transport repeats buffered requests. Upload progress streams
and local listeners are outside this step's scope. The web's wasm host
opens event streams and WebSockets. It reads byte streams as buffered replies.
`fail source <name> ["<message>"] [times N]` and `pass source <name>` fail and
restore an app data source (resource queries, mutations, and direct package
calls) at the runner and web-js source boundary with `code: "error"` and the
given message (default `"source failed (driver fault)"`), before invoking
the source owner. Its message counts toward the fault table's 64 KiB (below).
Like `fail fetch`, `fail source` may lead a test or file
(before the first load) or run mid-test, survives `reload`, fails at its line if
a counted `times N` fault matched no call, and is counted as an arranged failure
by `expect no failures`. Unknown sources, runner-owned sources (`exactPage`,
`exactViewport`, `exactTime`, etc.) and geometry facts (`exactGeometry`,
`exactNativeChain`, `exactSafeAreaUnsettled`) are refused at compile time for
`fail source` and `pass source` (a scripted `answer source` does answer a
runner-owned source such as `exactTime`, at boot and mid-test). On a resource
read, the resource keeps its prior settled value, its `else` placeholder, or the
type's zero value (refusing the commit when a placeholder `else source()` itself
fails); on a mutation send, the failure is recorded without poisoning the
session. Indirect package calls made inside Rust or TypeScript data code stay on
`prefer extension <ext>.<name>={"error": …}`. `contract verify` skips tests
using `fail source` / `pass source` (source failure is outside the synchronous
Lean oracle, LLP 1109 D3); run them on host drives.
`answer fetch "<prefix>" [method GET] with <status> [header "<name>" "<value>"]… [<body>] [after <ms>]`
supplies an HTTP response, with no request to the service. It may lead
a test or the file, like `fail fetch`, so the first resource load receives it.
An HTTP method limits the answer to those requests. A test can return the old
value for `method GET` and the saved value for `method PUT` at the same URL.
A later rule replaces the rule for the same prefix and method. A test's
leading rule overrides the matching rule in the file.

By default the response arrives immediately. With `after 200`, the request
selects its response when it starts and delivers it 200 milliseconds later on
the test clock. Replacing the rule leaves that response in flight. `clock data`
can finish a save while its earlier read waits. `clock +200` delivers the read.

JSON bodies are sent as `application/json`; a quoted string is sent as
`text/plain; charset=utf-8`, and an omitted body is empty. An explicit
`content-type` header overrides that default. The status is 200 through 599,
excluding redirects 301, 302, 303, 307 and 308. Statuses 204, 205 and 304
require an empty body. A response has at most 1,024 headers and a body of at most
64 KiB; the complete encoded fixture table must also fit 64 KiB, including headers
and URL prefixes. An answer that exceeds a limit is refused before arming. `set-cookie` and `set-cookie2` headers are
refused on the web host because browsers hide them; native hosts accept them.
A repeated header keeps its values in order. Request validation, grants, file-body
preparation, aborts, deadlines and response-size limits still apply. A refused fixture records no hit
or answered journal line.

The longest matching prefix wins. Measure the canonical prefix when the origins
match and the literal prefix for a literal-only match. At equal lengths, an
explicit method wins over a rule that matches any method, then the later entry
wins. `fail fetch` replaces the rule for any
method. `pass fetch` clears all rules at that prefix. Long polls ignore answer entries when choosing a failure, so
a longer answer prefix does not hide a shorter failure. Otherwise the request
goes to the network. Each test starts with its own table; `reload` keeps the
current answers and cleared entries. On the web, only the top-level document on
the original app origin receives the table; child frames and other origins do not.
Development render servers apply the table before fetching request-time data.
A web launch revalidates only matching checkpoint answers through the real source;
unrelated rendered answers stay settled.
The real source parses the response, so an HTTP error status is a response,
where `fail fetch` is a rejected connection. `answer fetch` covers buffered HTTP
requests, including a worker's and `exactBodyTo`; streams, long polls, redirects
and response files are not supported.

`hold fetch "<prefix>" [method GET]` parks admitted matching buffered HTTP
requests before transport without opening a connection or selecting a reply
fixture (LLP 1158.000). It may lead a test or the file, or run mid-test; holds
live in their own namespace (`family: "hold"`), so a test can arm both
`hold fetch` and `answer fetch` on the same prefix. Request validation, grants,
and file-body preparation still run before parking. Parked fetches do not block
`clock data` or `clock settle` (so loading UI stays visible and testable) and
their virtual `exactTimeout` or `AbortSignal.timeout` deadlines advance only on
explicit `clock +<ms>`, timing out in chronological order and counting as
arranged failures for `expect no failures`. Aborts and safe-request let-go prune
parked fetches immediately. `release fetch "<prefix>" [method GET]` (mid-test
only) disarms matching holds and dispatches matching parked fetches in FIFO
issue order against the current fault table with remaining deadlines preserved;
a release that matches neither an armed hold nor a parked fetch fails the step.
`reload` keeps armed holds and drops ended-session parked fetches. Held fetches
are not supported on the wasm web host.

`hold source <name>` (LLP 1103 D5a) holds what each resource that reads the
source would publish. Each ask is still made, sent and answered, with every
effect, but the value or failure it ends with is kept: the resource stays
pending and shows what it showed while other sources answer and the screen
settles. One asked fresh shows what it shows before any answer, as on a device
whose source has not answered yet: `pending(r)` is true, and `current(r)` is
false while it shows its `else` or its type's zero, true while it shows a
build-time answer for its arguments.
`release source <name>` ends the hold and publishes each kept result in the
order it became ready, each its own commit, as its reply would have landed
then; with no hold armed for the source, the step fails. A valid
`answer source` for the source also ends its hold. Leading a test or the file,
`hold source` is armed before the app's first data load; later it is a step.
Leading lines apply in order: an `answer source` after a `hold source` ends the
hold, and a `hold source` after an `answer source` keeps the answer's result
pending until the release.
`clock data` and `clock settle` wait for a held source's requests until their
results are kept, never for a kept result, and `state.pending` lists a kept
result with `"hold": "source"`, which `clock held` does not wait for. A
stream's messages and a mutation's reply are not held. An `else <source>()`
placeholder must answer at once, so holding its source refuses the commit by
name.
Unknown and runner-owned sources, geometry facts and a source no resource reads
are refused at compile time. `reload` keeps an armed hold and lets go of the
results kept before it. Only the native runner holds a source (macOS, iOS,
Linux, Android and Windows): on the web a test with either step fails at that
line, so scope it with `on`. `contract verify` checks a test only up to either
step, since its synchronous oracle keeps no result; run the test on a host drive.

`answer stream "<prefix>" [method POST] with <status> [header "<name>" "<value>"]…`
answers matching HTTP(S) `exactStream` requests (event streams and byte streams)
without opening the network (LLP 1103). Like `answer fetch`, it may lead a test
or the file, or run as a step; `pass stream "<prefix>"` disarms all stream
fixtures at that prefix. Stream fixtures live in their own namespace, so an
`answer fetch` and an `answer stream` can share a prefix without colliding.

For a streaming 2xx status (200–299 except 204 and 205), indented lines declare
the schedule, with monotonically non-decreasing cumulative `after <ms>` offsets
from stream open (default `after 0`):

- `event <string | JSON> [name "<name>"] [id "<id>"] [after <ms>]` delivers an SSE event (`content-type: text/event-stream` by default).
- `bytes <string | base64 "<b64>"> [after <ms>]` delivers a byte chunk (`content-type: application/octet-stream` by default; cannot mix with `event` rows).
- `end [after <ms>]` ends the stream cleanly (HTTP EOF).
- `fail "<message>" [after <ms>]` ends the stream with a network error and counts as an arranged failure for `expect no failures`.

Without a terminal `end` or `fail`, the stream stays open after its last row so
the test can act mid-stream (such as pressing Stop or running `drop stream`).
`after 0` rows and `exactStreamOpen` land on `clock data`; later rows and
virtual `exactIdleTimeout` deadlines do not extend `clock settle` on their own
(advance virtual time with `clock +<ms>`, though any clock advance past their
offset—including a `clock settle` moving for an unrelated animation or data
timer—delivers them). For a non-2xx status (400–599) or 204, 205 or 304,
the inline form `answer stream "<prefix>" with <status> [header …] [<body>] [after <ms>]`
delivers a terminal buffered HTTP response without `exactStreamOpen`. Long polls,
WebSockets, upload progress streams, `exactBodyFrom` and `exactBodyTo` are
outside `answer stream`.

`answer source pairing with {"phase": "code", "code": "123456"}` supplies a typed
answer in `contract verify`. It applies to every argument list for that source.
An omitted record field keeps its previous value for those arguments, or the
seeded value on the first call. Verify checks the named fields against the
declared result type before running the test. If the run installs a source
answer, or asks neither the oracle nor a source verify leaves unanswered (a
package name whose implementation answers under the agent, or a declared
source's request), a false expectation, refused boot or poisoned step fails
verification. A refused boot or poisoned step reports the runner's reason and
any source site it names.

A leading line supplies the answer at boot. A test's leading line replaces the
file's default for that source. After boot the line changes the answer and asks
the source's live readers again in one commit. Lean and `--js` replay the
changes in order. On a device, `agent --test` gives the answer through the
driver's fault table: a leading line at launch, a later one as a step that
`clock data` lands.

`request POST "/polls/1/votes" {"option": 2} as bob`
(LLP 1116.006 D8) is the driver, not the app, writing through the app's server as
another person: a method, a path in quotes under the server URL app.ts calls (its
first local one, `http://127.0.0.1:8787`; or a whole `http://` URL), an optional JSON
body (sent as `content-type: application/json`), and `as <persona>`, sent as
`Authorization: Bearer <persona>` (the `rest` pattern's tokens are `ada` and `grace`;
`as "token-grace"` for a token that is not one word). Each persona also keeps its own
per-test cookie jar (empty at start, surviving `reload`, never shared with the app,
another persona or a `request` without `as`) across responses and redirects using
wall-clock expiry: cookies go only to the origin that set them (port included; `Domain`
does not widen it), `Secure` cookies are kept over HTTPS and loopback HTTP
(`127.0.0.1`, `[::1]`, `localhost`), and `HttpOnly` and `SameSite` change nothing. A status outside 200 through
299, or no answer, fails the step naming the status and the body's start; `expect 409`
after the persona (a status from 100 through 599, LLP 1116.010 D3) is the test of a
refusal: that status passes it, any other (a success too) fails it. The app
shows the write when it next reads, so follow it with `clock +<its poll's ms>` and
`clock data` before the `expect` (a failed `expect` before the clock moved says so).
`test`, `verify` and `agent --test` restart an owned server empty for each test,
including memory-only servers (`database: false`). Remote servers stay shared.
Only `test` and `agent --test` share an ancestor's server, saying so;
`verify` refuses an answering local server, including an ancestor's.
A dev server already answering at an owned server's address is refused. Runs take the server's port in turn (another checkout's
run on it is waited for, and named). `fail fetch` does not reach a `request`: the driver sends
it, not the app. Arguments after the entry in app.json's `commands.server` are passed
through in order. For a server that keeps no database, set `"server": { "database": false }`
beside `commands` to omit `DB` and skip scratch database creation and removal.
`tap "id" drag to "other" [at x y]` ends on the other
node (LLP 1094 D12). `tap "id" drag dx dy` is the driver's `tap … drag` (from the
node's middle, or `from x y` in its box, in points; `press`, `over`, `hold` in
milliseconds; each once; `modifiers "Shift"` held throughout). `then dx dy`, up to
seven times, moves on from where the drag before it ended, with its own `over`,
`hold` and `during`: `tap "stage" drag 100 0 from 50 50 press 500 over 200 then 0 80
over 200 hold 100` presses for half a second, drags right, then down, holds and
lifts (not after `drag to`). It is a finger where the carrier has one (the web;
the Android emulator and Android devices; Linux and Windows; and iOS, where a
simulator uses the touch runner's real gesture, LLP 1080.000 §11, which a test
with a drag starts for its session, while an iOS phone has none yet and fails
the step); `mouse` makes it the left button on the web (with the page's pointer
`fine`, so a desktop path is what runs) and on Android, Linux and Windows (iOS
refuses it; macOS drags with the mouse anyway). A finger's drag the browser
takes to scroll an ancestor ends in `panrelease` and a `pan cancelled` journal
line naming the `touch-action` that keeps it. `during "op" …`: each quoted op is a read
(`tree`, `layout`, `state`, `logs`, `screenshot`), `clock`, or — on a leg that
moves, or on an explicit zero-travel leg (`drag 0 0`, `then 0 0`) with `hold > 0` —
a checkpoint expectation (`expect state …`, `expect tree has|missing "…"`,
`expect text "…" == "…"`, `expect layout …`), run while the contact is down, after its
leg's press or move and inside its hold (LLP 1080.000 §11 AR6). Plain reads return their
replies in a drive's `during` list (`bun exact.mjs agent macos 'tap knob drag 0
40 mouse hold 300 during "state"'`) and are not compared in a test file. A
checkpoint `expect state`, `expect tree` or `expect text` sends the plain `state` or
`tree` read at the waypoint. A checkpoint `expect layout` resolves its operands and
measures their geometry in one host layout snapshot via the host's targeted geometry
routine, refusing unlisted, ambiguous, unshown or boxless operands after reveal and
before pointer down (`baseline` on either operand is refused at parse and plan time).
The runner verifies that every entry in the returned tree has a unique node id, that
the snapshot's returned ids match the uniquely resolved, shown targets in its tree, and
that each detail matches its tree entry's id, `testId`, type, generation, incarnation
and epoch, with a box of finite or null coordinates and no negative size. An Apple host
lands what the runner committed before it reads and refuses the read during an active
landing or apply or while an unapplied batch remains; an attached painted display
likewise refuses the read until its acknowledged frame matches the runner's commit. A
contradictory or malformed reply aborts the drag
and stops subsequent test steps (cancelling the contact where the carrier can, lifting
on macOS where AppKit has no cancel, and waiting for an already scheduled iOS
`--touch platform` gesture to finish before surfacing the error). The runner keeps
each checkpoint's reply and compares it once in order after the drag lifts —
one sample with no retry (an ordinary `expect` step after the drag reads the
state after lift), failing with its leg number (`checkpoint 1: moves is 0,
expected >= 1`). Because a plain `state` read masks live password field values,
a checkpoint `expect state` whose state operand contains a masked value is refused by
leg number without printing either value (authored literals are not checked). What a
checkpoint asserts is the reply read at that waypoint and nothing about how the
drag ended: the drag step itself passes or fails exactly as a plain `during`
drag does, so a test that cares how the gesture ended asserts it with an
`expect` after the step. Stationary legs without `hold > 0` (and any
`drag to` whose resolved delta is zero, which is refused before pointer input is
sent), `baseline` inside `during "expect layout …"`, more than 32
checkpoint expectations on one leg, more than 64 distinct `expect layout` targets
across one drag, and every other `expect` form (such as
`expect sample` and `expect screenshot`) are refused by name.
The gesture takes its `press`,
`over` and `hold` on the test's clock, so `performanceNow()` in the app's pointer
actions reads them: a move's samples are a frame apart on the clock, the first
one frame after the press (500 ms of press reads 515 on the web before a 200 ms
move, its first sample's), and the lift reads the whole gesture. iOS's touch is
real, so there the clock follows it on real time, at each phase's start no
earlier than that phase's time (the same press reads 500 to about 501), and the
lift reads the whole gesture exactly; assert a hold as a range, `expect state
heldMs >= 500` and `<= 520`. Under `--timing platform` the platform's own clock
owns the gesture.
`tap "id" pinch <scale> [at x y]` is the driver's pinch: `scale` greater than 0,
about the node's middle or about `at` in its box. A canvas that takes raw input
receives it as a real pinch arrives there: two touch contacts on the web and iOS,
a Control-held wheel on macOS. A zoomable scroll (`-exact-max-zoom`, LLP
1057.001.000) is left zoomed as the platform's pinch leaves it at rest, its
`scrollZoom` times `scale` within its range; the iOS agent's `--touch platform`
plays it as two real fingers, which UIKit's own recognizer reads. On Android and
Windows it is the pinch the reader's recognizer or the second contact tells the
presenter, in steps about the point; Linux answers it unsupported. The agent's
`tap <t> dblclick touch` is a finger's double tap rather than a mouse's: on iOS,
the web, Android and Windows it zooms a zoomable scroll where no `dblclick`
handler takes it (two real taps under `--touch platform`, two touch points in
Chrome, two touch contacts on Android and Windows), and macOS and Linux answer it
unsupported. The agent's `tap <t> fingers <n> [at x y]` puts two to five real
fingers down together under iOS `--touch platform`, level about the node's middle
or `at`, 50 points apart, and lifts them together, as the window's recognizers
read several fingers (four open the developer menu); without the runner, and on
other hosts, it answers unsupported. On the web, Android, Windows and Linux, `tap <t> wheel 0 <dy>
modifiers Control` is a trackpad's pinch, as the platform delivers one.
`tap "id" wheel <dx> <dy>` is the driver's wheel (the agent's `tap <t> wheel
dx dy`) at the node's middle, in points (CSS pixels on the web): a positive `dy`
scrolls on toward the content's end, so its offset grows, and a negative one back
toward its start; a positive `dx` scrolls right. It lands at once, with no
momentum, so a Mac's scroll can be tested where a drag selects text instead.
`tap "root" history <delta>` traverses browser history on the navigation root:
a nonzero 32-bit integer, negative for Back and positive for Forward. It uses
the browser's `history.go`, including entries kept across `reload`; other hosts
report unsupported. Scope these tests with `on web`.
`tap "zone" drop file "a.pdf" text "Mount Fuji" url "https://example.com/"` is
the driver's drop (the agent's `tap <t> drop`) at the node's middle: a drag
from another app carrying the files, each `file` once and its path from the
test file's folder, the plain text and the link, at least one of them
([Pointer](#pointer), `drop`). `text` and `url` come once each; `item
"x-exact/landmark" "7"` is a custom value. On iOS and macOS each is an item of
its own, after the files and the words; on the web the drag is one item whose
custom types the target's first listed one wins, at `index` 0, so each `item`
there needs its own type (LLP 1094.002 D1). `dragenter` brings the same drag over
the node and holds it there until the next drag step; a final `refused`
(after `drop` only) expects the host to refuse the drop, which leaves the
nodes it entered hearing their `dragleave`
([dragging between parts of the app](recipes/drag-between.md)). It runs where
drops do ([the reference's table](reference.md#files-dropped-or-pasted));
custom items run on iOS, macOS and the web.
`tap "id"`, `tap "id" contextmenu`, and `tap "id" dblclick` accept a final
`at <x> <y>`. Offsets are in CSS pixels from the target's
top-left corner. Use Contract numbers, such as `0.05`. A leading minus is
accepted by the parser. For inputs a carrier supports, the agent refuses points
outside the target or covered by another view and reports the reason on the
test step. The compiler refuses `hover` with a point. Positioned double
clicks use the Chromium, macOS or iOS carrier. Linux does not carry double clicks.
`tap "list" into "key"` brings a virtualized
list's row into view by its key, so a row outside the rendered window can be
tapped by its own id on the next step. For a mounted target, `scroll "id"`
brings its middle into view through the enclosing scrollers without pressing it.
A plain `tap "id"` already asks the host to reveal its target before pressing it. `type "id" "text"` sets the field's
value, as Playwright's `fill`; `append` adds the text after the value the tree
shows (a prefilled reply). `type "id" key "Name"` presses the key (on iOS,
ArrowRight or ArrowLeft at an `input type="range"` that shows its `UISlider`
is the slider's accessibility increment or decrement, the call VoiceOver's
swipe makes; its halves are that step's keydown with the move, then its
keyup, and a held key's repeats move it again);
`down` and `up` are the two halves, and `for <ms>` holds it that long on the
virtual clock (`down` or `up` together with `for` is refused). `contract verify`
delivers a key press to a box or text and its ancestors, including the release.
Tab and keys on controls or elements with `press` stop verification at that step
(`semantics/README.md`). `reload` restarts the app on the store it had: the
web page reloads its current URL in the same profile, keeping Back and Forward
entries; each separate test starts with an isolated history. A native app
relaunches on the same scratch store with a fresh navigation stack. On Linux,
Windows, macOS and iOS, a path or app scheme `--url` supplies the launch
location. Without one, the host uses its no-link cold launch location: where the
routes' `launch=` names, else the manifest's `start_url` on Apple (`/` by
default), `/` on Linux and Windows.
An HTTP(S) `--url` selects a development
server and does not override that launch location. A leading `at` changes
only the test's first launch, not the native reload destination. On every
host, state starts over and `performanceNow()` is 0 again, at the date the test
had reached (`epoch` plus its `clock` steps); what the app stored is what it
reads, so persistence is testable.

To test a detail-route launch on Linux, Windows, macOS or iOS, lead the test
with `at "/item/7"` and assert the detail screen before any `reload`. To test
reloading at that URL, run
`bun exact.mjs test linux app.test.contract --url /item/7`
(or use `windows`, `macos` or `ios`). That opens a fresh stack at `/item/7`
on each reload; it does not preserve the stack the test built through navigation.
Android's APK reader opens a path or app scheme `--url` and a leading `at`
path as its launching intent's data, as a link opens the app. `agent android
--headless` runs the Linux host on Android and accepts both.

`close` presses the window's close button as ⌘W or the red button does (the
driver's `close`): its
`beforeunload` handlers hear it, and a window one keeps stays open, so the
test goes on to the app's own "Save changes?" (on the web the browser's "Leave
site?", answered "Stay"). A window that closes, by `close` or by a press the app
answers with `close()`, takes the session with it, and a step after it fails
naming the line. macOS and the web; iOS and Linux close no window and refuse it.
`back` is the platform's Back, as a person takes it, from what is on top: an
open dialog's cancel (a modal `dialog` or `role="alertdialog"` popover: Escape
on the web and macOS, the alert's Cancel on iOS) or, on painted hosts, an open
`popover="auto"` or menu popover dismissed (a `popover="manual"` presented in
the page leaves Back to what lies beneath), else the top sheet dismissed
(a `navigationPresentation="modal"` route: iOS's swipe down), else the pushed
route popped (iOS's Back button, the browser's Back, ⌘[ on macOS, Alt+Left on
Linux). A route goes back as those do: its Back control pressed, else the root's
`navigate` with the location beneath, else the router's own `back`. On Android,
with nothing beneath at the root of another `routes` tab, Back returns to the
first declared tab with its retained stack (through the root's `navigate`, else
`select`). One the app
refuses (a disabled Back control, `closedby="none"`) is a note, and the test
goes on; with nothing to go back from the step fails. It names no target: `tap`
the app's own control to press it.
`type` on a `select` chooses an enabled option by value, else by its one label;
on a date, time or range input it sets the value in HTML's format; on a checkbox
it takes `true` or `false`, on a radio `true`. A target out of view is scrolled into view first.
A plain `tap` the host refuses as covered is scrolled into view again and pressed once more when that
moved it (an Android keyboard leaving between the two gives the navigation bar its room back, which
can park the target under it); one nothing scrolls clear is refused.
On iOS a plain `tap`, and on the Mac any `tap`, on page content outside an open modal dialog (a native sheet or a
painted dialog) is refused: `view <id> is inert under the open modal dialog`. Sent again once the
dialog has closed, the same `tap` runs.
An input step ends with what it settled (an answer given in the input's turn,
and its mutation's `then`; on a native host, not one given while another
answer's storage is in flight, LLP 1097). Use `clock data` to land pending
replies and run their `then` actions at the current virtual time. `clock settle`
can advance virtual time for motion and can reach a task due within 1 ms even
without motion. Use `clock +N` to advance to a timer's due time directly.
`expect text` reads the node's text, else a control's value (a `select`'s chosen
value, not its options), else its descendants' text in order (a button's label),
else a field's value: the text in its editor, which is not its bound `value`
after an edit its `input` action did not assign. A `text` with nothing to draw
reads as `""`. A `text` that has a value and holds runs reads as the host draws
it: the web draws the value and then the runs, and the other hosts draw the
value alone, so write such a line as a `text` with no value whose runs carry
every word.
`expect name "remove" == "Remove item"` compares the whole accessible name
of a node by its `testId`, using the platform's `tree --ax` read. This can
come from `aria-label`, an image's `alt`, or the node's content. A heading
the platform shows as a title is read there. On iOS that is the navigation
bar's title, inline or large, for a route's header or the header of a
`dialog` shown as a sheet. Where UIKit draws that title it says the
heading's words, so an `aria-label` or `aria-labelledby` on the heading does
not name it; where Exact draws it (beside an avatar, say) it is named as the
heading is. A title that presses the `button` around its heading is that
button's element: read it through the button's `testId`. On macOS it is a
sheet's title row, named as the heading is. The step
never passes on an empty name (empty after trimming): a node the host exposes
with no name fails as empty, a node with no joined accessibility element fails
as unavailable, and an empty or blank expectation (`== ""`) is refused when
the test is parsed. A test cannot assert that a node has no name with this
step; `verify` reports an exposed control without one (`unnamed`). The
assertion also fails if the node is unshown, multiple platform elements share
the best join, the name was truncated, or a coverage gap can affect the
selected node (an element that could be the node, or an ancestor or owned
projection that could supply or override its name); gaps elsewhere in the
tree, such as a guest iframe or siblings outside a UIKit modal container
holding the node, do not refuse it. The step uses Chromium on the web, UIKit
on iOS, AppKit on macOS and the Android reader. Headless Linux reports that
its accessibility tree is unavailable. The terminal driver has its own screen
commands.
`expect state name.field` reads a field of a record at any
depth, `name.0` reads a list index (a whole number from 0), and `name.length`
reads a list's item count; a missing field fails
naming the fields there. A leading dot (`expect state.badge == 3`,
`expect state.notifications.0.title == "Ready"`) reads a record of the `state`
reply itself instead of the app's own state, with the same comparisons against a
literal (never `state <path>` on the right); keys that are not identifiers (such
as `failed` entries keyed by call arguments or keys with punctuation or digits
after a hyphen) use bracketed strings (`expect state.failed["fetch(\"a\")"] ==
"offline"`), and reserved words are accepted after `.`. `clock until state.badge == 3
within 100` waits on such a record too (`==` only, against a string, a number,
`true`, `false`, `null` or a list of them). For `expect state`, the expected
value uses the expression grammar's literals:
numbers, including negatives (`== -3`), strings, bools, `none`, `some(literal)`,
lists (`["a", "b"]`, `[[1, -2], []]`), and shapes with literal fields
(`Point(x=1, y=-2)`). Lists and shapes may span lines and keep a trailing comma.
`==` and `!=` compare structurally, without type coercion. Numeric bounds use
`>=` or `<=`; `in` checks membership in space-separated literal alternatives.
Every operator also accepts `state <path>` on the right: `expect state pinned == state locked`,
`expect state offset >= state minimum`, or `expect state mode in state allowedModes`.
Bounds require two numbers; membership requires a list on the right whose element
type matches the left. Incompatible path types fail compilation with both types
named. Both paths read one state reply; a missing path fails even with `!=`, while
a present `none` compares as a value. A mismatch prints both values and, for a state
operand, its path. Computed expressions (`-1 + 2`, `[count]`) are refused.
`expect sent <source>[.<path>] <op> <operand>` reads the last arguments sent to
that mutation source (`state.sent.<source>.last`, a list indexed from `.0`, with
record arguments keyed by field name), and `expect sent <source> times <op>
<operand>` reads how many times it was sent in the current session (`0` before
any send, incremented even when `fail source` fails the call, reset on `reload`).
It takes the same comparisons (`==`, `!=`, `>=`, `<=`, `in`) and literal or
`state <path>` operands as `expect state`. A module send that answers nothing
is called as an action statement (such as `setAppBadge(contents=3)`) or from
data code (such as `@exact/serial`'s `write`) and leaves no `state.sent` entry,
so naming its plan source in `expect sent` fails compilation.
`expect fetch "<prefix>" [method METHOD]` inspects HTTP requests matched by an
`answer fetch` fixture this test declared, naming the fixture's exact prefix and
optional method (naming no declared `answer fetch` fails compilation; `hold fetch`
and `fail fetch` are not recorded yet):
- `expect fetch "<prefix>" [method METHOD] times <op> <uint>` counts validated,
  granted requests that reached the `answer fetch` substitute (`0` when none did).
- `expect fetch "<prefix>" [method METHOD] method <op> "<METHOD>"` compares the
  last matching request's method, uppercased (`==`, `!=`, `in`): with a fixture
  that names no method, it tells a `GET` from a `POST`.
- `expect fetch "<prefix>" [method METHOD] body[.<path>] <op> <json>` reads the
  last matching request's body (up to 64 KiB) as JSON, with `.<path>` selecting
  object fields and zero-based array indexes. At the whole body, a quoted string
  compares the raw UTF-8 text and any other operand the JSON; `in` compares each
  alternative as it would alone. A non-JSON body compared as JSON, a missing
  path, a non-UTF-8 body or a body over 64 KiB fails saying so.
- `expect fetch "<prefix>" [method METHOD] has header "<name>"` and
  `missing header "<name>"` check header presence case-insensitively.
- `expect fetch "<prefix>" [method METHOD] header "<name>" <op> <string>`
  compares a header's value (`==`, `!=`, `in`). Header checks inspect the
  request's own headers (`Request.headers` on the web, `Request::headers` minus
  forbidden transport headers natively), not transport-synthesized cache headers
  (`cache: "no-store"` or forced refresh) or browser wire headers. Credential
  headers (`authorization`, `proxy-authorization`, `cookie`, any case) allow
  presence checks only: value comparisons are refused at compile time, and their
  values are never recorded.

A body is recorded only from what the host holds in memory when the request is
answered; nothing is read or awaited to record one. A string, bytes or
`URLSearchParams` body is recorded on every host, and an `exactBodyFrom` file
body on none. A `Blob`, `File`, `FormData` or `Request` body is recorded
natively, where the runtime has already turned it into bytes, and not on the
web, where a browser reads one only asynchronously: there a `body` step on it
fails with `body could not be read`, naming the kind.

Every form other than `times` reads the last request in issue order (even when
an earlier delayed `after <ms>` reply finishes later or a held request releases
after a newer one) and fails with `no matching request` when none matched (`!=`
does not pass on nothing). The record is development-only, bounded to one count
and the last request per fixture, and cleared on launch and `reload` like
`expect sent`. Requests that no `answer fetch` matched are never recorded.

A request can carry a kept secret or a password in any header or field, so its
contents are compared and never shown. `state.fetches` gives each fixture's
`times`; only the revealed read the test runner compares with, which an attached
session refuses, adds the last request. A failed step names its own path and
comparison and the recorded value's JSON type and size (`got an object with 2
fields`) or count (`times failed == (got 2)`), never a method, header name,
field name or value from the request, nor the expected operand. As after any
failed step, the runner then adds why a resource failed, in the app's own words.
`expect wakelock held` and `expect wakelock released` compare `state.wakelock.held`.
This is the runner's holder record: displayed elements requesting the lock, not
whether the OS or browser granted it. A failure names the holding view ids and
their testIds when present, or says nothing holds it.
`expect sound has "assets/x.wav"`
passes when the runner's record of voices (every host's, under the driver's
clock) holds one of that source matching each clause given: its start (`at`,
runner milliseconds), its `gain`, its end (`ends`), its `playbackRate` and `pan`
(a voice that set neither has 1 and 0), and how it ended (`by
end|group|cut|stop|cancelled`); `missing` is the negation. A dropped call is not
a voice, and a test that asks about a voice the 1,024-voice record no longer
holds fails and says so. MIDI's steps (LLP 1125 §4): `prefer midi.state
granted midi.outputs "OP-XY, IAC" midi.inputs "keys"` sets what a request
finds under the driver (granted unless named) and the ports, by name (a port
named no longer is disconnected); `tap midi "keys" 90 3c 64` is one delivery
from that input now, refused unless the input is connected and a mounted
element hears it or a sequence follows it; `tap midi "keys" clock 125 2000`
sends Timing Clock from that input at that tempo for that long from now, as
an arm does, a delivery every 50 ms with the clock moved to each (a tempo
whose tick is a whole number of milliseconds, such as 125 or 100, keeps
every stamp exact); `expect midi sent "OP-XY" 99 4c 7f at 500` passes when the
runner queued that message for that output and has not taken it back (at
that time, when given), `missing` the negation. Each byte is two hex digits.
`tap "audio" mediasession "seekforward"` calls the
handler the platform would call for that media session action (LLP
1098 D10): `play`, `pause` or one of the
six; its number is a seek's `seekOffset` (absent: the element's own) and
`seekto`'s time (required there). It is never a press, needs no box, and is
refused when the element does not own the session or does not offer the action.
`expect mediasession` reads `state.mediaSession`: `owner` (by testId, or
`none`), `title`, `artist`, `album`, `artwork` (as authored) or `playbackState`
`==` a string, or `has`/`missing` an offered action. The test compiler emits steps as JSON;
the agent driver executes them. Its interactive API (`bun exact.mjs agent --help`) is
larger than this test-file grammar.

## Standard functions and intrinsics

The complete current `stdlib` name inventory is below. `T` and `U` express generic
relationships enforced by the type checker, not user-declarable type parameters.
Signatures are authored forms; localization's internal lowered signature differs.
An app's `fn` of one of these names shadows it in every free call (`indexOf(xs, x)`), as
a JavaScript function declared over a global does: a name the inventory gains later
never breaks an app that declared it first. A method call (`xs.indexOf(x)`, `s.length`)
is always the built-in, so a file that declares a `fn`, shape or action of that name and
also calls it as a method is refused (`syntax-method-shadowed`), since the call would
otherwise reach the app's function, which TypeScript's method never does.

`contract vocab <name>` prints one function's entry from these tables (its rows and
examples) beside the roster's signature, so what a row says here is what `vocab`
says. Every roster function has a row and an example, and each example written
`` `call` is `value` `` holds: a contract test evaluates them. A row written
`x.f(…)` is called on its first argument, as the web's method is
([expressions](#expressions-and-types)); the others are called as functions.

| Call | Result / restriction | Example |
| --- | --- | --- |
| `performanceNow()` | Milliseconds on the runner's clock since this launch of the app (it restarts at 0 on every launch; the driver's clock under the agent, from 0), as the web's `performance.now()`, not `Date.now()`: the date is `time.epochAtZero + performanceNow()`, with `resource time = exactTime() as shape T` declared, and that sum is what anything stored or sent takes ([timer recipe](recipes/timer-that-survives-relaunch.md)). `now()` is refused (`type-now-renamed`, LLP 1109 D1) with both repairs. A read does not schedule a render, and a derive that reads it is not read again as time passes (when it is depends on the host's clock), so a value that follows the clock comes from a timer: keep the time in state that a `task … every` action writes | `performanceNow() - startedAt`, in a timer's action, is the milliseconds since `startedAt` |
| `formatShortcut(chord)` | String in the reader’s keyboard notation, empty during server rendering | `formatShortcut("Mod+Shift+O")` gives ⇧⌘O on a Mac |
| `formatTime(ms, offsetMinutes, "short" or "2-digit" or "iso")` | String; fixed offset east of UTC, in the [format locale](#formatting-by-locale) (`exactTime().utcOffset` is the zone's offset now, answered again when it changes). `"short"` is `Intl.DateTimeFormat`'s `{ timeStyle: "short" }`; `"2-digit"` is `{ hour: "2-digit", minute: "2-digit" }`, each locale's own pattern for it (`01:02 AM` in en-US, `凌晨01:02` in zh-TW); `"iso"` is locale-free 24-hour zero-padded ASCII `HH:MM:SS` (time of day only, `""` for invalid input or an offset outside ±1080 minutes) | `formatTime(1790000000000, 0, "short")` is `"2:13 PM"`; `formatTime(3720000, 0, "2-digit")` is `"01:02 AM"`; `formatTime(1790000000000, 0, "iso")` is `"14:13:20"` |
| `formatDate(msOrDayKey, offsetMinutes, "medium" or "month-year" or "month-day" or "weekday" or "weekday-short" or "weekday-narrow" or "month" or "month-short" or "iso")` | String; format is a literal choice, not an expression containing `or`. `"medium"` is `Intl.DateTimeFormat`'s `{ dateStyle: "medium" }`, `"month-year"` `{ month: "long", year: "numeric" }`, `"month-day"` `{ month: "short", day: "numeric" }` (`Sep 21`, `21. Sept.` in de); five styles print one field alone in the locale's standalone form with no case change (LLP 1054.000.003 D2): `"weekday"` `{ weekday: "long" }` (`Friday`), `"weekday-short"` `{ weekday: "short" }` (`Fri`), `"weekday-narrow"` `{ weekday: "narrow" }` (`F`), `"month"` `{ month: "long" }` (`October`), `"month-short"` `{ month: "short" }` (`Oct`). A number is epoch milliseconds shifted by the offset; `"iso"` is the date at that wall time, `toISOString`'s date part at a whole-minute offset (a fractional offset's sub-millisecond wall time is not clipped again) (LLP 1102 §3.4). A string must be exactly `YYYY-MM-DD` in ASCII digits and a real Gregorian date in years 0001–9999; it keeps its calendar day regardless of the offset. Every style prints `""` for invalid input, years outside 1–9999, or a non-finite offset or one outside ±1080 minutes ([dates recipe](recipes/dates-and-days.md)) | `formatDate("2026-10-16", 0, "medium")` is `"Oct 16, 2026"`; `formatDate("2026-10-16", 0, "weekday-short")` is `"Fri"`; `formatDate("2026-10-16", 0, "month")` is `"October"` (en-US) |
| `formatDay(then, now, offsetMinutes, "day" or "day-time" or "list" or "section")` | String; `then`'s day named from `now`'s, both at the one offset (its calendar days, so a DST change between them is not applied), in the [format locale](#formatting-by-locale) (LLP 1116.020 D8); in en-US: `"day"` is `Today`, `Yesterday`, `Tomorrow`, else `formatDate`'s `"medium"`; `"day-time"` adds ` at ` and `formatTime`'s time (`Today at 4:42 PM`, `Oct 11, 2026 at 4:42 PM`); `"list"` is Mail's and Notes' list label: the time today, `Yesterday`, the weekday two to six days back, else `10/11/26` (a later day too); `"section"` is a chat's day separator (LLP 1168.000 D5): `Today`, `Yesterday`, `Tomorrow`, the weekday two to six days either side, else `Thu, Oct 15`, with the year when it is not `now`'s (`Sun, May 4, 2025`). Pure: `now` is the app's ticked clock ([dates recipe](recipes/dates-and-days.md)); `""` when either instant is outside years 1–9999 | `formatDay(1790000000000, 1790000000000 + 86400000, 0, "day")` is `"Yesterday"` |
| `formatNumber(n, "compact")` | String; admitted deterministic compact format (`1.2K`) | `formatNumber(1249, "compact")` is `"1.2K"` |
| `formatNumber(n, "decimal")`, `formatNumber(n, "decimal", digits)`, `formatNumber(n, "percent")`, `formatNumber(n, "currency", code)` | String; `Intl.NumberFormat`'s deterministic forms in the [format locale](#formatting-by-locale) (LLP 1116 D8), in en-US: `"decimal"` is grouped with at most three fraction digits (`1,234.567`), and with `digits`, a whole number from 0 to 100, exactly that many (`minimumFractionDigits` and `maximumFractionDigits` both `digits`: `formatNumber(1, "decimal", 1)` is `1.0`, `1,0` in de), `"percent"` multiplies by 100 with none (`0.256` is `26%`), `"currency"` takes an ISO 4217 code and prints its symbol and fraction digits (`$1,481.47`, `-$5.00`, `¥1,235`, `CHF 5.00`; the codes are USD, EUR, GBP, JPY, CNY, INR, CAD, AUD, NZD, HKD, SGD, CHF, SEK, NOK, DKK, PLN, MXN, BRL, KRW, ZAR, TWD, ILS, PHP and VND). Each rounds the value's shortest decimal digits half away from zero, as `Intl` does (`1.005` is `$1.01`, where `toFixed` says `1.00`), and signs a negative zero (`-0`). The style is a literal; `code` and `digits` may be computed (`string` with `"currency"`, `number` with `"decimal"`): a literal is checked at compile time, and a computed code outside the 24, a computed count that is not a whole number from 0 to 100 (`-0` is `0`), or a non-finite `n` prints `""` (LLP 1054.000.003 D7/D9). A third argument is refused with `"compact"` and `"percent"` (`type-format-style`) | `formatNumber(1481.47, "currency", "USD")` is `"$1,481.47"` |
| `n.toFixed(digits)` | String; JavaScript's `Number.prototype.toFixed`: the binary value rounded (`(1.005).toFixed(2)` is `"1.00"`), a tie away from zero, `-0.001` at 2 is `"-0.00"`, `1e21` and up as `toString` prints. `digits` is a whole number from 0 to 100, written as a literal or computed (LLP 1102 §3.2, LLP 1054.000.003 D7/D9): a literal is checked at compile time, and a non-finite `n` or a computed count outside whole numbers 0–100 prints `""` (`-0` is `0`) | `(3.14159).toFixed(2)` is `"3.14"` |
| `formatDecimal(units, digits)` | String; an integer count of a smallest unit as a decimal, exactly: `formatDecimal(1234, 2)` is `"12.34"`, `formatDecimal(-5, 2)` is `"-0.05"`, `-0` is `"0.00"`; a count that is not an integer, or not finite, is `""`, so money is a count of cents, or `formatDecimal(round(price * 100), 2)` for a price of at most two decimals under a trillion. `digits` is a whole-number literal 0–20 (LLP 1102 §3.2) | `formatDecimal(1234, 2)` is `"12.34"` |
| `value.length` | Number; list item count or string UTF-16 code-unit count | `[4, 5, 6].length` is `3` |
| `value.isEmpty()` | Boolean; empty string or list | `"".isEmpty()` is `true` |
| `value.toString()` | String; number, boolean, or string conversion | `(42).toString()` is `"42"` |
| `floor(n)` | Number | `floor(2.7)` is `2` |
| `ceil(n)` | Number; `Math.ceil` | `ceil(2.1)` is `3` |
| `round(n)` | Number; JavaScript's `Math.round`: a half rounds up (`round(2.5)` is 3, `round(-2.5)` is -2), not away from zero. Two decimals is `round(v * 100) / 100` | `round(2.5)` is `3` |
| `parseNumber(text)` | `option<number>`; `some` for a decimal numeral in the text, trimmed as `trim` does: an optional sign, digits with an optional fraction or a fraction alone, an optional exponent (`" 12.5 "`, `"-3"`, `".5"`, `"1e3"`), the nearest double as `Number()` reads it; `none` for anything else (`""`, `"12px"`, `"0x1F"`, `"1_000"`, `"Infinity"`), past the largest finite, or a nonzero numeral that rounds to zero (LLP 1102 §3.1) | `parseNumber(" 12.5 ")` is `some(12.5)` |
| `calendarDiff(from, to, "years" or "months")` | `option<number>`; whole years or months from one `YYYY-MM-DD` date to another, counted as an age is: a period completes when `to`'s month and day reach `from`'s (months compare the day), so a Feb 29 start completes a year on Mar 1 of a common year and a Jan 31 start a month on Mar 1, as Temporal's `PlainDate.until` counts with `largestUnit` `"years"` or `"months"`. When `to` is earlier, the count back, negated; `none` when either is not a real date (LLP 1102 §3.4) | `calendarDiff("1990-05-10", "2026-05-09", "years")` is `some(35)` |
| `max(a, b)` | Number | `max(3, 7)` is `7` |
| `min(a, b)` | Number | `min(3, 7)` is `3` |
| `sin(rad)` | Number; `Math.sin`, CSS's `sin()`. The native runners' `libm` gives the same bits on every target; the web's `Math.sin` may differ in the last bits | `sin(0)` is `0` |
| `cos(rad)` | Number; `Math.cos`, CSS's `cos()`, computed as `sin` is (a point on a ring is `cx + r * cos(a)`, `cy + r * sin(a)`) | `cos(0)` is `1` |
| `cbrt(x)` | Number; `Math.cbrt`, computed as `sin` is (`libm` on native targets; the web's `Math.cbrt` may differ in the last bits). Signed zero, negative inputs, infinities and NaN follow ECMA-262 | `cbrt(-8)` is `-2` |
| `atan2(y, x)` | Number; `Math.atan2`, CSS's `atan2()`, computed as `sin` is (radians from the positive x-axis to `(x, y)`, e.g. an OKLCH hue `atan2(b, a)`). Signed zeros on both axes, infinities and NaN follow ECMA-262 | `atan2(0, 1)` is `0` |
| `sqrt(x)` | Number; `Math.sqrt`, CSS's `sqrt()`. Correctly rounded IEEE-754 binary64 square root across all targets; signed zero (`sqrt(-0)` is `-0`), negative inputs (`NaN`), `+Infinity` and NaN follow ECMA-262 | `sqrt(9)` is `3` |
| `exp(x)` | Number; `Math.exp`, CSS's `exp()`, computed as `sin` is (`libm` on native targets; the web's `Math.exp` may differ in the last bits). Signed zero (`exp(±0)` is `1`), infinities, overflow/underflow and NaN follow ECMA-262 | `exp(0)` is `1` |
| `sum(xs)` | Number; a list of numbers added left to right from 0, as `xs.reduce((a, x) => a + x, 0)` (`sum([])` is `0`), a list step an item; `sum(xs.map(x => …))` totals a field | `sum([1, 2, 3])` is `6` |
| `range(n)` | `number[]`; Exact's own, not the web's: the whole numbers from 0 to `n - 1` in order (`range(0)` is `[]`), a list step an item. `n` is a whole number at least 0: another literal is refused, and another computed value traps (`TypeMismatch`), refusing the commit that made it. `range(a, b)` is refused: the numbers from `a` are `range(b).slice(a)`, a window `range(n).slice(a, b)` | `range(4)` is `[0, 1, 2, 3]` |
| `text.includes(substring)` | Boolean, case-sensitive literal substring | `"grocery".includes("roc")` is `true` |
| `xs.includes(item)` | Boolean; `T` a string, number or bool, compared by SameValueZero (`NaN` is found, `-0` is `0`) | `["a", "b"].includes("b")` is `true` |
| `text.startsWith(prefix)` | Boolean, case-sensitive | `"/settings".startsWith("/")` is `true` |
| `text.endsWith(suffix)` | Boolean, case-sensitive | `"photo.png".endsWith(".png")` is `true` |
| `text.trim()` | String, JavaScript whitespace/line-terminator trimming | `"  milk ".trim()` is `"milk"` |
| `text.slice(start, end?)` | String; JavaScript's `slice` over UTF-16 code units: fractions truncate, NaN is 0, a negative index counts from the end, an omitted `end` is the end; a cut surrogate half is U+FFFD | `"Tuesday".slice(0, 3)` is `"Tue"` |
| `xs.slice(start, end?)` | `T[]`; the items, the indices clamped as text's are | `[1, 2, 3, 4].slice(1)` is `[2, 3, 4]` |
| `xs.concat(T[])` | `T[]`; both lists' items in order (`[...xs, x]` is `xs.concat([x])`) | `[1, 2].concat([3])` is `[1, 2, 3]` |
| `xs.flat()` | `T[]`; a list of lists' items in order, one level, as the web's `flat()`. It takes no depth (`flat(2)` is refused): two levels are `xs.flat().flat()`, and the web's `flatMap` is `xs.map(x => …).flat()` when the callback returns a list (`xs.map(x => …)` when it returns one value) | `[[1], [2, 3]].flat()` is `[1, 2, 3]` |
| `text.indexOf(substring)` | Number; the first match's position in UTF-16 code units, `-1` for none, `0` for `""` | `"a,b".indexOf(",")` is `1` |
| `xs.indexOf(item)` | Number; `T` a string, number or bool, compared by `===` (`NaN` is never found, `-0` is `0`); `-1` for none | `["a", "b"].indexOf("c")` is `-1` |
| `text.split(separator)` | `string[]`; the pieces between the separator's matches, left to right; `""` splits into UTF-16 code units (a cut surrogate half is U+FFFD), and `"".split("")` is `[]` | `"a,b,c".split(",")` is `["a", "b", "c"]` |
| `text.replaceAll(find, with)` | String; every match of the string `find`, left to right; `$$`, `$&`, `` $` ``, `$'` in `with` (`$1` is literal); an empty `find` inserts at every code-unit boundary; no regular expressions | `"a-b-c".replaceAll("-", " ")` is `"a b c"` |
| `text.toLowerCase()` | String; Unicode's default lowercase, final sigma kept, no locale (the web core links the case tables by use) | `"Milk".toLowerCase()` is `"milk"` |
| `text.toUpperCase()` | String; Unicode's default uppercase through the same tables, its full mappings included (`"ß"` is `"SS"`), no locale. Text on screen is uppercased by `text-transform="uppercase"`, which each platform applies as it draws; `toUpperCase` is for a string handed elsewhere: a native view's argument, `share`, a value stored or sent | `"Straße".toUpperCase()` is `"STRASSE"` |
| `foldAccents(text)` | String; Exact's own accent fold for matching, with no locale and no case change: Unicode canonical decomposition (NFD) with every nonspacing mark (`General_Category` `Mn`) removed, Hangul syllables (`U+AC00`–`U+D7A3`) left as written. Letters with no canonical decomposition (`ß`, `ø`, `ł`, `æ`, `ı`) and compatibility forms (`ﬁ`) stay; every nonspacing mark goes, Arabic and Hebrew points and nonspacing Thai and Devanagari vowel signs too. A key to match on, not text to show: `names.filter(n => foldAccents(n.toLowerCase()).includes(foldAccents(query.toLowerCase())))`. Native runners fold with pinned Unicode data and the JS target with the engine's, which differ only for a code point one does not know yet. A wasm artifact does not link it yet and refuses the plan at boot (`fold_accents`) | `foldAccents("CALÉ".toLowerCase())` is `"cale"` |
| `first(T[])` | `option<T>` | `first([4, 5])` is `some(4)` |
| `xs.at(index)` | `option<T>`; truncates index toward zero, negative from end | `[4, 5, 6].at(-1)` is `some(6)` |
| `xs.map(callback)` | `U[]`; callback returns one value | `[1, 2].map(x => x * 10)` is `[10, 20]` |
| `xs.filter(callback)` | `T[]`; callback returns boolean | `[1, 2, 3].filter(x => x > 1)` is `[2, 3]` |
| `xs.join(separator)` | String; `xs` a list of strings, numbers or bools, each printed | `["a", "b"].join(", ")` is `"a, b"` |
| `sortBy(xs, x => key)`, `sortBy(xs, x => key, "desc")` | `T[]`; the items in a stable order of one key, a number or a string, computed once an item (the callback is `map`'s, item and index). Numbers ascend by `<` with `NaN` counted as `0` (so `NaN`, `-0` and `0` tie); strings by UTF-16 code units as `<` compares them, no locale. `"desc"` (a literal, as is `"asc"`, the default) reverses the order of the keys, not of ties: equal keys keep their input order in both directions, so a second key is an earlier sort (`sortBy(sortBy(xs, x => x.created), x => x.bpm)` is by bpm, ties oldest first). Exact's own function, not TypeScript's `toSorted`, whose comparator is refused; a locale's collation, a stored order and rows the view has not loaded are the data module's (LLP 1116.016 §5) | `sortBy([3, 1, 2], x => x)` is `[1, 2, 3]` |
| `encodeURIComponent(text)` | String | `encodeURIComponent("a b&c")` is `"a%20b%26c"` |
| `escapeHtml(text)` | String; `&`, `<`, `>`, `"` and `'` as `&amp;`, `&lt;`, `&gt;`, `&quot;` and `&#39;`, the way data enters a drag's `html=` in text and attributes | `escapeHtml("Fuji & <Rainier>")` is `"Fuji &amp; &lt;Rainier&gt;"` |
| `cssValue(text)` | String; only ASCII letters and digits, spaces, `# . , % - / ( )` and characters from U+00A0 up kept, the way data enters a `style` declaration's value in a drag's `html=` | `cssValue("red; display: none")` is `"red display none"` |
| `encodeRouteSegment(text)` | String; routing's checked segment encoding | `encodeRouteSegment("a b")` is `"a%20b"` |
| `open(router, location)` | Router | `top(open(nav, "/item/7")).name` is `"item"` |
| `push(router, location)` | Router; same top URL does not add a visit | `depth(push(nav, "/item/7"))` is `2` |
| `replace(router, location)` | Router; the top visit takes the location and keeps its id. One at another path is a new page, whose scrollers start over (at `scrollTop=`, else at their start) | `top(replace(push(nav, "/item/7"), "/item/8")).url` is `"/item/8"` |
| `back(router)` | Router | `depth(back(push(nav, "/item/7")))` is `1` |
| `select(router, tabName)` | Router | `nav = select(nav, "search")`, in an action, shows the `search` tab |
| `go(router, location)` | Router; on native hosts, the top, a pop to it on the selected stack, another tab whose top it is, or else a push onto the selected stack, whatever tab declares its route (into the route's declared tab: `open`). On the web, in answer to a Back or Forward traversal, `go` returns to the history entry's visit (selecting another tab or remounting dropped visits for a paired entry, or matching by location otherwise); outside a traversal, `go` omits the selected-stack pop — keeping the same-location no-entry rule (an explicit fragment can still reveal its target), the same-visit fragment update, and selecting another tab's top, and pushing a fresh visit and history entry otherwise (including for an earlier visit beneath on the selected stack) | `top(go(nav, "/item/7")).name` is `"item"` |
| `stack(router)` | `Entry[]` | `stack(push(nav, "/item/7")).length` is `2` |
| `top(router)` | `Entry` | `top(nav).name` is `"home"` |
| `depth(router)` | Number | `depth(nav)` is `1` |
| `params(router, parameterName)` | `string[]`: that parameter's non-empty values over the selected stack, bottom first, duplicates kept (one entry's own value is `entry.params.<name>`, `""` where its route does not bind it; the name must be a parameter of some route) | `params(push(nav, "/item/7"), "id")` is `["7"]` |
| `searchParam(entry, name)` | String | `searchParam(top(push(nav, "/item/7?tab=notes")), "tab")` is `"notes"` |
| `fragment(entry)` | String: what the entry's location had after `#`, fragment-encoded as the browser's `hash` is, `""` when none. It is no part of the screen: `/item/7#moves` is the visit to `/item/7`, and a `push`, `replace` or `go` that changes only the fragment changes it on that visit. Written as `path("item", id) + "#moves"`, or `href="#moves"` on a `link` to the screen shown. Once the route's content has arrived, each host scrolls to the element with that `id` in the entry's route, as a browser scrolls to a fragment (`top`, or no such element: the route's top) (LLP 1153 D5); on the web, a page with no navigation root is the route of the visit on top. A visit given another path with none, a page swapped in by `replace`, starts each of its scrollers over instead: at its `scrollTop=`, at the end of a list with `scroll-start="end"`, else at its start; `scroll-restoration="manual"` keeps one where it was (D5.1) | `fragment(top(push(nav, "/item/7#moves")))` is `"moves"` |
| `sharedFiles(entry, name)` | `SharedFiles`: `{files: Picked[], dropped, pending}`, the files a received share carried, by the token in the entry's `name` parameter; `pending` counts those still being copied, and a token the host did not set this launch answers no files (LLP 1133.024 D3; [`share_target`](reference.md#shares-from-other-apps-share_target)) | `sharedFiles(top(nav), "files").files.length` is the count of shared files that have landed |
| `shareId(entry)` | String: the canonical lowercase UUID of the live acknowledged inbox share bound to `entry`'s `_exact_share` launch token once attachments have landed (`pending == 0`), or `""` otherwise (while copying, under `"delivered"`, on forged or restored entries, on the web, or after `acknowledgeShare(id)`) (LLP 1133.024 D3; [`share_target`](reference.md#shares-from-other-apps-share_target)) | `shareId(top(nav))` passed to a save mutation so data code calls `acknowledgeShare(id)` |
| `t("key", name=value, …)` | Localized string; validates tables/placeholders | `t("greeting", name=user.name)` is the `greeting` string of the app's locale with `{name}` filled |
| `frame(id)` | `Geometry`, actions only; last layout where the viewer sees it, as `getBoundingClientRect`: in the viewport, every scroll offset and transform applied | `frame("card").height`, in an action, is the card's height as drawn |
| `scrollMetrics(id)` | `option<ScrollMetrics>`, actions only. Reports `scrollLeft`, `scrollTop`, `scrollWidth`, `scrollHeight`, `clientWidth` and `clientHeight` in CSS pixels, as `scroll=` does. On the web (JS and wasm), painted hosts (Linux, Windows, Android) and Apple hosts (macOS, iOS, tvOS), mounted, visible scrollports answer even when their content fits. These include `scroll`, `scroll document=true`, `list`, boxes with `overflow` set to `auto`, `scroll` or `hidden`, textareas, Markdown editors and single-line text inputs, plus scrolling listbox `select` controls on the web. Virtualized lists report their measured and estimated extent without mounting more rows. On painted hosts, that extent includes overflow from authored transforms on mounted row content. Reorder previews leave the range unchanged. With a display attached on painted hosts, the acknowledged picture determines which boxes have a scrollport and supplies its dimensions and scroll range. A `resize=` action reads the layout that triggered it. Missing, hidden or leaving elements and boxes without a scrollport answer `none`, as do platform-hosted single-line text inputs on Apple, Android and Windows RichEdit. The terminal always answers `none`. | In an action, compare `scrollHeight` with `clientHeight` to detect vertical overflow before the first scroll. |
| `rangeFrame(id, start, end)` | `Geometry`, actions only; a textarea's or plain text `input`'s (`text`, `search`, `email`, `url`, `tel`) UTF-16 range as `Range.getBoundingClientRect()` (on a `text` with `atoms`, the union of the atom pills the range meets, [inline atoms](#inline-atoms-atom-atoms-atomfaces-atompress)): collapsed, the caret's rectangle; unavailable past the text, while composing, for non-plain-text inputs, or when the host cannot supply a verified rectangle ([decorations](#plain-textarea-decorations), LLP 1114.007) | `rangeFrame("composer", caret, caret)`, in an action, is where a mention popover goes |
| `measure("id")` | `Geometry`, actions only; literal id, the border box as if `height` were `auto`, other styles kept (padding, border, `min-height`, `max-height`, insets): 0 for a bare box whose children are all absolutely positioned (a navigation root); motion in flight counts at its end (a `height` transition's end value, a layout transition's laid-out box); `unavailable` before the first layout, for an id no element has, for a box with no single size (an inline run, `display: none`) and, on the web, under a `keyframes` animation of a font axis in or above it; `frame` is the laid-out box | `measure("note").height`, in an action, is the note's natural height |
| `elementFromPoint(x, y)` | `option<string>`, actions only; the `id` of the front-most of `frame`'s boxes at the viewport point, or of its nearest ancestor with one (DOM's `elementFromPoint(x, y)?.closest("[id]")?.id`): a box reaches as far as its `-exact-hit-slop`, ancestors' overflow clips apply, `pointer-events: none` and hidden boxes are passed over. The front modal's host-reported backdrop also hits where it accepts input, beneath later top-layer content | `elementFromPoint(x, y)`, in a pointer action, is `some("card-3")` over that card |
| `elementsFromPoint(x, y)` | `string[]`, actions only; own ids of every hit box, including hit ancestors, front to back; id-less boxes skipped, with `elementFromPoint`'s clips, transforms and skips. The front modal's host-reported backdrop includes its own id once where it accepts input, beneath later top-layer content | `elementsFromPoint(e.clientX, e.clientY)` sees through an Inspect overlay |
| `querySelectorAll(selector)` | `string[]`, actions only; only `[data-word~="value"]` for a declared `data-*` word; own ids of mounted, displayed, non-inert matches in tree order, excluding covered routes and unselected tabs; any other dynamic selector gives `[]` | `querySelectorAll("[data-paint~=\"accent\"]")` lists the accent nodes |

On Apple, Android, Linux and Windows, `frame` of an inline `text` run returns
the viewport-space union of its line fragments, using the run's own font ascent
and descent and excluding collapsible spaces at a soft wrap. Preserved spaces
and tabs remain in the rectangle, including at a soft wrap. A painted empty
run (`text ""`) has a zero-width rectangle at its insertion point with its font's
height, grown by authored padding and borders. Scrolling moves this rectangle;
clipping does not trim it. Android, Linux and Windows keep each run's line
rectangles in the paragraph's border box from the accepted picture and map each
through the paragraph's own `frame` mapping before bounding: a run reads
committed rows as its paragraph does (a transform in flight at its end value,
press feedback not at all, a 3D transform by its 2D parts), answers
`unavailable` when its paragraph does or before the paragraph is drawn, and
sets `provisional` when the paragraph's layout changed before the next picture
arrives. These readers give a cross-run ligature's advance to its first
character's run; later runs have zero-width rectangles at its end, as in
Chrome. Android and Windows share the Linux presenter; runtime verification was
on Linux. The terminal has no inline-run reader.

For `elementsFromPoint`, an id-less hit outside a named ancestor's own box
includes that ancestor once before lower layers. This keeps its first entry
equal to `elementFromPoint`'s nearest-id answer; LLP 1001 §1 declares the
rare difference from Chrome's raw filtered list.
An id-less hit inside that box is skipped even when it covers a named sibling.
Both point reads skip covered navigation routes, inert subtrees, and closed dialogs or popovers. Open painted top-layer content uses its presented frame and escapes clips on its authored ancestors. A macOS alert projected as an `NSAlert` sheet or an iOS UIKit confirmation has no authored hit boxes.
The front modal's host-reported backdrop names its dialog or presented route
where it accepts input, below any later popover. Its hit region is independent
of the content's clip and pointer events. Native sheet chrome outside authored
content is not part of the backdrop; neither read exposes the page or a lower modal.
For `querySelectorAll`, a closed popover or dialog is hidden by its presenter;
an open one is included when it matches. A wide split list is included only
where the host presents it (on the web); native hosts hide the unselected route.

The router functions (`open` through `shareId`) and `encodeRouteSegment`
exist only in an app with a `routes` declaration.

`<`, `<=`, `>` and `>=` take two numbers or two strings. Two strings compare as
JavaScript's do, by UTF-16 code units in order with a proper prefix first, no
locale (`"09:30" < "10:00"`, `"Z" < "a"`). `slice` and `replaceAll` work on code
units as JavaScript does and make the whole result well formed once: a lone
surrogate half is U+FFFD, since the native runners hold Unicode scalar values.
A result past the runner's string bound (64 MiB of UTF-8) traps on every
executor. `padStart` is not in Contract;
the refusals say what to write instead. Neither `indexOf` nor `split` takes
the web's second argument (a start position, a limit), and `split` takes no
regular expression.

`concat`, `split`, `sum`, `range`, `flat`, and `slice`, `includes` and `indexOf` over a list, take
list steps on the evaluation's budget as `map` and `join` do (LLP 1090): one
for each item `concat`, `slice`, `split`, `range` or `flat` makes (and `flat` one for each list it reads), taken before the list is
built, one for each item `sum` adds, and one for each item `includes` or
`indexOf` scans up to its match. A
list they build is bounded as any built value is. `sortBy` takes one step an
item, as its key is computed, and none for its comparisons: a stable merge sort
makes at most n·⌈log₂ n⌉ of them, which is the cost the budget does not count.
So 5,000 rows filtered and then sorted take 10,000 of the 65,536 steps, and
the sort of 30,000 is about 450,000 comparisons on every evaluation that reads
it, which a `derive` makes once per change of what it reads.

Compiler intrinsics and special forms additionally include:

| Form | Meaning | Example |
| --- | --- | --- |
| `pending(resourceOrMutation)` | Boolean; request is in flight | `pending(saved)` is `true` from `send saved = …` until its reply |
| `current(resource)` | Boolean; it shows an answer to its current call arguments: not its placeholder, not an answer kept from other call arguments or across idleness (`when`). A refresh of the same arguments, or a changed `with` value, leaves it true (LLP 1161.001) | `if not current(detail)` shows "loading" for a newly selected item, and not after a refresh |
| `failed(resourceOrMutation)` | Boolean; current resource request failed without an answer | `failed(weather)` is `true` once the weather request fails |
| `failure(resourceOrMutation)` | `option<Failure>`: `none` until the current request fails without an answer, then `some({ code, message, reason })` (LLP 1109 D3); `code` is the nonempty source `reason` when supplied, otherwise the infrastructure vocabulary below, the same on every host; `message` is what the agent's `state.failed` shows, and says more and differs by host; `reason` is the source error’s string `reason` (such as an `OAuthError` code like `signed_out` or a Snapback refusal’s code like `SLOT_FULL`), else `""`, on every host | `match failure(weather)` with `case some(f)` reads `f.code`, `"offline"` with no connection |
| `path("route", args…)` | Checked encoded route location | `path("item", "7")` is `"/item/7"` |
| `empty(field=value, …)` | Resource placeholder's zero record with overrides | `resource days = loadDays() as shape Days else empty()` shows `Days`' zero until the answer |
| `some(expr)` | Construct an option | `some(3)` is an `option<number>` holding 3 |
| `DeclaredShape(field=value, …)` | Construct a record | `Day(key="mon", ml=0)` is a `Day` |
| `DeclaredShape(base, field=value, …)` | Copy a record | `Day(d, ml=d.ml + 250)` is `d` with `ml` changed |

`failure(x).code` preserves a domain refusal code (`SLOT_FULL`, `E_RULE`, `E_OFFLINE`)
when the source throws an error carrying that string as `reason`. Otherwise it uses
one of six infrastructure words, by what reached the runner
(`runner/src/failure.rs`):

| Code | When |
| --- | --- |
| `offline` | A request the source made reached no server (no connection, DNS, TLS, a reset, the driver's `fail fetch`) and the source let the rejection through |
| `timeout` | A request's deadline (`exactTimeout`) passed, let through |
| `refused` | The host refused a request outside the app's grants or limits (admission, or a response over its size limit), let through |
| `shape` | The answer is outside the resource's declared shape |
| `storage` | A storage call failed (a coded storage refusal: `denied`, `full`, `EBUSY`, a filesystem error, storage unavailable here), let through |
| `error` | Anything else: the source's own error (a TypeScript `throw` or rejection, a Rust source's `Err`), an aborted request, a host that cannot make it, a module over its time budget |

"Let through" means the TypeScript module rethrew the `fetch` or storage
rejection or did not catch it; an error the module makes of its own without a
nonempty `reason` is `error`. An HTTP error status is an answer, never a
failure: a module that throws on a 500 without a nonempty `reason` fails with
`error` (`@exact/oauth`'s `provider.json()` throws `OAuthError` with
`reason: "server"` and exposes `server`). A Rust source's own error is `error` on
every host. A request the caller aborted is `error`. A response over its size
limit (`exactIndependentHttp.maxResponseBytes`, else the host's 64 MiB; a
stream's event or message over its ceiling) is `refused` on every host: the
server answered, and the host will not take more than the app said it would;
asking again gets the same answer, which `offline` would not imply. A
new code is a breaking change; branch with a default case.

`failure(x).reason` retains the domain string as well. A module turn that
fails its resource or mutation by exceeding the time budget has code `error`
and reason `overrun`. Other failures without a reason carry the empty string.
For a mutation, failure belongs to its latest send: a new send, a successful answer,
or an explicit assignment clears it. A `parallel` mutation's belongs to its latest
send to conclude: a send's failure shows unless a later send has already answered
or failed, and an earlier send's success, which does not land in the slot then,
leaves a later send's failure standing. A failed request retains its previous value,
does not retry, and does not run `then`. When a Rust mutation source returns
`BadArguments` or `Unavailable`, the sending action commits and
`failure(receipt)` reports `error` with the source's message. An unknown
source or a call that fails the declared argument checks still refuses the action.

A resource whose source answers outside its declared shape reports `shape`
and keeps the previous value or its `else` placeholder. A resource with
neither refuses the commit because it has no value to display.

Finite string parameters are written `enum<"draft", "published">`. Members must be
quoted, distinct strings, with at least one member. A literal call argument must be a
member. A dynamic argument must have a compatible declared enum type. A list call
that keeps its list's items (`concat`, `slice`, `filter`, `sortBy`, `flat`, `first`,
`at`) is checked by those items, so `ks.concat(["a"])` is a `Kind[]` when `"a"` is a
member of `Kind`. In `==` and `!=`, a string literal compared with an enum must be a
member, in either operand order. This includes literals inside `some(…)` and list literals when comparing
options and lists. The same rule applies to item comparisons in a list’s `includes` and
`indexOf`. A dynamic string can be compared with any enum. Shapes may use enums
too. A source answer outside the declared vocabulary fails its shape check.
Generated TypeScript uses the corresponding string literal union. An enum's placeholder
is its first member. Enums use ordinary string values at the data seam.

A top-level `enum Name` declares a named enum: an indented block of one quoted
string member per line, at least one, each distinct. `use Name from "./file.contract"`
imports it the same way as a shape. A named enum is interchangeable with an inline
`enum<…>` of the same members and with string literals. `contract types` exports it as
`export type Name = "a" | "b";`. `contract rust` emits a `pub enum Name` with a
variant for each member (the first is the `Default`), `as_str`, `Display`,
`FromStr` and conversions to and from a value. An inline `enum<…>` stays a
`String` there. Two members that become one Rust variant name are refused,
naming both.

`Router`, `Tab`, `Entry`, `Params` and `SharedFiles` are introduced by routes. The
compiler also declares `Geometry` (geometry reads), `Failure` (`failure(x)`'s
`{ code: string, message: string, reason: string }`), `MarkdownSelection` (the `select`
payload), `Picked` (a file input's `change` payload, and each file in `DragEvent.files` and `ClipboardEvent.files`: from a drop or a paste, `path` is a `doc:` handle and the media fields `width`, `height` and `duration` are `none`) and others, such as `Selection`
and `MouseEvent`. None of these is constructible, and an app's `shape` cannot take the
name of one: a name of routes is refused in an app that declares `routes`
(`type-shape-reserved`), and each other name in every app (`type-duplicate-shape`).
The actual sources are [`format.json`](../plan/tables/format.json),
[`runner/src/stdlib.rs`](../runner/src/stdlib.rs), and the compiler's type/lowering
modules. A function available in JavaScript, CSS, Swift, or a data module does
not automatically become a Contract function.

### Formatting by locale

`formatTime`, `formatDate`, `formatDay` and `formatNumber` format in the locale of the
strings table the app shows (`exactTime().resolvedLocale`, so `setLocale` moves them
too), as `Intl` (ICU 78.1, CLDR 48) formats that locale (LLP 1054.000.003 D6): with a
`de` table, `26.09.2026`, `September 2026`, `13:02`, `1.234,5`, `26 %`, `1.234,50 €`,
`1,2 Mio.` and `Heute, 13:02`. An app with no tables, or with only `en` and `en-US`
tables, prints the en-US forms above. The compiler bakes each table's data into the
plan; a host carries none.

- **A table's tag chooses CLDR's locale**, the longest prefix CLDR lists (`de-AT-x`,
  then `de-AT`); a tag CLDR lists no prefix of formats as `en`. A region is a table's:
  `en-GB` prints `26 Sep 2026` and `13:02`, `de-CH` `1'234.5`. An app that wants a
  region's formats ships that region's table, which may be `{}` (it reads the base).
- **The viewer's 12- or 24-hour choice applies**: `exactTime().formatLocale`'s
  `-u-hc-h12` or `-u-hc-h23`, which Apple's hosts tell when the person set one. A
  table whose own name forces a cycle (`en-u-hc-h23`) keeps it over the viewer's. A
  table named with a Unicode extension (`de-u-ca-gregory`) formats as its language
  and region (`de`); of the extension's keys only `hc` changes a format. The viewer's region does not otherwise change a format.
- **Digits are the locale's own** (`ar-EG` and `fa` print their digits, `ar` Latin
  ones), as `Intl` and Apple choose them. **Money and percentages keep their own
  symbols and grouping**, which CLDR sets apart from a number's (`de-AT` groups a
  number with a no-break space but money with a period: `€ 1.234,50` beside
  `1 234,5`). **Dates are Gregorian** in every locale
  (`Intl`'s `-u-ca-gregory`): `th`, `fa` and `ar-SA` print Gregorian years where
  their platforms default to another calendar.
- **`formatDay`'s words** are CLDR's relative day names with a capital first letter
  (`Heute`, `Gestern`, `Morgen`), in the date's place in the medium date and short
  time (`Heute, 13:02`; en-US `Today at 1:02 PM`). A `"section"` label begins with a
  capital as a line does, the locale's first letter upper-cased (`Mercredi`,
  `Jeu. 15 oct.`, `Dim. 4 mai 2025`); its dates are CLDR's `MMMEd` and `yMMMEd`.
- **`"iso"`** is `YYYY-MM-DD` in every locale.

## Built-in tags

The compiler's built-in tag vocabulary is grouped here by use. It is not an
HTML parser: arbitrary HTML names outside this table are not implicitly accepted.
Several tags share a kernel node type with different fixed properties.
`radiogroup`, `tablist` and `menu` have group keys; other composite widget roles
warn with `lower-role-keys` unless they handle keys, another element names their
literal `id` with `aria-controls`, or a toolbar has `toolbarPlacement`.

| Family | Names |
| --- | --- |
| Boxes / layout | `view`, `box`, `row`, `column`, `scroll`, `list` |
| Structure | `main`, `header`, `nav`, `section`, `footer`, `article`, `aside`, `dialog`, `hr` |
| Tables / description lists | `table`, `caption`, `thead`, `tbody`, `tfoot`, `tr`, `th`, `td`; `dl`, `dt`, `dd` |
| Text and controls | `text`, `h1`–`h6`, `time`, `button`, `link`, `input`, `textarea`, `select`, `option`, `progress` |
| Media / metadata | `image`, `video`, `audio`, `iframe`, `canvas`, `head` |
| SVG scene | `svg`, `g`, `path`, `polyline`, `polygon`, `circle`, `ellipse`, `line`, `rect` |
| SVG definitions | `defs`, `symbol`, `use`, `clipPath`, `marker`, `mask`, `pattern` |
| SVG color / text / embedding | `linearGradient`, `radialGradient`, `stop`, `tspan`, `foreignObject` |
| SVG filters | `filter`, `feBlend`, `feColorMatrix`, `feComponentTransfer`, `feComposite`, `feConvolveMatrix`, `feDiffuseLighting`, `feDisplacementMap`, `feDropShadow`, `feFlood`, `feFuncR`, `feFuncG`, `feFuncB`, `feFuncA`, `feGaussianBlur`, `feMerge`, `feMergeNode`, `feMorphology`, `feOffset`, `feSpecularLighting`, `feTile`, `feTurbulence`, `feDistantLight`, `fePointLight`, `feSpotLight` |

`h1` to `h6` are `text role="heading" aria-level=1` to `6` (LLP 1116.017 D1). `text` inside SVG has SVG semantics. A hyphenated tag names a native module: the
bake checks it against `app.json`'s `modules` list or a dependency's `exact.json`
`views` (`bake-unknown-module`). An app module's unknown attributes, and an SVG
element's own props, pass to the module as one object. A package view accepts only
its declared props and events beyond standard box attributes and common module
events; an undeclared attribute is `lower-native-attr`.
A literal `role` must name a concrete ARIA role, or it is refused.

| ARIA attribute | Value | Meaning |
| --- | --- | --- |
| `aria-actions` | Space-separated element ids | Offers each target's press under its accessible name. A literal reference must name another element with a literal id in the expanded view and a press handler or link destination. Computed references resolve against mounted elements. |
| `aria-selected`, `aria-expanded`, `aria-disabled`, `aria-busy`, `aria-hidden`, `aria-modal`, `aria-required`, `aria-atomic`, `aria-multiselectable`, `aria-readonly` | `bool` or `option<bool>` | Boolean ARIA state. `none` omits or clears the attribute on every host; `some(b)` writes `b`. `aria-multiselectable` requires a literal `role` of `listbox`, `tree`, `grid`, `treegrid` or `tablist`. `aria-readonly` requires `select`, `th`, or a literal `role` of `checkbox`, `columnheader`, `combobox`, `grid`, `gridcell`, `listbox`, `radiogroup`, `rowheader`, `searchbox`, `slider`, `spinbutton`, `switch`, `textbox` or `treegrid` (`input` and `textarea` take HTML's `readonly`). |
| `aria-checked`, `aria-pressed`, `aria-invalid`, `aria-haspopup`, `aria-current` | ARIA word, `bool`, or `option<bool>` | Word-valued ARIA state that also accepts a bool. `none` omits or clears the attribute on every host; `some(b)` writes `"true"` or `"false"`. `aria-checked` takes `"true"`, `"false"` or `"mixed"`, refusing literal `"mixed"` on `radio`, `menuitemradio` and `switch`. |
| `aria-roledescription` | Non-empty `string` | Custom spoken role name on an element with a literal concrete `role` (other than `none`, `presentation` or `generic`) or an implicit HTML-AAM role (`section` needs an accessible name; decorative `image` with `alt=""` has no role). Empty or whitespace-only computed values omit or clear the attribute. |
| `aria-posinset` | Whole number `1..=2147483647` | One-based position of an item in a hand-windowed set. A computed value outside the range is unset and journaled. |
| `aria-setsize` | Whole number `0..=2147483647`, or `-1` (size unknown) | Total count of items in a hand-windowed set (WAI-ARIA 1.2). A computed value outside the range is unset and journaled. |
| `aria-rowcount` | Whole number `0..=2147483647` | Rows in the whole of a table that mounts a window of them. `-1`, ARIA's unknown count, is refused. A computed value outside the range is unset and journaled. |
| `aria-rowindex` | Whole number `1..=2147483647` | One-based place of a row in the whole table. A computed value outside the range is unset and journaled. |

The four are honoured on the web; on Linux, Windows and Android, authored `aria-posinset` and `aria-setsize` win over mounted set positions and counts (AppKit and UIKit expose no public counterpart on macOS, iOS and tvOS), and on all six graphical native hosts authored `aria-rowcount` on a real `table` and `aria-rowindex` on a real `tr` win over mounted table counts and indices (propagating to the row's cells and logical row lookup). Terminal, watchOS and snapshot builds refuse all four by name; a box-built grid (`role="table"`, `role="grid"`, `role="treegrid"` or `role="row"` on a non-`table`/`tr`) stays web only and is refused by name on every native build and at native boot. `aria-posinset` and `aria-setsize` go on an element whose role takes them: a literal `role` of `article`, `comment`, `listitem`, `menuitem`, `menuitemcheckbox`, `menuitemradio`, `option`, `radio`, `row`, `tab` or `treeitem`; an `li`, `article`, `option`, `tr` or `input type="radio"` that writes none; or a `button` without an `href` that writes none inside a literal `role="menu"`, which the web makes a `menuitem`. A `link` in a menu, or an item a `portal` moves into or out of one, writes `role="menuitem"` itself: whether the web makes it an item depends on its URL or its place at run time. A `role` or `type` a component is given counts as the literal it is given, and a constant template as its text. They are refused where a `list virtualized=true` numbers a row itself: on each row's root, whichever component writes it, and on the element the root's `swipeContent` may name when the list's role numbers that element's role and not every role the root's `role` may give (a `listbox` its `option`s, a `feed` its `article`s; a `list` numbers the row itself). The list reads the role written on the element, a radio `input`'s, an `article`'s, or a menu's plain button's `menuitem`, so a `tr`, `li` or `option` that writes no role is never the one it numbers. That element is one written in the row, a nested list's fixed content included, even one with a `portal` (the web may not make the move, and the JS target makes it only after the list has numbered its rows), or one a `portal` may show there, through boxes that can receive it and can all exist beside it and each other (none in another arm of an `if` or `match` from another); an `id` whose branches or template text before or after its values rule out the name is not it. A list whose `role` is computed is read as each literal its arms give, or as any role when an arm is computed. An independent set inside a row keeps its own, as does a `for` in the list's fixed content. `aria-rowcount` goes on a `table` or a literal `role` of `table`, `grid` or `treegrid`, and `aria-rowindex` on a `tr` or a literal `role="row"`. On a grid built from boxes they stay web only, since a native host presents only a real `table` as a table.

A known attribute binds to the module's box, and the box takes only layout,
box and paint rows, handlers, `testId`, `id`, `class`, `data-*`, `role`, ARIA,
`disabled` and `inert`; any other known name (`color`, `value`, `command`, `href`)
is `lower-native-attr` (LLP 1024 D1, LLP 1088 D7.2). A package cannot declare a
view prop whose name writes a layout row (`width`, `padding`, `flex`): the bake
refuses the declaration with `bake-view-prop-layout`, naming the package, view
and prop. Other declared props go to the view when written on the tag, even
under a known name (`exact-camera`'s `object-fit`). A class's rows style only
the box: `object-fit` in a class never configures the camera's viewfinder;
write it on `exact-camera` for that. A renamed spelling (`fontSize`) is refused
whatever is declared. A capitalized name is a component use, not a
built-in tag. Platform support can further restrict an admitted tag, notably
native `foreignObject`.

On an `iframe`, `zoom` multiplies the frame's own lengths and the guest's page zoom.
A frame sized by its container keeps that size. On macOS, `zoom` can change where text
wraps. `scale` preserves the guest's layout and can soften text when enlarged.
On Android a person's touch reaches the frame. A drag scrolls the frame's page when,
as the drag starts, that page can scroll the way the finger goes, and keeps to it until
the drag ends; otherwise it scrolls the page around the frame.

`contract vocab` lists every tag and attribute the compiler admits, including
`h1`–`h6` and the compile-time attributes `class`, `part` and `-exact-row-look`,
with each style row's codec, values and default, the renamed spellings and the
contextual restrictions: `cargo run -q -p contract -- vocab padding` for one
name, no name for the card (what an app writes, at most 12 KB), `--all` for everything,
`--json` for the same entries as JSON. From an app made by
`exact new`, run `bun exact.mjs contract vocab`.
`padding`, `margin`, `inset`, `border-width`, `border-style` and `border-color` take
CSS's one to four values (`padding="12px 40px"`: top and bottom 12, sides 40), and
`border-radius` its one to four corners (`border-radius="18px 18px 0 0"`: top-left,
top-right, bottom-right, bottom-left; no `/` elliptical radii), as a literal or a
literal arm; `gap` takes its row and column gaps, and `overflow` and
`overscroll-behavior` their x and y values, the same way (`gap="8px 16px"`,
`overflow="hidden auto"`). A template is split the same way at its own text's white space,
each interpolation part of one value that also holds text, outside parentheses
(`` border-radius=`${r}px ${r}px 0 0` ``: the top corners `r`). Another list (`` `${a} ${b}` ``,
a concatenation, a `fn` or a `derive` that returns one) is refused
(`lower-css-shorthand`): write the longhands, each of which may be computed. A computed
single value (`padding=pad`) is every side's.
`padding-inline-start`, `padding-inline-end`, `margin-inline-start`, `margin-inline-end`,
`inset-inline-start` and `inset-inline-end` are CSS's logical inline sides (LLP 1001 §1),
and `padding-inline`, `margin-inline` and `inset-inline` take one or two of them, start
then end. The start is the left under the node's own `direction: ltr` and the right under
`rtl`, so one row reads right in both directions:

```text
row direction=(arabic ? "rtl" : "ltr") gap=12 padding-inline="16 8"
  image icon width=24 height=24
  text title flex-grow=1
```

Left to right the row pads 16 at the left and 8 at the right, its icon first; right to
left, 16 at the right, where its icon now is. On one node a pair's left and right are
written either physically or logically: beside a logical side, `padding`, `margin` and
`inset` stand only where they give left and right one value, as one, two or three values do
(`padding=4 padding-inline-start=12`, `inset=0 inset-inline-start=12`), and a physical
side (`padding-left` beside `padding-inline-end`, `left` beside `inset-inline-end`) is
refused (`lower-logical-sides`) across the node, its classes, a class choice's arms and
`@media` rows; write `padding-inline-start` for `padding-left` or `inset-inline-start` for
`left`. Where two declarations write one side the later wins, as in CSS. Beside a logical
side the later may not be `none`: CSS then gives the side the earlier value, which a plan
cannot. `padding=8 padding-inline-start=(on ? 16 : none)` is refused; write `(on ? 16 : 8)`.
A logical side is refused where a text its value spells, in any arm, interpolation or `+`
part, reads an edge's inset (`env(safe-area-inset-left)`, `var(--exact-keyboard-inset-bottom)`):
write it on that edge. A string computed at run time is placed as CSS places it. The block
forms (`padding-block`, `margin-block`, `inset-block`) are not admitted: write
`padding-top` and `padding-bottom`, `margin-top` and `margin-bottom`, or `top` and `bottom`.
An empty or whitespace-only string explicitly clears a style row: it keeps the
author's declaration without an own value (inherited on inherited rows, otherwise
initial). For example, `background-color=dot` with `dot` `""` overrides class and
platform fills with a transparent background. An absent optional value (`none`)
removes the binding's declaration and exposes those lower-priority values.
`border-style` and each `border-<side>-style` accept `none`, `hidden`, `solid`,
`inset`, `dotted` and `dashed`. The two patterned styles keep their authored
border widths in layout. AppKit, UIKit and Linux paint their dots and dashes;
`column-rule-style` still accepts only `none`, `hidden` and `solid` on native hosts.
CSS hyphens are part of the authored name. `testId` and admitted host-specific
props retain their declared spelling.
`text-wrap-style="balance"` and its `text-wrap="balance"` shorthand are
inherited; `auto` restores ordinary greedy wrapping. `pretty` and `stable` are refused with the supported values, `auto | balance`. Every host balances the
lines before a paragraph's first forced break, up to six, where Chrome
breaks them (LLP 1001 §6).
`-webkit-font-smoothing` takes `auto` or `antialiased` and is inherited; `none`
and `subpixel-antialiased` are refused. It changes how glyphs paint, never how
text measures (LLP 1019 D12).

`-exact-hairline` is a length every length row takes but a font's size and line
height (LLP 1115.000 D10.3): one
device pixel, 1 px over the display's scale, which each host tells the kernel as
it tells it the root font size (UIKit's `displayScale`, AppKit's
`backingScaleFactor`, the browser's `devicePixelRatio`, the pixels a point a
Linux, Android or Windows shell draws at; 1 where a host says none). It is a
third of a point on a phone and half on a Retina Mac, in layout and in paint,
and follows a window to another display. Write it where a separator's
thickness was `0.5`, which is one device pixel only at 2x: `border-width`, the
`border` shorthand (`border-bottom="-exact-hairline solid -exact-separator"`), a
`height`, a `gap`; literal or bound. `hr` is that line: one solid top edge a
hairline thick in the separator role, as wide as what holds it (a flex column
included), with no margin of its own. Its `color`, `border-*` and `margin` are
yours to write.

`-exact-accessory-checkmark-width` and `-exact-accessory-checkmark-height` are
length ramps (LLP 1137): UIKit's list-cell
checkmark at the root font size, growing with the text size as a text style
does (19 × 17.33 at the default size, 48 × 43.33 at the largest). They are
taken where `-exact-hairline` is; a grouped list's checkmark in a row of your
own already has them on iOS. `-exact-accessibility-stack-gap` is 8 through the
largest standard size and wider than any line at the accessibility sizes: as
the `column-gap` of a row that wraps, it stacks the row's items there, as
UIKit's cells do (a grouped row's title and value already take it on iOS).

`-exact-row-look="platform"` on an element says its box's look (its
`background`, `border`, `padding` and `box-shadow` rows) is its own where it stands
alone and the platform's row where it is a grouped list's row (LLP
1139): there those rows are dropped
and the list draws the row, as Exact Content's `AnswerTile` is a tile in a quiz and a
list's cell in a poll. Elsewhere it does nothing. A grouped row's edge or background
image its author wrote otherwise stays the author's on every host, iOS's carried row
included.

An `image` takes no `loading` attribute: Exact decides when its picture is fetched
(LLP 1048.007 D5). It takes HTML's `decoding` attribute: `"async"` (the default),
`"sync"`, or `"auto"` (LLP 1145 D6). On the web a lone image loads with the page, and
the page's first one is preloaded at high priority. An image a `for` repeats is written
`loading="lazy"` unless it sets `decoding="sync"`, the first screen's rows included: the
browser fetches lazy rows at the page's first layout, not while it parses the document,
and the rest as they come near. Web targets pass the authored `decoding` word (defaulting
to `"async"`) and set both `decoding` and `loading` before `src`. Native hosts decode
displayed pictures as they arrive, whatever the word: a frame shows the pixels already
decoded for it, and a picture still decoding shows in a later frame (LLP 1145 D6). On
iOS and tvOS, and in a Mac view an embedder places in a window, a session's first frame
waits at most 100 ms for decodes already running for pictures inside the window (not an
SVG's), so a picture nearly ready shows with the first screen (LLP 1011 §4).

A `button` is the platform's own control by default (LLP
1104 D1). Your bare box
(`appearance="none"`, or a button given a background, border, radius or rich
children) lays out as Chrome's `<button>` does with Exact's reset (LLP
1001 §1): a block that shrinks to fit, whose
content is centred in its height (safely: content taller than the button
starts at the top) and whose text is `text-align: center`. `align-items`,
`justify-content` and `gap` do nothing on it, as on any block. Write
`display="flex"` (a row, CSS's default) or `display="grid"` to lay its
children out yourself; Chrome does not centre a flex or grid button's content.
Write `text-align="start"` for a row- or card-like button whose text reads
from the left. Declared: it is block-level, not `inline-block`, so buttons in
a block parent stack (put them in a `row` to set them side by side).

A link (`link href`, a text run's `href`, a Markdown link) to a path in the
app (`/note/3`, one of its declared routes) navigates in it, through the
navigation root's `navigate`, on every host; a path that names no route (a
file beside a document) is the browser's, or natively the app's document to
open. When a `link` or inline text run has both `href` and `press`, a plain
tap or `Enter` runs `press` and does not follow `href`, on every host;
`href` still supplies the URL for modified or non-primary clicks, `target`,
`download`, context menus, drags, and accessibility. An `href` that turns
out empty supplies no destination, link colour, implicit link role or pointer
and follows nothing, on every host, so a
component may write `href=r.href` on every run and leave plain prose's empty.
A relative path (`note/3`) starts at the app's mount on the web. Natively,
write it from `/`. On the web, `#help` keeps the page's path and query,
including an empty `?`. `?tab=b` keeps the path and replaces the query. When
the router handles a plain click, these references use the visit shown by the
app. A link to an absolute URL (`https://…`, `//…`) leaves the app: natively
it opens in the system browser (Linux's headless, DRM and VNC hosts have
none and log it), and on the web in a new
browsing context (`target="_blank" rel="external noopener"`), so the app is
still there when the reader comes back. A `rel` you write keeps its tokens; the
host adds `noopener` (and `external` for an absolute URL's default target) only
when they are missing, in any letter case (`rel="noreferrer"` gives
`noreferrer external noopener`). On the web, `target="_self"` keeps
such a link in the page (it replaces the app). `mailto:` and `tel:` links go
to their handlers everywhere.

A link to one of the app's paths goes where its `target` says, as HTML's does
(LLP 1030.004). Empty, `_self`, `_parent` and `_top`, in any case, navigate in
place; `_blank` opens a new window at the path each press; any other name opens
the window of that name there, or brings it forward, navigated to the path when
it shows another. A literal name that starts with `_` and is no keyword, or is
`window-<n>` (the agent's label for a window with no name), is refused
(`lower-attr-value`); a bound one that starts with `_` acts as `_blank`. On the
web these are the browser's windows and tabs. On the Mac each window is a
session of its own, rooted at its path (that screen alone, no sidebar or other
tab beneath it), and the windows share the app's store; the window named
`settings` is Settings…, which a `Meta+,` link opens without a `target`. The
other native hosts have one window and navigate in place. `exactPage().name`
says which window a page runs in ([a second window](recipes/second-window.md),
[a Settings window](recipes/settings-window.md)).

An unset `appearance` is `auto`: the platform's button, unless a background,
border, radius, rich children or a row the native control cannot carry makes it
your bare box. `appearance="auto"` written out asks for the platform's button and
refuses what it cannot carry; `appearance="none"` asks for your box. The literal
switch is resolved after class merging.
Native face content, styles, transitions/keyframes, and enclosing contexts have
an explicit allowlist in [`controls.rs`](../contract/lower/src/controls.rs).
`-exact-control-size` (`mini`, `small`, `medium`, `large`) is admitted on
native `button`, native `select`, native single-line `input` (directly and in
LLP 1139 `control` parts alongside `accent-color`; macOS `NSControl.controlSize`,
iOS/tvOS `UIButton.Configuration.buttonSize` on `select` with `UITextField` kept
at Dynamic Type `.body` as a declared stand-in, scaled typography and metrics on
the web and painted hosts; refused on `input type="file"` by Apple hosts, on
`input type="color"` by native hosts, and on terminal and watchOS targets), and
segmented controls (`role="tablist"` or `role="radiogroup"`), refusing `textarea`
and `appearance="none"` controls.
`buttonStyle` is a styleable host-policy prop whose complete vocabulary is the
schema's `buttonStyles` table. Unsaid, a button is the platform's default: plain
tinted text on iOS, a push button on macOS, bordered on the web and on the hosts
that paint their own (`contract vocab button`). This adds no tag or new
expression grammar. Platform looks and stand-ins are documented in
LLP 1069.011.

### Plain textarea decorations

`decorations` colours ranges of a plain `textarea`'s text that the app computes, as a
Bluesky composer colours @mentions, links and #tags: CSS's Custom Highlight API
(LLP 1114.007). Each range names a
`decoration` declaration, the app's `::highlight(name)` rule. The value stays a plain
string, and a decoration paints only: the field measures, wraps, edits and undoes exactly
as it does without one, so a declaration takes only what `::highlight()` admits, `color`,
`background-color`, `text-decoration` (`text-decoration-line`, `text-decoration-style`,
`text-decoration-color`, `text-decoration-thickness`) and `text-shadow`; any other
property is a compile error. Declarations are scoped and imported like styles.
On Linux and Windows, a decoration's Forma colour follows the textarea's app mode.

```text
decoration mention color="light-dark(#1083fe, #208bfe)"
component Composer
  state draft = "hello @alice"
  derive marks = TextDecorations(value=draft, spans=[TextDecorationSpan(name="mention", start=6, end=12)])
  action edit(value: string)
    draft = value
  view
    textarea id="composer" value=draft decorations=marks input=edit
```

`TextDecorations(value, spans)` names the text its spans were computed for, so an equal
span list for new text (`@alice` replaced by `@carol`) is still a new record. Spans are
UTF-16 offsets, clamped to `value`; where two overlap the later paints over the earlier.
Until the app's record for the field's current text arrives, as a person types, the host
paints the last record's spans moved across the edit as a DOM `Range` is (provisional).
On the web and Apple, decoration updates wait until composition ends. The web paints with
`createValueRange()` and `CSS.highlights` and leaves the `<textarea>` in place; a browser
without `createValueRange` paints nothing. macOS, iOS and tvOS paint TextKit 2 rendering
attributes; Linux and Windows paint colour runs with unchanged advances; Android and the
terminal paint nothing yet. The web and the Linux/Windows painter draw `text-shadow`.
Decoration shadows remain unavailable on Apple: macOS 27.0.1 and scene-backed iOS 27.0
draw `.shadow` in text storage but not as a TextKit 2 rendering attribute. Decorations
leave text storage, layout and undo untouched.
`input` and `textarea markup="markdown"` refuse `decorations`.

The agent's `tree` keeps the authored `decorations` record. `state.decorations` on the
web, Apple, Linux and Windows reports each field's `id` and `applied` snapshot: `source`,
`recordValue`, `provisional` and the resolved `spans` with declared styles. During
composition the web and Apple keep the last snapshot; Linux and Windows resolve the
current record against the composing text on the next paint. The web also reports
`painted`: false when the browser cannot paint OpaqueRange highlights, even though the
snapshot is resolved.

An action may call `rangeFrame(id, start, end)` for the `Geometry` of a UTF-16 range in a
`textarea` (plain or `markup="markdown"`, source offsets) or a single-line plain text
`input` (`type` absent, `text`, `search`, `email`, `url` or `tel`), as DOM's
`Range.getBoundingClientRect()` gives it: a collapsed range is the caret's rectangle where
the caret is painted (width 0, the height of the text there: its font's content area, as
Chrome measures it; on a textarea, an empty line's caret on that line and an empty field's
at its start), a wider one the union of its lines' text boxes (a line break's empty box
counted only when every box is empty), in viewport coordinates and not trimmed by scrolling
or the field's clip. Offsets are truncated toward zero; a non-finite or negative offset, a
start past the end, an end past the text, a missing or hidden field, composition, masked or
non-plain-text inputs (`password`, `number`, `date`, `color`, `checkbox`, `radio`, `range`,
`file`), and a host without a verified reader (the terminal; Windows RichEdit-hosted
single-line fields; a browser without `createValueRange` for a plain textarea) give
`unavailable`. On the web, a plain text `input` answers from the browser's own value range
or `caretPositionFromPoint` caret rectangle when it passes geometry checks, and
`unavailable` otherwise (including empty inputs, scrolled-out or occluded offsets without
`createValueRange`, and Safari/WebKit, which supplies no caret rectangle for text controls).
Apple hosts read `UITextField` and `NSTextField` (active field editor when focused, Core
Text layout when unfocused); Android reads its hosted `EditText` snapshot (cross-checked
against the live `Layout` caret, unavailable under non-translation transforms); Linux and
non-hosted Windows read the field as last painted through its paint transform (a field under
a perspective is `unavailable`). On a textarea, the web measures an empty line's and an
empty field's caret from a copy of the field's text laid out in its box, as Chrome's
`createValueRange` answers those at the text before the line and at the viewport's origin.
`rangeFrame` reads the layout last drawn, so a `setRangeText` earlier in the same action is
not yet measured.

### Markdown: `markup`, `format`, `select`

`markup="markdown"` on a `text` or a `textarea` styles the node's own string as
Markdown (LLP 1045); `none` is the
default. It is not CSS: CSS has nothing for this. The value stays the Markdown
source, so storage, search and export are the string.

The web build prepares literal reader strings and text available from initial
data answers. Prepared pieces keep their source identity; new or changed content
loads the Markdown parser on demand, as do inline-atom bindings. Fonts and line
wrapping follow the reader's platform and viewport at runtime. Preparing readers
makes no network requests.

- `text note.body markup="markdown"` is the reader: headings, lists, quotes,
  code and links painted as one node, on every host. Its dialect (LLP 1045 D2)
  has no setext headings, indented code, reference links or HTML, and a list
  item holds one paragraph and its nested lists: an indented code block is
  drawn as a paragraph, and an item's second paragraph at the left margin.
  A list marker takes 1 to 4 columns of spaces or tabs after it (tab stops every
  4 columns), and a task's box may be followed by a tab. A quoted link or image
  title may hold parentheses. A bare URL inside a link's label is not linked on
  its own: the label opens the link's destination. A blank line between two
  items, with CRLF line ends or white space on it, keeps the list's gaps.
- `textarea id="editor" value=draft input=edit markup="markdown"` is the editor:
  on the web, Markdown shown as it reads, with the syntax hidden away from the
  caret; on macOS and iOS, the platform's text view keeping each link's
  `](destination)` out of layout always and hiding the syntax the shared styler
  marks hidden outside the blocks the selection touches (touched blocks show
  their marks dimmed; an unfocused field shows none; fence lines, bullets,
  dividers and ordered numbers stay as source, and no quote bar is drawn).
  Every host shows the syntax of a link whose `](…)` holds a line or paragraph
  break (LF, CR, U+2028 or U+2029, as a title can): hidden, the break would
  draw an empty line. On macOS and iOS each task
  item's `- [ ] ` or `- [x] ` prefix is a checkbox, wherever the caret is: a
  click or tap toggles it as `toggleTask` does (one undo step), reports an
  `input`, and leaves focus and the selection where they were. A disabled,
  inert or read-only editor refuses the toggle. Linux, Windows and
  Android edit the source as plain text. `setSelectionRange` selects source
  offsets. `format` and `setRangeText` report a refusal in the app log. Without `markup` the same source is a plain textarea: the
  source mode.
- A thematic break (`---`) is drawn in the colour of the text around it,
  dimmed, so that it reads on a dark ground as on a light one: on the web a
  line across the field, as dim as the syntax shown at the caret; on macOS
  and iOS its `---`, wherever the caret is, at the opacity of the platform's
  secondary label colour (`secondaryLabelColor`, `UIColor.secondaryLabel`).

`format(id, command)` and `format(id, command, argument)` edit the editor whose
`id` is given, at its selection, as one undo step reported through its `input`
as typing is. The commands are `bold`, `italic`, `code`, `strike`, `link` (the
argument is the URL), `heading` (`"1"` to `"6"`), `bullet`, `ordered`, `task`,
`toggleTask`, `quote`, `codeblock`, `footnote`, `figure` (the argument is the
media `src`), `indent`, `outdent` and `newline`; another name, or a missing
argument, changes nothing. `retainFocus=true` keeps a pointer press on the
element or any descendant under it from moving focus (inputs, textareas and
selects inside still take focus when clicked), so putting `retainFocus=true` on
a toolbar container covers every button in it without repeating the attribute.
On macOS and iOS a click or tap on a button already leaves focus where it was;
on the web and painted hosts (Linux, Windows, Android) clicking a button without
`retainFocus=true` focuses it. On iOS a press on a row of a grouped list ends the
editing and hides the keyboard unless the row or an ancestor writes
`retainFocus=true`.

The editor's `select` hands its action a `MarkdownSelection` when the selection
or the source changes: `formats`, space-separated (the inline command names,
`heading1` to `heading6`, `bullet`, `ordered`, `task`, `quote`, `codeblock`);
`mixed`, true when the selection spans different formats or links; `link`, the
common link target or `""`; `unavailable`, the commands that cannot apply
there, space-separated (most of them, inside a code block); and `atom`, the
selected atom's source when the selection is exactly one [atom](#inline-atoms-atom-atoms-atomfaces-atompress),
else `""`. It carries no offsets. A toolbar reads one format as `` ` ${s.formats} `.includes(" bold ") ``;
[Markdown Stress](../apps/markdown-stress/app.contract) is a whole toolbar and
link sheet.

The editor's `input`, `selectionchange` and `beforeinput` are a text field's
([form controls](#form-controls-radio-inputevent-setselectionrange)): their
`InputEvent` carries the source and its selection, in UTF-16 offsets into the
source, with the edit's `inputType`, `data` and `isComposing`. `beforeinput`
comes before the editor's own handling: a Return it cancels continues no list.
`setSelectionRange` and `setRangeText` take the same source offsets on the web,
macOS and iOS; each `setRangeText` is one undo step, as a `format` is, and
both are refused while an input method composes. On the web, where hidden
syntax is not drawn, a caret put inside it is drawn at its visible edge and
reads back there (LLP 1045 D6).

`paragraphDirs` gives the editor's lines their base direction: one word per
source line, HTML's `dir` (`ltr`, `rtl` or `auto`), the first word the first
line's. A line feed ends a line, so a Markdown paragraph broken over three
source lines takes three words. A line past the last word takes the last, so
`dirs = "ltr rtl"` draws the first line left to right and every line after it
right to left. An editor where Arabic or Hebrew sits beside English binds the
words to what it derives from its value (one per `value.split("\n")`), by
whatever rule the app keeps, and so sends the next ones with each change. A
literal says one word, which every line takes: it never changes, so the
compiler refuses a list written there (`lower-paragraph-dirs-literal`). Until
the app's next words, each word stays with its line through edits, undo and
redo give back the words of the lines they restore, and a line an edit adds
takes the word above it. A line without a word takes the field's `direction`;
`auto` is the line's first strong letter outside its syntax and atoms. The
web, macOS and iOS draw it, a right-to-left line's list marker and quote on
its right (the web's quote bar; on Apple the quote's indent, with its `>`
dimmed while the selection touches it and hidden otherwise); Linux, Windows
and Android, which show the source, ignore it
(LLP 1045 D11).

### Inline atoms: `atom`, `atoms`, `atomFaces`, `atompress`

An atom is a span of source text that the editor and the reader show as
one pill: a label that is not its source, an optional icon, a tooltip
(LLP 1045.000). A caret cannot stand
inside it, a selection takes it whole, Backspace at its end (Delete at its start)
removes its whole source as one undo step, ⌥⌫ takes it with the spaces before
the caret, and a press selects it and, unless declared `role="none"`, is the node's `atompress`. The value
stays the source; copy takes the source, ⌘⇧C the labels.

```text
atom citation link="cite:"
atom file link="relative"
atom mention prefix="@"
atom skill prefix="$" background-color="light-dark(#efe7ff, #2c2340)"

component Composer
  state draft = ""
  derive faces = [AtomFace(source="@src/main.rs", label="main.rs", icon="assets/file.svg", title="src/main.rs", color="", backgroundColor="light-dark(#e3f0ff, #1d3045)", direction="", ariaLabel="")]
  action pressed(e: AtomEvent)
    open = e.source
  view
    textarea value=draft input=edit markup="markdown" atoms="citation file mention skill" atomFaces=faces atompress=pressed
    text draft markup="markdown" atoms="citation" atompress=pressed
```

- `atom <name>` takes one form: `link="scheme:"`, any `[text](dest)` or
  `![text](dest)` whose destination has that scheme (compared without case);
  `link="relative"`, such a link whose destination has no scheme, between white
  space; or `prefix="@"`, one of the characters at the start of a word, then a
  bare run or a `"…"` string, followed by white space. A relative link and a
  prefix token are atoms only when a face names their source; a scheme link
  always is. It may take `role="link"` or `role="none"` (`button` by default). An
  atom declared `role="none"` is a token that only shows: it is read once as part
  of the field's or text's value, is not announced as a button, is no stop of its
  own for a screen reader, and raises no `atompress` (in the editor a press still
  selects it). It also takes its style,
  CSS's rows on its line or in an indented block under it: `color`,
  `background-color`, `border-color`, `border-radius` (one length in px),
  `outline` (a width, `solid` and a colour, or `none`), `outline-offset` (px,
  negative inside the pill) and `text-decoration-line` (`underline`, the
  label's), each also in a `:hover` block (the pointer over the pill) and a
  `:checked` block (the selection exactly the atom, as a press leaves it); and
  on its own, `padding-inline` (px or em, both sides), `-exact-icon-size` (px or
  em, the icon's side; unsaid, the cap height), `gap` (px or em, between the icon
  and the label; unsaid, a quarter em) and `border` (`1px solid <colour>`, or
  `border-width` with `border-style="solid"`). The icon is centred on half the cap
  height above the baseline. Unsaid, each is the
  platform's token's. A pill keeps its line's height: its border's top and
  bottom are drawn inside it, and a ring takes no room (on Apple one that would
  reach past the pill is cut at its edge). Anything else is `lower-atom-style`.
  It is scoped and imported as `style` is.

  ```text
  atom mention prefix="@" padding-inline="0" border-radius="4px"
    :hover
      text-decoration-line="underline"
    :checked
      outline="2px solid light-dark(#2563eb, #60a5fa)"
      outline-offset="-2px"
      border-radius="6px"
  ```
- `atoms="a b"` on a `text` or `textarea` lists the kinds it recognizes
  (`lower-atom-field`, `lower-atom-unknown`). Two kinds with one scheme,
  a shared prefix character, or both relative are refused
  (`lower-atom-duplicate`). On the web and Apple hosts (macOS, iOS, tvOS),
  omit `markup="markdown"` or write `markup="none"` for a plain field with
  pills. The declared forms still
  match, including bracketed links with a declared scheme or relative kind.
  All other text is literal, so `*word*` keeps its asterisks, `# heading`
  stays text, and Return inserts only a newline. A plain textarea with atoms
  counts UTF-16 source units for `maxlength` and sends `change` with the source
  and selection when an edit commits on blur. Its `select` takes
  `MarkdownSelection`, whose `atom` is the source of the selected pill and
  whose `unavailable` lists all format commands. Selection offsets in a
  plain reader count the pill's source in UTF-16 units. A plain textarea
  takes either `atoms` or `decorations`. watchOS, Linux, Windows, Android,
  and the terminal host require `markup="markdown"` with `atoms`.
- `atomFaces` takes `AtomFace(source, label, icon, title, color,
  backgroundColor, direction, ariaLabel)` records, keyed by an atom's whole source: equal
  source is one atom, and new text is a new key. An empty label is a link's text
  or a token without its prefix and quotes; the icon is an image source, drawn
  in its own colours (an asset, an `app:/` file, a `data:` or http(s) URL; of
  the symbols, Apple draws `symbol:sf/<name>` in the pill's ink and the web
  none). `color` and `backgroundColor`
  paint that atom over its kind's `color` and `background-color`, or are empty
  for the kind's. Each is a colour as a bound `color` takes one: `light-dark()`,
  a theme entry's name, a role, a `-exact-platform-color()` only as one of the
  app's literals, or a colour in a wide space (`color(display-p3 …)`), which
  every host with pills draws in that space. A colour in a standard space the
  platforms ship (`color(--dci-p3 …)`) is drawn by Apple and refused on the web,
  and one in a profile the app declares with `color-profile` is refused on every
  host. One that names a token follows `setMode`, a pin and a token's new value;
  when that value is no colour, faces the token painted stay as they were, where
  a themed row would be unset, and the journal says so. A role's web form
  (`var(--exact-separator, …)`) is that role, whatever its fallback holds but an
  unadmitted `-exact-platform-color()`. Any other value that holds
  `currentcolor`, `inherit` or another cascade keyword, or a substitution
  function (`var()`, `env()`, `attr()`, `if()`, `inherit()`), is no colour on
  every host. So is a colour the kernel does not read, on the native hosts and
  the web's wasm target, and one the build's colour map or the browser refuses,
  on the JS target. A colour that is none leaves the kind's paint, and the
  journal says so. A pill lays out its icon and then its label in its line's
  direction, so in a right-to-left line its icon is on the right; `direction`
  (`ltr`, `rtl`) pins its own, and empty follows the line. Assistive
  technology reads the label as the pill's name and `title` as its description;
  a nonempty `ariaLabel` is the name instead, as `aria-label` names a node, so
  a pill can say more than it draws (`ariaLabel="Image attachment, a.png, 2 MB"`
  over a label of `"a.png 40%"`).
- `atompress` hands its action an optional `AtomEvent`: `kind`, `source`,
  `href` (a link's destination as written), `start`, `end` (UTF-16) and the
  modifiers. It never navigates. In the reader an interactive atom (`button` or
  `link`) is a tab stop that Return or Space presses (a link atom, Return only);
  a `role="none"` atom is not focusable and raises no `atompress`. In the editor
  none is a tab stop.
  `rangeFrame` over its range is its pill, in the editor and the reader alike,
  where a popover anchors; elsewhere in a reader's text it is unavailable, as
  it is in a macOS paragraph that lays out off the main thread (LLP 1072): 64
  KB of text, or 16 KB in 256 runs or more, a Markdown text being one run per
  piece.

With Markdown, the web, macOS and iOS draw atoms in the editor and the reader (on Apple the
reader's pill draws icons, but no border, ring or `:hover` paint, and UIKit's smart
delete takes one of the two spaces an atom's deletion leaves). In the editor,
VoiceOver on macOS and iOS reads an atom's accessible name in place and its
role from its element after the field. The next-item command reaches each
atom in source order (LLP 1045.000 §10 Q10). Linux, Windows and Android show
the source in the editor and the link text in the reader, with no `atompress`. The driver's
`state atoms` lists each one: its node, kind, source, range, label and frame from the node's top
left, where `tap <node> at <x> <y>` presses it.

### Keep-awake: `wakelock`

`wakelock` on any element takes `"screen"` or `"none"` (the default), literal
or bound (LLP 1125
D11). While an element that is mounted and displayed (no ancestor
`display: none`, under no unselected tab and no screen a stack keeps under
its top; the one a sheet covers is shown) says `"screen"`, the display does
not dim or lock for idleness. Any other literal word is refused (`lower-attr-value`, naming the
two); a computed one is journaled and holds nothing. `keepScreenOn`,
`idleTimerDisabled` and `keepAwake` are refused with this name. The agent
reads `state.wakelock` (`{held, by}`); [the reference](reference.md#keep-the-screen-awake)
has each host's lock.

### Orientation lock: `orientationlock`

`orientationlock` on any element takes a Screen Orientation API lock type
(`"portrait"`, `"landscape"`, `"portrait-primary"`, `"portrait-secondary"`,
`"landscape-primary"`, `"landscape-secondary"`, `"natural"`, `"any"`),
`"current"` or `"none"` (the default), literal or bound
(LLP 1133.029). It holds while the element
is displayed, by `wakelock`'s rule, and outside every `dialog` and popover.
Any other literal is refused (`lower-attr-value`, naming the words); a
computed one is journaled and holds nothing. The bake refuses a lock inside
a `dialog` or popover (`orientationlock-in-top-layer`) and a literal type
that shares no orientation with the manifest's `orientation`
(`orientationlock-outside-manifest`). `screenOrientation`, `lockOrientation`,
`orientation`, `requestedOrientation` and `supportedInterfaceOrientations` are
refused with this name. The agent reads `state.orientationlock`;
[the reference](reference.md#lock-the-screen-orientation) has the rules
and each host's lock.

## Events

An event binding is an action reference or partially applied action. Captured
arguments precede the event payload. The table names every handler `contract vocab` lists.
Numeric multi-argument payload ordering should be copied from the feature's
working fixture, not inferred from JavaScript's Event interface.

These events bubble, as in the DOM: `key` and `keyup` from the focus,
`focusin` and `focusout` from the element gaining or losing focus,
`pointerdown`, `pointerup` and `pointercancel` from the node pressed, and `wheel` from the node
under the pointer, each to every ancestor that declares it, innermost first
(`keycapture` goes outermost first). An action that calls `stopPropagation()`
ends Exact's dispatch to the remaining handlers of that event. On the web, it
does not call DOM's
[`Event.stopPropagation()`](https://dom.spec.whatwg.org/#dom-event-stoppropagation):
the browser goes on delivering the DOM event, so the host's own document and
window listeners (such as Enter's `submit`, keyboard navigation in groups and
menus, and a sheet's Escape) and any other DOM listeners still hear it. The
stop is that event's alone. A
stopped `pointerdown` still sends its `pointerup` to every node it passed, and
the pointer's moves stay with the node that holds them. The event's default
action still happens: only `preventDefault()` stops a key's typing, a
wheel's scroll, a press's focus move or a `contextmenu`'s system menu,
and a stopped `pointerdown` or `pointerup` leaves the click's `press` alone.
A `pointerdown` action that
calls `preventDefault()` keeps the focus where it is, places no caret and
starts no selection, as Chrome's does, by mouse and by touch; the `press`
still fires, and an action's own `focus()` still moves the focus. (On iOS a
field that already has the focus still places its caret where the touch
lifts; LLP 1005 §3.) A formatting toolbar keeps its editor focused so:

```text
action keep(e: PointerEvent)
  preventDefault()
button pointerdown=keep press=bold …
```

`press` is DOM's `click` stopped at its handler: a press goes to the nearest
node from the one pressed up that takes a press (a `press` handler or a
link), and to no node above it. Content in an open popover or a modal
`dialog` presses the popover's or dialog's authored ancestors, as a click
bubbles out of the top layer, never a node only under it: a modal dialog's
ancestors take that press though the dialog makes them inert, while an
authored `inert` still silences them. That ancestor's own box is seldom
under the pointer, so the press lands as the content it went down on judges
its own: a pointer that leaves that content before it lifts presses nothing.
A press that reaches an invoker (`commandfor`, `popovertarget`) behind a
modal dialog runs its `press` handler, and opens or closes its target only
where the target is inside the modal's subtree; a target the modal makes
inert stays as it is, as a `contextPopover` on an ancestor behind the modal
opens no menu. While a modal `dialog` is open, every sibling outside it stays
inert even when a `popover="manual"` paints above the backdrop; an app that
wants a persistent toast or player usable beside a dimmed scrim uses a
non-modal `dialog` (`show()`) or popover with an authored `inert` on the
background region, leaving the dialog and persistent layer outside the inert
subtree (without setting `aria-modal="true"` on the scrim).

On the web, a modal `dialog` stays in the top layer while its
`-exact-exit-animation` plays. Its `close` event and focus return follow the
animation. Reduced motion closes it immediately. An unpositioned modal
dialog uses the browser’s viewport positioning.

A popover closed on the web by Escape, a click outside, `hidePopover`,
`togglePopover` or another popover's opening plays its
`-exact-exit-animation` inert, in a browser with CSS `overlay` (Chromium). It
stays where it stood as it closed, at the size it had, even if its invoker goes
meanwhile. As an `if`'s exit does, the exit follows the animations it already
plays, which keep running; it is the exit written as the popover closed,
whatever its `toggle` action writes then. Its `toggle` reports `closed` and
focus returns as the exit begins; opened again meanwhile, it and its contents
play their entrances from the start. An `if` that removes it during the exit
lets the exit finish. A popover inside another that closes without an exit
goes with it, as a view inside a removed one plays no exit. Firefox and Safari
close it at once and say so once in the journal; reduced motion closes it at
once in every browser.

A text field, a checkbox or another form control takes a tap or a click
itself, so an ancestor's `press` does not fire, in the page or in a dialog.
That is the platform's rule on macOS and iOS (a hand-built screen's control
consumes its touch, LLP 1115);
on the web the click bubbles from the control to the ancestor. A `press`
written on the control itself gives the same result on every host. A
`button` with no `press` of its own presses the nearest ancestor's on every
host. On every host, a press on a link with no `press` of its own follows
its `href` without reaching an ancestor's `press` handler.

| Payload appended to captured arguments | Handler names |
| --- | --- |
| A string, then optionally an `InputEvent` | `change`, `input` on a text field, textarea, `select`, date or time input, and `type="radio"` (the radio's `value`); an action taking one more parameter also hears the [target](#form-controls-radio-inputevent-setselectionrange) |
| A tag string, then optionally a `NotificationEvent` | `notificationshow` on the root for a local post presented while visible, and `notificationclick` for a click ([notifications](reference.md#notifications)) |
| One string | `message`, `error`, `pictureinpictureerror` (why picture in picture failed), `compositionstart` and `compositionend` (on plain text `input` or `textarea`: the field's full value when an IME composition session opens or ends) |
| A string, then optionally a `KeyboardEvent` | `keycapture` (capture-phase `keydown`), `key` (bubble-phase `keydown`) and `keyup`: the key's name; an action taking one more parameter also hears the [modifiers, the physical key and whether it repeats](#keys) |
| Two numbers, then optionally a `ScrollEvent` | `scroll`: left and top; an action taking one more parameter also hears the scroller's extents (below) |
| Zero or one `IntersectionObserverEntry` | `intersect`: `isIntersecting` (bool) and `intersectionRatio` (number), mount then enter/leave at threshold 0; the web, AppKit, UIKit and Linux |
| Two numbers, then optionally a `DOMRectReadOnly` | `resize` given an action: the content box's width and height; an action taking one more parameter also hears its `contentRect` (below). A string `resize` is CSS's property |
| One boolean | `hover`; `fullscreenchange` (whether the video is now full screen) |
| One boolean, then optionally an `InputEvent` | `change`, `input` on a checkbox or `switch` |
| One number | `timeupdate`, `durationchange` |
| One number, then optionally an `InputEvent` | `change`, `input` on `type="range"` |
| One `Picked[]`, then optionally an `InputEvent` | `change`, `input` on `type="file"` |
| One `MarkdownSelection` | `select` on a `textarea` with Markdown or atoms |
| One `InputEvent` | `select` on a text field or any other `textarea` ([form controls](#form-controls-radio-inputevent-setselectionrange)) |
| Two numbers | `pan`, `panrelease`, `heightrelease`; `visiblerangechange` on `list virtualized=true` (half-open `[start, end)` row indices intersecting the visible viewport; `(0, 0)` when empty) |
| Three numbers | `pinch`, `pinchrelease` (scale, viewport x, viewport y) |
| A string, an `option<string>`, then optionally a `ReorderEvent` | `reorderdrop`, on a vertical `list virtualized=true` or a grouped settings list, whose reorder rows are keyed by strings: the dragged row's key, then the key it lands before (`none` at the end); an action taking one more parameter also hears `ReorderEvent { from, to }`, the two lists' `id`s (equal within one list; LLP 1094 D2) |
| Four numbers | `transformgeometry` |
| Six numbers | `transformrelease` |
| Special: zero or one location string, no captured args | `navigate` |
| Zero or one `PointerEvent` (the action takes it or leaves it) | `pointerdown`, `pointerup`, `pointercancel`, `pointermove`, `contextmenu` (UI Events makes it one: where the secondary click or long press was; a keyboard's menu key targets the focus) |
| Zero or one `WheelEvent` (the action takes it or leaves it) | `wheel` |
| Zero or one `HistorySwipeEvent` (the action takes it or leaves it) | `historyswipe`, on the navigation root |
| Zero or one `ScrollDragEvent` (the action takes it or leaves it) | `scrolldragend`: the release velocity and where the scroll will stop (below) |
| Zero or one `DragEvent` (the action takes it or leaves it) | `drop`, `dragenter`, `dragover`, `dragleave`, `dragstart`, `dragend`: `files` is `Picked[]` (empty outside `drop`, each `path` a `doc:` handle with `width`, `height`, `duration` as `none`) |
| Zero or one `ClipboardEvent` (the action takes it or leaves it) | `copy`, `cut`, `paste`: `text` and `files` (`Picked[]`, each `path` a `doc:` handle with `width`, `height`, `duration` as `none`; empty outside `paste`) ([clipboard](#clipboard)) |
| Zero or one `FocusEvent` (the action takes it or leaves it) | `focusin`, `focusout`: `target` is the focused element's `id` (or `""`); `relatedTarget` is `some(id)` for the other element or `none`; `within` is whether the other element is the listening node or inside it |
| Zero or one `Selection` (the action takes it or leaves it) | `selectionchange`, on a `text` ([text selection](#text-selection)) |
| Zero or one `InputEvent` | `selectionchange` and `beforeinput`, on a plain text field |
| Zero or one `MediaSessionActionDetails` (the action takes it or leaves it) | `seekbackward`, `seekforward`, `seekto`, `previoustrack`, `nexttrack`, `stop`, on an `audio` or `video` with `metadata=` ([media session](#media-session)) |
| Zero or one `ToggleEvent` (the action takes it or leaves it) | `toggle`, on a popover: `oldState` and `newState`. It fires at the popover, never at the button that opens it, so on an element with no `popover` it is refused (`lower-handler-tag`) |
| Zero or one `AtomEvent` (the action takes it or leaves it) | `atompress`, on a node with `atoms=` ([inline atoms](#inline-atoms-atom-atoms-atomfaces-atompress)) |
| Zero or one frame record (the action takes it or leaves it) | on an `iframe`: `currententrychange`, `navigatesuccess` and `navigateerror` (`FrameNavigation`), `capture` (`FrameCapture`), `download` (`FrameDownload`), `newwindow` (`FrameNewWindow`) and `userpromptopened` (`FrameUserPrompt`) |
| Zero or one `MIDIMessageEvent` (the action takes it or leaves it) | `midimessage`, on an element with `midiinputs=` ([MIDI](#midi-exactmidi-sendmidi-midimessage)) |
| Zero or one `KeyboardGeometryEvent` (the action takes it or leaves it) | `keyboardgeometrychange`, on the root `main`: `height` (number), the committed resting overlap `exactViewport().keyboardHeight` now holds, in logical points (iOS, Android API 31+, web; macOS, desktop Linux, Windows and tvOS emit none outside `keyboard height`) |
| Zero or one `MouseEvent` (the action takes it or leaves it) | `press`: `shiftKey`, `ctrlKey`, `altKey`, `metaKey`, `clientX` and `clientY` (the point in viewport CSS px), `detail` (click count) and `pointerType` (`mouse`, `pen`, `touch`, or `""` when unknown). A keyboard, scripted, or assistive activation without a pointer has `detail == 0`, `pointerType == ""` and a point at 0, 0. Both web targets report the click count and device, including on presses replayed during page activation, where the point is 0, 0. macOS and iOS report them from the click or touch that made the press: on a node, an inline run, an SVG element, a native button, a checkbox or, on macOS, a switch, sidebar row or native list row (checkboxes, macOS switches, iOS SVG elements and custom iOS alert openers stay at 0, 0); the agent's tap reports `1` and `mouse` (macOS) or `touch` (iOS), `0` and `""` on a macOS sidebar row or standard iOS grouped list row (at 0, 0 with no modifiers) and on what it paints for a platform control pressed with no click or touch (`NSMenu`/`UIMenu` rows, iOS pull-down openers, and what iOS's bars show as their own: a route's or a sheet's header buttons, bottom toolbar buttons and root tabs), and `0` and `""` on tvOS. A press the platform hands with no click or touch reports `0` and `""`: a key's, VoiceOver's, the tvOS remote's Select, and those of native controls whose callback carries no event: on macOS, toolbar items, segmented controls, table headers, menu and status items, alert and sheet buttons and spring-loading; on iOS, `UIAction` menu items, pull-down menu openers, alert and action-sheet buttons, navigation and tab bar items, segmented controls, search scopes, grouped list detail buttons and non-touch row selections, swipe actions, switches and spring-loading (a touch on a standard iOS grouped list row reports `1`, `""`, where it lifted and the modifiers held). Linux and Windows count consecutive mouse clicks. The Linux window uses dispatch time when the input supplies no native timestamp, including on X11. Terminal clicks, Android pointer presses, and plain agent taps on the painted hosts report `1`. Windows' tray icons and menus report `pointerType == ""` (LLP 1021 D2). |
| Zero or one `ImageLoadEvent` (the action takes it or leaves it) | `load` on an `image`: `naturalWidth` and `naturalHeight`, the size of the source that loaded, in CSS pixels (LLP 1011 §2) |
| None | `enterpictureinpicture`, `leavepictureinpicture`, `beforeunload`, `cancel`, `close`, `scrollend`, `scrolldragstart`, `focus`, `blur`, `submit`, `load` on an `iframe` or a native module, `dblclick`, `swipe`, `refresh`, `loadedmetadata`, `play`, `playing`, `pause`, `ended`, `waiting`, `seeking`, `seeked`, `ratechange`, `volumechange`, `canplay`, `reachstart`, `reachend` |

On text fields and textareas, `input` reports every edit. An `input` handler
should update raw draft state so live search, validation and button enablement
follow typing. `change` reports a committed value: Enter or blur for a text
field, the end of editing for a textarea. Its handler should normalize the
draft. Use `submit` for explicit submission. Checkboxes, switches and selects
use `change` when a value is chosen. On painted hosts, a checkbox's pointer
press reports the point where the pointer lifted. In the terminal, pointer
presses report viewport columns and rows. An addressed tap uses a cell where
a click reaches the requested node. A covered node with no reachable cell
refuses the tap.

A dialog's `close=action` runs after dismissal and focus restoration on the web,
macOS and iOS, whether an action, an invoker button or Escape closed it. It takes
no payload. Closing an already-closed dialog fires nothing; removing a dialog or
resetting the session does not fire `close`.

A dialog's `cancel=action` runs on a user close request (Escape, Back, a
backdrop press under `closedby="any"`, or an iOS sheet swipe); `close(id)` and
`command="close"` fire no `cancel`. On the web (JS and wasm), macOS, iOS,
tvOS, Linux, Windows and Android, `cancel` runs before dismissal, and calling
`preventDefault()` synchronously inside `cancel` (or an action it calls) keeps
the dialog open; on the web it cancels the browser's `cancel` event when that
event is cancelable. A `cancel` action that calls `close(id)` closes the dialog
once, with one `close`. On macOS, `NSAlert` likewise stays open on Escape or
Command-period; on iOS and tvOS, an alert-shaped `dialog` whose `cancel` action
calls `preventDefault()` presents in a sheet or top-layer dialog rather than
`UIAlertController` so `cancel` can be asked before dismissal (a passive
`cancel` without `preventDefault()` keeps the native `UIAlertController`).
Terminal does not keep the dialog open yet. Under HTML's
[close-watcher rules](https://html.spec.whatwg.org/multipage/interaction.html#close-watcher-infrastructure),
a refusal consumes the window's history-action activation and Escape grants none,
so a second Escape with no click or typed input between fires a noncancelable
`cancel` and closes the dialog; a backdrop press under `closedby="any"` is always
cancelable ([`dialog`](https://html.spec.whatwg.org/multipage/interactive-elements.html#the-dialog-element)).
`close` still fires whenever the browser closes the dialog, so reset in `close` any
state that `cancel` set (such as an unsaved-changes prompt). A close request made
while another commit is evaluating and settling its writes (for instance, a custom
element constructed during settlement calling `requestClose()`) cannot be refused:
the `cancel` action joins that commit, as the action of any event dispatched then
does, and the dialog closes. Host commands such as `focus(id)` run after that
phase, so a close request dispatched from a DOM `focus` listener runs in its own
commit and can still be refused.

A presented route's `cancel=action` (a route with `navigationPresentation` of
`"modal"`, `"popover"`, or `"fullscreen"`) runs with no payload when a user's
dismissal attempt is refused by `closedby="none"` or a disabled or inert
`navigationBack` control, while the sheet stays open so the action can present a
confirmation (`showModal` on a `dialog role="alertdialog"`). It fires on an
attempted swipe-down, popover outside tap, zoomed interactive dismiss, or agent
`back` on iOS/iPadOS (`presentationControllerDidAttemptToDismiss`), on Escape,
Command-period, refused backdrop click, or agent `back` on macOS, on a refused
scrim tap, downward drag past the lowest detent, or refused system Back on
Android/Linux/Windows, and on a refused Escape, outside click, or browser Back
on both web targets. A dismissal that succeeds goes through the route's Back
path without firing `cancel`.

An `audio` is HTML's: `video`'s props and events without `poster`, `playsinline`
or `playbackVisibilityThreshold`; no box unless `controls` (then Chrome's 300×54,
which `width`/`height` override), whatever `display` says
(LLP 1042 §8).
A `video`'s or `audio`'s `error` appends a stable code, never the engine's text: MediaError's
`aborted`, `network`, `decode` and `src-not-supported` (a source that never loaded),
`not-allowed` (the browser refused to start playing) or `invalid-value` (a number out
of range). A play interrupted by a pause or a new source is no error. A `video` the
tree removed reports nothing more, on every host
(LLP 1042 §3).

### Media session

`metadata=MediaMetadata(title=…, artist=…, album=…, artwork=…)` on an `audio`
or `video` claims the platform's media session (Now Playing, the media keys, the
lock screen; LLP 1098). `MediaMetadata`
is a compiler shape an app builds as it builds its own records (every field a
string, each named once; `artwork` is one image's source), so a `fn` may return
one; an app's own `shape MediaMetadata` or `fn MediaMetadata` is refused. The
element's six actions append a `MediaSessionActionDetails { action: string,
seekOffset: number, seekTime: number, fastSeek: bool }` to an action that takes
one: `seekOffset` is the platform's, else the element's `seekbackwardOffset` or
`seekforwardOffset` (seconds, greater than 0, default 10), 0 for the other four;
`seekTime` is `seekto`'s. An action or an offset on an element without
`metadata=` is `lower-media-session`. The platform's play and pause act on the
element, whose own `play` and `pause` events report them; the session's position
and playback state are the player's. Of several claimants, the one that most
recently started playing owns the session (else the latest mounted).
`scroll` appends left then top offsets, and to an action that takes one more
parameter a `ScrollEvent`: the scroller's own `scrollLeft`, `scrollTop`,
`scrollWidth`, `scrollHeight`, `clientWidth` and `clientHeight` as the event
fires, what a web handler reads off `event.target`, and `scrollZoom`, a
zoomable scroller's zoom (1 on any other; LLP 1057.001.000). "At the end" is the web's
arithmetic, on every host and on a virtualized list too (chat F4, a
jump-to-latest pill). A native host's `scrollHeight` is its port plus the range
it clamps to. The web and painted hosts report widths and heights in whole
CSS pixels and keep subpixel scroll offsets.

```text
action moved(x: number, y: number, e: ScrollEvent)
  away = e.scrollHeight - e.scrollTop - e.clientHeight > 1
list appearance="none" virtualized=true scroll-start="end" scrollFollowEnd=true scroll=moved …
```

On a virtualized list, the record also carries `firstVisibleKey: option<string>`
and `firstVisibleOffset: number`: the first row intersecting the port, and the
signed distance in CSS pixels from its wrapper's start to the port's start,
on the list's axis. Keys are text (numeric and boolean keys use their text
representation). The snapshot uses the event's offset and the list's latest
measured/estimated sizes; zero-size rows are skipped. An ordinary scroller,
an empty list, or a port showing only padding reports `none` and `0`.

The app can save these two fields by document or conversation and restore
after mounting the list with `scrollIntoView("feed", key, offset=within)`.
`offset=` is a finite number and belongs only to the list form. It places the
port that many pixels into the keyed row wrapper, overriding that list's
`block`/`inline` alignment and scroll-padding, clamped to the scroll range.

A virtualized list mounts the rows near its port and unmounts the rest.
On the web, virtualized lists use the same wrapper roles as ordinary lists.
When the wrapper keeps `role="listitem"`, it carries `aria-posinset` and
`aria-setsize`; otherwise each mounted item reports its position and the full
collection size on the first element with an eligible item role (the row root
or its swipe scroller's named `swipeContent` descendant). That role can come
from HTML, as it does for `input type="radio"` in a `radiogroup` and `article`
in a `feed`, or from Exact, as it does for a plain button in a menu. An element
authored as `none` or `presentation` is not an eligible item role. Tree items
keep their authored hierarchy.
`keep-mounted=` names rows that stay mounted wherever the window is: a list of
up to 64 keys as the `for`'s `key=` gives them, each possibly an `option`
(`none` names no row), computed or literal. A screen reader moves only through
mounted rows, so a transcript keeps its first and last message,
`keep-mounted=[first(ids), ids.at(-1)]`; a row playing audio keeps its player.
A key the list does not hold is passed over; another value keeps none and
says so in the journal (LLP 1010 §6.11).

`scroll-padding` (or its four physical sides) insets any scroll container’s
alignment port. It takes nonnegative lengths and percentages; negative literals
are refused. A calculation's negative result clamps to zero.
`scroll-margin` expands the target element’s border box for
`scrollIntoView`; its signed lengths change neither layout nor scroll range.
Scroll margins refuse percentages, including inside `calc()`, `min()`, `max()` and `clamp()`.
Padding percentages use the corresponding scrollport dimension on ordinary
scrollers; a virtual list still requires resolvable main-axis lengths.
Negative offsets preserve padding showing before the row. With `row=`, only
the inner list takes the offset; the outer row aligns normally. Unmounting a
top-level list saves nothing automatically, with either `scroll-restoration`
value.

As on the web, the event comes when the offset changes (a follow of the end
moves it); content that grows below a reader who is not following it changes
no offset and sends none.

`scrollend`, on a `scroll` or a `list`, comes once a scroll that moved the
offset is over, after its last `scroll`: the finger lifted with nothing thrown,
the momentum or a smooth scroll stopped, or (a jump, a mouse wheel's notches)
the offset still for 100 ms on Apple's hosts. It takes no payload. An app that
needs to know a fling has stopped hears it, instead of restarting a timer on
every `scroll`. Linux and the shared Android Presenter complete notches and
instant jumps at the next delivery point. Android's drag ends at the lift
when nothing is thrown and when its fling stops, however long a finger rests on
the list meanwhile; other reader samples use 100 ms quiet.
Delivery uses the existing host clock after its runner work, so a late wake may
run a later timer first. Android device qualification remains open (LLP 1005,
“Linux, first step”).

`scrolldragstart` and `scrolldragend`, on a scroller, bracket a drag of it by
the reader: UIKit's `scrollViewWillBeginDragging` and
`scrollViewWillEndDragging(_:withVelocity:targetContentOffset:)` (Charlie,
2026-11-10). The start comes once the drag moves the scroller and takes no
payload; the end comes as the finger lifts, before that drag's momentum
`scroll`s and its `scrollend`. An action taking one parameter hears the end's
`ScrollDragEvent`: `velocityX` and `velocityY`, UIKit's velocity in its own
units, CSS pixels (points) per millisecond, positive in the direction
`scrollLeft` and `scrollTop` grow (a flick up the page that will scroll further
down is positive `velocityY`), and `targetLeft` and `targetTop`, `some` offset
where the scroll will come to rest when the host knows it before the momentum
runs (UIKit), else `none`. A collapsing header tells a flick from a bounce by
it:

```text
action released(e: ScrollDragEvent)
  headerShown = e.velocityY < -0.5
scroll scrolldragend=released …
```

A mouse wheel, the keyboard and a programmatic scroll send neither event.
iOS hears UIKit's delegate calls, and its target is where the scroll will rest
after any snap. AppKit has no such calls: macOS takes a trackpad's two fingers
as the drag, from the first move the scroller takes to the lift, and estimates
the velocity from the moves of the last 100 ms, with no target. The web takes a
touch on the scroller, from its first `scroll` under the finger to the last
finger's lift, with no target and the finger's velocity over its last 100 ms
of moves (UIKit's is the pan's too), 0 if it rested that long before
lifting; a mouse or a pen sends neither. Android takes a finger's drag of each
scroller it moves (an outer one the hand-off reaches too), from the drag's first
move of it to the lift, with the platform's velocity (`VelocityTracker`) and, as the target, where
the fling will rest (`OverScroller`), or where the scroller is when nothing is
thrown. Linux and Windows scroll by no drag and send neither.

`intersect=action` offers an optional final `IntersectionObserverEntry` after
any authored arguments. The record contains `isIntersecting: bool` and
`intersectionRatio: number`. The nearest ancestor CSS scroll container is the
root, otherwise the viewport; threshold is fixed at 0. `intersect-margin` is a
literal rootMargin string (one to four px/% lengths, default `"0px"`). It fires
on mount and enter/leave, not every ratio change; removal stops observation
without a leave event. Both web targets implement it; native delivery remains
owed (LLP 1005, "Intersection visibility").

`resize` is two things, told apart by its value, as nowhere else: a string
(`resize="none"`) is CSS's `resize` property, and an action is the element
resize event, `ResizeObserver`'s. Its action hears the content box's width
and height after layout: once the element is first laid out, then whenever
its content box changes size (a commit that leaves it alone says nothing; one
under `display: none` reads 0 by 0). A box that straddles the columns of a
multi-column flow is one column wide and as tall as its pieces end to end, as
Chrome reports it, while `frame()` answers its union (LLP 1093 D11). One more
parameter hears the entry's `contentRect`, a `DOMRectReadOnly`: `x` and `y` the padding's left and top,
`width`, `height`, `top`, `right`, `bottom`, `left`. The web delivers through
the browser's `ResizeObserver` before paint. Native hosts follow the same depth
limit. Each round lays out again and delivers only to elements deeper than the
shallowest the previous round reached. The web rechecks shallower boxes at the
next layout. Both journal `ResizeObserver loop completed with undelivered
notifications` for measurements carried over. An action can read geometry
with `frame(id)`.

```text
action fit(w: number, h: number)
  columns = floor(w / 240)
column resize=fit …
```

`pan` supplies the move since its last event (dx, dy),
the first one since the press, so their sum is the drag's offset from the press. `panrelease` appends x/y release velocity;
`heightrelease` appends height and velocity. A `pan` hears a drag that starts
anywhere inside it, a nested `button` or `press` node included: past the slop
the pan takes the contact and the press does not fire, while a tap still
presses. A nested text input or control keeps its own drags, and the innermost
recognizer wins (LLP 1057.001 §1).
The compiler validates arity and
available payload types; tags and hosts constrain where events make sense.
`navigate` belongs on the first root element, outside any region, which must
also carry `navigationKey` (the navigation root; its `navigationBack`, naming the
Back control, is optional). An empty `id` is no id (DOM's rule), so an element whose
`id` is `""` is never the Back control: `id=(cond ? "photo" : "")` names it only
where `cond` holds. `historyswipe` belongs there too: on macOS it
hears the two-finger swipe back or forward as AppKit tracks it, so an app can
draw its own sign of the swipe (an arrow at the window's edge) while the step
stays the platform's (LLP 1115.000
D5.5). Its `HistorySwipeEvent` has `phase` (`"began"`, `"changed"`, then
`"ended"` just before the step or `"cancelled"` when the lift goes nowhere),
`direction` (`"back"` or `"forward"`, the way the swipe set out), `amount`,
AppKit's `gestureAmount` along that way (0 at rest, 1 a whole page; a slow lift
steps from about 0.25 on macOS 27, a quick one from less), and `clientX` and
`clientY`, where the pointer was as the swipe began. The swipe follows
System Settings › Trackpad › Swipe between pages, so with it off nothing comes.
The web's browser draws its own arrow and tells the page nothing, so the web,
iOS, Linux and Windows send none. The root's `navigationHistory` says which
ways through history it offers now: `"back forward"`, the default, offers each
wherever the router has somewhere to go, and `"back"`, `"forward"` or `"none"`
withholds the rest. Bind it when the app's own Back and Forward go less far
than its router's visits (a palette open over the page, a history capped at so
many visits). On macOS a way withheld is no swipe AppKit tracks, so no
`historyswipe` either, and no Go ▸ Back or Forward or mouse side button (Command-Left and Command-Right
run Go ▸ Back and Forward while each item is shown and enabled and the focus is not in an editable text view or field); the
web's history is the browser's, and the other hosts ignore it. Transform geometry/release
bindings are required as a pair. See
[`handler_arity`](../contract/analyze/src/lib.rs) and the corresponding corpus/tests.

Any node, including a `list` or `scroll`, can bind `pinch=action` and
`pinchrelease=action` independently. Each appends `(scale, x, y)` after any
bound arguments. Scale is positive and relative to the initial span (1). The focal point
uses `PointerEvent.clientX` and `clientY` coordinates. Movement reports
`pinch`. The first lift ends the pair with one `pinchrelease` carrying the scale and focal point
from the last moment both fingers were down. Cancellation releases at scale 1. Both
bindings observe alongside one-finger scrolling and pointer events. On iOS and iPadOS,
UIKit delivers both bindings; other hosts accept them and stay silent
([reporting a pinch](reference.md#reporting-a-pinch)).

## Pointer

`pointerdown`, `pointerup`, `pointercancel` and `pointermove` are DOM's, on every host. A
touch or a button going down (any: `buttons` says which, 2 for a right-click)
is the `pointerdown` of every enabled node from the one under it up that
declares it, innermost first, as `key` and `wheel` bubble, before any gesture
decides; a press inside a popover or a modal dialog reaches its authored
ancestors, never a node only under it. A lift sends `pointerup` before the click's `press`. A cancelled contact
sends `pointercancel` instead, before a begun pan's `panrelease(0, 0)`.
Each terminal event visits the nodes the down passed, innermost first,
wherever the pointer is. The innermost enabled node that hears any pointer event holds the pointer: its
`pointermove`s follow the pointer wherever it goes until it lifts, and a
`pointermove`, or a `pan` that takes the contact, takes no ancestor's down
or up. A node disabled when the pointer goes down hears none of them, and
its ancestors still do. A handler's `stopPropagation()` ends Exact's dispatch
to the remaining handlers of that down, up or cancel ([Events](#events)). A
free pointer (a mouse or a pen
hovering, no button down) moving over a node is that node's `pointermove`
too, the innermost hearing it; a touch has none. Moves go out at most once a frame,
the latest. Multiple simultaneous touches are tracked independently across
sibling nodes or on the same node, each with its own active `pointerId`,
bubbling path, and `pointerup`/`pointercancel` lifecycle. None of them takes
anything from `press`, `pan`, `swipe`, `reorder` or scrolling (which remain
single-pointer), so a drawing or multi-touch control surface sets
`touch-action="none"`, as on the web, or a touch that scrolls is cancelled.

On Android, a stylus that reports proximity can hover before contact and
after release, including while a finger is down. When hover moves queue up,
the last position is delivered before the next exit or contact change.
Leaving proximity ends hover.

A node removed while it holds a pointer hears nothing more of it, and no node
takes its place: neither one rendered where it was nor the one under the
pointer. For a drag that re-renders what it drags, such as a card moved
between two lists, put `pointerdown`, `pointermove`, `pointerup` and
`pointercancel` on an ancestor that stays mounted through the drag, and none
on the nodes the drag re-renders. A row that stays in one keyed `for` keeps
its node across a reorder; to reorder a list, use `reorderFor`. On the web,
Apple (macOS, iOS) and painted hosts (Linux, Windows, Android) that ancestor
hears the contact's end (unless on the web the browser sends a touch's end only
to the removed node, in which case the contact cancels at the next press with
its `pointerId` or when the window loses focus). When a begun pan's node is
removed before the contact's end is delivered, the nodes still holding the
contact hear `pointercancel`; removed while that end is delivered, they hear the
end.

A mouse's back and forward buttons go Back and Forward at their release, as
Chrome's do, after their `pointerdown` and `pointerup` (`button` 3 and 4); a
`pointerup` handler's `preventDefault()` keeps the page where it is
(LLP 1115.000 D5.5).

An action that takes one more parameter than the binding captures gets a
`PointerEvent` (DOM's names, LLP 1056 §8.6):

| Field | Meaning |
| --- | --- |
| `offsetX`, `offsetY` | The point from the node's content box, CSS px (DOM measures from the target's padding edge; a canvas draws in its content box) |
| `button` | The button that went down or came up, DOM's number: 0 primary, a touch or a pen's contact; 1 auxiliary; 2 secondary; 3 back; 4 forward; -1 on a move, on Android's long press, on the menu key's `contextmenu` on iOS and macOS, and on macOS VoiceOver's show menu |
| `buttons` | DOM's bits: 1 primary, a touch or a pen in contact; 2 secondary; 4 auxiliary; 8 back; 16 forward; 0 on `pointerup` and a hover |
| `pressure` | 0 to 1: a pen's or a pressed touch's force where the platform measures one, else 0.5 while down and 0 while not |
| `pointerType` | `mouse`, `pen` or `touch` |
| `pointerId` | 1 for the mouse. A touch or pen has its own while down. On Android a pen keeps its ID as it moves between hover and contact. |
| `clientX`, `clientY` | The point from the viewport, CSS px: `frame()`'s space, so a hit test against `frame` needs no scroll bookkeeping (LLP 1094 D11) |
| `shiftKey`, `ctrlKey`, `altKey`, `metaKey` | The modifier keys held (a hardware keyboard's, on iPadOS) |
| `isPrimary` | True for the mouse and for the first touch or pen of its type held in the window. A secondary contact stays secondary after the primary lifts. Both web targets, macOS, iOS, tvOS, Linux, Windows and Android report it, with `false` on `contextmenu`. Hosts that do not report primary status treat each contact as primary (LLP 1005 §3). |

```text
action stroke(e: PointerEvent)
  points = `${points} ${e.offsetX},${e.offsetY}`
canvas surface=ink(points) pointerdown=begin pointermove=stroke touch-action="none"
```

A `contextmenu` (a right-click, a long press) offers the same record. On Linux
and Windows it comes on the secondary button's release, after its `pointerup`,
with `button` 2, `buttons` 0 and the point in each listener's own box. On Linux a
release whose press the host no longer held (after Escape or a lost pointer)
opens no menu. On a Mac and in a browser on one it comes on the button's down, after its
`pointerdown`.
A Control-click there is a secondary click too: where a `contextmenu` or
`contextPopover` answers it, it holds the primary button and Control, and
nothing presses. On Android, a recognized long press carries the held point in
client and content-box coordinates with `button` -1, `buttons` 0, `pressure` 0
and the contact's `pointerType`. A secondary click in a modal dialog reaches an ancestor's
`contextmenu` behind it, but that ancestor's `contextPopover` stays shut,
since the modal makes it inert; a press bubbling to an invoker behind the
modal follows the same rule ([Events](#events)).
On iOS and macOS, the unmodified `ContextMenu` key and Shift+F10 open it at the
focused node's centre, after `key` handlers run, with `button=-1`, `buttons=0`
and `pressure=0`. A `key` handler's `preventDefault()` cancels it. The nearest
`contextmenu` handler runs before its `contextPopover` opens; either declaration
is sufficient. On the web, on macOS for a right-click or Control-click, and on
Windows over a text field, a `contextPopover` hides the system's menu (the
browser's, on macOS the view's, selectable text's or responder chain's, or on
Windows the field's editing menu), and a `contextmenu` action hides it only by
calling `preventDefault()` (on macOS a canvas that takes the pointer hides it
too), so an action that draws its own menu calls it; on the wasm web target,
when the event is queued behind a held batch, a due `change()` task or a
loading module and cannot answer before its DOM listener returns, the listener
prevents the browser's menu. On the web and Apple hosts, a text field keeps its
editing menu.
Drive it with `type "row" key "ContextMenu"` or `type "row" key "Shift+F10"`. UIKit presents
keyboard-invoked actions through its native menu without the long-press preview.
Disabled controls and inert nodes do not open menus. On macOS a request that
no node answers, from the key or from VoiceOver's show menu, gets the menu a
right-click at that point would show, as Chrome shows its own menu then: the
menu of the view drawn there or above it (selected text's), else whatever
answers past the session's view (an embedder's or an app's responder). No
`pointerdown` or `contextmenu` fires, and selected text keeps its selection.
With nothing focused and text selected, the key opens at the selection's first
line, as Chrome's does. The web shows the browser's own menu; the other hosts
have no page menu to show.

`wheel` is DOM's: a wheel's turn or a trackpad's scroll over the node, heard by
every node from it up that declares it, innermost first. Its `WheelEvent` is
`offsetX`, `offsetY`, `deltaX`, `deltaY` (CSS px; positive scrolls down and
right), `deltaMode` (0 pixels) and the four modifiers. A trackpad's pinch is a
wheel with `ctrlKey` and `deltaY` of -100 × its magnification, as browsers
deliver one. An action that calls `stopPropagation()` ends Exact's dispatch of
that wheel event at its handler and leaves the scroll alone
([Events](#events)); one that calls `preventDefault()` keeps the scroll from
happening (web, macOS, Linux; iOS has none). On macOS a
trackpad gesture that a scroller scrolls reaches the handler only in its first
events, since AppKit runs the rest on its scrolling thread, unless the handler
prevents them or the scroller snaps or has a `scrolldragstart` or
`scrolldragend` handler:

```text
action wheeled(e: WheelEvent)
  if e.ctrlKey or e.metaKey
    zoom = zoom * (1 - e.deltaY / 100)
    preventDefault()
scroll wheel=wheeled …
```

`drop` is DOM's `drop` of what another app drags in (Finder, Explorer, Photos,
a browser, another Exact app) onto the innermost node that declares it, when
the drag carries files, plain text or a link and its source allows a copy
(LLP 1094.001): its `DragEvent` is `offsetX`, `offsetY`, `files` (a
`Picked[]`, each `path` a `doc:` handle minted as a picker's is, LLP 1069.010 D1,
readable under `fs.read doc:/`, with `name` as the handle's last segment,
`size` as the file's bytes, `type` as the browser's `File.type` where given
and otherwise `Picked`'s name table, `type` `""` and `size` 0 for a folder,
and `width`, `height` and `duration` always `none`), `text`, `url`, `dropEffect` (`"copy"`, the
operation Exact takes), the modifiers, and `clientX` and `clientY` (the point from the viewport, `frame()`'s space). `text` is
the drag's plain text, its items' joined by line breaks; `url` is its first
link that is not a file (a `file:` URL is a file), of any scheme, so check
it before following it. Each is `""` when the drag has none, so a link
whose source gives no plain text has `text` `""`. Each file
arrives as a `Picked` whose `path` is a `doc:` handle, whatever its type, on the hosts that take files (the reference's table), and a dropped folder, on a host that takes one, has `type` `""`, `size` 0 and a folder's handle (`fs.stat` says
`isDirectory`, `fs.readdir` lists it); the app never learns an absolute
path. A file whose name or size cannot be read at delivery is left out of `files` and logged. The size is a snapshot taken when the action runs; `storage.fs.stat` reads it later if the file changed. A dropped file is lent, not given: its handle reads the source's file,
which may change or be deleted, or the session's copy, and a handle not kept
ends with its window, so an app copies an attachment it keeps into
`app:/data` ([recipe](recipes/drag-in.md)). A drag with files over an `input` or a `textarea` inside such a node
is the node's, as on the web, where its listener prevents the field's own
drop: the field inserts no path text. A drag of text over a field is the
field's, which inserts it, unless the field itself declares `drop`. On the
web a field takes only plain text, as HTML inserts it, so a link with no
plain text goes to the `drop` above; a macOS field takes links too. On
Windows a field takes no drag, so any drag goes to the `drop` above unless
the field itself declares `drop`. On Android a field keeps a drag only over
its content box: over its padding the drag goes to the `drop` above. While a drop waits for its files,
only the taker defers the next drag's `dragenter`; other entered zones leave on release and can re-enter
on a later drag (on Wayland, an earlier pending drop can still hold a later drag's enters until settlement).
A deferred enter runs when the waiting drop lands or the next drag drops, and the next drag's leave cancels it. Web, macOS
and Windows deliver files in the order the source supplies them, and macOS
receives a promised file (Photos', an Exact app's) before the action runs.
A browser without `getAsFileSystemHandle` hands the app read-only copies.

On the web, while a `drop` node is mounted, the host cancels a file drag over
the page background (`html` and `body`) and over the elements it made inside the
app root, so the browser neither opens the file nor leaves the app. Away from
every drop zone the drag's `dropEffect` is `"none"`. Over a drop zone the zone
answers as usual, and a file drop that it declines is cancelled too, keeping the
effect its hover showed: one it refuses, one it leaves to a field because its
`dropAccept` refuses the drag, and one it no longer takes because a handler
disabled it during the release. Left to the browser are `<input type="file">`; a
writable text field or `contenteditable` host when the drag also carries text
that is not empty (or HTML or a link, for rich editing); elements outside the
root and unrecognized foreign elements inserted inside it; and the subtrees of
web hatches and module views, including what they portal elsewhere. So a drag of
only files over a text field, a `select` or a Markdown editor is cancelled. A
`drop` on the app root receives drops over the root's own box; a root shorter
than the page leaves the rest of the page background to the guard.

iOS and iPadOS take a drag from another app or from the same one through
UIKit's drop interaction, a file as a copy and no folder; a field there
keeps text, links and text files, and the text of a drag that also carries
files, as UIKit's text views do. Android takes one from another app or
from the same one, a file as a copy of its `content:` item and no folder,
and no `file:` path, which another app cannot share; a field there keeps
text, links and text files, as Android's text views do, unless the field
declares `drop`, and gives a file to the `drop` above it. Android's apps
send a link as text, so Android alone makes `url` from text: while a drop
has no `url` yet, a text item whose whole last line is an `http://` or
`https://` link gives that link as `url`, and its lines before it, such as
the title Chrome sends, as `text`. Linux's Wayland window takes a drag from another app, or
from its own window, as a copy: its files and folders in place, its text, and its link from
the URI list or the titled link a browser sends; its fields take no drag, and Wayland tells it
no keys, so a drop's modifiers are those the window holds. In a Flatpak sandbox it takes a
drag's files from the document portal's file transfer key, else only those the sandbox shares
with the host. A drop
waits for a source still copying its files until the source ends or another drop is taken. tvOS and the terminal take no drop. The driver's
`tap <target> drop [<path…>] [--item <type>=<value>] [--text "…"] [--url "…"]` drops files,
folders (not on iOS or Android), custom items, text and a link, at least one of them, as a test's
`tap "zone" drop …` step does.

What a `drop` node takes is its own to say (LLP 1094.002; [dragging between
parts of the app](recipes/drag-between.md)). `dropAccept` lists it,
comma-separated: `files`, `text/plain`, `text/uri-list`, file types such as
`image/*` and `application/pdf`, file endings such as `.csv` and `.tar.gz` (2 to
16 ASCII bytes of letters, digits, `+` or `.`, not ending in `.`, matched
case-insensitively against each dropped file's name and never a folder), and
custom types `x-exact/<name>`; left out, the node takes files, plain text and
links, as above, and `"none"` refuses every drag. A file type and an ending read
the file a dropped link points to, and neither takes a folder by its name: a
folder named `data.csv` is no CSV. Where the host reads a file's
name as the drag moves (a dragged file on macOS, a file dragged within the page
on the web), a file whose name and type match nothing listed is refused as it
hovers. Where the name comes only with the file (another app's file in a
browser, every file on iOS, a promised file on macOS — another app's or this
app's, written as it drops), an ending matches provisionally as copy, and the
drop decides from each delivered file's name before minting. On iOS, when a
representation matches a listed file type it keeps that type's normal copy path;
when it matches only through an ending, a representation offered in place (as
Files does) is read in place and keeps its own name. An item with several
representations delivers the first in provider order that loads and matches,
once every one before it has loaded or failed. A file UIKit copies instead, because the source offers only
a copy or an in-place request comes back as one, is named from the source's
`suggestedName`, to which UIKit may append the type's usual extension: `photo`
typed as a JPEG arrives as `photo.jpeg`, `backup` typed as gzip as `backup.gz`
and `rows.csv` typed as an Excel sheet as `rows.csv.xls`, while `backup.tar.gz`
typed as gzip keeps its name. The ending matches the delivered name, so list
`.jpg,.jpeg` or `image/jpeg` to take both spellings of a JPEG; `.tar.gz` refuses
`backup.gz`, and `.csv` refuses `rows.csv.xls`. Another app's CSV offered only
as a copy is a file as well as text, though its type is in `public.plain-text`'s
tree: `files`, `text/csv` and `.csv` take the file and `text/plain` its text,
while a dragged string is text alone. An ending never joins `DragEvent.types`. `dropReject` names custom values the
node refuses though `dropAccept` takes their type, compared byte for byte. A
source carries a custom value with
`DataTransfer(type="x-exact/<name>", data=…)`, `data` up to 64 KiB, beside what
other apps read. As a drag moves, the platform shows copy over a node that
takes it, forbidden over one that refuses it, and nothing elsewhere; only UIKit
shows forbidden apart from nothing, and AppKit, the web, Android, Linux and
Windows show the two alike. The node the drag came from takes it as any node
does, but its refusal shows as nothing. A node that declares `dropAccept` hears
the drag's events only while it takes the drag. On iOS, macOS and the web, `DragEvent` also
carries `types`, the drag's offered types sorted, on every drag event but
`dragstart` and `dragend`, and, at `drop`, `items`: one `DragDataItem` (`index`, `type`, `data`) per item
of the first 256 that carried an accepted custom value, together at most 1 MiB.
`springload` on a `link`, a `button` or a `tab` opens it when a drag rests on
it, through UIKit's and AppKit's own spring loading; with `drop` beside it, only
for a drag the node takes. Where the authored view itself handles spring
loading, a `dragenter` or `dragover` on it leaves the spring highlight to the
app, which paints the hover; a button or tab shown in an iOS system bar and a
row whose native cell handles spring loading keep their usual cues. Android, Linux and Windows read none of these: a `drop` node there takes what the paragraph above says.

`dragenter` and `dragleave` are DOM's, as a node hears them when it ignores
moves between its own descendants (the `currentTarget.contains(relatedTarget)`
test a drop overlay makes): a node that declares one hears `dragenter` when
a drag from another app comes over its box, and `dragleave` when it leaves
the box or is cancelled. On both web targets, each `dragenter` ends with one
`drop` or `dragleave`. A node that starts to retire ends its visit with
`dragleave`, including when its exit animation keeps it on the page.
An exiting node cannot start a new visit.
The taker claims the browser's drop and alone receives its payload, even
if it becomes disabled while the files arrive. Other entered nodes still
on the page, including ancestors, hear `dragleave` at the claim. If delivery
fails, the taker hears `dragleave`. Retirement ends a taker's waiting visit
before its files can be delivered. After an unclaimed
release, a newer drag's `dragenter` waits for the earlier `dragleave`
unless the newer drag drops first. On macOS, iOS, iPadOS, Android, Linux
and Windows, the other visits in the release chain end from innermost
to outermost. When the data is in hand at release, the taker hears `drop`
first, even if the release crossed a sibling zone. When data is pending,
the host starts the reads before dispatching `dragleave` to the other
entered zones at release. Only the taker's visit waits for those reads.
Native delivery requires the original taker to stay mounted, enabled and outside inert
content, with its `drop` handler still bound. On failure, a still-mounted
taker with a hover visit hears its own `dragleave`. Painted keeps the last
live event record and the row's arguments for an entered zone removed with
an exit animation, including a zone removed by a descendant's handler.
A drop no node takes, including one a field keeps, leaves the entered
nodes. The `DragEvent` for
`dragenter` and `dragleave` has the point, the modifiers and, on iOS, macOS
and the web, the drag's `types` (`"files"`, `"text/plain"`, `"text/uri-list"`,
a file's media type where the host knows it, and `x-exact/<name>`; `[]` on
Android, Linux and Windows) and no data (`files` `[]`,
`text` and `url` `""`, `items` `[]`, `dropEffect` `"none"`), which the DOM
keeps from a page until the drop. A node without `dropAccept` hears them
whether or not a `drop` will take the drag, so an overlay can say where it
would land:

```text
state over = false
state paths = []
action entered
  over = true
action left
  over = false
action took(e: DragEvent)
  over = false
  paths = e.files.map(f => f.path)
column dragenter=entered dragleave=left drop=took position="relative"
  textarea placeholder="Message"
  column position="absolute" inset=8 pointer-events="none" opacity=(over ? 1 : 0) border-width=2 border-style="dashed" align-items="center" justify-content="center"
    text (over ? "Drop files to attach" : "") role="status"
```

The web, macOS, iOS, Android, Linux and Windows support these events; tvOS and the terminal take no drag. The driver's
`tap <target> dragenter [<path…>] [--text "…"] [--url "…"] [at <x> <y>]` brings that drag over the target, at that
point from its top left or its middle, and leaves it there (for a screenshot); another `dragenter` with the same
paths, text and link moves it; `tap <target> drop … [at <x> <y>]` drops it, and `tap <target> dragleave` takes it
away undropped.

`dragover` is DOM's `dragover` heard as a notification (LLP 1094.000 D18): a node that declares it hears where a drag
is while it is over its box, to draw where a drop would land, such as the line between two rows. It decides
nothing: what a drop there does is still what `drop` declares. Each node under the drag that declares it hears it,
innermost first, at its own offsets, at most once a display frame and only when its record changed: the offsets,
`clientX` and `clientY`, the modifiers, or its `dropEffect`, which is `"copy"` when a release there would deliver
the drop to this node and `"none"` otherwise (over a nested `drop`, over a field that keeps the drag, or where nothing
takes it). A still drag over content that scrolls or moves hears the new point; one held still over still content
hears nothing more. It comes after the node's `dragenter`, none comes after its `dragleave` or the drop, and the drop
carries its own point, which an action places by:

```text
state rows = ["Fuji", "Rainier", "Hood"]
state line = -1
action moved(e: DragEvent)
  line = e.dropEffect == "copy" ? min(rows.length, max(0, round(e.offsetY / 44))) : -1
action left
  line = -1
action took(e: DragEvent)
  line = -1
  rows = rows.slice(0, round(e.offsetY / 44)).concat([e.text]).concat(rows.slice(round(e.offsetY / 44)))
column dragover=moved dragleave=left drop=took position="relative"
  for row in rows key=row
    text row height=44
```

Rows of differing heights count the rows above the point with `frame(id)`: `rows.filter(r => frame(r).y +
frame(r).height / 2 <= e.clientY).length`. Every host that takes a drag supports it.

`draggable` is HTML's attribute: a node a person can lift and drop into
another app, a boolean that may be bound, on a box, a `link`, a `button` or
an `image` (LLP 1094.000). `dataTransfer=DataTransfer(text=, url=, files=[…], names=[…], html=, pictures=[…])`
declares what the drag carries, by `DataTransfer`'s names: `text` as
`text/plain`, `url` (absolute `http:` or `https:`) as `text/uri-list`, and
each file as itself, a shipped `assets/` file or an `app:/` path behind
`fs.read`. `html`, which needs `text` beside it, is the drag's formatted
text, which Notes, Mail and a document take where a plain field takes
`text` ([recipe](recipes/drag-formatted-text.md)). It is HTML with CSS, the
elements and properties at least one platform's rich text keeps: blocks
`p`, `div`, `h1` to `h6`, `blockquote`, `pre`, `ul`, `ol`, `li`, `dl`,
`dt`, `dd`, `hr`, `table`, `caption`, `thead`, `tbody`, `tfoot`, `tr`, `th`
and `td`; runs `b`, `strong`, `i`, `em`, `u`, `s`, `del`, `ins`, `mark`,
`small`, `sup`, `sub`, `code`, `kbd`, `span`, `br`, `a` and `img`;
attributes `href` on `a` (`http:`, `https:`, `mailto:` or `tel:`), `src`,
`alt`, `width` and `height` on `img`, `colspan` and `rowspan` on cells,
`start` on `ol`, and `dir` and `style` on any; in `style`, `font-family`,
`font-size`, `font-weight`, `font-style`, `font-variant-caps`,
`font-stretch`, `font-variant-ligatures`, `color`, `background-color`,
`text-decoration` and its longhands, `vertical-align`, `letter-spacing`,
`text-shadow`, `-webkit-text-stroke`, `text-align`, `direction`,
`text-indent`, `margin`, `line-height`, `tab-size`, `hyphens`,
`white-space`, `list-style-type`, and on cells `border`, `padding` and
`width`. A colour is hex, named, `rgb()`, `hsl()`, `color(display-p3 …)`,
one of CSS's system colours or an `-exact-` role, the colour the app shows
as the drag begins. Any other element, attribute or property is refused by
name when compiled, and a value outside its grammar or bounds is left out,
journaled. Its markup is the author's: a literal or a template whose
interpolations are markup, `escapeHtml(…)` in text or a quoted attribute,
`cssValue(…)` in a `style` declaration's value, a number or a boolean; a
choice of markup; `xs.map(x => …).join("")`; a derived name or a `fn` whose
body is markup. Each piece closes what it opens, and a block stands at the
top or in `div`, `blockquote`, `li`, `dd`, `th` or `td`. What the author
leaves unsaid, a run's font or colour, is the destination's own. A
picture's `src` is one of `files`, each once and in their order, and each
file's item carries its file and then the text through the block that
holds its picture, so a collection of places is one item a place, which
Notes takes as its pictures alone; with no `files`, `pictures` lists the
pictures, and the drag is one item of the text with its pictures inside,
which Notes takes whole (LLP 1094.000 D19). **On
Android a destination that takes plain text gets the words of `html`, not
`text`**: Android reads a drag item's plain text from its formatted text,
so write `html` whose words read well alone. `names`, which needs `files`, gives the name a destination is
offered for the file at the same place; a missing or empty name keeps the
file's own. A name whose suffix is the file's, or another spelling of its
type (`.jpeg` for a `.jpg` file), is offered as written; any other gets the
file's suffix added (`Mount Fuji` for a `.jpg` file is offered as
`Mount Fuji.jpg`, `Fuji.png` as `Fuji.png.jpg`). Exact accepts a name of 1
to 255 bytes of UTF-8 with no control character, none of
`< > : " / \ | ? *`, no space at either end, no dot at the end, and not a
name Windows keeps for a device (`CON`, `NUL`, `COM1`, …); a bound name it
refuses is journaled, and the file keeps its own. `draggable` and
`dataTransfer` each need the other. On iOS, iPadOS and the Mac each file is
one item of the drag, and the `url` and `text` are further forms of the first
file's item, or the one item of a node with no file. A drag's count is its
items, so the app sets it by what each node carries: a card with a picture and
a caption is one item, and a collection with a file for each member one item
per member; the system shows the count, and Exact adds none. A receiver takes
the form it reads, so one that takes the picture leaves its caption, and an
Exact app's `drop` takes all three. On iOS a first file that is itself text
keeps the `url` and `text` on an item of their own (LLP 1094.000 D4, D5). When a
destination asks for an `app:/` file, the copy reports its progress to the
destination (on iOS the item's `Progress`, on the Mac a file progress for the
destination's URL), and the destination can cancel it (LLP 1094.000 D17). A
file the app opens as a database is not one to drag: on Apple and Android the host opens and closes the file as a
destination asks for it, which drops SQLite's locks on it
([How To Corrupt An SQLite Database File, §2.2](https://sqlite.org/howtocorrupt.html#_posix_advisory_locks_canceled_by_a_separate_thread_doing_close_)),
so drag a copy made with `storage.fs` while the database is closed, or an
export of its rows. The data is declared on the node, not set in
a `dragstart` listener, because every platform takes a drag's items as it
begins. `dragstart` and `dragend` on the draggable node (LLP 1094.000 D16)
tell it, after the platform began the drag and once it ended, for the
node's own look, a card that dims while it is dragged: they change nothing
the drag carries, which a change to `dataTransfer` gives the next drag.
Their `DragEvent` has the point in the node where the drag began, the keys
held, and no data; at `dragend` its `dropEffect` is `"copy"` when a
destination took the drag, and `"none"` when it was cancelled or refused,
the app's own `drop` counting once it is delivered. A drag the app drops on
itself hears `dragstart`, the drop's `dragenter` and `drop`, then `dragend`,
in that order. Either on a node that never drags is refused
(`lower-drag-event-source`), and `drag`, HTML's source motion, everywhere
(`lower-handler-later`). The runner admits each file, name and `url` for the
host and journals a refusal (`drag: refused: …`); `expect drag` asserts what a node
carries ([recipe](recipes/drag-out.md)). On iOS, iPadOS and Android a press
held on the node lifts it into another app, and on the Mac and the web a mouse
drags it. In Linux's Wayland window a mouse drags its `text` (UTF-8, as
`text/plain;charset=utf-8` and `UTF8_STRING`), its `url` (as
`text/uri-list` and `text/x-moz-url`) and its files, into another app or
back into this one. Each file goes as a copy made when a receiver first
asks, never as the app's own file, in `text/uri-list` and, while the
document portal answers, as its file transfer key, which a Flatpak receiver
reads. The copies are temporaries the receiver may keep: in the system's
folder for large temporary files (as `systemd-path temporary-large` names
it), aged as the system's configuration ages that folder, or in a Flatpak
app's own cache, which the app empties of copies unused for 30 days as it
starts and as each drag makes its folder. Linux gives formatted text as
`text/html`. In a Windows window a mouse drags the node through OLE, as a
Win32 app drags: its `text` as `CF_UNICODETEXT` and `CF_TEXT`, its `url` as
the shell's `UniformResourceLocator`, its formatted text as `CF_HTML` and
Rich Text Format, and its files as `FileGroupDescriptorW` and
`FileContents`, then as `CF_HDROP` once their copies are made; an `app:/`
file goes as a copy, never as the app's own file. The drag carries the
node's picture through `IDragSourceHelper`, and the window displays
incoming drag pictures through `IDropTargetHelper`; a touch or a pen does
not lift there yet (LLP 1094.000 D20).
On the web, a page drags a shipped file as its link. A drop on the same page that
carries no file item and whose `text/uri-list` holds every link of that drag
delivers the files in place of their links, each fetched from the page's origin under
the name the drag offers, with the drag's text and any other link as before. A drop from elsewhere, or after the drag ended, is read as
any other drop.

`beforeunload` is DOM's: the window is about to close or the app to quit
(macOS: its close button, File ▸ Close Window, ⌘Q; the web: leaving the page).
Every element that declares it hears it; an action that calls `preventDefault()`
keeps the window open. The browser then asks "Leave site?" itself; a Mac app asks
its own question, and calls the host command `close()` once it is answered,
which closes the window without asking again (on the web, `window.close()`, which
a browser honours only for a window a script opened). Windows asks it as the Mac
does, before its close button, Alt+F4 or the taskbar's Close window closes the
window (a window that `keepRunning` hides asks nothing) and before a sign-out,
restart or shutdown ends the app (a handler that keeps the window keeps the
session, and Windows names the app as preventing it; a critical end asks
nothing), and its bare `close()`
closes the window and ends the one-window app without asking again. A Linux
desktop window (Wayland, or X11 checked under Xvfb) asks before its title-bar
close or the desktop's close command, and `close()` ends the app without
asking again. SIGTERM, SIGINT and SIGHUP end the desktop window app without
asking. A second termination signal ends the process immediately. iOS has no
window-close event.

`head edited=…` marks the document
as unsaved: on macOS the dot in the window's close button, beside the proxy icon
of the file the window opened;
other hosts show nothing (a declared deviation: the web has no unsaved mark).

HTML's global `title` attribute, on any element but `head` (whose `title` is the
document's), is advisory text: the browser's tooltip on the web, `toolTip` on
macOS, and the system tooltip control on Windows (including its hover delay and
dismissal), drawn in the current style by the common controls the executable's
manifest names. Linux, touch hosts, and a touch or a pen on Windows show none.
The painted hosts' accessibility (UI Automation on Windows, TalkBack on Android)
reads it as the element's description where it is not its name, and as its name
where nothing else names it (an icon-only button), as HTML-AAM has it.

## Clipboard

`copy`, `cut` and `paste` are DOM's, on every host: ⌘C, ⌘X and ⌘V (Control on
Windows and Linux keyboards, the Edit menu, an iPad's hardware keyboard) with
the focus at a node or inside it are heard by the nearest node with the
handler, itself or an ancestor — so a node with one takes the focus, as a
`key` node does. With nothing focused they go to the first root, as the
DOM's go to `<body>` (web, macOS and iOS, and the chord on Windows; the Edit menu's item is enabled
while the root has the handler; a Mac sheet's own window holds none). On the web and macOS Paste and Match Style
(⌥⇧⌘V on the Mac) is a `paste` too, as Chrome's is: an app that treats it
apart tells by the key before it, as a page does. In a field whose node or
an ancestor hears `paste`, Paste is enabled on the Mac while the clipboard
holds only files or image data, which the field cannot take itself; the
paste carries them as `files` and inserts nothing. An action that takes one more parameter gets a
`ClipboardEvent` whose `text` is the clipboard's plain text: what is pasted,
and empty on `copy` and `cut`, as the DOM's is until a listener sets it — the
action writes the clipboard with `copyText`. Its `files` is the paste's
`clipboardData.files`, a `Picked[]` shaped as a drop's `files`: each `path` is
a `doc:` handle (a copied file or folder, any type), `name` is its last
segment, `size` is the bytes (`type` `""` and `size` 0 for a folder), and
`width`, `height` and `duration` are `none`; image data with no file behind it
(a screenshot, an image copied from a page) arrives as one `image.png`. A paste of text alone
has none, and `copy` and `cut` none. Web, macOS and iOS; on Windows `files`
holds only image data, as one `image.png` (the clipboard's PNG, else its
bitmap, at most 64 MiB), and only when a `paste` listener on the field, an
element around it or, with nothing focused, the root hears the paste. A window
keeps at most 128 pasted images and 256 MiB until it closes; a full window
refuses the image with a warning, and the paste's text still arrives.
Linux, Android and the terminal paste text only, and tvOS has no pasteboard
(`files` is empty). In an `input` or `textarea`
the event comes first and the field's own cut, copy or paste follows,
unless the action calls `preventDefault()`, which cancels it as the DOM's
does (a paste then inserts nothing): on the web and on macOS and iOS alike,
where the field's editor fires the three (a password field's on macOS
fires none). The driver's `type <id> paste <text>` delivers a paste
carrying that text, `type <id> paste --file <path…>` one carrying those files
(and folders), `type <id> paste --image <png>` one carrying that image's data
with no file, and `type <id> copy` and `type <id> cut` the others,
without touching the system clipboard; at a field, an unprevented paste
inserts the text.

```text
action pasteAt(cell: string, e: ClipboardEvent)
  send pasted = pasteCells(cell, e.text)
column key=move paste=pasteAt(selected) copy=copyCells cut=cutCells
```

A Paste button or menu command can send a mutation whose data code calls
`readText()` or `read(options?)` from `@exact/clipboard` on macOS, iOS, Android and the web
(pass `{ types: ["image/png"] }` or `{ types: ["text/plain"] }` to read only those types).
Android requires window focus and supplies `text/plain` and `image/png`.
Declare `clipboard.read` in the data source's grants. A mount, tool, wake or
headless session rejects with `NotAllowedError` and `person-required`.
iOS decides whether to show its system paste prompt before reading another app's copy. The agent reads its session pasteboard.

Foreground data code on macOS, iOS, Android and Windows can use `has(type)` and
`changeCount()` with the `clipboard.probe` grant. These calls work on mount
and use pasteboard metadata. See [clipboard probes and formats](reference.md#clipboard-images).

Data code can write `text/html` on macOS, iOS, Android and the web. Pass the markup
as a string in a `ClipboardItem` with an optional `text/plain` fallback.
The host sanitizes the HTML before writing the item. An iOS write accepts
a second argument such as `{ apple: { localOnly: true, expirationDate: when } }`,
where `when` is epoch milliseconds. Other hosts ignore these options. [Clipboard formats](reference.md#clipboard-images).

To write an image, data code imports `@exact/clipboard` (LLP 1133.006): the
Clipboard API's `write([new ClipboardItem({"image/png": path, "text/plain":
text})])`, with an `app:/` path to a PNG (or at most 2 MiB of PNG bytes)
and `writeText(text)`. The host writes a new PNG of the image's pixels, frame
0 of an animation; convert another format first with
`storage.fs.compressImage(…, {type: "image/png"})`. Web, macOS, iOS and Android
(Android holds an item's strings, including any image URI, to 256 KiB, serves
sanitized PNGs read-only through its unexported `Files` provider in a bounded
8-file / 128 MiB cache, and writes promised `ClipboardItem` data in per-call
order across native Copy/Cut and `copyText`);
Windows accepts the `app:/` path form and `writeText`, but refuses in-memory
image bytes with `NotSupportedError`. A path's file is at most 64 MiB and
its image at most 64,000,000 pixels. Windows offers registered `PNG` first,
then `CF_DIBV5` with alpha for sRGB or untagged input, and `CF_UNICODETEXT`
when text is supplied. Other colour information (gamma, primaries or an ICC
profile) stays in the PNG; those images have no bitmap fallback, so the paste
recipient must accept PNG. Full-range sRGB cICP `(1, 13, 0, 1)` without
mDCV or cLLI is normalized to sRGB, replacing lower-priority colour tags,
and gets a bitmap. Other cICP values, mDCV and cLLI are refused. Without
cICP, iCCP takes precedence over sRGB and the sRGB tag is removed. See the
[Windows paste limitations](reference.md#clipboard-images).
The app's Contract names the package with a `use` (`use ClipboardItem from
"@exact/clipboard"`), which links it. Under the agent neither this nor
`copyText` touches the person's clipboard: the write lands on the session's
own pasteboard (in memory on the web and Windows), and `state.extensions.clipboard.implementation`
shows the last one (`EXACT_DEVICE=real` writes the real one on Apple, Android and Windows).

### Text selection

`selectionchange` on a `text` is the web's `selectionchange`, per element:
when the part of the reader's text selection inside that paragraph changes —
a drag, a double or triple click, select-all, a click that clears it — an
action that takes one more parameter gets a `Selection`: its `text` (the
selected source text), its `rects: Geometry[]`
(the selected fragments in viewport coordinates), and its `start` and `end`,
UTF-16 offsets into the node's own text as written (white space before CSS
collapses it, a `text`'s inline children joined in order, and Markdown line
breaks counted as newlines). Inline IDs use offsets within that inline text.
Nothing selected
there is `text: ""` with `start == end == 0` and `rects: []`; it fires while a drag moves,
once per change. The web and macOS select text; iOS selects text its author
made selectable (`user-select="text"`), by a long press, a double tap and the
selection's handles; a `user-select="text"` container around multiple selectable
paragraphs shares one selection across them when none has a context menu and no
scroll container or pressable lies between the touched paragraph and the
container (a paragraph inside a nested scroll container joins while a selection
started outside that scroller is active, and stays local when started inside
it; a `user-select="all"` container spans its paragraphs atomically when none has
a context menu). Copy joins separate `text` blocks with a blank line
(`\n\n`) on macOS and iOS; the iOS edit menu offers Select All alongside Copy
and the system actions, and tapping outside the selection clears it. On Android a long press selects a word in an opted-in
paragraph. Dragging its handles changes the selected range and Select all
takes the paragraph's selectable text. On Linux and Windows, dragging the mouse selects
text in opted-in paragraphs. Double-click selects a word and triple-click selects
a paragraph, including text that wraps onto another line. For Markdown, the offsets count UTF-16 units
in the rendered text. Ctrl+C copies the visible text, with a newline between
paragraphs, when the host supplies a clipboard. In a
`user-select="all"` element one click (a long press on Android or iOS,
or a double tap on iOS) selects the whole element, and a selection that reaches
into it takes all of it.

On web, macOS and iOS, `removeAllRanges()` clears the reader's selection. Each
paragraph that held a part reports its empty selection. The documented
extension `setSelectionRange(id, start, end[, direction])` also selects a
`text` on web and macOS: offsets are UTF-16 in its source text, clamped as for a field; an end
before the start collapses at the end. Requested source boundaries survive
CSS whitespace collapsing. `backward` puts the anchor at the end,
as `Selection.setBaseAndExtent` does. The command replaces the page's previous
selection and fires `selectionchange` for changed parts without focusing a
field. An unchanged part does not fire again. On iOS and Android selection events carry
an empty rectangle list.

Rectangles are snapshots at that event, not live layout facts. On the web they
are the paragraph's selected `Range.getClientRects()`; macOS uses the same
CoreText fragments as its selection highlight and inline-run geometry. Linux
reports the clipped fragments of its painted highlight. The `provisional` and
`unavailable` flags are false; an empty selection has no
rectangles. Native paragraphs rendered by the reader worker currently return
an empty rectangle list: their caret geometry is not available synchronously.
Scrolling alone does not emit another selection event.

```text
action mark(para: string, s: Selection)
  selection = Excerpt(para=para, from=s.start, to=s.end, text=s.text)
text para.body selectionchange=mark(para.id)
```

### Progress: `progress`

`progress value=… max=…` is HTML's determinate progress bar, each platform's
own: `UIProgressView` (`.default`) on iOS, tinted by `accent-color` (UIKit's
tint where none is said); a determinate `NSProgressIndicator` bar on macOS
(small, regular where the box holds its 20 points; AppKit gives it no tint);
the browser's `<progress>` on the web; and on Linux a painted bar, a 4-pixel
track filled with the accent. `max` is 1 unless said (a number above 0), and
`value` is held to 0 and `max`, as HTML holds it; both take numbers, bound or
literal. It is as wide as what holds it and `1em` tall: the compiler gives it
`width: 100%`, as it gives `input type="range"`, since neither platform control
has a width of its own (LLP 1115.000 D10.2). That is an ordinary CSS row, so a
`width` you write replaces it, and in a `row` the bar or slider takes what the
row's other children leave and shrinks below its own width to do so, while a
label of several words beside it shrinks too and wraps: give the control
`flex=1 min-width=0` and the label keeps its line. Where the percentage has
nothing to resolve against (a box sized by its content), or under
`width="auto"`, each is its intrinsic size: a progress `10em` by `1em` (160 × 16
at 16 px), a range 129 wide. The bar is centred in the box at its own thickness. Its role is
`progressbar`, its value the platform's (UIKit's "25%", AppKit's value of its
maximum, the DOM's attributes); name it with `aria-label`, and `aria-valuetext`
gives the words a reader speaks instead. A change of value eases on iOS, except
under the agent's clock.

`progress` with no `value` is HTML's indeterminate progress, shown as the
platform's activity indicator: `UIActivityIndicatorView` on iOS (`.medium`,
`.large` where the box's shorter side is 37 points or more), a spinning
`NSProgressIndicator` on macOS (small, regular from 32 points), and on the web
and Linux a spinner the host draws, since HTML's own indeterminate progress is
a bar (the one deliberate divergence, LLP 1069.001).
It is a 20 × 20 box until `width` or `height` sizes it, and the indicator is
centred in it. Its own `color` colours it on iOS, the web, Linux and Android's
reader, else an authored `accent-color` (on it or around it, or the design's
`AccentColor`), else the platform's ink (an inherited colour never does: LLP
1115 D4, LLP 1121 D9); macOS draws the system's colour, as AppKit gives a
spinner no tint. Its role is `progressbar`,
busy (`aria-busy`); name it with `aria-label`. It turns while it shows, and
stops where it is hidden or gone; under the agent's held clock it shows one
still frame (on the web, the frame at the agent's time, as every CSS animation;
Linux paints one still frame always). A `max` with no `value` is refused (it is
the bar's), and so are children, `type`, and `aria-valuenow`, `aria-valuemin`
and `aria-valuemax` (`value` and `max` are its range).

```text
progress value=glasses max=8 aria-label="Water today"
progress aria-label="Loading"
progress width=37 height=37 color="#1083fe" aria-label="Loading posts"
```

### Form controls: radio, `InputEvent`, `setSelectionRange`

`input type="radio"` is HTML's (x2apps survey #2). Its `name` is its group:
the radios of one non-empty `name` in the window are exclusive, and a radio
with no `name` is a group of its own. Choosing an unchecked radio checks it and
unchecks the rest at once, then fires `input` and `change` on it, carrying its
`value` (`on` when it has none); choosing the checked one fires nothing. With
a radio focused, ArrowDown and ArrowRight move the focus and the check to the
next enabled radio of its group, ArrowUp and ArrowLeft to the previous,
wrapping. Left and Right reverse when the radio's parent group is right to
left. Each move fires `input` and `change`; Space checks the focused one.
`checked` is controlled as a checkbox's: after the action, every radio shows
its bound `checked` again, so an action that writes nothing snaps the group
back. The driver's `type <radio> true` checks it as a click does; `false` is
refused, a radio being unchecked only by checking another.

```text
action pick(value: string)
  color = value
for c in colors key=c
  input type="radio" name="color" value=c checked=color == c change=pick aria-label=c
```

`input` and `change` hand an action that takes one more parameter an
`InputEvent`: the target's own fields as the event leaves it, by the DOM's
names — `value` (a checkbox's or a radio's own `value`, `on` when it has
none; a range's number as text), `checked`, and a text field's
`selectionStart`, `selectionEnd` (UTF-16 offsets into its value) and
`selectionDirection` (`forward`, `backward` or `none`); a control without a
text selection reports 0, 0 and `none`. `inputType` names the edit (for example
`insertText`, `insertFromPaste`, `deleteContentBackward` or `historyUndo`).
`data` is `option<string>`: inserted text, or `none` for deletion and history.
`cancelable` and `isComposing` report whether the event can be canceled and
whether it belongs to an IME composition. Events without edit metadata
(`change`, `select`, `selectionchange`) report `""`, `none`, `false`, `false`.
After typing, the caret sits after
the typed text; the direction then is the platform's (Chrome's varies with
the input), so test the offsets. A text field's `select` (an `input` that is
no control, a `textarea` that is not the Markdown editor) is HTML's: it fires
when the person selects text (a non-empty selection, each time it is
extended), and when `setSelectionRange` changes the selection, collapsed
included; typing and a plain caret move do not fire it. Its payload is the
`InputEvent`.

A text field (including search) or textarea shows its
bound `value` after its own `input` action assigns state that expression
read. Assigning the old value counts. For `value=form.name` the slot is
`form`, including when a child receives the name from its parent and calls
the parent's action. A guard that skips the assignment, a data layer that
issues no write, validation and a save awaiting a reply all leave the draft
visible. A later change to the binding updates the field normally. The
caret follows the accepted part of the edit. The terminal currently displays
the bound text between keystrokes even when the action only validates.

A `select`, an `input type="range"` and a `date`, `time` or `datetime-local`
input follow the same rule for their `input` and `change` actions, on every
host: the control shows its bound `value` after its own action assigns state
that expression read, the old value included, so `level = min(v, 40)` stops a
range at 40 and `pick = pick` refuses a choice. With both handlers, `change`
carries the value the control shows after its `input` action, as the DOM's
`change` reads the element: a cap in `input` holds though `change` assigns
what it is given. An action that writes nothing, or only `send`s a mutation
whose reply will write the value, leaves the person's choice showing until
the binding changes. A checkbox, a switch and a radio show their bound
`checked` after every action.

While an input method composes in a text field or a textarea (Japanese kana
before its kanji, pinyin, a Korean syllable), `input` fires at every change
with the composing text in the value, as the DOM's does, on every host that
composes (the web, macOS, iOS, Linux, Windows, Android): "に", "にほ",
"にほん", then "日本".
An input action can inspect `InputEvent.isComposing` to distinguish composition
edits from other edits; the value includes the current composing text.
`compositionstart=` and `compositionend=` on a plain text `input` (`type`
absent or `text`, `search`, `email`, `url` or `tel`) or a plain `textarea` (no
`markup`) each pass the field's full value as a string. `compositionstart` runs
when the input method opens a session (at the DOM `compositionstart` on the
web). `compositionend` runs once per session, on
commit or cancellation, after any `input` its commit causes and before any
later `beforeinput`, `input`, `key`, `change` or `blur` of that field. A
`compositionstart` handler that moves the focus, disables the field or makes it
read-only ends the session as it begins, so `compositionend` follows at once
with the same value. A field that loses the focus while it composes keeps the
composed text, committed within its `maxlength`. A field that runs a query
from both `input` and `compositionend` should deduplicate by value.

The web JS, web wasm, macOS, iOS, tvOS, Linux, Windows and Android targets
deliver both events; the terminal and watchOS refuse both attributes by name at
build time. Known differences: a field removed while it composes hears no
`compositionend`, as it hears no `blur`; a rewrite the app's `value` held while
composing is not in the end's text and shows once the composition ends, which on
the web is after `compositionend`'s handler and a focus move it makes, so the
`change` that move causes carries the composed text there and the app's value
elsewhere; on Android and on Windows with RichEdit (`EXACT_INK_RICHEDIT=1`), the
system's field has begun a composition before `compositionstart` runs, so a
`setSelectionRange` or `setRangeText` its handler runs does not move what the
composition replaces, as it does in Chrome, on Linux and on painted Windows
fields; on the web JS target, where the app's own reconciliation takes focus from a composing
field (for example by disabling it), `change` runs before `compositionend`, as
`change` runs before `blur` there. On macOS and iOS the commit of what is composed as it stands changes no
text and is not another `input`; `change` is still the end of the editing. An
action that writes the value it was handed back (a controlled input) changes
nothing in the field, and the
composition goes on. One that writes a different value (trimmed,
upper-cased, cut to a length) does not interrupt the person either: on every
host that composes, the value is held while the text composes and lands when
the composition ends, committed or cancelled, so the rewrite shows a moment
later. The latest accepted value takes precedence even if the input method
sends no further `input`.

`setSelectionRange(id, start, end)` and `setSelectionRange(id, start, end,
direction)` are the field's own method, by its `id`, after the commit's tree
is in place (so a `value` written beside it is there first). It does not
focus the field; the field keeps the selection, and the next key typed there
replaces it. The offsets are clamped as the DOM's are (`-1` is past the end).
On the web and macOS, a selection this or `selectText` sets in the `focus`
handler of a press that focuses the field stays once the press ends, as in
Chrome (an address bar selects its URL as a click focuses it); a press that
drags or double-clicks keeps what it selected.

On **web (JS and wasm), macOS, iOS, Linux, Windows and Android**,
`setRangeText(id, text)` on a plain text field replaces the
current selection; `setRangeText(id, text, start, end[, selectionMode])`
replaces the given UTF-16 range. `selectionMode` is `preserve` by default,
or `select`, `start`, `end`, following HTML. It does not focus the field or
apply `maxlength`. On macOS, wherever the field has an editor (a textarea, or
an input being edited), and on iOS while the field is focused, a changed value
is one undo step that restores the text and selection before it. On iOS, redo
also restores the replacement and its selection. Without an editor, without
focus on iOS, or while an input method composes, the value is written as the
app's own is, clearing only that field's undo history. On the web it is HTML's,
which Chrome makes no undo step, and Linux keeps no field undo history. Invalid
ranges, modes, unsupported input types and missing ids log a refusal without editing. On the Markdown
editor (web, macOS and iOS) the offsets are the source's and each call is one
undo step ([Markdown](#markdown-markup-format-select)). Linux, Windows and
Android refuse range replacement in Markdown textareas. The terminal host
refuses the command for every field.

**Deliberate deviation (Charlie, 2026-10-12):** unlike the DOM method,
Exact fires one noncancelable `input` after a successful replacement, even
when the value is unchanged. Wire `input` to update your bound value. Its
`InputEvent.inputType` is `insertReplacementText`. This type also describes
hatch replacements and browser spelling corrections; it does not identify
a `setRangeText` call uniquely. The event's `data` carries the replacement
text. The browser still delivers its own `select`/`selectionchange` events. Chrome delivers
`select` after the added input, only when the selection changes; native
hosts queue replacement selects after the action's commands and report the
field's current value and selection at delivery. macOS Chrome resets direction
to `none` on replacement; Apple follows it. URL inputs strip leading and trailing
ASCII whitespace after removing CR/LF. Contract's
field `selectionchange` also reports collapsed caret moves through an optional
`InputEvent`, independently of a reader's `Selection`. It is queued and
coalesced per field, and reads the current value and selection at delivery.

`beforeinput=action` takes an optional `InputEvent` describing the old value
and selection and the proposed `inputType` and `data`. `preventDefault()`
keeps a cancelable edit from changing the field. A subsequent `input`
describes the applied edit and is noncancelable. IME composition edits are
noncancelable; `preventDefault()` cannot interrupt them. `setRangeText`
continues to emit only its recorded extra input, without beforeinput.
The web forwards the browser's metadata. AppKit and Linux intercept ordinary
field edits and paste before applying them; AppKit's undo/redo responder
commands are cancelable too. UIKit's delegate observes ordinary edits,
but undo operations that bypass its delegate remain a host limit. Linux
has no native field undo history. An edit in a field of Android's reader asks
`beforeinput` first, with `insertText`, `insertCompositionText` or
`deleteContentBackward`; `preventDefault()` keeps a cancelable edit out, and the
field takes back the text from before. A caret move there that leaves the text
unchanged queues `selectionchange`. The Markdown editor's events are these,
over its source ([Markdown](#markdown-markup-format-select)).

```text
action edited(text: string, e: InputEvent)
  send doc = edit(text, e.selectionStart, e.selectionEnd)
action jump(line: number)
  setSelectionRange("editor", line, line)
textarea id="editor" value=source input=edited select=selected
```

## Keys

`focusin` and `focusout` bubble from the element that gains or loses focus to
each ancestor handler. A wrapper with either handler gains no Tab stop. Both
offer an optional `FocusEvent`: `target` is the focused element's `id` (empty
when it has none), and `relatedTarget` is `some(id)` for the other element or
`none` when there is none. `within` is DOM's `currentTarget.contains(relatedTarget)`,
answered for each handler: true when the other element (the one gaining focus
for `focusout`, the one losing it for `focusin`) is the listening node or inside
it, and false when there is none. An element a `portal` places elsewhere counts
as inside the node that declares it, not the one that shows it. `focusout`
fires even when focus moves to another descendant of the same wrapper; `within`
tells that move from one that leaves the subtree, also when neither element has
an `id`. `stopPropagation()` ends Exact's dispatch of that event
to further ancestor handlers without stopping the DOM event on the web
([Events](#events)). Autofocus also delivers focus transitions;
IDs reflect their value when focus moves. On a web page drawn before its runtime
starts (`render=build`), the runtime makes the autofocus again as it starts, on
the field it names at the reader's viewport, as on a page it draws. Where the
reader, a script or the address's fragment moved the focus, or the reader acted
first, the field the focus rests in hears its arrival instead, with the element
the focus came from, in its place among the reader's other early acts. It does
not where the field can no longer take the focus or something has since moved
the focus. A reader who left the focus on the page keeps it there.
Web, AppKit, UIKit and Linux dispatch these transitions. An edited field sends
`change`, `blur`, `focusout`, then the next field's `focus`, `focusin`. If `blur`
removes a wrapper, its `focusout` still runs inside the detached subtree;
former connected ancestors do not hear that event, even while an exit animation
keeps the removed wrapper visible. A blur caused by a tree update runs before
the update's focus commands or autofocus. A nested focus transition
from commit processing does not cancel the outgoing event.

`key` is the DOM's `keydown` and `keyup` its `keyup`, on every host (web,
macOS, iOS, iPadOS and Android with a hardware keyboard, Linux, Windows):

- **Where.** The key goes to the focused element: a field or textarea being
  edited, a `button`, or any element with a `press`, `focus`, `blur` or `key`
  handler (such an element takes the focus, as `tabindex="0"` gives it, and
  is in the Tab order), or with a `tabindex`. It then bubbles: the
  focused element's handler hears it first, then every ancestor's, innermost
  first. With nothing focused (at load, or after the focused element is
  removed) the path is the first root, the app's outermost node: its
  `keycapture`, `key` and `keyup` handlers hear the key after the
  `aria-keyshortcuts` buttons, as the DOM's `window` listeners hear a key
  whose target is `<body>`, and a `preventDefault()` there cancels the key's
  default (Tab's move to the first stop; the terminal's scroll). On Linux,
  Windows and Android, one removal does not leave nothing focused: removing the
  focused member of a surviving `radiogroup`, `tablist` or `menu` moves the
  focus to the next eligible member, else the nearest preceding one, unless the
  commit's own `focus(id)`, `blur()` or another surface takes it (LLP 1166.000
  D6). Hearing a key at the root does not focus it: it gets no `focus` event
  and no ring. So on the web, macOS, iOS, Linux, Windows and Android. Nor is
  the first root a Tab stop for what it hears this way: a `key`, `keyup`,
  `copy`, `cut` or `paste` handler alone gives it no `tabindex` on the web and
  no focus on the other hosts, so a click on the page's text does not focus
  the root and Tab does not stop at it; a `press`, `focus` or `blur` handler,
  or a `tabindex`, makes it a stop as it makes any element one. On tvOS, where
  a node hears the remote only while it holds the focus, such a root stays
  a stop. The terminal's root hears `key` alone, and first, as its focused
  node's handler does: before the shortcuts and a dialog's Escape. On Android,
  keys forwarded to the page (**What** below) reach the focused element or the
  first root; a hosted text field keeps its own keys (apart from Tab and its
  action key).
  On the Mac a click on a `button`, or on a box that is only pressable, leaves
  the focus where it is, as a click on an AppKit button does: a field beside
  it keeps its caret, and its pending `change` is committed before the `press`
  runs. A click on empty ground moves no focus either. An element with a
  `tabindex`, a `button` included, or a box that is no button and has `focus`,
  `blur` or `key` handlers, still takes a click's focus there, and `focus(id)`
  moves it to any of them.
- **What.** The payload is `KeyboardEvent.key`: the character typed, Shift's
  included (`"a"`, `"A"`, `"7"`, `" "`, `"/"`), or the key's name (`"Enter"`,
  `"Escape"`, `"Tab"`, `"Backspace"`, `"Delete"`, `"ArrowUp"`…, `"Home"`,
  `"End"`, `"PageUp"`, `"PageDown"`, `"F1"`…, `"Shift"`). Every key is heard,
  printable ones in a field included. On Android's page, printable characters,
  Enter and Backspace reach `key` and `keycapture` (keydown only) at the focused
  element or the first root, and Tab (without Ctrl, Alt or Meta), the four
  arrows (without Ctrl, Alt or Meta off a TV) and a TV remote's Select reach
  `key`, `keycapture` and `keyup`; Home, End, PageUp, PageDown, Delete, Escape,
  function keys, standalone modifiers, and Ctrl/Alt/Meta chords on Tab, off-TV
  arrows and (apart from AltGr characters) printable keys do not. On macOS and
  iOS, keys an input
  method is composing are its own, but for two: a modifier's own press and
  release (so a Shift let go mid-syllable is still a keyup), and a ⌘ chord,
  whose keydown commits the composed text first: the chord's `key` handlers
  then run on committed text and read the value Chrome's would, which the
  field's `input` heard as it was composed (the commit is not heard again). A
  composer's ⌘Enter `key` action sends what was typed. On macOS such a chord
  presses no `aria-keyshortcuts` button, as the web's skip a key that came
  composing. On macOS a press outside the field (a mouse-down anywhere else
  in its window) commits the composition before the press runs, as
  Chrome's mousedown ends one, where AppKit would leave it marked: a Send
  button's action reads committed text, and no syllable stays with the
  input method once the action clears the field. On the web, Chrome hands
  the `key` handlers every key while composing, each `isComposing` (below),
  and commits nothing before a chord's handlers.
- **Modifiers.** An action that takes one more parameter, typed
  `KeyboardEvent`, hears the event too: the record `{ key: string, shiftKey:
  bool, ctrlKey: bool, altKey: bool, metaKey: bool, code: string, repeat:
  bool, isComposing: bool }`, the DOM's fields (`altKey` is Option and
  `metaKey` Command on a Mac). A key typed with Control or Meta held is a shortcut: it types
  nothing. `code` is the physical key, whatever the layout or input source
  types there (`"KeyB"`, `"Digit1"`, `"Space"`, `"MetaLeft"`), so a shortcut
  can match the key under a Korean or Russian layout; `""` where the host
  cannot tell (a software keyboard's key). `repeat` is true on the keydowns
  the platform repeats while a key is held, so an action can act once per
  press (iOS reports none: UIKit's presses carry no auto-repeat).
  `isComposing` is true on a key that comes while an input method composes
  text, between its `compositionstart` and `compositionend` (UI Events). On
  the web that is every such key, the Enter that picks a candidate
  included, so an Enter or Escape handler skips it with `not e.isComposing`,
  as web code does. A keydown an input method processed, `keyCode` 229 in
  the DOM, is composing there too, as web code's `e.keyCode === 229` test
  takes it: Safari sends the Enter that commits a composition after
  `compositionend`. On macOS and iOS the only composing keys a handler hears
  are a modifier's own press and release, which are `isComposing` as
  Chrome's are; a ⌘ chord is not, and neither are the keys after it, ⌘'s
  release included, since its keydown has committed the text (Chrome's
  stay composing).
  Linux, Windows, the terminal and Android hand handlers no composing key,
  and it is always false there.
- **Release.** `keyup` hears the key coming up, at the focus, bubbling as
  `key` does (`stopPropagation()` stops it the same way), with the same
  name and record (`repeat` is false). A modifier's release is one too
  (`key` `"Meta"`), and its own flag is no longer held (`metaKey` is true
  on Meta's keydown, false on its keyup), so an app shows a "⌘ held" hint
  between the two. A keyup reaches the focus whatever took the keydown (a
  shortcut, a `preventDefault()`). It has no default to prevent on a native
  host. An element with a `keyup` handler takes the focus, as one with
  `key` does.
- **Capture.** `keycapture` hears a keydown on the outermost ancestor first,
  down to the focused target, before the target and ancestors hear `key`.
  It takes the same name and optional `KeyboardEvent` as `key`. Calling
  `stopPropagation()` during capture ends Exact's dispatch to the remaining
  capture, target and bubble handlers, including the target's `key` handler
  when called at the target; on the web, the browser goes on delivering the DOM
  event ([Events](#events)). A capture stop still lets Enter submit; a capture
  handler's `preventDefault()`
  cancels the field edit, submission or other default.
  Putting `keycapture` on a container does not add a Tab stop.
- **Then the default.** After the handlers, the key does what it would have:
  a character is typed into the focused field, Backspace deletes, Enter
  commits an input (its `change`, when its value changed, as HTML's does)
  and then submits it (`submit`), breaks a textarea's line (a textarea has no
  `submit`, as in HTML) or presses a button, Space presses a button (Enter and
  Space press any element with a `press` handler as they do a button, Enter alone
  a `role="link"`; give it `role="button"` to be announced as one), on the painted
  hosts Space toggles a focused checkbox or switch (its `press`, then `input` and
  `change`; Enter does not), Tab moves the focus, arrows move the caret; on the web arrows, Space and
  the page keys also scroll the page or the focus's scroller (a native
  scroller does not scroll by key, so there is nothing there to prevent).
  On a native host a screen reader's step of an `input type="range"`
  (VoiceOver's swipe up or down; the increment and decrement macOS and
  Windows offer; Android's scroll forward and backward) is its arrow keydown
  first, ArrowRight to raise and ArrowLeft to lower (swapped where its
  `direction` is `rtl`): a handler that calls `preventDefault()` makes the
  move itself, as it does for a keyboard's arrow on the web, and otherwise
  the host steps the range.
  Where Exact paints the group (on the web, Linux, Windows and Android's
  reader always; on the Mac and iOS where no segmented control, sidebar,
  toolbar or tab bar stands in for it), a
  `radiogroup` of `button role="radio"` has one Tab stop and arrows move and
  press the next eligible radio; a `tablist` has one stop and arrows move
  without pressing (Left/Right, mirrored in RTL, or Up/Down with
  `aria-orientation="vertical"`), with Home/End reaching its ends. A `role="menu"`
  painted in the page moves by Up/Down and Home/End among its buttons, links
  and `menuitem`s without pressing, and each item stays a Tab stop. On the painted
  hosts, a link in a line of text (a `text` run with an `href`) takes
  focus as on the web: the menu's arrows reach it, Tab stops on it, and Enter
  follows it.
- **Claiming a key.** An action run by a `key` event that calls the host
  command `preventDefault()` is the handler's `event.preventDefault()`: that
  default does not happen, while ancestors' handlers still hear the key, as on
  the web. Calling `stopPropagation()` ends Exact's dispatch to the remaining
  handlers of that key ([Events](#events)) and, on the web, lets the browser go
  on delivering the DOM event. Called alone, `stopPropagation()` keeps the
  default (an inline rename field's Enter submits without the list around it
  opening the selection); called alongside `preventDefault()`, both take effect:
  no ancestor hears the key and the default does not happen. Call either only
  for the keys you handle, so typing still works:

```text
action move(k: string)
  if k == "ArrowDown"
    cursor = cursor + 1
    preventDefault()
```

Enter sends and Shift+Enter breaks the line, as a chat composer does (on a
phone the software keyboard's Return is Enter, so it sends there too):

```text
action compose(k: string, e: KeyboardEvent)
  if k == "Enter" and not e.shiftKey
    send(draft)
    preventDefault()
```

`textarea value=draft input=write key=compose`. A shortcut reads the modifier
the platform's users press: `(e.metaKey or e.ctrlKey) and k == "s"` saves on a
Mac and elsewhere. The driver presses chords in Playwright's spelling (`type
"composer" key "Shift+Enter"`, `key "Meta+s"`). Use `key "Mod+K"` to press
the same shortcut as `aria-keyshortcuts="Mod+K"` on the host under test.
`Mod` means Command on Apple platforms and Control elsewhere. It can
combine with Shift or Alt. Use it once, without an explicit Meta or Control.

Hints while ⌘ is held, and a held ⌘W that closes one panel, not one per
repeat, by the physical key whatever the layout types. Held modifiers are
tracked as a page tracks them: every keydown and keyup says what is held,
and losing the window's focus forgets it, since a key let go while another
app or window has the focus sends no keyup, here as in Chrome. A page's
`window` `blur` listener is `exactPage().hasFocus` turning false, the gate of
a task that clears the flag:

```text
action down(k: string, e: KeyboardEvent)
  hints = e.metaKey
  if e.metaKey and e.code == "KeyW" and not e.repeat
    closed = closed + 1
    preventDefault()
action up(k: string, e: KeyboardEvent)
  hints = e.metaKey
action forget()
  hints = false
task release when hints and not page.hasFocus
  after(1, forget)
```

`resource page = exactPage() as shape Page` (`hasFocus: bool`), `column
key=down keyup=up`, and `if hints and page.hasFocus` around the hints. The
driver holds and releases a key with `type "list" key "Meta" down` and `key
"Meta" up`, takes the focus away with `prefer has-focus false` (then `clock
+1` for the task), and `key "a" for 1200` repeats a key while held, as a
keyboard does (the first repeat 500 ms after the down, then every 83 ms, on
the virtual clock).

- **A game's canvas.** A key at a canvas whose world takes input, or at a
  node inside one, goes the same way first: a shortcut takes it, then the
  `key` handlers from the focus out hear it, and one that calls
  `preventDefault()` keeps it from the world. The world hears the rest, so a
  canvas's `key=` handler hears what the world binds as well as what it does
  not (the platformer's diary, R8).
- **Shortcuts.** An `aria-keyshortcuts` button hears its chord before any
  `key` handler, and takes the key (no `key` handler hears it), on the web,
  macOS, iPadOS (a hardware keyboard's chord; the session's view holds
  the focus when nothing else does) and Linux. While a modal is shown — a modal
  `dialog`, or an `aria-modal` view, the last shown — only the buttons
  inside it hear their chords (on the Mac, an item of the app menu or Help
  still does, as below), and Enter or Space with the focus on a
  control they activate (a button, a pressable, a checkbox) is that
  control's, whatever button declares it. A chord's key is one character,
  a named key, or F1–F35; the paste chord (⌘V, Control+V off the Mac) is a
  chord like any other, so a button declaring it takes the driver's `type
  … paste` too and the paste never lands. A key that types no Latin letter
  (Russian's с, Greek's ψ, ㅠ under Korean 2-Set) also takes the chord of the
  key the US layout puts in its place, as browsers match it: under such a
  layout Control+C copies in a field and a button declaring Control+K takes
  the K key. A Latin letter is the key wherever it is (AZERTY's A, German's
  ö). On iPadOS a hardware keyboard's
  F13–F24 reach `key` handlers but no shortcut (UIKit's key commands name
  F1–F12 only); the driver's reach both, as everywhere.
  `Mod` is the primary modifier in any modifier position. It means `Meta`
  on Apple platforms and `Control` elsewhere. In a single chord, combining
  `Mod` with either spelling is ambiguous. Chords in a list are alternatives for the
  same action, including when two resolve to the same chord. The web reads
  `navigator.userAgentData.platform` when present and otherwise
  `navigator.platform`; an iPad reporting Mac receives Command. A server
  render omits an attribute containing `Mod` until the browser sets the
  resolved `aria-keyshortcuts` on the element. The host checks chord spelling
  in literal attributes, list items, conditional arms, concatenations and state
  initializers, while the compiler checks the literal `-exact-menu-keys` override.
  `formatShortcut(chord)` gives one chord's key cap in the reader's notation,
  or the empty string for an invalid chord or during server rendering.
- **The Mac's menu bar.** Every button whose chord holds ⌘ is also a menu
  item, titled by its `aria-label` (or its text), placed by its chord as
  Apple's HIG places one: ⌘, is Settings…; ⌘[ ⌘] and a `tablist`'s tabs are
  Go; ⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⇧⌘V ⌥⇧⌘V ⌘A ⌘D ⌘F ⌘G ⇧⌘G are Edit; ⌘= ⌘+ ⌘- ⌘0 and
  any ⌃⌘ chord are View; the rest are File. One whose chord is the host's own
  Edit item's (Undo, Redo, Cut, Copy, Paste, Select All) takes that item's
  place, so Edit ▸ Undo is the app's "Undo Move"; a paste variant (⇧⌘V,
  ⌥⇧⌘V) follows Paste, as Paste and Match Style does in TextEdit, Safari and
  Chrome ("Paste as Text"); the rest follow Select All. Any other host item
  whose chord a button declares keeps its place without the chord (File ▸
  Close Window beside the app's ⌘W). A button that is inert (`inert` on itself
  or an ancestor, a route behind a modal route, a modal dialog or a
  full-screen route's cover over it), or whose window has a sheet, claims no
  chord: the host's item keeps its chord and its place, so ⌘C copies in a
  field. A button in the app menu or Help gives up its chord only for `inert`,
  a route behind a modal route or a cover. The button's own `disabled` still
  claims the chord. Drop the chord while a field is being edited and the
  host's text Undo, Cut, Copy and Paste come back (studio diary R16). Edit
  also holds Speech ▸ Start Speaking and Stop Speaking, which read the
  selected text aloud, in a field or out of one.

  Explicit placement: `button "Check for Updates…" -exact-menu="about"
  press=checkUpdates` also becomes a menu item without a shortcut. The literal
  ids are `about` (the app menu, directly under About, as apps that update
  themselves place Check for Updates…), `app` (after About's separator, with
  Settings…), `file`, `edit`, `view`, `go`, `window`, `help`, and `none`, which
  shows no item and keeps the chord a shortcut (a host item with that chord
  keeps its place without it); they are independent of localized menu titles
  and override chord filing. A placed item shows and takes the button's first
  chord holding ⌘, or else its first holding ⌃ (`Control+Space`,
  `Control+Meta+1`); a chord of ⌥ or ⇧ alone stays out of the menu, since those
  type, and one press runs the command once whichever of the window and the
  menu takes it. ⌃Space is macOS's default shortcut for Select the Previous
  Input Source; where it is on, the system takes it before the app. The label
  remains the button's `aria-label` or text. `disabled`/inert disable the
  item; hidden or removed buttons leave the menu. A menu lists its
  items in document order, so the buttons a `for` makes follow their data as
  it is inserted or reordered. Of two commands sharing a
  chord in the same layer (the page, or the same open popover), the one earlier
  in the document takes it; a command in an open popover still takes the chord
  from one on the page beneath it.
  An item in the app menu or Help (`about`, `app`, `help`, and Settings…)
  is the app's, not its window's: it stays enabled, and its chord works, while
  no window is key, under a sheet and under a Contract modal dialog, as in a
  hand-built Mac app; an authored `inert`, a route behind a modal route or a
  full-screen route's cover still disables it, and an app-modal panel
  (`NSApp.runModal`) disables it as AppKit disables every item then. The agent uses `tap` on that
  same button. Help retains the system search field; the standard menus, and
  Develop in a development build, remain unless removed. Other hosts keep the ordinary button
  and ignore this Mac presentation hint. On a top-level root,
  `-exact-menu-remove="show-tab-bar close-all"` suppresses the named
  standard items and their menu equivalents. The literal whitespace-separated
  ids are `close-all`, `show-tab-bar`, `show-all-tabs`,
  `enter-full-screen`, `minimize`, `zoom`, `bring-all-to-front`,
  `show-previous-tab`, `show-next-tab`, `move-tab-to-new-window`,
  `merge-all-windows`, `back` (Go ▸ Back), `forward` (Go ▸ Forward), `develop` (the Develop menu),
  `paste-and-match-style`, `find`, `spelling-and-grammar`, `substitutions`,
  `transformations`, `app-help` (Help ▸ *App* Help), `actual-size`, `zoom-in`
  and `zoom-out`, and `status-quit` (the host's Quit ending a status item's
  menu, LLP 1133.025 D7). A removed submenu (`find`) takes its items' chords with it,
  and an app command that would stand in there follows Select All instead.
  Empty removes nothing; duplicates are harmless. Unknown ids, expressions and
  non-root use fail with `lower-menu-remove`, which names the accepted set.
  Removing the root declaration restores the items; the policy follows the
  active window. It never removes an app button; `develop` takes the Develop
  menu off the bar and leaves its chords (Save Trace's ⌥⌘T among them);
  other hosts ignore it (LLP 1021 §5.3).

  On a top-level root, `-exact-menu-keys="close-window=none"` keeps File ▸
  Close Window (built with ⌘W) in its place with no chord, so ⌘W reaches the
  page, and `close-window=Meta+Shift+W` gives it ⇧⌘W. `close-window` is the
  one id; the chord is one `aria-keyshortcuts` chord with `Meta` or `Mod` that is not
  one of the host's or the system's own (⌘Q, ⌘W, ⌘H, ⌘M, ⌘-comma and the like).
  Another id, an id named twice, a chord without `Meta` or `Mod`, a standard chord,
  expressions and non-root use fail with `lower-menu-keys`. With nothing
  holding ⌘W, AppKit's Close All ⌥⌘W shows as a row of its own: an app that
  removes ⌘W declares `-exact-menu-remove="close-all"` too. An app command
  with the same chord still takes it from the item; removing the declaration
  gives it ⌘W back. Other hosts ignore it
  (LLP 1021 §5.3.3).

  The Dock menu and the status item (LLP 1133.025
  D4, D5): `dock` beside one menu id, or alone, files the button in the Dock
  menu too, above AppKit's own items, in document order, from the key
  window's session. `-exact-menu="status"` stands alone (with another id it
  fails `lower-menu-status`) and presents the button as the app's
  `NSStatusItem` on macOS, taking its place in the page; its `popovertarget`
  menu is the item's menu. A click opens the menu when there is one and runs
  `press` when there is none. On Windows the button is a notification-area
  icon and likewise leaves the page: a left click or a keyboard
  selection runs `press`, or opens the menu when there is none, and a right
  click opens the menu, which ends with Exit unless `status-quit` is removed.
  In a Linux desktop window (Wayland, or X11 checked under Xvfb) the button
  leaves the page and is published over the session bus through
  StatusNotifierItem where the desktop runs a watcher; X11 refuses the XEmbed
  tray by name. The panel draws its menu, which ends with Quit unless
  `status-quit` is removed.
  Every other host (including DRM/KMS and headless Linux) keeps the button an
  ordinary button in the window. With
  `host.macos.activationPolicy: "accessory"` the app has no Dock tile and
  opens no window at launch. Bare `focus()` is the window's, as the web's
  `window.focus()`: on macOS and Windows it shows the session's window if
  hidden, brings it forward and activates the app. In a Linux desktop window
  it recreates a hidden window; on Wayland it passes along any
  `xdg_activation_v1` token (or requests attention for a window already shown),
  while X11 refuses activation tokens by name and uses winit's own focus and
  attention requests. `focus(id)` focuses an element;
  `focus(id, preventScroll=true)` forwards HTML's `preventScroll` option on
  the web and skips the command's scroll-into-view in ancestor scrollers and
  the page on native hosts (subsequent caret scrolling and software keyboard
  avoidance when the keyboard opens or changes size still apply). tvOS and
  watchOS refuse the option at build time; macOS native menus and unrealized
  offscreen iOS grouped rows refuse it in the journal.
  `hideWindow()` puts the session's window away as the person's close does
  under `keepRunning`, or on macOS while a status item is placed, and the
  app keeps running; the next `focus()` shows it.
  On Windows `host.windows.window.keepRunning: true` makes closing the window
  hide it, as on the Mac, and a login item registered `hidden` opens no
  window at that launch. A Windows app is one process: launching it again
  shows the window it has, and a location on that command line (a
  jump-list task) opens in it. A placed status item does not make the close
  hide the window there, as Windows' guidelines advise; it is a way back to a
  window `keepRunning` hid, and its menu's Exit a way out.

  `@exact/global-shortcuts` on Windows accepts `PrintScreen` and modified
  chords such as `Control+PrintScreen`. Bare `PrintScreen` answers
  `registered: false, reason: "reserved"` when the Snipping Tool keyboard
  setting (`HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled`)
  is a nonzero DWORD, unreadable or of the wrong type. A missing value is
  reserved on Windows 11 (build 22000 or later), or if the build cannot be
  read. An explicit DWORD 0, or a missing value before build 22000, lets
  `RegisterHotKey` decide. Registration and checks of an already-held chord
  apply the same rule; modified chords are unaffected by this refusal.
  Turn off "Use the Print screen key to open screen capture" in
  Settings › Accessibility › Keyboard, or choose another chord. The host
  does not monitor setting changes or intercept the key with a keyboard hook.

  View holds Actual Size ⌘0, Zoom In ⌘+ (⌘= too) and Zoom Out ⌘-, as Safari's
  and Preview's View does, stepping through Safari's zoom levels (50% to 300%)
  for the main window (the key one, or the one under a key panel). It is a
  page zoom, as a browser's: a CSS px is the factor's points, so the viewport
  the page lays out in shrinks (media queries and `resize` see it) and `px`,
  `rem` and the controls in the page all scale, drawn at the display's scale
  times the factor. It is per window and not kept across a launch. An app's
  own ⌘0, ⌘= or ⌘- command takes the host item's place and sets its own steps
  with `setPageZoom(factor)` (LLP 1021 §5.3.1).

  A held ⌘Q, as Chrome's Warn Before Quitting asks for: a root `key` handler
  that calls `preventDefault()` on ⌘Q (match `code == "KeyQ"`: under a
  non-Latin input source `key` is that source's letter) hears its press, each
  auto-repeat (`repeat`) and its `keyup`, and the menu's Quit never runs; the
  app calls `close()` to end a one-window app when the hold completes. Quit
  chosen with the pointer still quits at once, after `beforeunload`. The
  host's own items (Copy, Quit, Minimize, …) match a ⌘ chord under a
  non-Latin input source as AppKit matches them in any Mac app: the event's
  characters with ⌘ are the key's Latin letter (measured under Korean 2-Set).

### Focus order: `tabindex`

HTML's `tabindex` (no `tabIndex` alias; LLP 1088
D7.3), on any element and a module tag's box, a number or bound to state. Present, it
makes the element focusable — a click, `focus(id)` and `autofocus` reach it, and the
`key` handlers above it hear its keys; absent is never `0`, so a plain box is no stop.
`tabindex >= 0` is a Tab stop: positive values first in ascending order, then `0` and
the elements that are stops by kind (inputs, buttons, handlers) in tree order. A
negative value is focusable but skipped by Tab, a handler's element included
(`button tabindex=(revealed ? 0 : -1)` keeps a hidden swipe action out of the order).
An inert or `display: none` element is never focusable, nor is a disabled `button`,
`input`, `textarea` or control. `disabled` means nothing on a box, as on a `<div>` in
Chrome: `box tabindex=0 disabled=true` is still a Tab stop, and so is a `link` with
an `href` (the web's `<a>`, which `disabled` does not touch). Rendering SVG elements (all SVG elements except definitions, filter primitives
and `tspan`) also take `tabindex`, `focus` and `blur` on the web, macOS, iOS,
tvOS, Linux, Windows and Android (LLP 1055.000 D17): Tab order, `focus(id)`,
`blur(id)`, Enter/Space activation of `press=`, shape-following focus rings
and per-shape accessibility elements work there; watchOS refuses shape `focus`,
`blur` and `tabindex` (`lower-svg-focus-host`). Tab and Shift-Tab walk
and wrap on the web, macOS, iPadOS's hardware keyboard and Linux; tvOS's remote skips a
negative value and keeps UIKit's geometric order.

On the painted hosts (Linux, Windows, Android) a select, a range and a file control are
Tab stops, and a press focuses each, as in Chrome. A date or time control is a stop only
where its press opens a picker (the platform's, or the agent's); with none it takes no
press or key. A focused file, date or time control takes Space and Enter as a click. Tab
also scrolls the new focus into view: each scroller above it, then the page, moves only as far as it
must, as `focus()` does in a browser.

On the Mac which elements are stops by kind follows the person's Keyboard navigation
setting (System Settings ▸ Keyboard), as in every Mac app. Off, the default, Tab moves
between text fields and what takes keys of its own (a box that is no button with
`focus`, `blur` or `key` handlers, a canvas that takes input): a `button`, a pressable
box and a radio group are passed over. On, Tab reaches every control, including
each inline link or pressable text run inside a paragraph, including in a dialog.
Return activates a focused inline link before a dialog's default button. Space
activates a pressable run only when it has no `href`; it never follows a link.
Return presses no other focused button on the Mac: it belongs to a dialog's default
button, as in AppKit (LLP 1115.000 D7.3). An app that copies a web app's keys writes
`-exact-return-presses="descendants"` on a container: under it Return presses the focused
button as Space does, before a dialog's default button, as Chromium presses a focused
`<button>` on Enter. The web does that already, and other hosts ignore the property.
A `tabindex` you write wins either way: `0` or more is always a stop, a negative one never. A button that
`focus(id)` or `autofocus` reached while it is no stop still goes on to the next stop
with Tab, and back to the one before with Shift-Tab. On the Mac, a fragment navigation takes
the focus from a control of the page that is not a text control (its `blur` runs), and Tab and
Shift-Tab then start at the fragment's target, as from HTML's sequential focus navigation
starting point. Focus in a text control, in another session or in the containing app stays
where it is. Under the agent the setting is the
drive's, off unless it says `prefer keyboard-navigation true` (`state.focus.keyboardNavigation`
reads it); a `type <id> key Tab` after that walks every control.

A new Mac window puts the caret in its first stop, as AppKit does: with Keyboard
navigation off the first text field, and with no stop nothing. An `autofocus` you wrote
elsewhere wins, and a window whose first stop is in a `canvas` that takes input opens
with nothing focused. The web and iOS focus nothing on load unless `autofocus` says so.
An `autofocus` mounted later takes the focus only when nothing holds it, as in Chrome: a
`tabindex` button a tap focused keeps it when a timer remounts an `autofocus` element.
The tap's own work is the exception on the web and iOS: a field it shows, or the
`autofocus` field of a sheet, dialog or popover it opens, takes the focus from the control
tapped (LLP 1035.000 D9). On macOS and
iOS a click or touch whose press mounts an `autofocus` text field or textarea begins editing
it as the platform's click-to-edit does: on the Mac the field takes the focus from any field
that held it, and on both the caret goes under the press (the end below the text). The web
puts the caret where its focus does, at the end.

`aria-disabled=true` (or `aria-disabled="true"`) reports an unavailable control
to accessibility while keeping its focus and Tab behavior. It accepts a bound
boolean on a control or an element with a role, including a group. Its `press` still runs,
as on the web; guard the action in the app when it must do nothing. Descendant
controls and inline links inherit this state, including toolbar items, grouped-list
rows and content lifted into a popover; an explicit
`aria-disabled=false` on a descendant overrides it. Use HTML
`disabled=true` when the control should leave the Tab order and refuse input.

## Host commands

The command names are:

`blur`, `copyText`, `deliveryActivate`, `deliveryCheck`, `fastSeek`, `focus`, `format`,
`load`, `navigate`, `traverseHistory`, `stopLoading`, `captureScreenshot`, `openDevTools`,
`openURL`, `requestFullscreen`, `exitFullscreen`, `requestPictureInPicture`, `exitPictureInPicture`, `removeAllRanges`, `selectText`, `setSelectionRange`, `setRangeText`, `setScheme`, `setLocale`, `setMode`, `setRootFontSize`, `setPageZoom`, `setWindowOpacity`, `setWindowAlwaysOnTop`, `setWindowIgnoreMouseEvents`, `setBounds`, `setAspectRatio`, `showPicker`, `share`, `showFile`, `saveFile`,
`showOpenFilePicker`, `showDirectoryPicker`, `showSaveFilePicker`, `requestPermission`, `cancelReorder`, `scrollIntoView`, `scrollBy`, `showModal`, `showPopover`, `hidePopover`, `togglePopover`,
`hideWindow`, `startViewTransition`,
`haptic`, `postMessage`, `reload`, `relaunch`, `close`,
`observe`, `observeAttributes`, `observeError`, `observeFeedback`, `playSound`, `playSounds`, `stopSounds`, `setSounds`, `requestMIDIAccess`, `sendMIDI`, `startTrace_EXPERIMENTAL`, `stopTrace_EXPERIMENTAL`,
`preventDefault` ([keys](#keys); [pointer](#pointer): a window's `beforeunload`) and
`stopPropagation` ([events](#events)).

These appear only as action statements. They are not ordinary value-returning
functions. Some have dedicated compiler checks while others also rely on host
argument validation. Use the working implementation when selecting arguments:

| Operation | Starting point |
| --- | --- |
| `observe(name)`, `observe(name, Attributes(...), severity)`, `observeAttributes(Attributes(...))`, `observeError(message)`, `observeError(message, type)` or `observeFeedback(id, message[, rating[, min, max]][, Attributes(...)])`: optional Observe events, attributes merged into later events, error reports and user feedback. Feedback's attributes come last; a rating without a scale is on 0 to 10. Attributes use a shape constructor. Event names contain 1–256 characters and do not start with `expo.`; severity recognizes `trace`, `debug`, `info`, `warn`, `error` and `fatal`, defaulting to `info`. Declare the `observe` launch module and its project configuration to dispatch them. | [Observe configuration](../modules/observe/README.md), [compiler tests](../contract/cli/tests/it/observe_commands.rs) |
| `postMessage(text, target)`: ordered messages to a canvas by literal surface name, or string replies and host updates to a live iframe by `id` on Apple, Windows, Linux and both web executors; iframe targets may compute. Missing, ambiguous, replaced or navigation-revoked iframe targets are dropped without entering the canvas queue. A direct Apple iframe, a Windows or Linux iframe or a web iframe reports `close=` once when guest navigation revokes its message channel, including a reload of the same URL. To reopen the app’s original URL, put the iframe in `for mount in [generation] key=mount` and increment `generation` in its close action. The fresh mount can exchange messages after the guest announces it is ready. | LLP 1020 §11, [iframe fixture](../scripts/fixtures/iframe-post-messages.contract), [compiler tests](../contract/cli/tests/it/post_message.rs) |
| `navigate(id, url)`, `traverseHistory(id, delta)`, `reload(id)` or `reload(id, ignoreCache=true)`, `stopLoading(id)`: move the mounted `iframe` with that `id`, by the Navigation API's and WebDriver BiDi's names; bare `reload()` stays the development host's reboot. The frame reports with `navigate=`, `currententrychange=`, `navigatesuccess=` and `navigateerror=`, each with a `FrameNavigation` record as the action's optional last parameter. On Apple a frame with `partition=` is a top-level page in that partition's own storage (`persist:` names last across launches) and takes them all; an unpartitioned frame refuses the commands (`navigateerror`, `NotSupportedError`). Android keeps a `persist:` partition as a WebView profile where its WebView has profiles and a navigation listener (`exactPage().iframePartition` is then true), refuses every other partition (`navigateerror`, `NotSupportedError`), and there a kept partition takes the events and the commands as on Apple, but for `ignoreCache=true` (`NotSupportedError`: WebView has no reload from origin); a failed load shows Chromium's error page, and a document's title comes with its `navigatesuccess` (LLP 1020.002 §11). Linux has no frame navigation yet: each of `navigate`, `traverseHistory`, `reload(id)` and `stopLoading` fires the frame's `navigateerror` with `NotSupportedError`, `captureScreenshot` answers its `capture=` record with that error, and `openDevTools` writes a line to the journal. Windows gives the same answers, and Windows and Linux refuse every `partition`: the frame is not loaded, and its `navigateerror` says so (`NotSupportedError`). Android gives the same answers for a frame outside a kept partition, and to `captureScreenshot` and `openDevTools` for any frame. The web honours no `partition` (`exactPage().iframePartition` is false) and gives a same-origin frame what the browser lets a page see. A literal id no `iframe` carries is refused here; `partition` beside `sandbox` (`lower-iframe-partition-sandbox`), beside `message=` or a `postMessage` to it (`lower-iframe-partition-message`), or with a literal `src` that is not a web page (`lower-iframe-partition-src`) is refused. A partition is cleared with `clearSiteData` from `@exact/browser`: `send m = clearSiteData(partition=…, types=[…])`, or from data code `await clearSiteData({ partition, types })` once the Contract names the send (LLP 1133.002 D14); Android clears `"cookies"` or all of a partition (`"*"`), and refuses `"storage"` or `"cache"` without `"*"` (`NotSupportedError`). On Apple any frame that handles `newwindow=` asks for windows, with a `FrameNewWindow`: a `new-window` (`window.open` with features) from a partitioned frame has already opened as the platform's popup in the same partition; a `foreground-tab` or `background-tab` (`target=_blank`, ⌘-click), or a `new-window` from an unpartitioned frame (part of the app's page), opened nothing and is the app's; `download=` reports a download with a `FrameDownload`. Dialogs, file inputs, a download's destination and another app's scheme are the platform's sheets and panels, and `requests` under the agent (`dialog`, `open-file`, `save-file`). A guest's `window.print()` prints its own frame (a PDF frame the PDF's pages): on macOS the print panel, a sheet on the window, and the `print` request under the agent, for a web view's main frame or a PDF in a frame below it (another frame below it does not print: no public API prints it); the web prints as the browser does; iOS does not print yet. `captureScreenshot(id, "app:/tmp/shot.png")` writes a PNG of any frame's guest, and `clip=DOMRect(x=…, y=…, width=…, height=…)` a part of it in the guest's CSS pixels, as a pinch or pan leaves it; the frame answers with `capture=` and a `FrameCapture` (`path`, `width`, `height`, or `error` and `message`); a literal path outside `app:/data`, `app:/cache` and `app:/tmp` is refused here (`lower-frame-capture-path`); the web answers `NotSupportedError`. On Apple an unpartitioned, unsandboxed frame of a local PDF (`app:/` or `assets/`) shows it in PDFKit's `PDFView`, `#page=N` opening at that page. Data code that holds the grant `browser.automation` drives a partitioned frame with `@exact/browser-automation` (WebDriver BiDi's `evaluate`, `callFunction`, `addPreloadScript`, `performActions`, `handleUserPrompt`, `setDownloadBehavior`, `captureScreenshot`); while it drives one, the frame's dialogs fire `userpromptopened=` with a `FrameUserPrompt` instead of showing a sheet, until a person's input takes the frame back. On Android a kept partition takes `evaluate`, `callFunction` and `addPreloadScript`: a `sandbox` runs in a WebView execution world in the documents that start after the app first names it (`InvalidStateError` before), and without one a promise is not awaited and a preload script is refused (`NotSupportedError`, naming `sandbox`), since Exact puts nothing in the page's own world; input, prompts, downloads and pictures answer `NotSupportedError` there. `openDevTools(id)` opens the platform's inspector for a frame's guest, as Electron's `<webview>.openDevTools()`: on macOS Safari's Web Inspector in a window of its own (brought to the front when open), through WebKit's private `_inspector`; iOS makes the frame inspectable from a Mac's Safari › Develop; the web refuses it in the log | LLP 1020.002, [fixture](../scripts/fixtures/iframe-partition.contract), [windows](../scripts/fixtures/iframe-windows.contract) |
| `focus()`, `focus(id[, preventScroll=bool])`: bare `focus()` brings the session's window forward. `focus(id)` focuses the element. `preventScroll=true` (literal or computed boolean, only with an `id`) forwards HTML's `preventScroll` on the web and skips the command's scroll-into-view in ancestor scrollers and the page on native hosts; subsequent caret scrolling and software keyboard avoidance still apply. tvOS and watchOS refuse the option at build time; macOS native menus and unrealized offscreen iOS grouped rows refuse it in the journal without scrolling. | [Markdown Stress](../apps/markdown-stress/app.contract), [window command tests](../contract/cli/tests/it/window_commands.rs) |
| `format(id, command[, argument])`: a Markdown editor's toolbar command ([Markdown](#markdown-markup-format-select)) | [Markdown Stress](../apps/markdown-stress/app.contract) |
| `blur()`, `blur(id)` | [Messages](../apps/messages/app.contract), [keyboard-bar corpus](../contract/corpus/keyboard-bar.contract) |
| `selectText(...)` | No app fixture; the hosts' field selection, such as [`FieldSelections.swift`](../host/apple/Sources/ExactKit/FieldSelections.swift) |
| `setSelectionRange(id, start, end[, direction])`: a text field's or text's selection, by its `id` ([form controls](#form-controls-radio-inputevent-setselectionrange)) | [radios conformance](../host/web-js/conformance/radios.contract), [control tests](../contract/cli/tests/it/controls.rs) |
| `setRangeText(id, text[, start, end[, selectionMode]])`: a field's range replacement, one `input`, preserve selection by default; one undo step on macOS, focused iOS fields and the Markdown editor ([form controls](#form-controls-radio-inputevent-setselectionrange)) | [Chrome comparison](../host/web/tests/field-range.test.mjs) |
| `copyText(text)` | [Messages](../apps/messages/app.contract) |
| `startTrace_EXPERIMENTAL()`, `stopTrace_EXPERIMENTAL()`: experimental, so named while the trace's fields may still change; a recording of each UI update UIKit makes, observed without asking for one or for a frame rate (iOS and tvOS 18 and later), elsewhere of each display-link callback, from which it estimates the frames the display showed again, from an app's own control and in any build, a production one included; `stopTrace_EXPERIMENTAL()` puts the trace on the clipboard as compact JSON and in a `trace-recording-*.json` file in the app's temporary directory; `stopTrace_EXPERIMENTAL(maxBytes)` copies it cut to that many bytes (its totals and scroll segments as rows, then the frames late the longest first, as many as fit), for a conversation that limits a message (a budget too small for its totals gets a note naming the size that fits them; that note can exceed the requested budget), and still saves the whole trace. On iOS it splits each scroll a person makes of an element's scroller, a route's page or the document into its drag and its glide, with its frame rate and delay relative to the display’s fastest rate; a Mac recording follows no scroller. It lists each late frame with its cause, its scroll offset, its update's phases, the main thread's busy time, its overrun and commit time, batches and host phases; [Frame trace fields](#frame-trace-fields) says what each field means. Apple hosts (tvOS, with no clipboard, only saves the file); the web and Linux refuse it in the journal | [`TraceRecording.swift`](../host/apple/Sources/ExactKit/TraceRecording.swift) |
| `openURL(url[, id][, target="_self" \| "_blank"])`: an absolute `http`, `https`, `mailto` or `tel` URL, or one of a scheme app.json's `open_url.schemes` declares (`"open_url": {"schemes": ["vscode", "zed"]}`, an editor's deep link), opened by whatever the system registered for it; the web's JS target, Android, macOS and iOS open declared schemes and journal one nothing could open. On the web the browser asks first. Under the agent these hosts journal the declared scheme instead (`openURL vscode: …`). With `target="_self"` (literal `"_self"` or `"_blank"`, default `"_blank"`), the web hosts accept only an absolute `http` or `https` URL and navigate the current tab via `location.assign` so Back returns to the app (for post-fetch redirects such as hosted checkouts or SAML/OAuth hand-backs; sign-in uses `@exact/oauth` / `openAuthSession`), and under the agent journal target and origin only (`openURL _self <origin> …`) without navigating; native hosts ignore `target` and open via the system handler as today. Under the agent an `http` or `https` URL with the default `"_blank"` opens in the driver's browser on the web, in a tab the drive does not control, while macOS and iOS journal it and open nothing, so a test cannot go on in the opened page. `openURL(url, id)` also says whether it opened, as Electron's `shell.openExternal` does: `change` at the element `id` names hears `opened` when the system took the URL, or `failed` when it was refused or nothing could open it (no app registered for its scheme, a host with no browser). On the web, with `"_blank"`, the browser does not say whether it opened the tab (a `noopener` open returns null either way), and its pop-up blocker opens one only inside a press ([transient activation](https://html.spec.whatwg.org/multipage/interaction.html#transient-activation)). So asked for an answer, the web opens the URL only inside a press and answers `opened`; outside one it opens nothing, journals it and answers `failed`, and an action that awaited a request can then offer a link the person presses, or use `target="_self"`. Unasked, the browser decides. Where the agent's drive journals an open instead, macOS answers whether an app is registered for the URL and the other hosts answer `opened`. A link's `href` of a declared scheme opens on macOS and iOS, which hand followed links to `openURL`; Android and the web keep inline links to the four ordinary schemes. `file`, `javascript`, `data` and the other schemes that run or read content cannot be declared. Any other scheme is refused in the journal (LLP 1133.000 §2) | No Contract fixture; the hosts' dispatch, such as [`host/web-js/commands.js`](../host/web-js/commands.js), [`OpenURL.swift`](../host/apple/Sources/ExactKit/OpenURL.swift) |
| `setScheme(scheme)`: the app's scheme, `"light"`, `"dark"` or `"system"` (follow the system's appearance) | [Caltrain](../apps/caltrain/app.contract), [Markdown](../apps/markdown/app.contract) |
| `setLocale(tag)`: the language the app's strings read, over the host's locale: `t(…)` texts, `lang`, `exactPage().lang` and `exactTime().resolvedLocale` follow the table `tag` resolves to, by the lookup the host's locale takes (`"de-AT"`, then `"de"`, then the base); `dir` and `exactPage().dir` follow that table's script direction except where the host fixes its process direction at launch (such as macOS, where `NSApp.userInterfaceLayoutDirection` stands). `exactTime().locale` and `formatLocale` stay the device's. The choice is kept across launches and applies before the first frame of the next; `setLocale("")` forgets it and follows the host's locale. A literal tag is checked here (`type-set-locale`), a computed one in the log when it runs; an app with no strings tables is refused (`type-strings-missing`) | [strings tests](../contract/cli/tests/it/strings.rs) |
| `setMode(axis, value)`: sets one of the window's app modes, an axis of the app's design (`app.forma`) to one of its values, as `setMode("dark-style", "dim")`; a subtree pins its own with `-exact-mode` (LLP 1121 D5) | [Forma recipe](recipes/forma.md), [compiler tests](../contract/cli/tests/it/forma.rs) |
| `setRootFontSize(px)`, `setRootFontSize("125%")`, `setRootFontSize("medium")`: CSS's `:root { font-size }`, the root font size every `rem` follows, in px above 0, laid out in the action's own commit; `px` lengths stay. It stands over the host's own size (the browser's setting, iOS Dynamic Type, 16 on macOS and Linux), as an author's `html { font-size: 20px }` stands over a browser's font-size setting, and `"medium"` hands the size back to the host. A percentage (CSS's number syntax, above 0) is that share of the host's size and follows it as the host's changes (LLP 1121 D6). A literal of 0 or less is refused here, a computed one in the log when it runs. Not kept across a launch: set it again from a mount task (LLP 1069.000 D3) | [rem tests](../contract/cli/tests/it/rem.rs) |
| `setPageZoom(factor)`: the window's page zoom, as View ▸ Zoom In sets it and Electron's `webContents.setZoomFactor`: a CSS px is `factor` points, so the viewport, media queries, `px` and `rem` all follow; `setPageZoom(1)` is Actual Size, and a factor is clamped to 0.25–5. For an app whose own ⌘0, ⌘= and ⌘- commands keep their own steps ([The Mac's menu bar](#keys)). The Mac's; iOS, Linux, Windows and the web refuse it in the journal (LLP 1021 §5.3.1) | [`PageZoomMacTests`](../host/apple/tests/ExactKitTests/PageZoomMacTests.swift) |
| `requestFullscreen()` asks the session's window (or document root on the web) to enter full screen. On Windows the borderless window uses the entire current monitor, including the taskbar area. On macOS the window takes its own full-screen space, as ⌃⌘F and the green button give it; a window AppKit keeps out of full screen (a panel, or any window of an accessory app such as a drive's or a menu-bar app) refuses entry in the journal. On desktop Linux (Wayland or X11) the window asks the compositor or window manager for borderless full screen (Wayland updates `exactViewport().fullscreen` once the compositor confirms it; X11 reports the requested state at once). On the web (both JS and wasm targets) bare `requestFullscreen()` calls `document.documentElement.requestFullscreen()`, requiring transient user activation and journaling any unavailability or rejection without flipping `exactViewport().fullscreen`. Hidden or minimized windows and iOS, tvOS, Android, headless and DRM hosts refuse bare entry in the journal. `requestFullscreen(id)` takes one string and keeps the video's element-level full screen where supported (LLP 1042 §3). `exitFullscreen()` restores the previous window frame and state on Windows, leaves the session's full-screen space on macOS, asks the compositor/WM to leave full screen on desktop Linux, and calls `document.exitFullscreen()` on the web. On Windows and desktop Linux, an exit requested while the window is minimized restores the frame once the window returns (on Windows, also while hidden). On macOS a command that would reverse a transition still animating is refused in the journal, as AppKit ignores ⌃⌘F then. Repeated entry or exit is a no-op (LLP 1069.010). | [window command tests](../contract/cli/tests/it/window_commands.rs), [`WindowCommandsMacTests`](../host/apple/tests/ExactKitTests/WindowCommandsMacTests.swift) |
| `setWindowOpacity(opacity[, duration])` draws the macOS session's window at an opacity from 0 (unseen, still key and still hearing keys) to 1 (`NSWindow.alphaValue`). It can take a fade duration in milliseconds. A literal opacity outside 0–1 is refused (`type-window-opacity`). Other hosts refuse the command in the journal (LLP 1069.010). | [`WindowCommandsMacTests`](../host/apple/tests/ExactKitTests/WindowCommandsMacTests.swift) |
| `setWindowAlwaysOnTop(flag)`, `setWindowIgnoreMouseEvents(flag)`: one boolean each (`type-window-flag`). The session's window floats above ordinary windows on the current Space, or passes clicks to the window underneath. The Mac's; every other host refuses them in the journal | [floating window recipe](recipes/floating-window.md), [window command tests](../contract/cli/tests/it/window_commands.rs) |
| `setBounds(bounds[, animate])`, `setAspectRatio(ratio)`: the session's window takes the outer frame a `DOMRect` gives, in one step or, with `true`, animated (`type-window-bounds`), and keeps its content to a width-to-height ratio, which 0 unlocks (`type-window-aspect`). Supported on macOS, Windows and desktop Linux (Wayland resizes and journals a positioning refusal); every other host refuses them in the journal | [window bounds recipe](recipes/window-bounds.md), [window command tests](../contract/cli/tests/it/window_commands.rs) |
| `hideWindow()`: the session's window put away with the app still running, as Electron's `BrowserWindow.hide`, for a menu-bar utility whose window goes once its work is done. On the Mac it is what the person's ⌘W does under `host.macos.window.keepRunning` or while a status item is placed: the window is ordered out, its session kept, `exactPage().visibilityState` reads `hidden` and `persisted` `true`, and the next bare `focus()`, Dock click or status-item press shows it as a restore (`restores`). Where the app would end without its window (neither, or a `navigate-new` app), it is refused in the journal and the window stays; `close()` still closes the window and ends the app. On Windows and Linux desktop windows (Wayland, and X11 checked under Xvfb) it is what the close button does under `host.windows.window.keepRunning` / `host.linux.window.keepRunning`, and refused in the journal without it. iOS, Android, DRM/headless Linux, and the web refuse it in the journal (LLP 1133.025 D4) | [window command tests](../contract/cli/tests/it/window_commands.rs), [`WindowCommandsMacTests`](../host/apple/tests/ExactKitTests/WindowCommandsMacTests.swift) |
| `startViewTransition()`: the action's commit cross-fades the whole window from how it looked before, as the web's `document.startViewTransition()` with the root's default animation, over 0.25 s. It takes no argument (`type-view-transition`). For a change that replaces most of the screen with no route of its own, such as a switch of the app's whole data set. The commit's own pushes and pops land without their own animation; a sheet or dialog it opens presents with its own. iOS runs `UIView.transition(with: window, options: .transitionCrossDissolve)`; a sheet the commit closes, or a dialog it closes with `close(id)`, slides out while what is beneath it cross-fades, and one that stays fades with the window. The Mac fades the window's content. iOS and the Mac fade under reduced motion too. The web (exact-web-js) runs the commit's tree update inside `document.startViewTransition`. It cuts under reduced motion or when a cancellable event is waiting for a mutation's `then` to run. The painted hosts (Linux, Android, Windows) draw the window's last frame over the commit and fade it out with CSS `ease`, the old look's share and the new look's adding up as the web's two images do; there the commit's own push or pop lands at once, a sheet keeps its own motion under the fade, and a plan that names `startViewTransition` keeps a drawing of each frame it shows to fade from. They cut under reduced motion, with a journal line, as the web does. The wasm web host cuts, with a journal line (LLP 1013.003) | [window command tests](../contract/cli/tests/it/window_commands.rs), [`ViewTransitionIOSTests`](../host/apple/tests/ExactKitTests/ViewTransitionIOSTests.swift), [`ViewTransitionMacTests`](../host/apple/tests/ExactKitTests/ViewTransitionMacTests.swift), [window transition test](../host/web-js/window-transition.test.mjs) |

## Files, scrolling, popovers, and media commands

| Operation | Starting point |
| --- | --- |
| `share(title=, text=, url=, files=)`: the system share sheet by the Web Share API's names, at least one of `text`, `url` and `files`, each its own item of the sheet (pass a picture alone to share only it, as a Share Card button does; `contract vocab share`); `url` absolute `http(s)`. `files=` lists `app:/` files, each behind the app's `fs.read` grant (on Apple a regular file of at most 64 MB, reached through no symbolic link), and `"#id"` entries: a PNG of that element as it is drawn now, at the display's scale, named by the share's `title` (else by the id) (iOS and macOS; the web refuses it, `share: refused: a picture of an element is not available on the web`, and Android refuses it, though it shares `app:/` files; Linux refuses files). A literal `#id` no element carries is refused here (`lower-share-picture`), a missing one at run time in the journal. Offer it where `exactPage()`'s `canShareFiles` and `canSharePictures` hold (LLP 1125 D12). The outcome is a journal line. A file the app opens as a database is not one to share: on Apple and Android the host opens and closes the file, which drops SQLite's locks on it ([How To Corrupt An SQLite Database File, §2.2](https://sqlite.org/howtocorrupt.html#_posix_advisory_locks_canceled_by_a_separate_thread_doing_close_)); share a copy made with `storage.fs` while the database is closed, or an export of its rows | [share corpus](../contract/corpus/share.contract), [Metronome](../apps/metronome/app.contract) |
| `showPicker(id)`, export `saveFile(id, from, suggestedName)`: the host copies the `app:/` file `from` to where the person chooses; `change` at `id` carries the chosen name, `cancel` a dismissal. As for `share`, a file the app opens as a database is not one to save: on Apple the copy's open and close drop SQLite's locks on it. `saveFile(id, text=…, suggestedName=…)` saves the text itself (UTF-8), no file written first and no grant, so "export what's on screen" is one press | [picker tests](../contract/cli/tests/it/picker.rs), [Fieldnotes](../apps/fieldnotes/app.contract), [Linux's save tests](../host/painted/src/presenter/save_tests.rs) |
| `showFile(path, title=)`: opens an `app:/` file, behind the app's `fs.read` grant, in the platform's file viewer; `title=` is optional and defaults to the file's name. `contract vocab showFile` says what each host opens it in, which types can open in a tab on the web, where the rest download, and which hosts refuse it (LLP 1069.012) | [compiler tests](../contract/cli/tests/it/show_file.rs) |
| `showOpenFilePicker(id[, multiple])` | [file-picker corpus](../contract/corpus/file-pickers.contract) |
| `showDirectoryPicker(id)` | Same corpus |
| `showSaveFilePicker(id, suggestedName)` | Same corpus |
| `apple.message=` on the three document pickers takes a string expression, for example `showDirectoryPicker("folder", apple.message=t("choose-project"))`. macOS shows it above the file list. The iOS picker has no message line and other hosts ignore the option. | [picker tests](../contract/cli/tests/it/picker.rs) |
| `startIn=` on the three pickers and `saveFile`: where the panel opens, the File System Access API's option. A well-known folder, `"desktop"`, `"documents"`, `"downloads"`, `"music"`, `"pictures"`, `"videos"` or `"screenshots"`, or a `doc:/` path the person chose earlier (its folder, or a chosen file's folder). A literal outside the names fails the build (`type-file-picker-argument`, `type-save-file-argument`); at run time a value that is neither, or a handle the session does not hold, is journalled (`<command>: startIn: refused: …`) and the panel opens where it would. macOS opens the folder each time, Linux's portal and Chromium likewise (Chromium's `screenshots` is `pictures`), and iOS opens a handle's folder and ignores a name (LLP 1173 D2) | Same corpus, [picker tests](../contract/cli/tests/it/picker.rs) |
| `requestPermission(id, path, mode)`: a kept document's access asked for again, `mode` `"read"` or `"readwrite"`, from a press (the web asks the browser under its activation; a native host answers `granted` for a document that resolves); `change` at `id` hears `granted` or `denied` ([documents kept across launches](reference.md#documents-the-person-chose-doc)) | No app fixture; [the web's kept documents test](../host/web/documents-kept.test.mjs) |
| `cancelReorder(id)` cancels an active reorder from the list with that string id. The ghost springs home, the previews close, and the list receives no `reorderdrop`. With no active reorder from that list, or while a sent drop awaits its answer, the command does nothing. | LLP 1094 D8 |
| `scrollIntoView(id, block=, inline=, behavior=)`: `Element.scrollIntoView()` on any element by its `id` (a string, dynamic as `focus`'s): every scroll container above it, innermost first, then the page, align it by the web's `ScrollIntoViewOptions` (`block` default `start`, `inline` `nearest`). `scrollIntoView(listId, key, …, row=, offset=)` reveals a virtualized list's row by key. The command evaluates the string `listId` once at runtime. A literal `listId` that no `list virtualized=true` in the view can carry is refused at build (`type-scroll-into-view`); the list is looked for outside every virtualized list's rows, or with `row=` in an outer one's row. A computed `listId` that names no list, or a missing key, leaves every scroller in place and records `refused` in the journal and `state.scrollIntoView` (LLP 1070.000). macOS, iOS and tvOS animate the element form with the platform's scroll animation unless `behavior="instant"` (LLP 1115.000 D8.4), landing immediately under reduced motion; `scrollend` comes once the animation ends. Linux and Android glide the element form the same way while the display owns the clock, and land it at once under the agent's (LLP 1070.000 §14). Either form owns its scrollers until it settles: `scrollFollowEnd` moves nothing meanwhile, and follows afterwards only where it rests at the end (LLP 1070.000 §15) | [collection tests](../contract/cli/tests/it/collection_into_view.rs) |
| `scrollBy(x, y)` scrolls the current window's document viewport (`Window.scrollBy`). `scrollBy(id, x, y)` scrolls the container with that `id` (`Element.scrollBy`). Both take CSS pixels and clamp to the available travel, so zero travel moves zero with no refusal (in a terminal, a row is 16 px and a column is 8 px). Both web targets (JS and wasm), painted hosts (Linux, Android, Windows), and Apple graphical hosts (macOS, iOS, tvOS) run both forms. The terminal and watchOS refuse `scrollBy(x, y)` at compile time (`lower-scroll-by-host`); watchOS also refuses it in `exact-bake`, and the terminal refuses it at boot. On the web `scrollBy(x, y)` neither follows nor releases a `scroll document` with `scrollFollowEnd` (LLP 1010 §6.5, LLP 1101.004 R3). The terminal runs `scrollBy(id, x, y)`. | [the LLP terminal reader](../apps/llp/terminal.contract), [`reading.rs`](../host/terminal/tests/it/reading.rs), [document scroll tests](../host/web-js/document-scroll.test.mjs), [wasm document scroll tests](../host/web/tests/wasm-document-scroll.test.mjs), [Apple document scroll tests](../host/apple/tests/ExactKitTests/DocumentScrollByTests.swift) |
| `showPopover(id, source="trigger")`, `hidePopover(id)`, `togglePopover(id, source="trigger")`: HTML's methods by element id. `popover` takes HTML's four values — `""` (same as `"auto"`), `"auto"`, `"hint"`, or `"manual"`. The compiler refuses (`lower-attr-value`) another word, compared by exact spelling (so `"Hint"` is refused), written as a string literal (including a template whose interpolations fold to a constant before this check runs, such as `` `bogus` `` or `` `bo${tail()}` `` when `tail()` returns a constant), as a string literal among the attribute expression's result leaves (arms of `?:` or `match`, an ascription, a read `let`, or the result leaves of a `some(…)` leaf), or as a member when the expression's inferred type is an `enum` or `option<enum>`. A `popover` word the compiler reaches only through a name (a `derive`, a `fn` call, a binding, a runtime-interpolated template, or an enum a conditional widens to `string`), or as an `enum` or `option<enum>` member in a component nothing uses, is not checked at build; at run time on every host, HTML's four keywords match ASCII case-insensitively (so a runtime string `"Hint"` acts as `"hint"`) and words that match none of the four fall back to `"manual"` (HTML's invalid value default). Showing a `"hint"` hides open hints that are not its ancestors (those that hold it or its source) along with any `"auto"` popovers opened from inside a dismissed hint, leaving independent `"auto"` popovers (such as an open menu or select list) open; showing an `"auto"` popover hides open hints that are not its ancestors (when opened from inside a hint, it keeps its ancestor hints open and stacks with them) and leaves `"manual"` popovers open. On Apple hosts a `"hint"` is drawn in the window it was shown in (never as `NSPopover`, `NSMenu`, `UIMenu` or an alert) and takes no keyboard focus unless a descendant has `autofocus`. On macOS a menu-shaped `"manual"` popover is still an `NSMenu`, which Escape and a press outside close, and an alert-shaped one's cancel still answers Escape; a runtime word that is none of the four is never an `NSMenu` or `UIMenu`, and on iOS/tvOS never becomes a `UIAlertController`, while on macOS its alert's cancel answers no Escape. Both `"auto"` and `"hint"` light dismiss on a press outside and close on Escape (a browser without `"hint"` shows it as `"manual"`). On Android, a shell menu or select list opens in a focusable, touch-modal `PopupWindow` stacked above the activity canvas, so a `"hint"` that overlaps the popup is drawn behind it, and a touch outside the popup (including on a hint drawn beside it) reaches nothing of the page: it dismisses a menu or a select's own list, and does nothing at the list of a `<select>` shown in the `"manual"` state, so the page beside that list takes no touch or text until an option is chosen or `hidePopover` closes it. System Back and hardware Escape dismiss a newer hint first; at a manual select's list, Back then goes to the page. `popover=(expanded ? some("manual") : none)` adds or removes that property on the same node; removing it closes the top layer and restores inline placement. `source=` is optional and explicit; it need not carry `popovertarget`, and the key handler's node is not inferred. Repeated show/hide is a no-op. Visibility changes immediately in command order, including hide then show during native dismissal. Bad targets or sources are refused in the journal. A popover's `toggle=changed` action may take `e: ToggleEvent`, with `oldState` and `newState` (`"open"` or `"closed"`); events follow logical visibility, coalescing changes in one turn. Without a source the popover has no invoker. A following `focus(id)` in the opening action selects a native menu row on macOS and windowed Linux; AppKit refuses changing the highlight once native tracking begins. A navigation-bar item's pull-down on iOS reports `open` as UIKit reads its rows, and `closed` at a pick, at a touch on the app's own views outside it, at `hidePopover` or another auto popover's showing, which dismiss it, and when its button leaves the bar; a close by a hardware keyboard's Escape or VoiceOver's escape gesture is reported only when the next pull-down opens, and the others as UIKit begins to dismiss the menu, not when it is gone (expo/exact#1462). A macOS toolbar or status item's menu reports both edges as AppKit tracks it. Linux, windowed or headless, and Windows present popovers, menus and confirmations over the page in the app's window. | LLP 1021 |
| `showModal(id)`, `close(id)`: `HTMLDialogElement.showModal()` and `close()` on a dialog by its `id`, from an action (bare `close()` is the window's). The terminal takes them (LLP 1101.001 P5); iOS presents a `dialog` or `role="alertdialog"` popover by its id as its confirmation (an alert or action sheet, with no invoker) and any other `dialog` as a sheet as tall as its content (LLP 1115.000 D11.5), the web shows the dialog (or the alertdialog popover), macOS the dialog in its top layer, or a `role="alertdialog"` one in the alert's shape as `NSAlert`, a sheet on the window (LLP 1115 D6, LLP 1115.000 D7.6). A `dialog`'s `id` names one mounted dialog (LLP 1021): the compiler refuses (`lower-duplicate-id`) a literal `dialog` `id` that can be mounted twice at once — two non-exclusive dialogs after component expansion, or one under a `for` (such as a tab's stack). Give each dialog its own `id` (a prop on a component, or ``id=`edit-${e.id}` `` under a `for`) or move it out of the repetition; computed `id`s are never refused, and where two mounted elements end up with one, every host takes the first in tree order, as `document.getElementById` does, and the action journals the `id` | [the harness](../apps/harness/terminal.contract), [the native fixture](../apps/native-fixture/app.contract) (`askClear`) |
| `fastSeek(id, seconds)`, `load(id)`: a `video` or `audio`, by HTML's method names (LLP 1042 §3). `fastSeek` seeks each time it runs, where a bound `currentTime` seeks only when its value changes; every host seeks to the exact time, which HTML's approximate-for-speed allows. `load` loads the source again, as a changed `src` does: the bound `currentTime` waits for its metadata and a bound `paused` false plays | [media tests](../contract/cli/tests/it/media.rs), [media conformance plan](../host/web-js/conformance/media.contract) |
| `requestPictureInPicture(id)`, `exitPictureInPicture()`: the `image` with that `id` floats in the platform's picture-in-picture window, which shows each picture its `src` names next, live (HTML has it only on `video`; this stands for the canvas `captureStream()` and hidden video a page builds). The image hears `enterpictureinpicture`, `leavepictureinpicture` (the person closed the window, or `exitPictureInPicture()`), and `pictureinpictureerror` with the reason when the request fails, as HTML's promise rejects; an image that leaves the document closes it with no event. One image floats in that window at a time, so `exitPictureInPicture()` takes no id, as HTML's `document.exitPictureInPicture()`. macOS (AVKit's sample-buffer source) and the web's JS target (`captureStream()` into `requestPictureInPicture()`) float it; iOS, tvOS, the wasm target, Linux and Windows refuse it in the journal and with the event. `requestPictureInPicture(id, presentation="window", title=…, width=…, height=…)` asks for a window Exact draws instead, by name as `scrollIntoView` takes its options: `"window"` a browser's picture-in-picture window as Chromium draws it on the Mac (bottom right, its title, Minimize, Back to tab and Close shown while the pointer moves over it), `"panel"` a floating panel with the platform's title bar, one per image beside the picture-in-picture window, which `exitPictureInPicture()` leaves open (LLP 1042 §9.2); `title`, `width` and `height` go only with `presentation`. The web shows either in Document Picture-in-Picture's window where the browser has it, else floats the default way; iOS and tvOS refuse it. The agent reads each window in `tree` (`pictureInPicture` on its image's row), presses it with `tap <image> pictureinpicture minimize\|back\|close\|hover` and pictures it with `screenshot <png> window pictureinpicture [<image>]` | LLP 1042 §9 and §9.1, [compiler tests](../contract/cli/tests/it/picture_in_picture.rs), [web test](../host/web-js/picture-in-picture.test.mjs), [window tests](../host/apple/Tests/ExactKitTests/PictureInPictureWindowMacTests.swift) |
| `deliveryCheck`, `deliveryActivate` | [delivery corpus](../contract/corpus/delivery.contract) |
| `playSound(src, at=, gain=, group=, playbackRate=, pan=)`: a new voice of a declared sound (a literal `src` must be declared, `type-sound-undeclared`), starting at `at` on the runner's clock (`performanceNow()`'s milliseconds; the past and the default are the commit's time), at a linear `gain` 0–1 (default 1; a literal outside is refused, a computed one clamped), in a `group` that is monophonic by start time, read at `playbackRate` 0.25–4 (default 1; pitch and length move together, so the voice lasts its file's length divided by it) and placed at `pan` −1 to 1 (default 0, centred; Web Audio's equal-power `StereoPannerNode`), each refused as a literal outside its range and clamped when computed, as `gain` is (LLP 1125 D10). `playSounds(hits)`: one voice per item of a list of a shape whose fields are, in order, `src: string`, `at: number`, `gain: number`, `group: string`, then optionally `playbackRate: number` and then `pan: number`. `stopSounds()`, `stopSounds(group=)`: what sounds stops, what waits is cancelled. `setSounds(group=, gain=, playbackRate=, pan=, ramp=)`: what sounds and waits (in `group` when given; a sequence's next steps keep theirs) moves to each value given, at least one of the three, ranges and clamping as `playSound`'s, linearly over `ramp` ms from the commit's time (default 20, a literal below 0 refused, a computed one clamped); one not yet started, or made by the same commit, takes them outright (LLP 1096 D14). The runner keeps the voice table (`state sounds`); the web and Apple play it, Linux and Windows keep the record (LLP 1096) | [sound tests](../contract/cli/tests/it/sound.rs), [sounds conformance](../host/web-js/conformance/sounds/app.contract) |
| `requestMIDIAccess()`, `sendMIDI(output, data, at=)`: ask for the MIDI ports `exactMIDI()` answers; send whole MIDI 1.0 messages to an output by `id` at `at` on the runner's clock. The runner keeps the queue (`state midi`); a host hands each message to its output 50 ms before it is due ([MIDI](#midi-exactmidi-sendmidi-midimessage), LLP 1125 D6, D7) | [MIDI tests](../contract/cli/tests/it/midi.rs), [MIDI conformance](../host/web-js/conformance/midi/app.contract), [Metronome](../apps/metronome/app.contract) |

Derive a viewer's full-screen state from the host's `fullscreen` flag on
`exactViewport()`, which on X11 is the requested state. On Windows and in
desktop Linux windows on Wayland the new mode, `fullscreen` flag, viewport size
and display scale (and on Windows, the title-bar area) take effect together; an
X11 window may commit the mode and `fullscreen` flag before the window manager
resizes it, and its new size after; in the windows Exact's Mac app opens, the
mode, `fullscreen` flag, size and title-bar area do; on the web, `fullscreen`
tracks root `fullscreenchange`.

```contract
shape Viewport
  fullscreen: bool
component App
  resource viewport = exactViewport() as shape Viewport
  derive full = viewport.fullscreen
  action toggle
    if full
      exitFullscreen()
    else
      requestFullscreen()
  action shortcut(key: string, event: KeyboardEvent)
    if key == "f" and not event.repeat
      toggle()
  view
    column key=shortcut
      button press=toggle testId="f"
        text (full ? "Exit Full Screen" : "Full Screen")
```

The Windows agent reads the same bit at `state.windows[].fullScreen` with
`EXACT_DISPLAY=window bun exact.mjs agent windows` from the app directory.
That drive follows the native window's size and display scale, refusing
`tap resize` and mismatched `prefer display-scale`. A Mac drive's app is an
accessory, so it takes no focus (LLP 1012), and AppKit gives an accessory's
windows no full screen: there the journal says `requestFullscreen refused: the
app is an accessory …`. Run the app itself (`bun exact.mjs mac --run`) to see
its window enter full screen.

The web (its JS target) and the Apple hosts carry every command whose row above
does not say otherwise. The
headless Linux host has no browser, clipboard, editor or dev menu: its
`openURL`, `copyText`, `format`, `reload`, `close`, `fastSeek` and `load` are
journaled as unsupported there (it has no media player), and `haptic` does nothing. Its `selectText` focuses the field
with its whole text selected, which the next typed key or Backspace replaces.
In a Wayland or X11 window, Linux hands `openURL` and a link out to the desktop's
handler for the scheme, as a GTK app does: `gio open`, else `xdg-open` where
GLib's tools are not installed. On Wayland the handler takes an activation
token from the window, so the compositor lets the browser come to the front; a
handler GIO starts over D-Bus (GNOME Web, for one) gets none, and may open
without coming forward. `openURL(url, id)` hears `failed` when neither program
is installed. Otherwise it hears `gio`'s answer when `gio` exits, which it does
once the handler has started: `opened`, or `failed` when it could not open the
URL (no application is registered for its scheme). `xdg-open` is answered
`opened` as it starts, since outside a desktop environment it knows it runs the
browser itself until the browser is closed.
On Android the same host has the platform behind it (LLP 1115.001 D5): `openURL` and a
link out open the browser, the mail app or the dialer. `openURL` also opens declared schemes. `copyText` writes the clipboard,
`haptic` and `-exact-press-haptic` play, and `share` shows the Sharesheet; notifications
and the pickers are still refused there.
iOS closes no window either: its `close` is journaled as unsupported. On the web,
`reload()` is the page's own reload, and `deliveryCheck` and
`deliveryActivate` find nothing (a web build has no update store; the page is
the newest root).

`relaunch()` takes no arguments. In the standalone macOS app it asks the same
`beforeunload` handlers as Quit, waits for pending storage and each native
module's quit work (`willQuit`) for up to five seconds in all, destroys the sessions, then starts the same executable with the same arguments
and environment after the old process exits. A cancelled quit cancels the relaunch.
It works without the development menu. iOS/tvOS and Linux refuse it in the journal;
the web reloads the page, with the browser's usual storage and unload rules.
Native agent sessions refuse it explicitly: start another drive on the same
`--storage` instead. `reload()` and update activation keep their existing lifecycles.

Element-targeted commands use `id`, not `testId`. File pickers publish handles
through the target's `change` event; cancellation uses `cancel`. Permissions,
accepted file types, app identity, and platform support remain part of the app
integration. A recognized command name alone does not prove those prerequisites.

## Popover `position-area`

On an element with `popover`, `position-area` places the popover against its
implicit anchor (the invoker that opened it; `anchor-name` and `position-anchor`
are not implemented). Exact admits `none`, `center`, twenty physical areas
(`top`, `bottom`, `left`, `right`, their `span-*` forms, and the four
`top|bottom left|right` corners), and their twenty logical twins
(`block-start`, `block-end`, `inline-start`, `inline-end`, and their `span-`
forms).

Keywords are ASCII case-insensitive and may be separated by CSS whitespace.
Logical areas resolve against the document's writing `direction` (the top-layer
initial containing block, CSS Anchor Positioning 1 §3.1): changing only the
popover's own `direction` does not move a plain logical area, and `left`/`right`
stay physical. The web emits the logical keywords as CSS. Native hosts and the
terminal resolve them through the kernel before placement; painted platform
menus (Windows overlays and Android popup windows) keep platform placement for
every `position-area`, physical or logical.
`lower-css-position-area` refuses `position-area` on non-popovers and refuses by
name `x-*`/`y-*` (no `writing-mode`), `self-*`, bare `start`/`end`, logical
spellings whose grid region has no admitted physical twin (such as
`span-inline-end` alone or `inline-end center`), and reordered spellings.

### Literal popover anchor insets

On a viewport-fixed element with `popover`, write literal `anchor(top)`,
`anchor(bottom)`, or `anchor(center)` in `top` or `bottom`. The element passed
as `source=` when the popover opens supplies the implicit anchor, including
laid-out fragments under a clip or with `visibility="hidden"`. Accompanying
insets must be plain lengths or unset (including the winning longhands of an
`inset` shorthand). Leave `position-area` unset.

`position-try-fallbacks="flip-block"` reflects the insets, queried edge, and
margins when the margin box overflows its inset-modified containing block;
`center` stays the centre. Use `margin-top` or `margin-bottom` for a gap that
follows the flip. Omitting `position-try-fallbacks` or writing `"none"` keeps
only the authored option.

A string literal or constant template (including one whose interpolations
substitute component parameters or pure functions, such as
`` top=`anchor(${side})` ``) is checked and lowered as that literal written in
its place; a terminal entry refuses it as `terminal-anchor-inset`.
An inline `enum<...>` parameter passed directly stays a computed inset, unset at
run time.

```contract
component App
  view
    column
      Card(pos="anchor(bottom)")
component Card
  props
    pos: string
  view
    column id="card" popover="auto" left=14 right=14 top=pos position-try-fallbacks="flip-block"
```

`lower-anchor-inset` names unsupported literal forms: `calc()` around
`anchor()`, inline-axis (`left`/`right`) and `inset` shorthand queries,
fallback arguments, percentages, logical sides, class, state, and media rules,
conditionals, queries outside the popover's own box,
positions other than `fixed`, and combinations with `position-area`. A computed
inset that evaluates to `anchor()` at run time is unset and journaled as
`popover-anchor-inset`. Both web targets (JS and wasm) place these insets
natively, and every graphical native host (iOS, tvOS, macOS, Linux, Windows,
and author-painted cards on Android) places a non-menu card with literal block
`anchor()` insets against a box or inline-run source (`best-effort` in
`contract vocab top`/`bottom`); terminal entries refuse them with
`terminal-anchor-inset`.

### Frame trace fields

`stopTrace_EXPERIMENTAL` writes its trace as data with no explanations; these are its fields. The compact copy writes the totals, segments and late frames as rows whose fields its `totalColumns`, `segmentColumns` and `lateColumns` name.

On iOS and tvOS 18 and later (not Mac Catalyst), with the session's view in a window scene, a recording's frames are the UI updates UIKit makes for it, seen by a passive `UIUpdateLink` that asks for no update and no frame rate, so a scroll runs at the rate the system gives it and a period at rest has no frames. Elsewhere they are the callbacks of a display link that asks for the display's full rate. A passive recording pauses while the app is inactive or its view is outside a window; the next active update starts a new timing baseline.

A frame is late by its gap or its commit alone. Presentation probe readings (`probe`, `screenLate`) remain diagnostic until qualified on a physical device: they make no frame late, and do not contribute to `lateFrames`, `hitchMs`, `hitchMsPerS` or `cause` (LLP 1144 D8).

| Field | Meaning |
|---|---|
| `source` | what the recording read: `ui-updates`, UI updates through a passive `UIUpdateLink`; `display-link`, the sampler's display-link callbacks (a Mac, a system before iOS or tvOS 18, or a view not yet in a window scene) |
| `t`, `from`, `to` | ms since the process started (the media clock): a UI update's expected presentation (`UIUpdateInfo.estimatedPresentationTime`), or a display-link callback's time |
| `interval` | ms between a frame's expected presentation and the one before's, or between a display-link callback and the one before |
| `period`, `periodMs` | the display's frame period in ms: for UI updates the fastest it runs (`maximumFramesPerSecond`), so a lower rate counts as missed frames; for a display link as the callback before announced it (`targetTimestamp − timestamp`). `periodMs` is the median |
| `hz`, `thermal` | a total's frames per second; the device's thermal state (`ProcessInfo.thermalState`) when the recording began and, when it changed, when it ended. A hot device and Low Power Mode (`lowPowerMode`) can lower a ProMotion display's rate |
| `phase` | `drag`: a finger moves the scroller (`isTracking` and `isDragging`); `glide`: it decelerates after release; `bounce`: it is past its content's edge; `moving`: it moves with no finger on it (an animation, the app's own scroll); `rest`: no scroll, and every frame on a Mac, which follows no scroller |
| `scroller` | the scroller a frame was read from: its node's test id, else `#` and its id, else `node` and the node's number, and `page` for the document's; a second scroller of one name is `name (2)` |
| `offset` | a late frame's or a motion row's scroller offset in points as its update committed it, along the scroller's axis (y, or x for a sideways one) |
| `missed` | frames the display showed again: `round(interval / period) − 1` |
| `quiet` | a gap between UI updates that owed no frame: no scroll continued through it, no batch was pending at its start, and the main thread was free for a period or more of it. A new batch or first scroll after rest does not owe earlier frames. It is not late, misses nothing, and counts one period of its total's `ms` |
| `cause` | what made a late frame late, by the part its `hitchMs` came from: `update`, its UI update's work ran past the completion deadline; `main`, the main thread was busy before the update began (its `start` longer than its `work`) or through all of a gap but one period; `rate`, a gap in which something moved, the main thread was free for a period or more of it, and UIKit made no update (the system's rate, as an animation at 80 Hz has, or the render server holding updates back). A display link's callback gap is `main`. `causes` counts them in a total |
| `start`, `events`, `links`, `work` | a UI update's phases (UIUpdateActionPhase.h), ms: from its `modelTime` to its event dispatch, which work the main thread was busy with before it delays (about 0.5 ms when nothing does); its touch and gesture handling; its display links' callbacks; and its work from event dispatch to the end of its last Core Animation commit, the three before it included. An update that dispatched low-latency events (Apple Pencil's) commits twice; a frame is kept as its update completes, after both. `meanWorkMs` and `maxWorkMs` are a total's |
| `overrun` | how late the frame's commit was, ms: for UI updates, past their completion deadline (`UIUpdateInfo.completionDeadlineTime`), which delays the frame's presentation; for a display link on iOS and tvOS 18 and later, the same, or, when larger, how late an update that sampled no frame committed since the frame before; elsewhere, how long past the frame's target the main thread's turn ran |
| `commit` | how long Core Animation's commit took, ms, the layout and drawing of the layers that needed it included: from the update's `beforeCATransactionCommit` to its `afterCATransactionCommit`, and its low-latency commit's too where it had one. `meanCommitMs` is a total's |
| `main` | ms of main-thread run-loop turns since the frame before: for UI updates, from the completion of the update before to the completion of this one |
| `own`, `ownMeanMs`, `ownMaxMs` | the recorder's own main-thread time in a UI update, ms, its probe's presentation included, and a total's mean and most |
| `batches`, `apply` | the app's batches applied in the frame, and the ms applying them took |
| `phases`, `unattributed` | main-thread ms by Exact host phase in the interval (`runtime` is waiting on the runner and the kernel's layout); `unattributed` is the rest: idle, UIKit's layout, the commit |
| `hatches` | per frame, ms in each hatch call; in the report, `not timed in a production build` where the bake installs no diagnostics |
| `phasesCoverage`, `coverage` | `partial` when the host phases or hatch calls kept no longer reach back over the whole frame |
| `hitchMs`, `hitchMsPerS` | delay relative to the display’s fastest rate, and that delay per second. This includes lower system cadence (`rate`) and is not Apple’s scroll hitch ratio. A frame counts once, by the larger of its callback gap beyond one period and its commit delay rounded up to a whole period; a gap right after a late commit of the frame's own UI update counts only what that commit's delay did not. Each late frame carries its own part as `hitchMs`. Presentation probe readings are diagnostic and excluded from this estimate. |
| `frames`, `ms`, `lateFrames`, `worstIntervalMs`, `meanMainMs`, `maxMainMs` | a total's frames, its length, its late frames (a gap that owed frames, or a commit past its deadline), its longest interval, and its main-thread time per frame, mean and most |
| `screenLate` | ms a frame reached the screen after UIKit expected it (`UIUpdateInfo.estimatedPresentationTime`), when over half a period, when the presentation probe heard it was `presented`: with UI updates, a recording keeps two transparent one-point Metal layers and, as each update for which a drawable of either is ready (cleared off the main thread) begins its commit, presents that drawable on its own; its `presentedTime` is when the composite holding it reached the screen. The simulator's Metal has no `presentedTime`: there the probe presents and hears nothing |
| `probe` | what the presentation probe said of a frame: `noDrawable`, no drawable was ready to present with it; `pending`, the probe had not heard of it when the recording stopped or the probe was removed (every frame, on the simulator); `zero`, its drawable's `presentedTime` was 0, as for a frame the render server skipped for a later one; `presented`, the probe heard when it reached the screen. In a total, how many frames had each, and `presentedLate` how many of those `presented` had a `screenLate` |
| `motion` | the motion series (LLP 1144 D8): each kept update in which a scroller was dragged, glided, bounced or moved, as rows of `columns` (`t`, `scroller`, `offset`, `phase`, `overrun`, `turnOverrun`): the newest 4,096 (about 34 s at 120 Hz) of the 36,000 frames a recording keeps, with `dropped` the number left out. A UI update's row is written as it completes, so its `offset` is the one that update committed and its `overrun` that update's last commit's, 0 on time. A frame not judged by an update's deadline (a display-link callback before iOS or tvOS 18, or before its view was in a window scene) has a null `overrun`: its `turnOverrun` holds how long past its target the main thread's turn ran, and its `offset` is the one the turn before committed. A drag's repeated offset is a finger held still. `stalls` holds the `t` of each stall candidate: a glide's update judged by its deadline and late by no measure, whose offset repeats the update before's, between steps of more than `pixel` (one device pixel, in points) and the offsets' rounding (0.01 pt) on either side, in consecutive updates of one scroller. A glide's slow end, an edge it stops at and a snap's settle step a pixel or less and are not candidates; whether the display showed a frame again is Instruments' display track's to say. A scroll with no phase flag (`moving`) is moving only where its offset changed, so an update in which it did not advance has no row and shows as rows more than a period apart. A copy to paste leaves the rows to the whole trace, saying so in `shown`; the compact copy says how many rows and candidates the whole trace has |
| `render` | on iOS and tvOS, what in the window costs the render server work of its own each frame it composites it, read once as the recording stops (`ms`, how long that took), counted as the scroll-feel recorder's render inventory counts it (`host/apple/feel/README.md`, "Render inventories"): `mounted`, the layers neither hidden nor transparent with their ancestors nor masked by an empty mask; `layers`, those whose bounds, clipped by their `masksToBounds` ancestors and the window, are not empty, and `bounds`, those clipped bounds summed in device pixels; `features`, the `[count, pixels]` of those layers with each feature that can need an offscreen pass: `mask`, `group` (group opacity over sublayers), `shadow` (without a `shadowPath`), `corner` (a rounded corner that clips sublayers), `filter` (a filter, or a compositing filter that blends), `rasterize` and `material` (a `UIVisualEffectView`, counted once, its own layers as nothing else); and `private`, the `[count, pixels]` of `backdrop` layers (a `CABackdropLayer`, which UIKit's blur and glass use: it renders what lies behind it first) and `portal` layers (another part of the tree rendered again), Core Animation's private classes, told by name only in a development build and `unavailable` in a production one (LLP 1035.003). `rows` under `columns` place those kinds, and `metal` (a Metal layer, as MapKit's map, which the GPU draws itself), one per `kind`, `place` and `node` (the Exact node's test id, else `#` and its id, else `node` and its number), with the `top` and `height` its layers span and their `count`; a kind more than four nodes have in one place is one row, its `node` how many. A `content` row is in the followed scroller's content coordinates, wherever it lies in the content, so a late frame's `offset` to `offset` plus the viewport's height is what was on screen; a `fixed` row (bars, overlays) is in the window's, inside it. The `fixed` rows come first. A list that builds its rows as they scroll in has only those near the viewport then. The compact copy keeps the counts and the rows that fit after its 12 worst late frames, and `shown` counts them |
| `scrolledPt` | a segment's distance, from where its first interval began; none for the first segment of a scroller taken as it moved |
| `droppedFrames` | frames after the first 36,000 (five minutes at 120 Hz), which a recording does not keep |
| `lateShown`, `shown` | how many late frames (and in the compact copy, scroll segments) the trace reports of all there were. The full report keeps up to 200 late frames in time order, those late the longest by `hitchMs` when there are more; the compact copy lists the ones that fit, those late the longest first, and leaves out the segments at rest |
| `fields`, `presentation` | the field-reference path, and `diagnostic` to identify the unqualified presentation probe readings; both are present in full and compact reports |
| `full` | the whole trace's file in the app's temporary directory and its size, or `not saved` |

## Semantic restrictions

Syntax is only the first layer. In particular:

- Types are closed; unknown/unresolved types, cycles, and invalid property values
  are refused. `none` and `[]` need enough context to infer their contained type,
  or a state's declared one (`state ids: string[] = []`).
- Record construction requires all fields once; copying requires a matching base.
  Shapes are finite and nonrecursive. Equality compares values structurally.
- Function bodies are effect-free, nonrecursive expressions (they may read
  `performanceNow()`); an app's function may shadow a roster name (and is then
  called `name(x)`, as it is declared) but not take a declared shape's constructor name.
- Action reads see the starting snapshot. Writes land together. Locals are
  immutable and cannot shadow visible names or escape their block.
- A child may own ordinary state, derives and actions, and, at bounded uses,
  resources, mutations and tasks (`type-child-resource`). Each instance owns its
  work; its task runs in that instance's frame until destruction. Hidden instances
  stay alive, so a task that should stop while hidden needs a `when` gate.
  An action writes only its own admitted slots.
- A `then` handler may take the admitted reply and must not send its own mutation.
- A state's initializer reads only props, injects and the states above it; a
  resource, derive, mutation, action or later state it names is
  `type-initializer-scope` (LLP 1088 D4).
- `persist` (LLP 1116 D5, LLP 1018 D2) keeps a root state across launches under
  its name: a stored value of its type replaces the initializer's before the
  first frame, and from the first standing commit that leaves the state at
  another storable value, the store holds the state's value after each commit
  that stands (a return to the initial value included). Only a
  number, string or bool, or an option or list of one, at most 16 KB as JSON;
  a record, a list of records or a state holding an action is
  `type-persist-type` (keep app data in a source), a child's state
  `type-persist-child`, a derive `syntax-persist-derive`.
  `persist window` uses the same types and limit and restores the value in the
  window that saved it. A fresh window uses the initializer.
  `forget <name>` in an action removes the stored value of a root `persist` or
  `persist window` state and restores the initial value in that commit. The key
  stays absent until a standing commit leaves the state at another storable
  value. Another open tab or window that sees a shared key's removal restores
  its own initial value without writing it back. The terminal keeps no
  persisted state, so a terminal build refuses `forget` (`lower-forget-host`).
- An action sends one mutation at most once on any path: a second send forgets
  the first's reply (LLP 1016 D5), so it is `analyze-send-twice` — unless the
  mutation is `queue`, whose sends each wait their turn (LLP 1092 D6), or
  `parallel`, whose sends each land (LLP 1161.000 D2). Exclusive
  `if`/`match` arms, and sequential `if`s testing one unchanged name against
  different literals, are separate paths (LLP 1088 D8). A `match` binder and an
  outer name it shadows are different values; their tests do not prove separate
  paths. The walk reads the root's actions with every call expanded, where a caller
  and its callees are one commit.
- A read of a state or mutation slot that the action assigned earlier on the
  same path sees the starting value, since writes land when the action ends: it
  is the warning `analyze-read-after-assign` (LLP 1116.003 D6; LLP 1035.005.002
  C2), in the action's own body or behind a call (the action's body, or another
  call, assigned it; LLP 1089 D3), one rule at one severity. The message names
  the repair: bind the value, `let next = …`, assign `next`, read or pass `next`;
  a `let` bound before the write keeps the old value. Not named: a read on a
  path exclusive with the assignment's, a condition the assignment's path
  decides (`if phase == 1` … `phase = 2`, then `if phase == 2`), and a field a
  record copy left unchanged (`s = S(s, f=…)`, then `s.g`). A derive, a resource
  and `pending(m)` read settled values. In 1,029 bake-off builds the body's read
  was met in 86 and the call's in 2, which is why the call's is no longer a
  refusal. `pending`/`failed` operate on declarations, not arbitrary values.
- An action that both sends a newest-wins mutation and assigns it on one path, in
  either order and through calls, is warned of (`analyze-send-assigned`, LLP
  1035.005.002 C1): a send is asked when the action runs; once the writes land,
  a request still in flight for a mutation the action assigned is forgotten and
  its reply dropped, and the slot keeps the assigned value (LLP 1016 D5). The
  message names the three intents' spellings; a `queue` or `parallel`
  mutation's assignment forgets no request (LLP 1092 D4, LLP 1161.000 D4) and
  is not named. No bake-off build wrote
  the combination; Weird Castle's logout means it.
- View roots cannot be conditional/repeated regions. Tags, attributes, and
  children must fit their lowering rules. Class application is not a CSS cascade.
- Scrollers need bounds; virtualized lists have specific axis, template, and
  nesting requirements. The bake additionally checks measured geometry.
- One root route table supplies implicit router state and types. `path` needs a
  literal known route name and the right number of parameter values.
- Source imports stay inside the app directory (or, when the entry is a symlink
  whose real path lies outside it, inside either that directory or the directory
  the entry's real file is in). A `.contract` import does not import arbitrary
  executable code.
- Timer intervals, literal-only styles, keyframe constants, font files,
  localization tables, native schemas, and optional capabilities have separate
  checks. Runtime/host coverage is not implied by successful parsing.

The [compiler corpus](../contract/corpus) and
[compiler integration tests](../contract/cli/tests/it) contain executable accept
and refusal examples. Use their diagnostic ids to find the rule that rejected a
program rather than expanding this grammar speculatively.
