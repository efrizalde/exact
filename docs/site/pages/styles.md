# Styles, fonts and icons

An attribute such as `padding=16` styles one element. A named style lets you share the same padding across cards and change their appearance on hover or press. The tables show which styles each host draws and which `exact check <host>` refuses. For named colours and lengths, see [Design tokens with Forma](forma.md). For transitions and animations, see [Motion and gestures](motion.md).

## Reusable styles

A `style` block names a set of attribute rows, written as on an element. A line can hold several rows. `class=Name` applies a style to an element.

- `style Raised = Card with:` starts from `Card`'s rows and adds its own.
- `style Badge(urgent: bool):` takes parameters, and a row can compute from them.
- `style=[Card, Badge(true)]` applies several styles, with arguments for a parameterized one. A later style wins over an earlier one, and the element's own attributes win over every style.
- `use Card from "./styles.contract"` brings in a style that another file declares.
- `with style(...)` gives the elements inside it attributes that children inherit: `color`, `font-size`, `font-weight`, `font-family`, `font-style`, `line-height`, `letter-spacing`, `text-align`, `color-scheme`, `direction` and `accent-color`.

```contract
style Card:
  padding=16  border-radius=12  gap=8
  background-color="light-dark(#f1f3f5, #1c1f24)"

style Raised = Card with:
  border-width=1  border-style="solid"  border-color="light-dark(#d4dbe2, #2e4052)"

style Badge(urgent: bool):
  padding=4  border-radius=6
  background-color=(urgent ? "light-dark(#fee2e2, #7f1d1d)" : "light-dark(#dbeafe, #1e3a8a)")

component App:
  view:
    column gap=12 padding=16:
      column class=Raised padding=24:
        text "A raised card with its own padding"
      text "New" style=[Card, Badge(true)]
      with style(color="-exact-secondary-label", font-size=13):
        text "Updated today"
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux.

`exact check` refuses a `class=` that names no style in the file or its imports (`lower-unknown-class`), a parameterized style without arguments or a plain one with parentheses (`syntax-style-args`), a computed row in a style without parameters (`contract-style-literal`), a row written as CSS, such as `padding: 8` (`syntax-expected-attr`), `@media (prefers-color-scheme: dark)` in place of `light-dark()` (`syntax-media-unsupported`), and an attribute in `with style(...)` that children do not inherit (`syntax-with-style-non-inherited`).

### Choose a style from state

`class=(selected ? Selected : Plain)` picks one of two styles from state, and `style=[Badge(urgent)]` passes state to a parameterized style. iOS, Android, macOS and Linux accept both. The web's static publication updates text, a control's `value` or `checked`, image sources, `aria-invalid` and supported animatable styles such as `scale` from state, so `exact check web` refuses a style that changes with state (`web.static-required`).

## States

A state block restyles an element while it is in that state. Write it in a style or under an element, as `:hover:` on its own line with its rows indented below.

| State | When | Rows |
| --- | --- | --- |
| `:hover`, `:focus-visible` | The pointer is over the element, or it has keyboard focus. | `background-color`, `color`, `border-color`, `opacity`, `box-shadow`, `scale`, `outline` and its longhands |
| `:active` | The element is pressed. | `background-color`, `color`, `cursor`, `opacity`, `scale` |
| `:disabled`, `:checked` | `disabled` is true, or `checked`, `aria-checked`, `aria-selected` or `aria-pressed` is true. | `background-color`, `color`, `border-color`, `opacity`, `box-shadow`, `-exact-tint-color` |

`:hover` and `:focus-visible` rows are literals. `:focus`, a combined state such as `:hover:active`, and a second block for the same state are refused (`syntax-state`).

```contract
style Tool:
  padding=8  border-radius=8  background-color="light-dark(#f1f3f5, #1c1f24)"
  :hover:
    background-color="light-dark(#e5e7eb, #2a2f36)"
  :focus-visible:
    outline="2px solid AccentColor"
  :active:
    background-color="light-dark(#d1d5db, #374151)"

component App:
  state count = 0
  action cut:
    count = count + 1
  view:
    button class=Tool press=cut:
      text "Cut"
