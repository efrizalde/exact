# Data on the web

## Data layers and `app.ts`

Author app logic on the `Contract -> .ts -> Rust` ladder:

- **Declared HTTP reads and mutations:** write `source` blocks (`url`, `method`, `body json`, `header`) in Contract and call them from `resource` and `mutation` (`send`).
- **Durable local rows** on hosts with an origin collection port use Contract `collection` and `write`. For static publication, see [Offline data on the web](#offline-data-on-the-web).
- **TypeScript (`app.ts`)** exports one named pure function per declared Contract source. Share helpers with named relative imports such as `import { label } from "./effects/label"`. Static web checks every imported `.ts` file inside the app, up to 256 KiB per file, and publishes the group as browser ES modules. A relative file reached only through type imports, such as `import type { Name } from "./types"` or `import("./types").Name`, joins the signature check and is not published. Use declared Contract sources for HTTP mutations and authenticated requests. A keyed resource can call the same export for each item. For example, `resource answers = read(id) for id in ids as shape string` calls `read(id)` and returns answers in the order of `ids`.

With the TypeScript tools installed, `exact check web` and static publication check the selected `app.ts` files against the same generated source declarations as `contract build`. A call such as `greet(name)` cannot use an export requiring both `name` and `suffix`. Supply the second argument or make it optional in the export. Editor checks use the supplied Contract buffers. If the tools are unavailable, `web.ts-check-skipped` reports the missing signature check. The publisher still checks imports, exports and purity.

### Calling an API after web sign-in

For a page at `https://app.example.org` whose API requires a bearer token, expose the API through a backend on `https://app.example.org`. Configure `auth.web.kind` as `cookie-session` and set its `session`, `signIn` and `signOut` paths. The backend holds the token and sets an `HttpOnly`, `Secure`, `SameSite=Lax` session cookie. The browser sends that cookie to the page’s own origin. The backend checks the session and adds the bearer header when it calls the upstream API.

```contract
type Profile = { name: string }

source me() -> Profile:
  url "https://app.example.org/api/me"
```

Call `me()` from a resource gated on `account.state == "signed-in"`. Send writes to the same backend using a declared source and mutation. A `{secret:…}` source header is refused by the web publisher. The current cookie-session publisher supports an interactive page without Contract routes. See the [account manifest](tests/auth-cookie/app.json) and [working Contract reads and writes](tests/auth-cookie/app.contract).

### Porting an Exact 2 data module

Give each Contract source a named export in `app.ts`. For example, a call to `hello(n)` selects `export function hello(n: number)`. Move shared computation into local TypeScript modules. On the web those modules become ESM. The mobile TypeScript toolchain compiles app logic to `.ibc` for ibex3.

A mutation can also request a pure result from a named TypeScript export. For example, `send saved = formatDraft(draft)` calls `export function formatDraft(draft)` after the action commits. The reply must match the mutation’s declared shape. On success the mutation refreshes its resources and runs its `then` action.

When a resource's or mutation's TypeScript export throws or rejects, the `code` of its `Failure` is the error's `code` data property, such as `"E_CONFLICT"`, if that is a string of 1 to 64 printable ASCII characters without spaces. Otherwise the code is `"error"`. Read it with `match failure(saved) { case some(x) => x.code, case none => "" }`.

Move each authenticated write from the old `answer` dispatcher to a declared HTTP source. The source owns the method, URL, headers and body. The action sends the mutation and its `refreshes` clause names the reads to reload. Express an optimistic local change on the web as a Contract state write and handle the mutation's pending and failure states in the UI.

A keyed read can use a declared HTTP source or a pure TypeScript export. Members retain their identity across reordering. Removing a key releases that member, and a late answer cannot replace a value after the key returns. File access and native operations need their own host capabilities.

A web action can keep `copyText(value)` when `app.json` declares the `clipboard.write` grant. See [Copy text on the web](../contract/reference/docs/recipes/native-module.md#copy-text-on-the-web).

Use `openURL(url)` to open a new tab or `share(title=, text=, url=)` to ask the browser to share a link. Both need an active user gesture. URLs must use HTTP or HTTPS, or start with a single `/`. The web host rejects credentials in URLs, file shares, and completion handlers for `openURL`.

### Trusted browser sources

If a source needs browser APIs, opt in with `"modules": ["app-sources"]` in `app.json`. This gives the module the page's full origin privileges. Publish only trusted code and keep secrets out of the module and its assets.

Without a `modules/web` directory, export a function for each source from `app.ts`. The publisher checks the signatures with the TypeScript tools and bundles the selected exports with esbuild. Functions can share module state and load a helper on demand with `await import('./helper')`. Declare public settings in `app.json` with `"env": ["API_BASE_URL"]` and read them directly as `import.meta.env.API_BASE_URL`. The build takes the first value from the environment, `.env.local` or `.env` beside `app.json`. A missing value is `undefined`.

To supply a separate web implementation, export `implementation()` from `modules/web/index.mjs` and return an object with a method for each app source. This entry takes precedence over `app.ts`.

Set `fn.pure = true` on a source method only if it computes its result from its arguments and has no side effects. Once the app module loads, the host can run an ordinary marked read before commit and discard its result on rollback. Paged reads and mutations still start after commit. For all three calls the host rejects streams and promises from marked methods before decoding the reply. Unmarked methods may return promises.

Methods take positional arguments and may return promises. Contract checks the reply shape. An ordinary read may also return a `ReadableStream` of replies. Its reader stays live until the stream ends, the request changes, its gate closes or the page retires. Implement `cancel()` to release the underlying connection. `current(read)` stays true while refreshing the same arguments, including changes to trailing `with` values.

A committed reply can feed a new read, even when the two reads change roles after navigation. Exact checks each key again before dispatch. Include the team or grant in the request key and check `current(read)` and the grant in the reply before using private data. Keep each chain of requests finite. A cycle through pending flags, page gates or derives still fails the order check. See [the stream and file tests](tests/app-data-browser.test.mjs).

### Offline data on the web

Run `exact check web app.contract --json` in the app directory before porting a collection. The unqualified check accepts both Notes declarations. Host admission depends on where the rows live.

| Target | [Local fixture](../apps/notes/fixtures/local/app.contract) (local rows) | [Notes release](../apps/notes/release/app.contract) (account rows) |
| --- | --- | --- |
| Static web | Refused | Refused |
| Android | Refused | Refused |
| iOS | Qualification build only | Admitted by the account build |
| macOS | Admitted by the native host | Refused |

The [web publication census](src/census_tests.rs) tracks the missing origin collection port. [LLP 1172.026.006](../llp/1172.026.006-the-first-collection-an-app-reaches.spec.md) describes the native port. Until the publisher carries it, a static build stops at the collection declaration.

For a small preference or draft, declare a root slot such as `state draft = "" persist`. Its default storage key includes the plan digest and its JSON save limit is 65,536 UTF-16 code units. To carry it across publications on the same origin, list `"draft": {}` in `web_settings.slots` and keep the namespace, version and slot name stable. To keep a choice in the current tab across reloads, use `"draft": {"scope": "window"}`. This reads and writes sessionStorage, including any legacy key. Each stable value must fit in 16 KiB of UTF-8 JSON. Both forms support scalars, optional scalars and scalar lists. An accepted turn saves a slot only when its value differs from the value the page loaded or last saved, so a page that changes one slot leaves the other slots as another tab saved them. A failed save is tried again on the next accepted turn. See [Sharing browser settings across publications](../contract/reference/docs/recipes/persisted-setting.md#sharing-browser-settings-across-publications).

For an offline web editor with thousands of records, store rows in IndexedDB from an app-owned view. Declare the view tag (for example, `"modules": ["diary-editor"]`) in `app.json` and mount `diary-editor` in Contract. Implement the view in `modules/web/index.js` and keep shared calculations in pure TypeScript. The [app-owned view example](src/modules.rs#L561-L601) shows the module exports, Contract props and message handler.

Open a database with a stable app-specific name and create an object store with `keyPath: "id"` during its version upgrade. Read an entry with `get(id)`. Save an insert or edit with `put(record)` in a `readwrite` transaction, keeping the same ID on edits. Report success when the transaction completes, surface open or transaction failures to the editor, and close the database when the view is destroyed. The same browser profile and serving origin can reopen those rows after publication. The view owns schema upgrades. If it syncs edits, store each pending edit with its retry ID and reuse that ID on retry. Local writes work offline once the page has loaded. An offline launch also needs a cached page and assets.

#### Signed-out Notes on the web

**Blocked on web support for one local collection.** The first milestone is to run [the local Notes fixture](../apps/notes/fixtures/local/app.contract) unchanged while signed out. The storage backend is still open. Account storage, multiple collections and aggregate queries are separate work.

In a clean copy of `apps/notes/fixtures/local`, run both commands with a fresh output path.

```sh
exact check web app.contract --json
exact --static-web build . --out ../site
```

Today both commands report `web.input-invalid` at the `notes` declaration and the build writes no site. Use the following checks to track the port.

- [ ] Both commands succeed. Serve the published site in a fresh browser profile.
- [ ] Add two notes with distinct titles. Verify that the newer note appears first and record both IDs.
- [ ] Edit and save the older note. Verify that it moves to the top by `updatedAt desc`, retains its ID and leaves exactly two notes.
- [ ] Reload on the same origin. Verify both IDs, the edited title and the order.
- [ ] Serve a second publication with a changed plan digest on the same origin. Reopen it in the same profile without clearing storage and verify the same two notes and order.

### Reads and saves in a routed form

Use the declarative `outlet` when a screen owns the request. A fixed child of a route can declare a resource with arguments supplied by that route. In [the visits example](tests/routes/visits.contract) two copies of the section own different reads. Back restores the surviving visit's values. A conditional section, a hand-written loop or a child-local state key needs a different owner. Put that read on a stable ancestor and pass its result down.

Keep drafts in the editor. For a save that can outlive Back, pass in an action from the root. The [settings example](tests/routes/settings.contract) has four independent edits, one operation in flight and an explicit reload. It sends the loaded revision with each edit. Reload updates the saved snapshot and leaves drafts alone. A forced refresh covers the whole lifted resource family, so this example opens one editor at a time.

Losing a response leaves the write outcome unknown. Prefer retrying with the same operation key and payload if the endpoint supports idempotency. The example exercises a non-idempotent append instead. Its service scopes operation numbers to a single session and can atomically reject a still unseen request. Only use Resolve with that guarantee. A new tab or a page reload needs a new namespace. A durable outbox requires persistence before dispatch.

### Formatted replies and ordered history

Use plain `text` for live editable content. For a formatted response after publication, a service can send ordered runs of `{ text: string, strong: bool, code: bool }`. A Rust producer can call [`exact_markdown::reply_runs`](../markdown/src/reply.rs) on one complete message. It returns literal text for unsupported formatting and declines messages over 2,048 bytes. Render each run as text. Keep the choice of font and weight in the view. A link in a reply grants no action.

The [history example](tests/routes/replies.contract) fetches a page on demand and keeps eight entries. It validates the echoed feed and cursor, sequence order and run bounds before replacing visible state. More fetches the next page. Snapshot explicitly replaces history after expiry. This requires a history API. It cannot subscribe to a server that only sends events. The [browser tests](tests/routed-input-mutation-browser.test.mjs) supply example service responses for all three screens.

For an editor buffer, `exact check --strict --stdin` checks preview admission against that buffer and saved imports. For a web release, also run `exact --static-web build APP --out NEW_DIRECTORY`. A strict preview check alone cannot establish publishability.


## Follow a declared stream

The [reply viewer](tests/fixtures/live-replies/app.contract) follows a same-origin GET. In [app.json](tests/fixtures/live-replies/app.json), `event_streams.event.on_event` names the root action that runs once per decoded event. Set `idle_ms` to the longest expected gap between bytes. Send a comment heartbeat to keep an otherwise quiet connection open. This standalone web beta needs an unkeyed resource without arguments, a pointer, an Accept override or `keep`. Optional `on_open` and `on_end` callbacks take no arguments. Callbacks cannot refresh resources. To fetch paginated history alongside a stream, declare a separate resource with `pages`.

For the example, send HTTP 200 with Content-Type `text/event-stream`. End each record with a blank line.

```text
data: {"snapshot":true,"text":"Build started"}

data: {"snapshot":false,"text":"**Tests passed**"}

```

A malformed event stops this reader. Earlier commits remain visible. Refresh explicitly to reconnect. Use a new snapshot or a separate history request to recover a gap. The example preserves order within one connection. It offers no replay guarantee. Other targets refuse the stream declaration. Use the static web build to check this entry.

## Preview a selected Markdown document

Turn on `"web_live_markdown": true` in the manifest and use `text event.text markup="markdown"` for a single reply. For a transcript, read a list field directly from a live resource or pass the field to a component as a list prop. The resource can wait for startup with a `when` gate.

```contract
for entry in reply.entries key=entry.id:
  column gap=4:
    text entry.id
    if entry.assistant:
      text entry.text markup="markdown" testId=entry.id
    else:
      text entry.text
```

Use a stable row field as the key. The reader formats only the selected text, so a user message like `**hello**` stays literal. Moving a reply preserves its formatting without parsing it again.

A row can use a `column` or `row` with numeric `gap` and `padding`. Keep a single Markdown binding across all branches. Beside it or in either arm of a row condition, you can show plain text from a literal or row field, offer a button or list files. For example, a change card can use these children in the `else` arm when the app tracks a selected ID and each entry carries a list of files.

```contract
button (selected == entry.id ? "Hide" : "Review") press=choose(entry.id) aria-expanded=(selected == entry.id)
for file in entry.files key=file.name:
  text file.name
```

A button takes one row field as its action argument. Its label, `aria-expanded` and `disabled` can read state. Read a nested list directly from the row and key it by a field of its own items. Each item can show plain text from literals or its own fields. Keep handlers off the Markdown text and leave the outer list unfiltered and unwindowed. A precomputed row still requires a single unconditional Markdown text with constant properties.

A client-routed page can read a transcript from a serving source, even with no buttons or editor. Use a resource gate to wait for startup. Keep event streams in a standalone entry. Snapshots, fragments and static page enumeration still exclude the live reader.

The publisher includes the shared Rust reader only for a changing binding. The bundled server uses the recorded script digests and `'wasm-unsafe-eval'` on this page. On an external host use its recorded `reader_policies` header. If the reader is unavailable the original text stays visible. Links, images and values above 16 KiB or 512 pieces also stay literal. Use typed runs for feeds.

## Edit a Markdown document

Use `textarea markup="markdown"` for source edits. The field's `selectionchange` handler receives an `InputEvent` with UTF-16 offsets. Its `select` handler receives a `MarkdownSelection`. To apply a toolbar command, use `format("draft", "bold")` with the field's ID. The editor needs WebAssembly and accepts up to 128 KiB of source and command text per edit. Without WebAssembly, the field still accepts plain text. An editor can share a publication with routed pages and static page enumeration; snapshots and fragments exclude it.

Set `"web_styled_markdown": true` to hide Markdown syntax in fields mounted on the client. Each field uses the reader's styles, keeps Markdown in its value and reports source offsets. Undo and redo stay with that field and reset when a new value replaces the draft. Server-rendered fields and browsers without plaintext editing support retain a native textarea.

Declare `markdown-paragraphs` in the manifest's `data` list and set `data-markdown-paragraphs="true"` on the field to start a new paragraph with Enter. Shift+Enter inserts a line break. In a list or quote, both keys continue the block.

With `web_live_markdown` enabled and no static page enumeration, an editor page can also preview changing text in keyed rows and routes. The reader accepts up to 64 KiB and 512 pieces when one of the options below is active. Its `selectionchange` handler receives UTF-16 source offsets, even inside a table cell.

Declare any of the following data keys in the app manifest and set the attribute to `"true"` on the Markdown text.

- `data-markdown-links` enables HTTP, HTTPS and root-relative links. They open in a new tab without an opener or referrer.
- `data-markdown-tables` draws pipe tables with column headers.
- `data-markdown-source-selection` reports a caret on click or tap and a range after a mouse drag. Use it to open the editor at the selected text. Links keep their own actions.
- `data-markdown-preview` shows only the first line as plain text. It overrides links and reduces a table to its headings.
