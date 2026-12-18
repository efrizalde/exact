# Build a website

Run `exact --static-web build . --out dist` beside `app.json` and `app.contract`. Use a new output directory. After the build succeeds, open `dist/index.html`. For links with literal paths, serve `dist` over HTTP and return `404.html` with status 404 for unknown paths.

From an [Exact checkout](README.md), run `exact --static-web build APP --out dist --json > dist.json` and then `bun web/serve/serve.mjs --publication dist`. The server reads the build record in `dist.json` and sends each document’s Content Security Policy. Only this device can connect by default. Pass `--lan` to listen on all IPv4 interfaces.

## Package a game and its Contract HUD

Run the shared builder from a checkout with the [game toolchain](../game/GUIDE.md) installed.

```sh
bun install --frozen-lockfile
bun web/game/build.mjs apps/plant-life --toolchain stable --out target/garden
bun web/game/build.mjs apps/vector-swarm --toolchain stable --out target/swarm
```

An app declares one surface in `app.json`, for example `"worlds": {"arena": "exact-game-example"}`. Use the same surface in `canvas surface=arena()`, `exactSurface("arena")` and `postMessage(text, "arena")`. Give the game workspace one embedded page whose package is `exact-game-example-contract-web`. Its `page.mjs` supplies the page name, `embed.command`, key bindings and any asset bake. The game accepts text on the command topic and publishes the HUD as a `hud_json` string. The app needs no packaging script.

The command builds a release by default. Add `--check` to enforce the page's recorded size and tier, `--development` for a debug build, or `--serve --port 8088` to play locally. Choose a new directory or the previous game publication. A failed build leaves the publication in place.

## Start with one page

Write `app.json`. The top-level `name` supplies the document title, and `lang` sets its language. The language defaults to `en`. The compiler reads `app.id` and `app.name` for the app's identity.

```json
{"name":"Field Notes","lang":"en","app":{"id":"com.example.fieldnotes","name":"Field Notes"}}
```

Write `app.contract`. Exact builds an HTML document for each route with a literal path and `render=build`. It writes the document for `/` to `index.html`.

```contract
routes nav:
  home "/" render=build

component App:
  view:
    text "Welcome"
```

Replace `app.contract` with this example to publish `/about` at `about/index.html`. The `notfound render=build` route supplies the content for `404.html`. If you omit that route, Exact writes a default 404 page.

```contract
routes nav:
  home "/" render=build
  about "/about" render=build
  notfound render=build

component App:
  view:
    column:
      if top(nav).name == "about":
        h1 "About"
        text "## The field guide" markup="markdown"
      elif top(nav).name == "notfound":
        h1 "Page missing"
      else:
        h1 "Field Notes" line-height=1.5
        link href=path("about"):
          text "About this site"
        column role="list":
          text "One entry" role="listitem"
        text#email-label "Email"
        input type="email" aria-labelledby="email-label"
        input type="text" aria-label="Short message"
        text "Open daily at 12:30" color="light-dark(#18202a, #eaeef2)"
```

## Publish gestures

- Bind `dblclick` to a control with `gesture="tap(taps=2)"` to handle its second tap. Each mounted control tracks its own taps, including in `if` branches and keyed rows.
- Gesture builds include `exact-motion.mjs` and `motion.wasm`. From a checkout, install the `wasm32-unknown-unknown` Rust target and fetch the locked crates first. The publisher builds missing WebAssembly offline. For a standalone publisher, set `EXACT_WEB_MOTION_WASM` to the path of `exact_web_motion.wasm` from the matching checkout.

## Mount a built game

Put the game’s built directory inside the app and declare the name used by the Contract canvas in `app.json`.

```json
{"web_worlds":{"world":{"dir":"worlds/preview"}}}
```

The directory must contain the game builder’s `bridge.json`, `embed.mjs` and the files listed in the manifest. The publisher copies those files together under a content address. Changing any listed file changes the import URL. A standalone live page runs the app-local bundle as supplied.

If you serve the publication under `/games/vfx/`, set `"url_prefix": "/games/vfx"` beside `dir`. The canvas loads its module and readiness file from `/games/vfx/worlds/` even on nested routes. The output directory still contains `worlds/`. Omit the prefix for origin-root hosting. Use a leading slash and path segments made of ASCII letters, digits, `-`, `_`, `.` or `~`. A trailing slash is optional. Empty segments, `.` and `..` are invalid.