```

This app passes `exact check web`. iOS, Android, macOS and Linux refuse it, because they do not draw `:hover`, `:focus-visible` or `outline`, and macOS also refuses `:active`.

| State | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- |
| `:hover`, `:focus-visible` | Yes | Refused | Refused | Refused | Refused |
| `:active` with `background-color` | Yes | Yes | Refused | Not yet | Refused |
| `:active` with `opacity` or `scale` | Refused | Yes | Refused | Not yet | Refused |
| `:active` with `color` or `cursor` | Yes | Refused | Refused | Refused | Refused |
| `:disabled`, `:checked` on a literal, such as `disabled=true` | Yes | Yes | Yes | Yes | Yes |
| `:disabled`, `:checked` on state, such as `aria-pressed=bold` | Refused | Yes | Yes | Yes | Yes |

"Not yet" means that `exact check android` accepts `:active`, but Android does not draw it yet. A native button, one without its own background, border or corner radius, keeps the platform's states: it takes `:active` only, and other states on it are refused with `lower-state-target`. So is `:checked` on `input type="checkbox"`. The [controls reference](controls.md) says when a button is native.

## Parts

A part block styles a piece of an element that has no element of its own. Write it like a state, with two colons: `::placeholder:`.

| Part | On | Rows |
| --- | --- | --- |
| `::placeholder` | A text field | `color` |
| `::selection` | Text | `color`, `background-color` |
| `::slider-track`, `::slider-fill` | `input type="range"` | `background-color`, and the track's `height` |
| `::slider-thumb` | `input type="range"` | `width`, `background-color`, `box-shadow`, and a `transition` of `box-shadow`. `:hover::slider-thumb` and `:active::slider-thumb` take `box-shadow`. |
| `::backdrop` | `dialog` | `background-color`, `backdrop-filter` |
| `::color-swatch` | `input type="color"` | `border-width`, `border-radius` |

In the slider parts and `::backdrop`, `background-color` is a literal `#RRGGBB` or `#RRGGBBAA`. Widths, heights and radii are whole pixels, and `backdrop-filter` is a `blur()` from 0px to 64px. `::before` and `::after` are refused (`syntax-part`).

```contract
component App:
  state query = ""
  action search(v: string):
    query = v
  view:
    column gap=12 padding=16:
      input value=query input=search placeholder="Search" aria-label="Search":
        ::placeholder:
          color="light-dark(#6b7280, #9ca3af)"
      text "Select this text":
        ::selection:
          background-color="light-dark(#bfdbfe, #1e3a8a)"
```

This app passes `exact check` on the web, iOS, Android and macOS. Linux refuses `::selection`.

| Part | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- |
| `::placeholder` | Yes | Yes | Yes | Yes | Yes |
| `::selection`, `::slider-*`, `::backdrop` | Yes | Not yet | Not yet | Not yet | Refused |
| `::color-swatch` | Yes | Not yet | Refused | Not yet | Refused |

"Not yet" means that `exact check` accepts the part, but the host does not draw it. macOS refuses `input type="color"` itself.

## Bundled fonts

A `font` declaration, outside any component, bundles a font file with the app. Name the family in `font-family`, in a style or on an element, with a fallback after it, such as a generic family: `system-ui`, `ui-sans-serif`, `sans-serif`, `ui-serif`, `serif`, `ui-monospace`, `monospace` or `ui-rounded`.

```contract
font "Inter" = "assets/fonts/InterVariable.ttf"

style Body:
  font-family="Inter, system-ui"  font-size=16

component App:
  view:
    column gap=8 padding=16:
      text "Chapter one" font-family="Inter, system-ui" font-weight=700
      text "The text of the chapter, in Inter." class=Body
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux.

- The one-line form reads the weights from a variable font's `wght` axis. A font without that axis is weight 400.
- The block form, `font "Inter":`, gives one file per line for a weight or a range of weights, with `italic` for an italic face: `400 = "assets/fonts/Inter-Regular.ttf"`, `700 italic = "assets/fonts/Inter-BoldItalic.ttf"` or `100 900 = "assets/fonts/InterVariable.ttf"`.
- `app.json` needs no entry. A Forma `family` token can name the bundled family: `family.text = "Inter", system-ui`.

`exact check` refuses a path that is absolute, uses `..` or is outside `assets/` (`lower-font-path`), a file that is not TTF or OTF, such as WOFF2 (`lower-font-format`), a missing file (`lower-font-unreadable`), a family that repeats a generic or declared family (`lower-font-duplicate`), and a weight outside 1 to 1000 or a range that runs backwards (`syntax-font-weight`).

The web loads each face with `@font-face` and `font-display: swap`. iOS and macOS register the files with Core Text. Keep font files in `assets/fonts/` so macOS (`ATSApplicationFontsPath`) and Android bundle them; Android takes up to 8 MiB a face and 24 MiB in all. Linux accepts the declaration, but does not load bundled font files yet.

## Icons and symbols

`image "symbol:<name>"` draws an icon. `color` paints it, and `font` sets its natural size: `font="-exact-title1"` follows the reader's text size. `width` and `height` size its box. A symbol comes from one of three sources:

- `symbol:<role>` names an icon that each host draws from its own set, such as `add`, `search` or `heart-fill`. Run `contract vocab symbol` for the full list. An unknown role is refused with `lower-attr-value`, and another name for a role, such as `gearshape`, warns with `lower-symbol-alias`.
- `symbol:sf/<name>` names an SF Symbol. If the name matches a Forma icon or a role, the compiler uses that icon or role and warns with `lower-symbol-alias`. For example, `symbol:sf/gearshape` becomes `symbol:settings`. For other SF Symbols, `exact check` warns with `lower-symbol-platform` about hosts listed under `host` in `app.json` that leave the image blank.
- `symbol:icon.<name>` is an icon token from the `icons` block of `app.forma` (see [Design tokens with Forma](forma.md)), such as `icon.split = icon(sf "rectangle.split.2x1", svg "icons/split.svg")`. `sf` names an SF Symbol, and `svg` names a file under `assets/` by its path there.

```contract
component App:
  view:
    row gap=16 padding=16 align-items="center":
      image "symbol:add" aria-label="Add"
      image "symbol:icon.split" aria-label="Split view" font="-exact-title1"
      image "symbol:icon.split" aria-label="Split view" width=24 height=24 color="AccentColor"
