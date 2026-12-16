# Start here: a website with Exact

The only required reading for a website: pages at URLs, served and read in a browser. A phone
or desktop app reads [Start here: building an app with Exact](start-here.md) instead. The rest is lookup.

## The idea

You write HTML's elements and CSS's properties, and the build makes the site: each page
rendered ahead or per request, sent whole, then a small script for its links and controls.

- **A tag is the HTML element it names:** `main`, `nav aria-label`, a `header` and `footer`
  beside `main`, `section aria-labelledby`, `h1`–`h6`, `table` (`caption`, `thead`, `tr`,
  `th scope="col"`, `aria-sort`), `dl` (`dt`, `dd`), `select`, `input type="search"`, `link
  href` (an `a`), `image "src" alt=""` (an `img`), `text "…"` (words; `role="heading"
  aria-level=2` makes them a heading). A `list` supplies item roles for links or cards and
  keeps each link's role.
- **An attribute is a CSS property**, with CSS's names and values: `padding="8px 16px"`,
  `display="grid" grid-template-columns="repeat(auto-fill, minmax(9rem, 1fr))"`,
  `border-bottom="1px solid var(--line)"`. A bare number is pixels; quote units and
  keywords. `row` and `column` are a flex `view`, `view` a `div`. `style Card` with its rows,
  then `class=Card`, is a class.
