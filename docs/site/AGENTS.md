<!-- exact:begin (exact new writes this block; bun exact.mjs update rewrites it) -->
# site: an Exact app

`app.contract` is the view, `app.ts` the data module, `app.test.contract` the tests, `app.json`
the manifest: set `app.name` and `app.id` before building. The app uses Exact at
`../..` by path (`EXACT` overrides it).

This file is already in your instructions. Start from the nearest pattern: `bun exact.mjs
pattern` lists them and `pattern <name>` writes one, tested. ../../docs/start-here-site.md (a site) or
../../docs/start-here.md is the only required reading. `bun exact.mjs contract vocab <name>` answers a
name (none: the card); `bun exact.mjs docs <heading words>` a guide's
section. Run `bun exact.mjs verify` when the features work, and `verify ios|android` at the end for a
phone app. When an iPhone app is ready to try, run `bun exact.mjs share` and send its link;
repeat for each change the person should see. `bun exact.mjs help` lists the verbs, including
app.json's `"commands"`.
To look at your changes in the native app, keep `bun exact.mjs dev --ios` (or `--android`, `--mac`)
running: a saved Contract or TypeScript change reloads the running app in place, in seconds, keeping
its state where it can. Its first run takes a few minutes. Rebuild with that platform's `--run` only
when native code changed.
`bun exact.mjs update` refreshes files. Native verbs (`ios`, `mac`, `linux`, `android`, `windows`)
name their platform in app.json on first use and build in a generated workspace;
`update --without <platform>` stops shipping it.
`bun ../../scripts/exact.mjs setup --check` names what a native build lacks.

Generated, so don't edit: `exact.mjs` and this block.

## Feedback (required)

When a doc was wrong or missing, a workaround was needed, something took several tries or a
command confused you, record it: `bun exact.mjs feedback note "<what happened>"`. It attaches
exact2's commit and the last exit code, never output or code. `bun exact.mjs feedback status` says
whether notes are sent and whether to keep a diary; under `never`, skip all of this.
<!-- exact:end -->

## Serving

`bun run build` generates the pages and their Markdown, indexes and redirects. `bun start`
uses the framework server: loopback by default, `--lan` for other devices, and `--port <n>`
for a chosen port. Its automatic rebuild does not run this site's postbuild step; after
editing sources, stop the server, run `bun run build`, then start it again. A page request
between the edit and the full build removes the generated Markdown and indexes.

## Publishing

The site builds on the `docs/exact3` branch of `expo/exact`. It uses the Exact 2
compiler for the publisher. Entries beginning with `@main/` in
`constants/navigation.ts` load Markdown from one commit on `origin/main`.
Edit those guides on `main`. Edit the introduction and navigation on this
branch. The version switcher reads the frozen Exact 2 guides under
`docs/versions/exact2`.

Fetch `origin/main` before running `bun run build`. Commit the routes that
the build writes in `app.contract`. A push to `docs/exact3` runs the docs
workflow, reads the latest guides and publishes the checked output to the
production branch of the Cloudflare Pages project `exact-docs`. To refresh
the published guides after a change on `main`, push an empty commit on
`docs/exact3`. A job that builds holds no Cloudflare credentials. The deploy
job installs the pinned publisher tools and uploads the files without
running the build.

`bun run build:pages` writes the Pages bundle to `dist.pages`. The release
omits the hidden component gallery at `/_components`. The worker (`worker/index.ts`) answers a request that prefers
`text/markdown` as `bun start` does, sends the Markdown to `ChatGPT-User`, `Claude-User` and
`Perplexity-User` when they do not ask for it, and marks every host but the site's origin `noindex`. At a
page's path, an `Accept` header that gives HTML and Markdown a quality of 0 gets a 406 that lists both
URLs (RFC 9110 §15.5.7). A request with no `Accept` header gets the HTML. A
page's `.md` copy carries `Link: <page URL>; rel="canonical"`, because a Markdown file has no `<head>` to
name its page in; other `.md` files carry none. A missing path, with or without a file extension, gets a
JSON 404 when the request prefers JSON, and so does a missing `.json` path when `Accept` is absent or `*/*`.
`_routes.json` keeps the build's files away from the worker by pattern, and its JSON files by path, so a
missing `.json` path such as `/openapi.json` still reaches it. `bun
run test:worker` tests the worker, and `bun run test:pages` the tree under `wrangler pages dev`.