To open an editor during a game build, add `"wait_for_bundle": true` beside `dir`. Put the game’s declared `bridge.json` in that directory before publishing the editor. When the game finishes, publish the app again to a fresh output directory and serve that publication at the same origin. An open editor picks up the completed game without a reload. Deploy the content-addressed files before their `worlds/ready/` entry. Changing the manifest’s input shapes or file list requires reloading the editor.

A whole-game page may combine `devices: true` and `embed` in `page.mjs`. The game receives its device bindings while the Contract page retains its shortcuts and HUD. In a development build, listen for the bubbling `exactgameframe` event on the backing canvas to read a supported game’s frame report in `event.detail`.

```contract
type Count = {
  count: number,
}
type Hud = {
  count: Count,
}
component App:
  resource hud = exactSurface("world") as shape Hud
  state problem = ""
  action startupError(reason: string):
    problem = reason
  action add:
    postMessage("add 7", "world")
  view:
    column:
      canvas surface=world(every=1) width=320 height=180 aria-label="Preview" error=startupError:
        button "Add" press=add
      text hud.count.count.toString()
      text problem
```

This example uses the bridge fixture’s `count` publication and text command. A canvas `message=` action takes one string containing a JSON object with the game’s `topic` and `payload`. The HUD inside the canvas takes input after the first record arrives. Removing the canvas closes its game. Put controls that must work during startup outside the canvas.

Use `sendGameMessage("world", "topic", value)` for a named input. The publisher checks the topic and the Contract payload type against the bundle’s `bridge.json`. Record fields match by name, including nested records and lists. For the counter game, these two messages add 12 and emit two `added` edits in order.

```contract
type Delta = {
  amount: number,
}
component App:
  action addBoth:
    sendGameMessage("world", "commands", "add 7")
    sendGameMessage("world", "add", Delta(amount=5))
  view:
    canvas surface=world() width=320 height=180:
      button "Add both" press=addBoth
```

An accepted action sends its captured values in statement order. Game-side value refusals, including a number outside the game’s integer range, reach the canvas’s `error=` handler. Use `message=` on the same canvas to receive game edits as JSON with `topic` and `payload`. An edit with a nonfinite float or a 64-bit integer outside the safe integer range raises a canvas error. Subsequent edits still arrive. An older bundle can still receive text through `postMessage`. Rebuild it with input declarations to use named sends.

For [app-controlled retries](GAME-INPUT.md), pass a fourth string argument such as `sendGameMessage("world", "edit", patch, revision.toString())`. The canvas reports a blocked send by topic and ID, then sends `inputReady` when space returns. The app chooses which values to retry.

To resize the game's backing buffer from a control, bind `canvas surface=world(renderScale=scale)` to a numeric Contract state such as `state scale = 1`. Set `scale = 0.5` in an action to halve the pixel ratio. The same worker keeps running and the canvas keeps its CSS dimensions. A new mount starts at the current scale. The game accepts a finite scale greater than zero and at most four. Its canvas `error=` action receives a resize refusal.

Read the backing dimensions with `resource pixels = exactCanvasPerformance("world") as shape Size`, declaring `pixelWidth: number?` and `pixelHeight: number?` in `Size`. Both fields are absent until the game is ready and after it retires. A resize updates them when the canvas takes on its new buffer size. Other optional performance fields have no samples in this publisher.

## Routes with parameters
A route with a parameter without static `pages=` publishes one HTML shell for the entire pattern. For a matching address such as `/entries/one`, use `routes.json` to find the shell and serve it with HTTP status 200. The browser uses the requested address to render the route.

For plain client routes, `web_routes.reserved_literals` lets a literal declared before a capture reserve its exact path. If `/items/new` precedes `/items/:id`, the literal opens at `/items/new`. Both `exact check web` and the web build reject `path("item", "new")`. They also reject `path("item", code)` because a dynamic value could spell `new`. The compiler diagnostic `route-unknown` names the route that would open on reload. Use a distinct path such as `/items/by-id/:id` for dynamic IDs. A non-reserved literal such as `path("item", "newer")` works, and a longer path such as `/items/new/edit` can still match a separate route.