- **A design's tokens** live in `app.forma` by default. Import CSS custom properties
  under `:root` and dark overrides under `@media (prefers-color-scheme: dark)` with
  `bun exact.mjs forma import css tokens.css`. For shadcn or Tailwind stylesheets,
  use the [theme import guide](contract-for-agents.md#importing-a-shadcn-or-tailwind-theme).
  A row names a token as `var(--ink)` or `ink`, including inside `calc()`.
- **A page is a route**, so Back, reload, a shared link and a new tab work.
- **The page's colour is the root's `background-color`**, on the `App` view's outermost node. The
  browser paints it wherever the page does not reach: behind an iPhone's status bar, in the
  overscroll and past a short page's end, as the native hosts paint their window. A translucent
  root leaves the platform's colour. A route's own background covers only its route.

## The workflow

```sh
bun <exact2>/scripts/exact.mjs new site && cd site
bun exact.mjs pattern site   # a tested website: start from it
```

The pattern writes `app.contract` (the pages), `app.ts` (the data module), `app.test.contract`
(its tests), `server.ts` (a stand-in for its API) and `.env` (the API's origin). Its comments
say why each line is so: keep its shape, replace its content. Read
[a website](recipes/website.md) next: when a page is made, serving it, the markup,
and [hosting below a path](recipes/website-hosting.md) such as `/app/`.

|`bun exact.mjs …`|What it does|
|---|---|
|`web-build --out dist`|Compiles and builds the site. A Contract error or an `app.ts` type error fails it, naming the line: it is the one check after an edit (`npm run build`).|
|`serve dist`|Serves it, rendering `render=request` pages per request, and builds again on an edit (`npm start`).|
|`test web`|Runs `app.test.contract` in Chrome.|

Keep scratch files in `.exact/` and helper scripts in `tools/`: neither makes the build stale.

From the site directory, `bun <exact2>/scripts/exact.mjs setup --platform web` installs the
web prerequisites. A Contract and TypeScript site can use matching prebuilt tools on a machine without Rust.
Add `--check` to see which tools are already installed. See [web CI preparation](reference.md#web-ci-preparation) for a Linux test runner.

## The language

```contract
routes nav
  home "/" render=request
  item "/item/:id" render=request
  notfound render=build

shape Item
  id: string
  name: string

fn label(n: number): string = `${n} ${n == 1 ? "item" : "items"}`

component App
  resource items = loadItems() as shape Item[] else empty()
  derive q = searchParam(top(nav), "q")
  derive shown = sortBy(items.filter(i => i.name.toLowerCase().includes(q)), i => i.name)
  action follow(url: string)
    nav = go(nav, url)
  action search(v: string)
    nav = replace(nav, path("home") + `?q=${encodeURIComponent(v)}`)
  view
    view navigationKey=`${top(nav).id}` navigate=follow
      for e in stack(nav) key=e.id
        if e.name == "home"
          main navigationKey=`${e.id}`
            head title="Items"
            input type="search" value=q input=search aria-label="Search" testId="q"
            text label(shown.length) testId="count"
            list
              for i in shown key=i.id
                link href=path("item", i.id)
                  text i.name
```

|Declaration|Where|Meaning|
|---|---|---|
|`shape Name` with typed fields|file|a record: `string`, `number`, `bool`, `T[]`, `option<T>`, another shape|
|`fn name(a: T): U = expr`|file|a function of its arguments|
|`style Name` with rows; `class=Name`|file|a class of style rows; an element's own rows win|
|`routes nav`|file|the pages: `name "/path/:param" render=…`, nested to stack, `notfound`|
|`component Name` with `props`|file|the first is the root; another is called as a tag, `Card(item=i)`|
|`state x = value`|component|a stored value an action assigns|
|`derive x = expr`|component|a value computed from others, kept current|
|`resource x = source(args) as shape T else empty()`|root|a read of the data module, again when `args` change; `pending(x)`, `failed(x)`, `failure(x)`|
|`mutation x as shape T`, `send x = source(args)`|root|a write with a reply (`refreshes y` reads `y` again)|
|`action name(arg: T)`|component|what an event runs: assignments and sends, landing when it ends|

A route's entry `e` (from `for e in stack(nav)`) has `e.name`, `e.id` and `e.params.id`;
`top(nav)` is the page shown. `path("item", id)` writes a route's path, `go(nav, url)` follows
a link (on the web, a link to a page beneath on the selected stack selects another tab whose
top matches, or else pushes a new visit and history entry rather than stepping back),
`replace(nav, url)` changes the location in place, `searchParam(top(nav), "q")` reads the query
and `fragment(top(nav))` what follows `#`.

An `href` such as `"about"` or `"./about"` points to `/about` from every page.
If the site is mounted at `/app/`, both point to `/app/about`.

- **Syntax.** Indent with spaces. Subtract with spaces (`a - b`): names hold hyphens. A view
  chooses with `if`/`else` and repeats with `for x in xs key=x.id`; there is no `form` (a
  field's Enter is its `submit`).
- **Expressions** are TypeScript's: what compiles means what it means there, and what does
  not is refused with what to write. Nineteen string and array methods are methods (`s.trim()`,
  `xs.filter(x => …)`), with `xs.length`: `trim`, `split`, `slice`, `includes`, `startsWith`, `endsWith`, `indexOf`, `replaceAll`, `toLowerCase`, `toUpperCase`, `at`, `concat`, `map`, `filter`, `join`, `flat`, `toFixed`, `toString`, `isEmpty`.
  Any other (`trimEnd`, `find`, `sort`) is refused; the rest are functions (`first(xs)`, `round(n)`,
  `formatNumber(n, "decimal")`). No truthiness; absence is an option (`none`, `some(x)`,
  `match x { case some(v) => …, case none => … }`), not `null`; a value never changes
  (`xs.concat([x])`); an order is `sortBy(xs, x => x.key)`, stable (`"desc"` third).
- **The query** holds a page's filters and sort, so Back, reload and a shared link keep them.
- **A page's head:** `head title=… description=… status=404` inside the page. A path no route
  matches is the `notfound` route, which `serve` answers 404. `status` is a literal 404, 410 or
  503; put its head behind a data condition when the status depends on an answer. The default
  server waits for such a page before committing a browser navigation's HTTP status.

**The data module**, `app.ts`, exports `answer`, which `sources` implements: each source is
`(args, store, storage, native)`, `args` its arguments in order (`loadItem: async ([id]) => …`).
It answers with exactly the declared shape: an extra field fails a resource, so build each
record field by field. Type a source's result (`Promise<Result<'loadItems'>>`) so the build
names one.
It reaches only what its `grants` name: `export const grants = \`net.fetch ${API}\``, with
`const API = import.meta.env.API_BASE_URL` in `app.ts` (app.json's `env`). A client may
also read settings in an app-local module imported transitively; type-only imports
read no settings. A failed read should throw,
failing its resource. It imports its own `.ts` and pure-JS npm packages; one needing Node
(`fs`, `Buffer`) or the DOM is refused by name. A page rendered on the server has no
storage. A source still waiting there on a `storage` call is left pending: its placeholder
shows with `pending(x)` true, and the reader's page asks it once it loads. A `storage` call
the source does not wait for does not run there, and nothing it chains runs either. If the
source answers anyway, the page keeps that answer and asks the source again on the reader's device.
The render's `store` stays empty and refuses writes, including deletions. A source can handle
the error. An uncaught TypeScript store error fails its resource and keeps its placeholder;
a Rust source that returns a refusal refuses the render.

An answer that depends on the visitor cannot be decided by the server renderer,
which has no visitor. With `--render js`, a credentialed fetch stays pending:
the page shows its pending state, the checkpoint marks it unresolved, and the
browser asks after adoption. The rule covers TypeScript fetches, declared sources
and Rust `data.fetch`: `credentials: 'include'` and default `same-origin`
requests to the manifest's `app.origin`, normalized to its URL origin. Use explicit
`include` for cookie endpoints when `app.origin` is unset; use `credentials: 'omit'`
for public reads that send no cookies. See [web sessions](recipes/web-sessions.md).

A render can send a public POST that reads settled inputs. The server holds a
request with effects if its answer has already read a device fact, or if its
inputs depend on device facts or are still unresolved. Once the render sends a
request with effects, adoption keeps its answer without asking it again.

A `render=build` page is rendered once at build time, at clock zero (`performanceNow()`
reads 0, so the page holds no build date) and at the default viewport (390×844), so
reading `exactViewport()` in a `render=build` route bakes mobile markup into the static HTML
until hydration. Use `@media (min-width: 900px)` blocks (on a `style` or directly under an
element, for literal CSS style properties — LLP 1048.003 D3) or fluid CSS (`responsive-columns`
recipe) on static routes, or declare routes that branch on `exactViewport()` as `render=cached`,
`render=request`, or `render=client`.

## CSS that is not here

Each is refused at build, with the remedy; write the remedy the first time.

|CSS|Write|
|---|---|
|`border-collapse`|`border-spacing=0` on the `table`, and a `border-bottom` on each cell|
|`display="inline"`, `inline-block`|leave `display` off inside a `row`, whose items are as wide as their content; in block flow, put the box in a `row`. A `text` inside a `text` is a run of its line|
|`display="inline-flex"`|`display="flex"`, as an item of a `row` to size it to its content|
|`display="list-item"`|`li` in a `ul` (bullets) or an `ol` (numbers), which draws the marker; `list-style-type` on the list or an item chooses it (`none`, `disc`, `circle`, `square`, `decimal`)|
|`list-style-position`, `list-style="disc inside"`|leave the position off: a marker is drawn outside its item|
|`background="…"`|`background-color` (and `background-image`)|
|`width="100%"` with padding|it overflows, as in CSS: drop the width; a `flex=1` field takes `min-width=0`|

## Look it up

This guide, the pattern and the website recipe are the language a site needs; look up a
name, not a chapter. `bun exact.mjs contract vocab <name> …` answers for any tag, property,
function or recipe in one call (`contract vocab head select table media`); `contract vocab`
alone prints the card, every name on one page. `bun exact.mjs docs <heading words>` prints the
one section of the long guides that answers a question. Recipes: `website`, `web-look` and `responsive-columns` (wide layouts), `select`,
`fetch-loading-error`, `rest-backend`, `forma` (a brand), `tools` (what a browser's agent may
call, through WebMCP), `tests`.