The worker also answers `/ask` with [NLWeb v0.55](https://github.com/nlweb-ai/website/blob/main/NLWEBSPEC.md)
(`worker/ask.ts`). `POST /ask` with `{"query": {"text": "<question>"}}`, or `GET /ask?query=<question>`,
sends the question, in lower case with single spaces, to the search index (see Search) and returns its
first 10 records as `TechArticle` results. Every word of the question but English stop words must match
(`removeWordsIfNoResults: "none"`), so a question the docs do not cover gets no results rather than
unrelated pages. These searches use the worker's own key (`workerKey`: search only, 3000 queries an hour
from one address). Algolia sees the worker's Cloudflare addresses, not the callers', so the limit caps what
`/ask` can spend apart from the search dialog's key. The searches stay out of the index's analytics
(`analytics: false`). With
`"prefer": {"streaming": true}`, or `Accept: text/event-stream` when `prefer.streaming` is absent, the
same results come as server-sent `start`, `result` and `complete` events. A malformed or empty query gets
an `INVALID_QUERY` failure with a 400, and a body over 16384 bytes the same failure with a 413, refused on
its `Content-Length` or as soon as that much has been read. No match gets a `NO_RESULTS` failure, and a
search error an `INTERNAL_ERROR` failure. A failure never repeats the question. The answer to a GET stays
in Cloudflare's cache (the Cache API) for five minutes under its normalized question; a failed search is
not kept. Every response carries `X-Robots-Tag: noindex`, and any origin can call it.

