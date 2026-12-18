# Agent resources

Use these instructions for a checkout of [expo/exact](https://github.com/expo/exact) on `main`. For an older project, use the [Exact 2 index](https://exact.expo.dev/docs/exact2/llms.txt).

## Start prompt

```prompt Start with Exact
{{START_PROMPT}}

Build the Hello example in a new directory. Open the generated page and verify that it displays Hello world. Tell me which file to edit and how to rebuild it.
```

## Choose where code goes

Write each part of an app in the first layer that can express it:

1. **Contract** (`app.contract`): views, state, actions, routes, types, HTTP sources, local collections and tests.
2. **TypeScript** (`app.ts`): logic that Contract cannot express, as one named export for each source. It runs on `ibex3` on iOS, Android, macOS and Linux, and as a browser module on the web. See [Call TypeScript from Contract](typescript.md).
3. **Rust**: deterministic games and simulations, codecs, and work that needs a Rust crate. See [Write a game](../../@main/game/GUIDE.md).
4. **A module**: a platform API that no layer above reaches. List an `@exact/*` package or your own `local/<name>` module under `packages` in `app.json`, with the `grants` it needs. See [Build an app-owned module](../../@main/modules/AUTHORING.md).

## Look up the language

`contract vocab` prints the [Contract lookup card](../../@main/contract/reference/CARD.md): every function, tag, part and test step, the session commands and short how-tos, in one read. Run `contract vocab <name>` for one function, tag, style or recipe, and `contract vocab --all` for every table. From the checkout, run it as `cargo run --locked -p contract -- vocab`.

## Drive the app

`exact open` starts a session for the `app.contract` in the current directory and keeps it under `.exact/`. Every later command reaches the same session. Name a host (`web` or `ios`) before the target to drive that host, or none for the session's own engine. With [the testing guide's counter](testing.md#write-a-test):

```sh
exact open /
exact press increment
exact show count
exact checkpoint
exact why count
exact close
```

- **Act:** [`press`](../../@main/cli/REFERENCE.md#press), [`type`](../../@main/cli/REFERENCE.md#type), [`back`](../../@main/cli/REFERENCE.md#back), [`scroll`](../../@main/cli/REFERENCE.md#scroll) and [`clock`](../../@main/cli/REFERENCE.md#clock) move the app forward and report the requests each turn released.
- **Read:** [`show`](../../@main/cli/REFERENCE.md#show) prints the screen's or a node's text, [`style`](../../@main/cli/REFERENCE.md#style) a style value, and [`wait`](../../@main/cli/REFERENCE.md#wait) blocks until a node shows a text or a state holds.
- **Answer the network:** [`requests`](../../@main/cli/REFERENCE.md#requests) lists the requests the app is waiting on, and [`answer`](../../@main/cli/REFERENCE.md#answer) replies to one with a body file or a failure.
- **Explain:** [`why`](../../@main/cli/REFERENCE.md#why) names the turn and source line that set a state, node, request or style. [`record`](../../@main/cli/REFERENCE.md#record) prints what turns did, and [`inspect`](../../@main/cli/REFERENCE.md#inspect), [`provenance`](../../@main/cli/REFERENCE.md#provenance) and [`lookup`](../../@main/cli/REFERENCE.md#lookup) map nodes to source.
- **Return to a checkpoint:** [`checkpoint`](../../@main/cli/REFERENCE.md#checkpoint) prints where the session stands, and [`reopen`](../../@main/cli/REFERENCE.md#reopen) replays a fresh engine to an earlier checkpoint.

A session keeps the app it compiled at its first `open`. After you edit the source, run `exact close` and open it again.

## Test and verify

Write tests in `app.test.contract` and run them with `exact test`. `exact verify` walks the app's screens, URLs and requests on its own. See [Test and verify an app](testing.md).

Before you report a change as done, `exact check` reports no errors, `exact test` reports 0 failed, and `exact verify` reports `verified (hostless)` or every unknown claim is explained. Then run the app on each host it ships to. `exact dev` serves it on the web, iOS, macOS and Linux.

## Check Contract over MCP

`exact-agent-mcp` is a local MCP server that type-checks Contract files with the compiler. Build it from the checkout:

```sh
cargo build --locked -p exact-agent-mcp
```

Add a stdio server to your MCP client that runs it on your app's directory:

```json
{
  "command": "/path/to/exact/target/debug/exact-agent-mcp",
  "args": ["dev-preflight", "/path/to/my-app"]
}
```

It offers three read-only tools:

- `check` type-checks a file in the app's directory (`app.contract` by default) and returns its diagnostics.
- `check_source` type-checks unsaved source at a path, without writing it.
- `list_contract_files` lists the `.contract` files in the directory, 64 by default and at most 128.

It reads no file outside that directory and no source over 16,384 bytes, and a session answers at most 1,024 tool calls. `exact-agent-mcp manifest <app-dir>` prints the routes, query parameters (`query_params`), shapes and declared `tools` the app exposes, as JSON.

This server runs on your machine. The docs site's own server, `https://exact.expo.dev/mcp`, searches these guides with `search_docs`, `get_page_markdown` and `get_site_overview`.

## Markdown pages

Add `.md` to a page URL or request Markdown directly.

```sh
curl -fsSL -H 'Accept: text/markdown' https://exact.expo.dev/docs/start
```

## llms.txt

[The guide index](https://exact.expo.dev/llms.txt) links to the latest Markdown pages. Use it to find a guide by topic.

## sitemap.md

[The sitemap](https://exact.expo.dev/sitemap.md) includes summaries, modification dates and prerequisites.

## Terminal lookups

After [building the CLI](start.md), run `target/debug/exact help` in the checkout. Use `exact help build` to inspect build options, `exact ops build --json` for schemas and `exact explain` followed by a diagnostic ID to look up an error.

## Feedback

Check `exact feedback status` before recording any notes. Respect the user's settings. Review notes locally with `exact feedback preview` and ask before sending anything. See the [command reference](../../@main/cli/REFERENCE.md#feedback).
