# Recipe: tools an agent or the system calls

Declare a root action as a `tool` and give it a face in `app.json` so
Siri and Shortcuts (App Intents), Android assistants
([AppFunctions](https://developer.android.com/ai/appfunctions)) and a browser's agent
([WebMCP](https://webmachinelearning.github.io/webmcp/)) can call it.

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
    if not refused
      items = items.concat([`${quantity} × ${name.trim()} (${aisle})`])
  action clearList
    items = []
  view
    main
      text "Shopping" role="heading" aria-level=1
      for i in items key=i
        text i
```

```json
{ "intents": { "tools": {
  "listItems": { "title": "List Items" },
  "addItem": { "title": "Add Item", "parameters": {
    "name": { "title": "Name" }, "aisle": { "title": "Aisle" },
    "quantity": { "title": "Quantity", "type": "integer" } } },
  "clearList": { "title": "Clear List" } } } }
```

- **After the name:** `reads`, `writes` or `destroys`; then `additive` (after `writes`: adds,
  never overwrites), `idempotent` (a repeat changes nothing), `closed` (touches only
  the app's data).
- **Clauses**, in order: `returns` (string, number or bool for faced tools, else `intents-face-type`), `fails when` (`outcome: failed`), `available when` (false: `reason: unavailable`; WebMCP withdraws it, App Intents does not). Bad `enum`: `reason: arguments`.
- **Siri & Shortcuts:** a `string` `returns` speaks via `ProvidesDialog` and returns to Shortcuts; `fails when` speaks its returned string. A parameter's `prompt` sets Siri's question; `apple.systemImage` sets the shortcut's SF Symbol; `apple.openOnFailure: true` offers to open the app on failure.
- **A face's `doors`** default to `apple`, `android` and `web`. A `destroys` tool
  defaults to `apple` alone. A parameter's `entity` names an `intents.entities` kind.
- **On Android 16 and later**, an assistant with permission to call app functions
  can use `exact.app.ExactAppFunctions#addItem`. When the list reaches 20 items,
  `available when` disables the function.
- **Web:** faced tools register with `document.modelContext` (secure contexts: `https`, `localhost`, `127.0.0.1`; Chrome: `--enable-features=WebMCP`). Unset `activate=` defaults to `idle`; `activate=interaction` waits for activation.
- **Drive:** `bun exact.mjs agent web 'call addItem {"name":"Milk","aisle":"dairy","quantity":2}' state`; `state.intents` lists tools and outcomes.
