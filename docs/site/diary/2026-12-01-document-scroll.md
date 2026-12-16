surfaces: web
agent: Claude Code, Claude Opus 5.5
task: make the page's own scroll the article's, and keep content clear of the safe areas

### Rough

- The article scrolled in an inner `scroll`, so Safari kept its toolbar expanded, drew nothing under it, and its scroll
  bar ran inside the card. `scroll document` made the document scroll it. The sidebar, the rail, the top bar and the
  menu then had to be `position="fixed"`, since the route and its ancestors are laid out in flow.
- The card's rounded frame scrolled away with the page, and a rubber band past either end showed the card as a box
  inside the frame. The article now draws no box: the page's background is the article's, and a fixed,
  `pointer-events="none"` box draws the border and corners, with a 10000 px spread `box-shadow` in the screen's colour
  outside them, so only the text moves. `box-shadow` takes px only, so `100vmax` was refused.
- A page opened from a scrolled page kept the old page's offset, clamped to the new page's length. The stack mounts only
  its top route (`stack(nav).slice(-1)`), and the runtime gave a new page scroller the top only while the one it
  replaced was still connected. It now also does where the new scroller lies in another route
  (`host/web-js/document-scroll.js`, `markDocument`).
- Back then landed where the browser's own restoration put it, which it does as `popstate` is dispatched, while the
  route still shows the page being left: 1319 for a place at 800 in Chromium, scroll anchoring holding that page's
  content as the page's own arrived, and 345 for a place at 2100, returning from a page that scrolls only that far. The
  Navigation API's `intercept()`, which should hold the restoration until the app is ready, placed neither Chromium nor
  WebKit. The runtime now keeps the page's place in each history entry: sampled before anything can change it, kept
  once the history owner has moved to another entry, and put back once a returned-to route's data has arrived and the
  browser's own restoration has run (`host/web-js/document-scroll.js` `Places` and `putBack`, `host/web/navigation/routes.js`);
  after a reload the browser's restoration places the page.
- Opening a page from a scrolled one slid the sidebar, the rail and the frame down by the old scroll and back up. A
  layout transition measures a box against its parent, and the page's return to its top moved each fixed box against
  its parent, which the page scrolls. The runtime now leaves the page's scroll out of a fixed box's place
  (`host/web/presence-glue.js`, `measure`). The article's own transition, there for the sidebar's slide, also animated
  its height to each new page's, since a page's scroller is as tall as its content. It now runs only while the sidebar
  slides.
- A fragment's heading, and a link the focus moved to, landed under the fixed top bar, since the document aligns them
  to the window's top. `scroll-padding-top` on a `scroll document` element did nothing, as the element no longer
  scrolls; the runtime now gives the viewport the page scroller's scroll padding (`markDocument`), so one value on the
  article clears the bar. A page opened without JavaScript has the same padding from its pre-paint style.
- On an open iPhone Duo, scrolling the page collapsed Safari's toolbar along the window's top, and the top bar jumped
  and grew: Safari reports a top inset (31 points) only while that toolbar is collapsed, and the bar padded by it. The
  bar, the content below it, the menu and the scroll padding no longer read the top inset; the collapsed toolbar is a
  small field over the bar's middle (`docs/agent-pitfalls.md`).
- The page ended 57 points below its footer, more on a phone with a home indicator. While the document scrolls, the
  shell gives a route `min-height: 100%` to fill the window, and under `box-sizing: content-box` the route's top
  padding, the room for the fixed bar, came again below its content. The route now writes `box-sizing="border-box"`,
  and the article's bottom padding is at least 24 points or the home indicator's inset, not both added. Every other
  app's padded route still adds its padding (`QUEUE.md`).
- The width at which the sidebar shows was written into each `clamp()` of the layout, a `derive` and the pre-paint rule. It is
  now `wideFrom()` in `components/widths.contract`, with "On this page"'s `roomyFrom()` and the `below` and `atLeast`
  helpers; `tools/postbuild.ts` reads it for the pre-paint rule, which cannot call Contract. The sidebar now shows from
  840 px, so an open iPhone Duo has it.
- Printing still repeats the top bar on each sheet, and the frame's shadow blanks a sheet. Contract has no print
  media, and the runtime does not yet leave the window's fixed chrome out of a printout.
- A test pressed the prompt's Copy button while the page-actions menu covered it. It passed only because the inner
  scroller moved the button out from under the menu; with the document scrolling, the menu moves with its anchor.

### Lean in

- `var(--exact-safe-area-inset-*)` with `viewport-fit="cover"` and `-exact-safe-area="none"` on the route: the bar and
  the card reach the screen's edges in landscape, and the padding that reads the inset keeps text clear of the sensor
  housing (iPhone 18 Pro simulator, iOS 27.0, Safari).

### Needed

- safe areas: provided

### Checkpoints

- web dev loop: smooth
- editing app.contract / app.ts: rough (see Rough)
- driving the app (`exact.mjs agent`, `exact.mjs test`): smooth