To prerender a finite set of pages with 0 B script (compatible with `"web_host": "exact-path"`), load typed static `.json`/`.md`/`.txt` files via top-level `data items: Item[] from "./items.json"` and declare `render=build pages=<expr>` (`string[]`) on a single-parameter route. Unenumerated slugs fall through to `404.html`, and `--previous` builds require a `redirect` before removing a published slug. External `pages=source(...)` calls and open parameterized routes under `"web_host": "exact-path"` are refused.

```contract
routes nav:
  home "/" render=build
  entry "/entries/:id" render=request

component App:
  view:
    column:
      text top(nav).url
      link href=path("entry", "one"):
        text "First entry"
```

For build-time data, declare a finite list of URLs in `web.url_states` and map request URLs to response files in `web.snapshots`. See the [snapshot example](../apps/web-fixture/products) and the [URL snapshots guide](README.md#url-snapshots).

## Data layers and `app.ts`

The [web data guide](DATA.md) covers declared sources, porting TypeScript logic, routed saves and recovery. Use [typed runs for a feed](DATA.md#formatted-replies-and-ordered-history) or [live Markdown for a selected document or a keyed transcript](DATA.md#preview-a-selected-markdown-document). The [streaming example](DATA.md#follow-a-declared-stream) receives ordered events on one connection.

## Read the browser clock and color scheme

Declare `resource clock = exactTime()` in a standalone page. In an action, `clock.epochAtZero + performanceNow()` gives the current Unix time in milliseconds. Each action reads one elapsed sample. The clock also provides the current UTC offset in minutes east of UTC, the language and time zone, and a random seed shared by the page’s clock declarations. For a heading such as “Tomorrow”, use `formatDay(then, now, clock.utcOffset, "section")`. It applies the same offset to both Unix timestamps in milliseconds. The web supports all [four day label styles](../contract/reference/docs/recipes/dates-and-days.md) in the default locale (en-US).

Read the browser’s color preference with `exactViewport()`. Declare `prefersColorScheme: string` in its shape. It answers `"light"` or `"dark"` and updates when the preference changes. Declare `devicePixelRatio: number` to read the current display density. It can be fractional and can change while the viewport keeps the same CSS width. The viewport also reports `displayMode`, `prefersReducedTransparency` and `keyboardHeight`. Keyboard height uses CSS pixels. Without keyboard geometry, the browser estimates the covered area from the visual viewport at normal zoom.

Declare `safeAreaTop`, `safeAreaRight`, `safeAreaBottom` and `safeAreaLeft` as `number` fields of `exactViewport()` to read the document’s safe area in CSS pixels. Each field follows its CSS `env()` value even if the window size stays fixed. Inside a sheet, use `var(--exact-safe-area-inset-top)` and the corresponding variables for the other edges when you need the sheet’s own clearance.

Use an unconditional `exactPage()` resource for `platform`, `navigationType`, `canShare`, `visibilityState`, `hasFocus` and `onLine`. The last three follow browser events. `onLine` cannot tell whether your service is reachable. Gate a read on `current(page)` to wait for the first browser sample. The same check works for the viewport and clock.

## When a page ships script

- **Static pages.** Links and browser controls can work without app script. A tab list can still need script for keyboard focus. Measure a release build because `--dev` can add inspection code.
- **Interactive regions.** Exact puts the initial text or field value in the HTML and updates the existing DOM after activation. In the [counter example](../apps/web-fixture/counter), a press updates `/counter` while `/` stays static. The release counter page is 1,009 bytes before Brotli compression and 375 bytes after. Its script accounts for 260 and 150 bytes respectively.
- **Browser sessions.** Parameterized routes, live URL bindings and navigation actions use a session to track the route. Supported visit state, live resources and controls can share it. Bindings and actions determine which code ships. Build errors point to the source when available. See [browser interactions](INTERACTIONS.md) for early input, editor shortcuts, dialog dismissal and [tooltips](INTERACTIONS.md#show-a-tooltip).

## Elements and styles

Use a Contract `keyframes` declaration and the `animation` shorthand on a standalone page. For example, `animation="appear 200ms ease-out both"` plays the rule named `appear`. A state binding can switch between that shorthand and `"none"`. The browser runs the animation, so a page with only a constant animation can ship zero JavaScript. See the [two-animation example](../contract/corpus/keyframes.contract).

- For a static list, use `column role="list"` and give each row `role="listitem"`.
- To fill a compact cell with a native color well, set the color input’s `appearance="none" padding=0 border-width=0`, give it the cell’s width and height, and set `border-width=0` inside its `::color-swatch` block.
- Use `::selection` with `color` and `background-color` on the editor that owns a selection theme. For a scrolling panel, `scrollbar-color="rail.ink transparent"` sets the thumb and track. These colors accept Forma color tokens, inherit through the subtree and yield to forced colors.
- On macOS, `-webkit-font-smoothing="antialiased"` requests grayscale smoothing. Omit it to use the browser default or set `"auto"` to reset an inherited choice. Browsers that do not support the property ignore it.
- A native range input accepts `height` and `background-color` in `::slider-track`, `background-color` in `::slider-fill`, and `width`, `background-color` and `box-shadow` in `::slider-thumb`. Use `:hover::slider-thumb` and `:active::slider-thumb` to change the shadow while the range is hovered or dragged. Inside `::slider-thumb`, `transition="box-shadow 110ms ease"` animates the shadow unless the user requests reduced motion or forced colors. The thumb is round. Its width sets the diameter. The fill follows the current value and bounds, including updates from another control.
- Use `input type="text"` for a single line and `textarea` for multiple lines. For a field label, use adjacent `text` with an `id` and set `aria-labelledby` on the field.
- For calendar controls, bind a string to `input type="date"` or `input type="time"`. Use `YYYY-MM-DD` for a date and `HH:mm` for a time in minutes. A native browser picker sends its local value through `input` and `change`.
- For a heading with a related link, place the `link` beside the heading.
- To change a hover color with selection, declare a Forma token such as `tool-hover` with values for `selection=idle` and `selection=selected`. Set `-exact-mode=(on ? "selection=selected" : "selection=idle")` on the button and use `background-color="var(--tool-hover)"` in its `:hover` block.
- For light and dark colours, write a `light-dark(light, dark)` pair and leave `color-scheme` unset to inherit the scheme. Use a single `light` or `dark` to fix a subtree's scheme, or call `setScheme("system" | "light" | "dark")` inside an action to build a theme toggle. Form controls inherit browser defaults unless you set `background-color`/`color`, and `disabled` buttons with an explicit `background-color` need authored `opacity`.
- To show a local date, bind epoch milliseconds with `time datetime=event.at`. Add `format="relative"` for a live age. The browser sets the UTC `datetime` and updates the label. For a page without script, use formatted `text`.
- Use `markup="markdown"` on constant text (or baked static `data` fields). Write numeric `line-height` without quotes. Local `assets/*` `image` tags emit intrinsic `width`/`height` (PNG/JPEG/WebP/GIF) with responsive `auto` CSS when one axis is set; pass `loading="eager"` for above-the-fold hero images. Omit unsupported CSS such as `text-underline-offset`. Reserved type name: `routes` declares `Entry`; common helpers include `parseNumber`, `toFixed`, `sum`, `first`, `round`, `min`, `max`, `slice`, `split`, `filter`, `map`, `concat`, `includes`, `trim`, `toLowerCase`.
- `content-visibility` (`visible` or `auto`) and `contain-intrinsic-height` (`none` or `auto <n>px`) are written to the web as authored and read by no other host: a native list is the platform's and lays out only what it shows. While a browser skips a row, the row is clipped to its box and sized by the declared length, so a row that paints outside itself, or whose real height differs from the declaration, differs between the web and a native host; the author who writes them answers for that.

The [element and style reference](ELEMENTS-AND-STYLES.md) lists the HTML and CSS emitted for each Contract spelling. Some properties, values and interactions have further limits. For build errors, see the [refusal codes](README.md#refusals).

## Preview another app

See [Preview another app](INTERACTIONS.md#preview-another-app) for fixed and interactive iframe examples and the readiness callback.
