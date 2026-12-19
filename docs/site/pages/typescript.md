# Write app logic in TypeScript

An app's `app.ts` holds functions that Contract calls by name, for work that is easier to write in TypeScript than in Contract, such as parsing, formatting, checking input and calculating. The web runs `app.ts` as JavaScript modules in the browser. Native hosts compile it to bytecode and run it in ibex, Exact's JavaScript engine, and `exact test` runs it the same way.

By default, a function in `app.ts` computes its answer from its arguments or awaits an operation from an [app-owned module](../../@main/modules/AUTHORING.md). For a network request, declare a `source` in Contract (see [Data on the web](../../@main/web/DATA.md)).

This guide covers that default. For browser APIs, shared module state or dynamic imports on the web, see [Trusted browser sources](../../@main/web/DATA.md#trusted-browser-sources). With `"modules": ["app-sources"]` in `app.json` and no `modules/web` directory, the web build uses the TypeScript tools to bundle `app.ts` with the page's full privileges.

## Export a function

In this example, a resource summarizes a title as you type. The **Save** button validates the title and reports an error if it's empty. To keep the title between launches, see [Keep data on the device](data.md).

Create `app.json`, `app.contract`, `app.ts` and `text.ts` in a new folder called `words`.

```json app.json
{
  "name": "Words",
  "app": { "id": "com.example.words", "name": "Words" }
}
```

```contract app.contract
type Summary = {
  words: number,
  longest: string,
}

type Saved = {
  title: string,
}

component Editor:
  state draft = "Exact runs TypeScript"
  resource summary = summarize(draft) as shape Summary
  mutation saved as shape Saved
  derive saveCode = match failure(saved) { case some(f) => f.code, case none => "" }
  action edit(v: string):
    draft = v
  action save:
    send saved = checkTitle(draft)
  view:
    column gap=8:
      input value=draft input=edit aria-label="Title" testId="draft"
      text `${summary.words} ${summary.words == 1 ? "word" : "words"}, longest: ${summary.longest}` testId="summary"
      button "Save" press=save testId="save"
      if saveCode != "":
        text `Not saved: ${saveCode}` role="status" testId="save-code"
```

```ts app.ts
import { words } from "./text";

export function summarize(text: string): { words: number; longest: string } {
  const list = words(text);
  let longest = "";
  for (const word of list) {
    if (word.length > longest.length) longest = word;
  }
  return { words: list.length, longest };
}

export async function checkTitle(title: string): Promise<{ title: string }> {
  const trimmed = title.trim();
  if (trimmed === "") {
    throw Object.assign(new Error("A title is required"), { code: "E_EMPTY" });
  }
  return { title: trimmed };
}
```

```ts text.ts
export function words(text: string): string[] {
  return text.split(/\s+/).filter(word => word !== "");
}
```

### Read the result in a view

The view reads `summary.words` and `summary.longest` from the record that `summarize` returns.

- If a name doesn't refer to a declared `source`, a built-in or a module operation, Contract calls the `app.ts` export with that name. Here, `summarize(draft)` calls `export function summarize`.
- A resource calls its function again whenever an argument changes, so the summary follows each keystroke.
- An action calls a function with `send`, as a mutation: `send saved = checkTitle(draft)`.
- A keyed resource calls a function once for each key, as in `resource answers = read(id) for id in ids as shape string`, and keeps the answers in the order of `ids`.

### Run the example

After [building the CLI](start.md), run these commands from the checkout. Replace `words` with the folder's path. The build needs a new output directory.

```sh
mkdir -p target/site
target/debug/exact --static-web build words --out target/site/words --json > target/site/words.json
bun web/serve/serve.mjs --publication target/site/words
```

The page shows **3 words, longest: TypeScript**. Clear the field and select **Save** to see **Not saved: E_EMPTY**.

To run the same functions in ibex, [install the TypeScript tools](#check-your-code) for the import from `./text`. Add `app.test.contract` to the folder and run `target/debug/exact test words`.

```contract app.test.contract
test "summary":
  clock settle
  expect text "summary" == "3 words, longest: TypeScript"

test "empty title":
  type "draft" ""
  tap "save"
  clock settle
  expect text "save-code" == "Not saved: E_EMPTY"
```

## Show a write while it is pending

To update a total on the same tap that sends a write, derive the displayed value in Contract. Suppose each mark adds one to the total and the app sends one mark at a time.

```contract
  resource total = loadTotal() as shape number else empty()
  mutation marked as shape bool refreshes total
  derive shownTotal = pending(marked) ? total + 1 : total
```

Display `shownTotal` and set `disabled=pending(marked)` on the button that sends `marked`. When the write succeeds or fails, the view goes back to reading `total`. It can show the previous answer until `loadTotal()` answers the refresh.

Named TypeScript sources receive only the arguments in their Contract calls. There is no automatic `overlay` hook. For a calculation in TypeScript, use a second resource that calls `projectTotal(total, pending(marked))`. The view gets the result when that call answers. If several writes can be outstanding, track the proposed changes in state and pass them explicitly. `pending(marked)` only tells you whether any write is pending.

## Match the types

Contract checks each answer against the type that the resource or mutation names. The function's TypeScript types follow from the Contract types:

| Contract | TypeScript |
| --- | --- |
| `number` | `number` |
| `bool` | `boolean` |
| `string` | `string` |
| A string enum such as `enum<"low", "high">` | A union of its string literals, such as `"low" \| "high"` |
| A record | An object with the same fields |
| A list, `T[]` | An array, `T[]` |
| An option, `T?` | `T \| null` |

A function can return its answer or a promise of it. Contract has no bytes type, so a function cannot return an `ArrayBuffer` or a `Uint8Array`. The web refuses TypeScript `enum` declarations, so use a string literal union for a Contract string enum. A declaration such as `enum Level = Low | High` defines cases and has a different type.

With the TypeScript tools installed (see [Check your code](#check-your-code)), a build also checks each function's signature against the call. A call such as `greet(name)` cannot use an export that requires both `name` and `suffix`.

## Return a failure

A function fails by throwing, or by rejecting its promise. The failure's `code` is the error's own `code` property when that is a string of 1 to 64 printable ASCII characters without spaces, as `"E_EMPTY"` is above. Otherwise the code is `"error"`. A `code` that a getter returns does not count.

Read the code with `failure(saved).code`, inside a `match` as in the example.

## Wait for a promise

An `async` function works on every host. On the web, iOS, macOS and Android, an `async` function can `await` an operation imported from an app-owned `local/<slug>` module (see [Build an app-owned module](../../@main/modules/AUTHORING.md)). On Linux, an app cannot combine Linux modules with an `app.ts` worker.

No host gives `app.ts` a timer or a `fetch` request to wait for. In ibex, any promise other than an app-owned module call must settle before the call returns, from work the call itself does. A promise still waiting at the end of the call fails with the code `"error"`.

## Split code into files

`app.ts` imports other files of the app by relative path, with named imports, such as `import { words } from "./text"`.

- To run on every host, import only `.ts` files inside the app folder with named imports.
- The web refuses packages from `node_modules`, default exports, re-exports and `import()`. Native builds can bundle pure packages from `node_modules` and accept default exports and re-exports inside imported files.
- A file that `app.ts` imports only for its types, with `import type`, is checked but not published.
- On the web, each file can be at most 256 KiB.
- Native hosts refuse an export of `app.ts` that Contract does not call, other than `grants` (`contract-ts-exports`). Keep helpers in another file, as `words` is in `text.ts`.
- `app.ts` can import operations and types from an app-owned `local/<slug>` module listed in `app.json` (on the web, iOS, macOS and Android), but cannot import a standard package (`@exact/*`). Call a standard package's operations from Contract instead.

## What a function can use

The web and ibex give `app.ts` different sets of globals. This table lists what works on each:

| Feature | Web | ibex (native hosts and `exact test`) |
| --- | --- | --- |
| Strings, arrays, `RegExp`, `TextEncoder` | Yes | Yes |
| `Intl` | Yes | No |
| `Date` | No | With the `clock` grant |
| `crypto.randomUUID()`, `crypto.getRandomValues()`, `crypto.subtle.digest()` | No | With the `crypto.random` grant |
| `Math.random()` | No | No |
| `fetch` and `setTimeout` | No | No |
| `window`, `document`, `navigator`, `self` | No | No |

The web refuses each "No" when it builds the app, with `web.static-required`. The native build refuses `Math.random()`, `setTimeout`, and `Date` and `crypto` without their grants, with `contract-ts-admission`, and `window`, `document`, `navigator` and `self` as forbidden globals. ibex has no `fetch` or `Intl`: the build accepts them, and a call that uses one fails.

`app.ts` declares grants in one export, one grant on each line:

```ts
export const grants = `clock
crypto.random`;
```

Named sources receive no `Storage` object. Native builds and the hostless runner refuse `sqlite.open` in `grants`. For [data kept on the device](data.md), check which hosts support `persist` and `collection`. If your iOS app needs SQLite, keep the connection in an [app-owned module](../../@main/modules/AUTHORING.md) and expose each transaction as one async operation. Each call to a named source starts with fresh module state in ibex.

The web also refuses state outside a function: a top-level `let` or `var`, a top-level statement, and a top-level `const` whose value can change, unless it is wrapped in `Object.freeze`. Write functions that use only their arguments and constants, so they behave the same on every host.

ibex stops a call that runs longer than 2 seconds, gives each runtime 64 MiB of memory and 1 MiB of stack, and refuses `eval` and `Function`.

## Check your code

`exact check web`, `exact check macos` and `exact check linux` compile `app.ts`. For named sources, `exact check ios`, `exact check android` and `exact check --strict` check the form of the `grants` export and flag `sqlite.open` without compiling TypeScript. Run the target build to check the full module.

[Install the TypeScript tools](start.md#typescript-tools) in the cache. Exact looks for `exact/ts-tools/esbuild-0.28.2-tsc-7.0.2` under `$XDG_CACHE_HOME` and then `$HOME/.cache`. If you set `EXACT_TS_TOOLS_DIR`, Exact looks only there for esbuild and TypeScript. Android then needs `bin/exact-ts-build` in the same directory.

Without the tools, the web still builds the Words example and reports `web.ts-check-skipped`. Both `exact check macos` and `exact check linux` fail with `contract-ts-tools-missing` for any `app.ts`. The `exact test` command runs a single-file `app.ts` inline but reports the same error when it imports other files.

## Choose where logic goes

- A short calculation over state: a `derive` in Contract.
- A longer calculation, parsing or formatting: a function in `app.ts`.
- A request to a server: a `source` in Contract.
- A platform feature, such as the camera or a file: a standard package or an [app-owned module](../../@main/modules/AUTHORING.md).

A data source written in Rust works on one host at a time today (`rust.module.package` on the web, a `logic/` crate on Linux, `store.rs` on macOS), so put logic that every host runs in `app.ts`.
