# Recipe: tools for agents and system callers

Declare a root action as a `tool`. Its entry under `intents.tools` in `app.json` is its
*face*. The compiler uses it to describe the tool to callers such as a browser's agent
([WebMCP](https://webmachinelearning.github.io/webmcp/)). The prebuilt iOS host cannot
run these tools through Siri or Shortcuts.

```contract
routes nav
  home "/" render=build

component App
  state items: string[] = []
  state lastFailed = false
  tool listItems reads "The shopping list, one item per line." = listItems
    returns items.join("\n")
  tool addItem writes additive closed "Add an item. Fails for an empty name." = addItem
    returns `${items.length} on the list`
    fails when lastFailed
    available when items.length < 20
  tool clearList destroys "Remove every item." = clearList
    available when items.length > 0
  action listItems
  action addItem(name: string, aisle: enum<"produce", "dairy", "other">, quantity: number)
    let refused = name.trim() == ""
    lastFailed = refused
    if !refused
      items = items.concat([`${quantity} × ${name.trim()} (${aisle})`])
  action clearList
    items = []
  view
    main
      text "Shopping" role="heading" aria-level=1
      for i in items key=i
        text i
```

Add this `intents` entry to `app.json`.

```json
{
  "intents": {
    "tools": {
      "listItems": { "title": "List Items" },
      "addItem": {
        "title": "Add Item",
        "parameters": {
          "name": { "title": "Name", "description": "The item to buy." },
          "aisle": { "title": "Aisle" },
          "quantity": { "title": "Quantity", "type": "integer" }
        },
        "apple": {
          "phrases": ["Add an item with ${applicationName}"],
          "authentication": "required"
        }
      },
      "clearList": { "title": "Clear List" }
    }
  }
}
```

- **After the name:** `reads`, `writes` or `destroys`; then `additive` (after `writes`: adds,
  never overwrites), `idempotent` (a repeat changes nothing), `closed` (touches only
  the app's data).
- **Clauses**, in this order: `returns` (a faced tool's is a string, number or bool, else
  `intents-face-type`), `fails when` (true after the action: `outcome: failed`), `available when`
  (a false condition refuses the call with `reason: unavailable`). An `enum` outside its
  list gives `reason: arguments`.
- **The face** requires a `title`. A string parameter's `entity` names a kind in
  `intents.entities`. Only a number can specify `"type": "integer"`. The default
  `doors` are `apple`, `android` and `web`. A `destroys` tool can use only `apple`.
- **On the web** a page registers its faced tools with `document.modelContext` once its script
  runs. A route with no `activate=` that would otherwise wait for the reader is `idle` in an app
  with a faced tool on the web door, so the tools are registered after load; a route that says
  `activate=interaction` registers them only when its script starts (the pitfall's triggers).
  `document.modelContext` exists only in a secure context: `https`, `localhost` or `127.0.0.1`,
  not a LAN address over `http`. Chrome: `chrome://flags/#enable-webmcp-testing`, or
  `--enable-features=WebMCPTesting`; without it the page runs as before.
- **Check the declarations and manifest** with `exact check`. Use `exact test` for
  in-app actions (`call` is not an authored test step).

## Use the action on iOS

The only Apple settings on a tool are `apple.phrases` (each includes `${applicationName}`)
and `apple.authentication` (`required`, `local` or `always`). Use a parameter's `title` and
`description` to explain the input and `fails when` to report failure. No manifest field
sets a custom Siri prompt for a missing value or offers to open the app on failure.

Remove `prompt` from parameters and `apple.openOnFailure`, `apple.systemImage` or
`apple.tool` from the tool. For each of these, `exact check` reports `[app-manifest]`
with `Remove unknown key` at the field's path. `exact build ios --plan` stops with
`build.stamp-refused`.

For the example above, `exact build ios --plan --json` exits 0 with `stampable: false`.
Its `native_reasons` list names both `/intents` in the manifest and `table.tools` from
the Contract declarations.

For the prebuilt host, omit `intents` and the `tool` declarations with their clauses.
Move the 20-item check into the `addItem` action and call it from a button. Ask for
the name in an `input` and show an error beside it when `lastFailed` is true.
