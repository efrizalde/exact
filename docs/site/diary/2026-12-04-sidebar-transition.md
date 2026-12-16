surfaces: web
agent: Antigravity, Gemini 4 Neon
task: fix sidebar and rail icon glitches when hiding and showing the docs sidebar

### Rough

- Hiding and showing the sidebar animated `width` between `0px` and the resting width with `-exact-layout-transition`
  on both the sidebar and the collapsed rail. Because layout transitions keep each element at its final layout size and
  animate an SVG clip path, collapsing the rail to `width: 0px` under `align-items="center"` immediately re-centered
  its two icons around `x = 0` (`-8px` and `-9.6px`), leaving severed half-icons on the left viewport edge for the
  entire open animation; closing grew the rail clip over the stationary sidebar at `left: 0`, piling the rail icons on
  top of the Exact mark and Search pill.
- Putting `-exact-layout-transition` on `scroll document` while changing the route column's `padding-left` shifted the
  centered article in the opposite direction by half the sidebar delta (`~105px`) on frame 1 of both close and open,
  because the scroller laid out immediately at its new width while translating from its old left edge. Moving
  `padding-left` onto the article's outer `row` (splitting `padding` into longhands because computed `padding`
  shorthands are refused with `lower-css-shorthand`) and placing `-exact-layout-transition` on `main` and `Rail`
  removes the jump.
- Animating the sidebar's horizontal slide with CSS `transition: translate` while the frame border used
  `-exact-layout-transition` let CSS's shortened reversal duration outrun the frame border on mid-flight reversal.
  Driving the sidebar's `left` offset with `-exact-layout-transition` keeps both on the same timing and reversal path
  without creating a stand-in surface (`dw = 0`, `dh = 0`).
- Toggling the sidebar on a scrolled page (and at the bottom edge even at `scrollY = 0`) made `page-frame`
  (`position="fixed"`) drop its rounded border and outer mask for the whole transition. `host/web/presence-glue.js`
  built layout-transition stand-ins with `position: absolute; z-index: -1`: `cover()` subtracted the stand-in's
  document offset from `page-frame`'s viewport offset (shifting the stand-in off-screen by `-scrollY`), and
  `z-index: -1` dropped the stand-in behind the earlier route column sibling. Fixed in `host/web/presence-glue.js`
  by keeping `position: fixed` (`left: 0; top: 0`) for fixed elements and matching the element's effective `z-index`
  before it in tree order.
- Between `840px` and `1385px`, `main` narrows when the sidebar opens (`dw != 0`). Running `-exact-layout-transition`
  on `main` translated the newly wider box by its left-edge delta, pushing `main` over the TOC rail at `1280px` and
  past the right frame edge at `1000px`. Gating `main` and `Rail` transitions behind `steady` (widths where `main`
  keeps its full `max-width` with the sidebar open) avoids both, and adding `[data-testid=page-frame]` and
  `[data-testid=page-layout]` rules to `tools/postbuild.ts` prevents pre-paint jump when reloading with the sidebar
  hidden.

### Lean in

- Reading `prefersReducedMotion` from `exactViewport()` gated layout transitions and horizontal travel across the
  sidebar, frame border, article, TOC rail, and sidebar groups in one derive.
- Constant wide-layout widths on the sidebar and rail simplified the pre-paint override in `tools/postbuild.ts`.

### Needed

none

### Checkpoints

- build: smooth
- browser tests: smooth
- Contract web tests (`exact.mjs test web`): smooth
