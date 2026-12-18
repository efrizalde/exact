<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Contract elements and styles on the web

The [website guide](AUTHORING.md) shows how to publish an app. Each row below gives the web projection for an authored element or style.

Use `clip-path="inset(50%)"` to clip a whole box while preserving its layout size. A binding such as `clip-path=(clipped ? "inset(50%)" : "none")` changes which points can receive pointer input. The button keeps its accessible name and keyboard focus behavior.

For an inline link in a `text` paragraph, put `href` on the `text` run.

```contract
text:
  text("See ")
  text("details", href="https://example.org/details")
  text(" here.")
```

<!-- Generated admission table -->

| Contract element | Web projection |
|---|---|
| `card`, `container` | Contract spelling — a box is `view` (or `column`, `row`), styled by a `style` declared in this file. |
| `divider` | Contract spelling — a divider is `hr`. |
| `div` | Contract spelling — a flex container is `column` or `row`, and a plain box `view`. |
| `grid` | Contract spelling — a grid is `view display="grid"` with `grid-template-columns`, or a `column` of `row`s. |
| `heading` | Contract spelling — a heading is `h1` (to `h6` for the level). |
| `flex`, `hstack`, `stack`, `vstack` | Contract spelling — a horizontal stack is `row`, a vertical one `column`. |
| `label` | Contract spelling — a label is `text` beside its field, and the field is named by `aria-label` (or `aria-labelledby` with the text's `id`). |
| `br` | Contract spelling — a line break is a new `text`, or `\n` in a string with `white-space="pre-line"`. |
| `a` | Contract spelling — a link is `link`. |
| `meta`, `title` | Contract spelling — a page's title and description are `head title=… description=…`. |
| `spacer` | Contract spelling — a spacer is `view flex=1` in a `row` or `column`. |
| `icon` | Contract spelling — an icon is `image "symbol:<role>"`, or an `svg`. |
| `img`, `picture` | Contract spelling — an image is `image`. |
| `code`, `paragraph`, `pre`, `small`, `subtitle` | Contract spelling — text is `text`, styled by its attributes (`font-size`, `font-family`, `white-space`). |
| `b`, `i`, `span` | Contract spelling — text is `text`. |
| `details`, `summary` | Contract spelling — there is no `details`: keep `open` in state, show the body `if open`, and toggle it from a `button`. |
| `form` | Contract spelling — there is no `form`: a field's Enter is its `submit` (`input … submit=save`), and a `button`'s `press` acts. |
| `head` | Document metadata |
| `canvas` | Drawing only. Otherwise refused because a drawing surface needs its renderer and lifecycle. |
| `article`, `aside`, `audio`, `button`, `caption`, `dialog`, `em`, `footer`, `h1`, `h2`, `h3`, `h4` | HTML element of the same name |
| `h5`, `h6`, `header`, `hr`, `iframe`, `input`, `li`, `main`, `nav`, `ol`, `option`, `progress` | HTML element of the same name |
| `section`, `select`, `strong`, `table`, `tbody`, `td`, `textarea`, `tfoot`, `th`, `thead`, `time`, `tr` | HTML element of the same name |
| `ul`, `video` | HTML element of the same name |
| `feBlend`, `feColorMatrix`, `feComponentTransfer`, `feComposite`, `feConvolveMatrix`, `feDiffuseLighting`, `feDisplacementMap`, `feDistantLight`, `feDropShadow`, `feFlood`, `feFuncA`, `feFuncB` | Refused. SvgFe projection: filter primitives need their fe tag and lighting child cases. |
| `feFuncG`, `feFuncR`, `feGaussianBlur`, `feMergeNode`, `feMerge`, `feMorphology`, `feOffset`, `fePointLight`, `feSpecularLighting`, `feSpotLight`, `feTile`, `feTurbulence` | Refused. SvgFe projection: filter primitives need their fe tag and lighting child cases. |
| `input type="radio"` | Refused. control Radio projection: radio needs controlled group selection; use a select. |
| `dd` | Refused. semantic element dd needs its web cases. |
| `dl` | Refused. semantic element dl needs its web cases. |
| `dt` | Refused. semantic element dt needs its web cases. |
| `circle`, `clipPath`, `defs`, `ellipse`, `filter`, `foreignObject`, `g`, `line`, `linearGradient`, `marker`, `mask`, `path` | SVG element of the same name |
| `pattern`, `polygon`, `polyline`, `radialGradient`, `rect`, `stop`, `svg`, `symbol`, `tspan`, `use` | SVG element of the same name |
| `link` | `<a>` |
| `blockquote`, `box`, `column`, `list`, `p`, `row`, `scroll`, `text`, `view`, `widget-surface` | `<div>` |
| `remote-surface` | `<exact-slot>` |
| `image` | `<img>` |
| `input type="checkbox"`, `input type="date"`, `input type="datetime-local"`, `input type="file"`, `input type="range"`, `input type="time"` | `<input>` |

| Contract style | Web projection |
|---|---|
| `--exact-safe-area-inset-bottom`, `--exact-safe-area-inset-left`, `--exact-safe-area-inset-right`, `--exact-safe-area-inset-top`, `-webkit-font-smoothing`, `-webkit-text-stroke-color`, `-webkit-text-stroke-width`, `accent-color`, `align-content`, `align-items`, `align-self`, `animation` | CSS property of the same name |
| `appearance`, `aspect-ratio`, `backdrop-filter`, `backface-visibility`, `background-attachment`, `background-clip`, `background-color`, `background-image`, `border-bottom-color`, `border-bottom-left-radius`, `border-bottom-right-radius`, `border-bottom-style` | CSS property of the same name |
| `border-bottom-width`, `border-left-color`, `border-left-style`, `border-left-width`, `border-right-color`, `border-right-style`, `border-right-width`, `border-spacing`, `border-top-color`, `border-top-left-radius`, `border-top-right-radius`, `border-top-style` | CSS property of the same name |
| `border-top-width`, `bottom`, `box-shadow`, `box-sizing`, `break-after`, `break-before`, `break-inside`, `caret-color`, `clip-path`, `clip-rule`, `color-interpolation-filters`, `color-scheme` | CSS property of the same name |
| `color`, `column-count`, `column-fill`, `column-gap`, `column-rule-color`, `column-rule-style`, `column-rule-width`, `column-width`, `contain-intrinsic-height`, `content-visibility`, `corner-shape`, `cursor` | CSS property of the same name |
| `cx`, `cy`, `direction`, `display`, `dominant-baseline`, `dynamic-range-limit`, `field-sizing`, `fill-opacity`, `fill-rule`, `fill`, `filter`, `flex-basis` | CSS property of the same name |
| `flex-direction`, `flex-grow`, `flex-shrink`, `flex-wrap`, `flood-color`, `flood-opacity`, `font-family`, `font-optical-sizing`, `font-size`, `font-stretch`, `font-style`, `font-variant-ligatures` | CSS property of the same name |
| `font-variant-numeric`, `font-weight`, `grid-auto-flow`, `grid-column`, `grid-row`, `grid-template-columns`, `grid-template-rows`, `height`, `hyphens`, `image-rendering`, `inset-block-end`, `inset-block-start` | CSS property of the same name |
| `inset-inline-end`, `inset-inline-start`, `interpolate-size`, `isolation`, `justify-content`, `justify-items`, `left`, `letter-spacing`, `lighting-color`, `line-height`, `margin-bottom`, `margin-left` | CSS property of the same name |
| `margin-right`, `margin-top`, `marker-end`, `marker-mid`, `marker-start`, `mask-image`, `mask-type`, `mask`, `max-height`, `max-width`, `min-height`, `min-width` | CSS property of the same name |
| `mix-blend-mode`, `object-fit`, `opacity`, `order`, `orphans`, `outline-color`, `outline-offset`, `outline-style`, `outline-width`, `overflow-wrap`, `overflow-x`, `overflow-y` | CSS property of the same name |
| `overscroll-behavior-x`, `overscroll-behavior-y`, `padding-bottom`, `padding-left`, `padding-right`, `padding-top`, `paint-order`, `perspective-origin`, `perspective`, `pointer-events`, `position-area`, `position-try-fallbacks` | CSS property of the same name |
| `position`, `r`, `resize`, `right`, `rotate`, `row-gap`, `rx`, `ry`, `scale`, `scroll-behavior`, `scroll-margin-bottom`, `scroll-margin-left` | CSS property of the same name |
| `scroll-margin-right`, `scroll-margin-top`, `scroll-padding-bottom`, `scroll-padding-left`, `scroll-padding-right`, `scroll-padding-top`, `scroll-snap-align`, `scroll-snap-stop`, `scroll-snap-type`, `scroll-timeline-axis`, `scrollbar-width`, `shape-margin` | CSS property of the same name |
| `stop-color`, `stop-opacity`, `stroke-dasharray`, `stroke-dashoffset`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`, `stroke-opacity`, `stroke-width`, `stroke`, `text-align`, `text-anchor` | CSS property of the same name |
| `text-box-edge`, `text-box-trim`, `text-decoration-line`, `text-indent`, `text-overflow`, `text-transform`, `text-wrap-style`, `top`, `touch-action`, `transform-box`, `transform-origin`, `transform` | CSS property of the same name |
| `transition`, `user-select`, `vector-effect`, `view-timeline-axis`, `visibility`, `white-space`, `widows`, `width`, `x`, `y`, `z-index` | CSS property of the same name |
| `-webkit-text-stroke`, `border-bottom`, `border-color`, `border-left`, `border-radius`, `border-right`, `border-style`, `border-top`, `border-width`, `border`, `column-rule`, `columns` | Expands to CSS longhands |
| `flex`, `font`, `gap`, `inset`, `margin-block`, `margin-inline`, `margin`, `marker`, `overflow`, `overscroll-behavior`, `padding-block`, `padding-inline` | Expands to CSS longhands |
| `padding`, `scroll-margin`, `scroll-padding`, `text-box` | Expands to CSS longhands |
| `-exact-mode` | Forma mode selection |
| `-exact-hit-slop-bottom`, `-exact-hit-slop-left`, `-exact-hit-slop-right`, `-exact-hit-slop-top`, `-exact-hit-slop`, `::placeholder color` | Literal color on the control’s CSS state or part |
| `press_background_color`, `press_color`, `press_cursor`, `press_scale` | No direct style attribute |
| `-exact-content-transition`, `-exact-control-size`, `-exact-corner-style`, `-exact-glass-tint`, `-exact-hover-effect`, `-exact-safe-area-ignore`, `-exact-safe-area`, `-exact-scroll-edge-effect-hidden`, `-exact-scroll-edge-effect-style`, `-exact-scroll-edge-effect`, `-exact-smart-invert`, `-exact-symbol-effect` | Refused by the CSS projector (a native host's behaviour, with no CSS property) |
| `-exact-symbol-palette`, `-exact-symbol-rendering`, `-exact-symbol-value`, `-exact-tint-adjustment` | Refused by the CSS projector (a native host's behaviour, with no CSS property) |
| `-exact-press-opacity-to`, `-exact-press-opacity` | Refused by the CSS projector (a pressed look the host applies while a press is held) |
| `font-feature-settings`, `font-variation-settings`, `shape-outside`, `text-shadow` | Refused by the CSS projector (a structured value needing a dedicated CSS printer and browser cases) |
| `wrap-flow` | Refused by the CSS projector (absolute exclusions need layout integration; Chrome does not implement wrap-flow) |
| `vertical-align` | Refused by the CSS projector (inline image and atom paint rows need the paragraph atom projection) |
| `-exact-drag-timeline`, `-exact-exit-animation`, `-exact-layout-transition`, `-exact-translate-velocity` | Refused by the CSS projector (motion the engine runs; a static page carries none) |
| `translate` | Refused by the CSS projector (only planar translations have a static printer), `translate` |
| `-exact-fit` | Refused by the CSS projector (text shrinking needs measured font scaling; CSS has no equivalent property) |
| `-exact-animation-trigger`, `animation-range`, `animation-timeline`, `scroll-timeline-name`, `timeline-scope`, `view-timeline-inset`, `view-timeline-name` | Refused by the CSS projector (timeline values need an animated target and scroll-driven browser cases) |
| `scroll-timeline` | Refused by the CSS projector (timeline values need an animated target and scroll-driven browser cases), `scroll-timeline-axis` |
| `view-timeline` | Refused by the CSS projector (timeline values need an animated target and scroll-driven browser cases), `view-timeline-axis` |
| `zoom` | Refused by the CSS projector (zoom needs a web preview size and zoom projection) |
| `-exact-press-haptic` | Requests vibration on primary pointer-down on an enabled control when the browser supports it |
| `line-clamp` | `-webkit-line-clamp` |
| `animation-delay`, `animation-direction`, `animation-duration`, `animation-fill-mode`, `animation-iteration-count`, `animation-name`, `animation-play-state`, `animation-timing-function` | `animation` |
| `-exact-tint-color` | `color` |
| `outline` | `outline-style` |
| `text-decoration` | `text-decoration-line` |
| `text-wrap` | `text-wrap-style` |