```

With that token in `app.forma` and a template SVG at `assets/icons/split.svg`, this app passes `exact check` on the web, iOS, Android, macOS and Linux. A template SVG holds filled `<path>` elements in one opaque colour under the `<svg>`'s `viewBox`, all with one `fill-rule` (`nonzero` or `evenodd`), and no stroke, transform, opacity or other element. It is at most 64 KiB. When `app.json` lists hosts under `host`, `exact check` refuses an icon that one of them cannot draw (`forma-icon-missing`): an icon with `sf` alone needs an `svg` for the web, Android and Linux.

| Source | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- |
| `symbol:<role>` | Yes | Yes | Yes | Yes | Yes |
| `symbol:icon.<name>` with an `svg` | Yes | Yes | Yes | Yes | Yes |
| `symbol:sf/<name>` with no matching icon or role | Refused | Yes | Yes | Not yet | Refused |

## Safe areas and layout regions

`env()` reads an inset that the host reports. Use it alone, or inside `calc()` or `max()`. `<edge>` is `top`, `right`, `bottom` or `left`.

| Name | Inset |
| --- | --- |
| `safe-area-inset-<edge>` | The safe area. |
| `-exact-layout-margins-inset-<edge>` | The platform's layout margins, at least the safe area. |
| `-exact-readable-content-inset-<edge>` | A width comfortable for reading, inside the margins. |
| `-exact-safe-area-corners-inset-<edge>`, `-exact-layout-margins-corners-inset-<edge>`, `-exact-readable-content-corners-inset-<edge>` | The same region, also clear of the display's or window's corners. |
| `titlebar-area-x`, `-y`, `-width`, `-height` | The title bar's area beside the window's controls. |

An unknown name is refused with `lower-attr-value`, which lists the names. There is no `env(keyboard-inset-height)`: `exactViewport()` reports the keyboard's height as `keyboardHeight`, and the safe area as `safeAreaTop`, `safeAreaRight`, `safeAreaBottom` and `safeAreaLeft`.

```contract
type Viewport = {
  keyboardHeight: number,
}

style Screen:
  padding-top="env(-exact-safe-area-corners-inset-top)"
  padding-bottom="calc(env(safe-area-inset-bottom) + 16px)"
  padding-left="max(env(safe-area-inset-left), env(-exact-readable-content-inset-left))"
  padding-right="max(env(safe-area-inset-right), env(-exact-readable-content-inset-right))"

component App:
  resource viewport = exactViewport() as shape Viewport
  view:
    column class=Screen gap=8:
      text "Each line keeps to a width that is comfortable to read."
      column padding-bottom=viewport.keyboardHeight:
        text "Above the keyboard"
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. iOS 26 and later report each region (earlier iOS versions fall back to the safe area). Android reports the window's insets as the safe area. On a host that reports no regions, every region is the safe area.

## Foldables

`exactViewport()` reports how a foldable device is held. `devicePosture` is `"folded"` or `"continuous"`, and `horizontalViewportSegments` and `verticalViewportSegments` count the screen's segments on each axis. `env(viewport-segment-<side> x y)` reads an edge of the segment in column `x` and row `y`, counted from 0. `<side>` is `top`, `right`, `bottom`, `left`, `width` or `height`. This app places its pane on the second of two side-by-side segments:

```contract
type Viewport = {
  devicePosture: string,
  horizontalViewportSegments: number,
}

component App:
  resource viewport = exactViewport() as shape Viewport
  derive book = viewport.horizontalViewportSegments == 2
  view:
    main width="100%" height="100%" position="relative":
      column position="absolute" top=0 bottom=0 padding=16:
        left=(book ? "env(viewport-segment-left 1 0)" : "0px")
        width=(book ? "env(viewport-segment-width 1 0)" : "100%")
        text `Posture: ${viewport.devicePosture}`
```

This app passes `exact check` on the web, iOS, Android, macOS and Linux. iOS and Android report a fold, and on the web the browser reports it. macOS and Linux report one segment and a `continuous` posture.