The worker also answers `/mcp`, a read-only MCP server over Streamable HTTP (`worker/mcp.ts`), with the tools
`search_docs` (the search index, see Search), `get_page_markdown` (a page's `.md`) and `get_site_overview`
(`llms.txt`). `search_docs` asks the index as the site's WebMCP `search_docs` does (`removeWordsIfNoResults:
"lastWords"`, English stop words removed), so a query that matches no page returns an empty list. It searches
through `/ask`'s code (`searchIndex` in `worker/ask.ts`), so it spends the same key's hourly limit as `/ask` and
stays out of the analytics, and its sections for a query stay in the Cache API for five minutes. The server keeps
no session. A request whose `_meta` names protocol version `2026-07-28` needs no handshake, and its
`MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers must match its body. An `initialize` request selects
an earlier version: `2025-11-25`, `2025-06-18` or `2025-03-26`. A `2025-03-26` client may batch up to 10 requests
and notifications, never `initialize`, and gets the answers as server-sent events. A request whose `Content-Type`
is not `application/json` gets a 415, so an HTML form elsewhere cannot have a browser show an answer, and no error
message repeats what the caller sent. A body over 16384 bytes gets a 413, as at `/ask`. A GET or DELETE gets a
405, and every response carries `X-Robots-Tag: noindex`. Any origin can call it; an `Origin` header that is not an
origin gets a 403. `/mcp/server-card` is its [Server
Card](https://github.com/modelcontextprotocol/ext-server-card), which names the server at the host that serves it
and carries an `ETag`, and `tools/postbuild.ts` lists the card in the agent catalog. The server's version is the
date and commit the site was built from, which `tools/pages.ts` sets (`0.0.0` in the unit tests); its name and
tools are in `worker/mcp.ts`, and `pages/agents.md` describes them for readers.

`constants/redirects.ts` holds the redirects. A moved page goes in `redirects`. A page split from a
guide takes its path from its heading, so renaming the heading moves the page. The routes block in
`app.contract` records the paths: `tools/gen.ts` stops the build when a route there has no page and
no redirect, and otherwise writes the block again. Commit the block that `bun run build` writes. A redirect or a
rewrite for any other path goes in `nonPageRules`, as the fields of a rule in [Pages'
syntax](https://developers.cloudflare.com/pages/configuration/redirects/): status 200 makes a
rewrite, and `from` can have a splat. The build writes both lists to `dist/_redirects`. Pages
applies those rules. `bun start` does not: it answers a moved page's old path with a fallback
page, and the path of any other rule with a 404.

## Prompts

A page shows the prompt in `prompts/<its source>`, after its introduction: `prompts/recipes/tabs.md`
is the prompt on `docs/recipes/tabs.md`'s page. A recipe with no file of its own shows
`prompts/recipes.md`, with `{{SOURCE}}` replaced by the recipe's path, and `bun run build` names
each recipe that does. To give a new recipe its own prompt, add `prompts/recipes/<name>.md` in the
form of the others: the task, the questions only the person can answer, the recipe's steps, a
test, the platform checks, the feedback step and what to report.

## Search

The search dialog (Cmd+K) asks the Algolia app and index in `constants/search.ts` with its
search-only key, so it works the same locally and on the deployed site. The key allows only
`search`, only on `exact_docs`, with 3000 queries an hour from one address and 20 hits a query
(Algolia dashboard, API Keys). The dialog and the WebMCP tools ask for 20 hits at most, the key's
cap. As on docs.expo.dev, the index is the Algolia Crawler's: it crawls the deployed site from
`sitemap.xml` on a schedule and writes DocSearch records (`hierarchy.lvl0` to `lvl6`, `content`,
`url`), so nothing here holds a write key. Its configuration lives in the Algolia dashboard (Data
sources, Crawler).

The dialog groups hits by `hierarchy.lvl0`, as docs.expo.dev groups its own by section: the
reader's section first, then the others by name. A heading names the section's tab before the
section when the two differ, as in "Home › Recipes". Each page shows its `description`, or its
matching text when the description does not hold the query, and up to five matching sections. The
query asks Algolia to rank the reader's `section` and `mainSection` (its tab) higher. The crawler's
record extractor writes `description` from the page's `<meta name="description">`, `section` and
`mainSection`, and a lower `weight.pageRank` for the Pitfalls pages. With nothing typed, the dialog
lists the pages that `searchSuggestions` in `constants/navigation.ts` names.

## Analytics

The docs report to the GA4 property "https://exact.expo.dev - GA4" (Measurement ID `G-L6GVXZ5W6J`)
with the events docs.expo.dev sends, and without cookies, so they show no consent banner.
`assets/analytics.js`, which `host.web.head` in `app.json` loads on every page, posts each event to
`/_event` with `sendBeacon`. It stores nothing on the device and loads nothing from Google.
`worker/analytics.ts` forwards the event to GA4's Measurement Protocol after checking it against its
list of events and parameters. It names the visitor by an HMAC, keyed by the API secret, of the day,
the IP address and the User-Agent, so a visitor counts once a day and cannot be followed across days.
It sends the country, region and city Cloudflare gives the request, never the address. A referrer
loses its query.

- The worker forwards only on `exact.expo.dev` and only when the Pages project has the secret
  `GA4_API_SECRET` (GA4: Admin, Data streams, Measurement Protocol API secrets). A local build and a
  pull request's preview send nothing, and neither does a browser that sends Global Privacy Control
  or Do Not Track.
- The script sends a `page_view` when a page loads, and again once the title changes after a route
  changes the path or the query. A session lasts as long as the page is open.
- The vote buttons (`helpful-yes`, `helpful-no`) send `page_vote_up` and `page_vote_down`.
- On the home page, a click sends `home_click` (section, link text, link URL), and a section that
  scrolls into view sends `home_section_view`. The section is the nearest `data-home-section`, a
  word that `app.json` declares under `data`.
- Each WebMCP tool call sends `webmcp_tool_call` with the tool's name, the call's outcome (`ok`,
  `failed`, `refused` or another the runtime gives) and the path where the call started. The script
  wraps `document.modelContext.registerTool`, so it sees only the tools registered after it runs. An
  `async` script runs before the `load` event, and the runtime starts after `load`, unless a click on
  an interactive control starts it sooner. The calls on that page then go unreported.
- A new event or parameter goes in both files: the worker drops what its list does not name.
  `tests/browser.test.mjs` answers `https://exact.expo.dev` from the local build and records what the
  page posts, and `tests/worker.test.ts` covers what the worker forwards.

## WebMCP tools

`app.contract` declares six tools for a browser's agent, and `intents.tools` in `app.json` holds
each one's title and the words for its parameters (`../recipes/tools.md`). `pages/agents.md` lists
them for readers.

- A tool that reads writes what it asks for to state, and the resource `answered` (`answerTool`
  in `app.ts`) holds the answer. The call ends when that resource settles. A tool whose action
  has a `send` is not read-only for the agent (`readOnlyHint`).
- A read tool's fetches are `exactHeld: true` (`../reference.md`, a long poll). The router
  scrolls to a link's fragment only once no counted request is in flight, and a held one does not
  count, so a table-of-contents link still scrolls while an agent's `search_docs` waits for
  Algolia. The search dialog's own query is not held.
- `app.ts` can fetch only `/assets/` files from the site's own origin. The tools read
  `/assets/markdown/<route>.md` and `/assets/llms.txt`, a copy of `/llms.txt` that
  `tools/postbuild.ts` writes.
- A tool's parameters are all required, each a string, a number or a bool, so an empty string
  stands for one left out.
- `tests/browser.test.mjs` gives the page a stand-in `document.modelContext` and calls each tool.
- Chrome gives a page `document.modelContext` only with its WebMCP flag, or with an origin trial
  token for the page's origin. `webmcpOriginTrialToken` in `constants/site.ts` is the token for
  `https://exact.expo.dev`, and the `/*` rule in `_headers` sends it as `Origin-Trial`. It expires
  on 30 March 2027, and `tests/pages.test.ts` fails from then on: register a new one in the
  [Chrome Origin Trials console](https://developer.chrome.com/origintrials/#/register_trial/4163014905550602241).
  Previews, `exact-docs.pages.dev` and `localhost` do not match the token and still need the flag.

## Descriptions

A page's description is under its title, and in `llms.txt`, `sitemap.md`, the page's head and the top of its Markdown.
`constants/navigation.ts` holds a written one: `description` on a page's row, the map given to
`pagesFromFolder` for a recipe, and `sectionDescriptions`, keyed by the section's anchor, for a
section of a split guide. A page with none takes its first sentence of 40 characters or more. A
section with no such sentence takes the first sentence of each item of its list, as many as fit in
180 characters. A sentence over 180 characters ends at its last full stop that fits, or is cut.
`bun run build` stops when two pages share a description, or when one is under 40 characters or
ends with a colon. It also stops when the text under a page's title repeats its description: every
sentence of it is in the page's first paragraph or list, or in what follows up to the next heading. A
description taken from that text always repeats it, so such a page needs a written one. The build
names each page whose description is cut and carries on.

## Titles

A page's `<title>` is its heading and " - Exact Docs", and its `og:title` and `twitter:title` are
its heading. SEO audits measure a `<title>` at 20 px Arial and rate one wider than 600 px as too
long, so `bun run build` stops when a `<title>` is wider. Write a shorter title for that page in `headTitles` in
`constants/navigation.ts`, keyed by the page's path: the head and the share tags use it, and the
heading, the path and the JSON-LD headline keep the heading. The build also stops when a key names
no page, and when two pages share a `<title>`, as two guides' sections with one heading do: give one
of them its own title in `headTitles`, and its own description in its guide's `sectionDescriptions`.

A recipe's heading is "Recipe: " and a phrase in lower case, as "Recipe: a remembered setting". A
phrase that starts with a name, as "Recipe: Android push through Expo" does, keeps the name's capital
once `RECIPE_TITLE_NAMES` in `tools/gen.ts` lists it. `bun run build` stops on any other recipe heading.

## Head tags

The page route's `head` in `app.contract` gives the title, description, share image and canonical
link, and the runtime keeps their tags in step when a link opens another page. `tools/postbuild.ts`
writes the other tags into each page's HTML: the page's Markdown link and JSON-LD, `llms-txt`,
`og:locale` and `twitter:site` on every page, and `og:site_name` (`exact.expo.dev` on `/` and
`Exact Documentation` on `/docs` and `/docs/*`). The runtime never changes those (and keeps the
first-loaded page's `og:site_name` across client-side navigations), so postbuild also writes each
page's Markdown link, JSON-LD and `og:site_name` to `assets/head/<path>.json` (`assets/head.json`
for the root page), and `assets/page-head.js`, which `host.web.head` loads, updates those tags once
the path changes. A new tag that differs by page needs the same. `tests/browser.test.mjs`
compares every head tag but the style sheets, after a link and after Back, with a direct load of the
page. Postbuild also writes `scrollbar.css` into every page's head as a `<style>`, so no style sheet
request holds back the first paint.

## Markdown parity

A page's Markdown carries everything that its HTML says. HTML that only a reader in a browser needs
carries `data-markdown-ignore`: the hidden agent note, the prompt card's title and subtitle, and the
previous and next links. `app.json` declares the word under `data`, as the build requires for each
`data-*` word. afdocs' `markdown-content-parity` skips an element with the attribute, so it compares
the content alone. Give new HTML-only text of this kind the same attribute.

## Link text

A link's text names what it opens, as "[Drags on iOS](...)" does, not "more" or "here".
`tools/seo-check.ts` stops the build on a link whose whole text is one of the phrases that
Lighthouse's `link-text` audit fails (`LIGHTHOUSE_VAGUE_LINK_TEXTS`), and it skips the links
Lighthouse skips: a fragment of the same page, `mailto:`, `javascript:` and `rel="nofollow"`.

## Audits and scorers

Fix what an audit (Lighthouse, afdocs, an agent-readiness score) finds when the fix serves readers
or agents: static files such as `llms.txt` and the Markdown copies, headers, and metadata. Do not add
a live endpoint, or anything else that someone must keep running, only to earn a score's points.

## Versioned docs and major-version cutover

Latest docs always build from top-level `docs/` to `/docs/...` (`/docs` is the docs home page, `/`
is a minimal placeholder linking to it, and `/docs/latest` plus `/docs/latest/*` 301 redirect to
`/docs` and `/docs/:splat`).
Archived versions live under `docs/versions/<id>/` and are registered in `constants/versions.ts`,
which also records `CURRENT_DOCS_VERSION`. `tools/gen.ts` fails whenever root `package.json`'s
`"name"` differs from `CURRENT_DOCS_VERSION`, whether or not earlier versions are archived, so a
major version bump cannot land before the outgoing version is archived and `CURRENT_DOCS_VERSION`
names the new one. A version id starts with a lowercase letter, and no two ids may give the same
route prefix (`exact2` and `exact-2` both give `exact2`). There is no manual feature flag: the
version switcher dropdown renders only when `archivedVersions` is non-empty.

Before (or right after) replacing top-level `docs/` for a major version (for example, freezing Exact 2
when Exact 3 lands on `main`):

1. Snapshot the outgoing docs from `docs/site/`:
   ```bash
   # Before replacing docs/ and root package.json (pass --next exact3 in the same cutover commit that updates package.json):
   bun run snapshot-version exact2 --label "Exact 2"

   # Or after docs/ and root package.json have already been overwritten by exact3:
   bun --cwd docs/site run snapshot-version exact2 --from-git --next exact3
   ```
   `--from-git` finds the last git commit whose root `package.json` `"name"` matched `exact2` (or pass
   `--from-ref <ref>` explicitly). This copies top-level `docs/*.md` (excluding `diary.md` and
   `issues.md`), `docs/recipes/`, `docs/site/prompts/`, and a stripped, frozen `navigation.ts` into
   `docs/versions/exact2/`, registers `exact2` in `constants/versions.ts` with the commit it copied
   from, and updates `CURRENT_DOCS_VERSION` to `exact3`. An archived page's link to a file that is
   not one of its pages, such as `../contract/README.md`, opens that file on GitHub at the recorded
   commit.
2. Replace top-level `docs/` and `constants/navigation.ts` with the new Latest docs, and add any
   moved-page redirects in `constants/redirects.ts`.
3. Rebuild and commit the updated routes block in `app.contract`:
   ```bash
   bun run build
   ```
   The build emits `/docs/exact2/...` pages, `/docs/exact2/llms.txt`, `version`/`archived` frontmatter
   on archived `.md` mirrors, `<meta name="robots" content="noindex, follow">`, and one wildcard
   `X-Robots-Tag: noindex` rule for `/docs/exact2/*` in `_headers` (`/assets/markdown/*`, the
   copies the app reads, is `noindex` for every version), while keeping `sitemap.xml`,
   `sitemap.md`, and `/llms.txt` scoped to Latest (with a single footnote line in `/llms.txt` linking
   to `/docs/exact2/llms.txt`). Files under `docs/versions/` are outside `scripts/caps.mjs`'s recipe
   caps and Rust doc-test scans (`contract/cli/tests/it/docs.rs`).
4. Update the Algolia Crawler configuration in the Algolia dashboard to exclude archived paths:
   add `"!https://exact.expo.dev/docs/exact2/**"` so Cmd+K, `/ask`, and `/mcp` `search_docs` stay
   Latest-only.
5. Pause `exact-docs-watcher` during the cutover, then reset its cursor once the new Latest docs land
   on `main`.
