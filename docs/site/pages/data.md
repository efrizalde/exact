# Keep data on the device

An app can keep two kinds of data on the device: a small value, such as a setting or a draft, and a collection of records that the app adds, changes and removes. Each kind runs on a different set of hosts today.

| Data | Declare it with | Web | iOS | Android | macOS | Linux |
| --- | --- | --- | --- | --- | --- | --- |
| A small value | `state name = value persist` | Saved | Saved | Saved | Saved | Not saved |
| Records | `collection` and `write` | Refused | Only per signed-in account | Refused | Saved | Saved |

"Not saved" means that the host runs the app, but the value starts from its declared value at each launch. "Refused" means that `exact check <host>` stops at the declaration.

Data from elsewhere has its own guides:

- A server's answers: [Data on the web](../../@main/web/DATA.md) declares a `source` and reads it with a `resource`.
- A calculation in TypeScript: [Write app logic in TypeScript](typescript.md).
- Records that belong to a signed-in account: [Sign-in and secrets](sign-in.md).

## Save a small value

`persist` on a state of the root component keeps its value between launches. The host reads the value when the app starts and saves it after each action that changes it.

```contract
component Settings:
  state units = "metric" persist
  state recent: string[] = [] persist
  action choose(u: string):
    units = u
  view:
    column gap=8:
      text `Units: ${units}`
      button "Metric" press=choose("metric")
      button "Imperial" press=choose("imperial")
```

- A persisted state holds a number, a string, a bool, or an option or list of those. A string can have a fixed set of values, as in `state level: enum<"low", "high"> = "low" persist`. A declared type such as `enum Level = Low | High` or a record gets `type-persist-type`. Save the selected case as a string or each field as a separate state.
- Only the root component's state can be persisted. A child component's state is refused with `type-persist-child`.
- The web keeps each value in the browser's `localStorage`. [Offline data on the web](../../@main/web/DATA.md#offline-data-on-the-web) covers its size limit and how to keep a value across publications.
- iOS and macOS keep each value in the app's preferences, named after `app.id` in `app.json`; without an `app.id`, values are not saved or loaded. Android keeps each value in the app's private `SharedPreferences` (`exact.state`). On iOS, macOS and Android, a value longer than 16 KiB once encoded is not saved.

### Isolate a packaged macOS probe

Pass `--exact-settings-dir <dir>` with `--exact-probe` to keep the app's persisted root state in a directory you control. Start with an empty directory for a fresh run. Reuse it to test a relaunch of the same app, then delete it to clear those settings.

```sh
settings=$(mktemp -d)
out/Probe.app/Contents/MacOS/Probe --exact-background --exact-exit-after-probe \
  --exact-probe report.json --exact-settings-dir "$settings"
```

Without the flag, the probe shares the installed app's preferences. A bad directory or failed save stops the probe before it replaces the report. The flag leaves Keychain items and other AppKit preferences alone. For a local collection, choose its store separately with `--exact-origin-dir <dir>`.

## Keep records in a collection

A collection holds records of one type, each with a unique string key. Actions add, change and remove records with `write`, and the host keeps them in a store on the device. A collection stays on the device: Exact does not sync it with a server.

In this reading list, type a title and select **Add book**. To rename a book, type its new title in the same field and select **Rename** on its row.

```json app.json
{
  "name": "Books",
  "app": { "id": "com.example.books", "name": "Books" }
}
```

```contract
type Book = {
  id: string,
  title: string,
  read: bool,
  addedAt: number,
}

type Clock = {
  epochAtZero: number,
}

collection books: Book key id origin:
  order (addedAt desc)

component Books:
  state draft = ""
  state lastAdded = ""
  derive hasTitle = draft.trim() != ""
  resource wall = exactTime() as shape Clock
  derive addWhy = match failure(added) { case some(f) => f.message, case none => "" }
  action typeTitle(v: string):
    draft = v
  action add:
    if hasTitle && !pending(added):
      write added = books.add(Book(title=draft, read=false, addedAt=(wall.epochAtZero + performanceNow())))
      lastAdded = added.id
      draft = ""
  action markRead(b: Book):
    write books.set(b.id, read=true)
  action rename(b: Book):
    if hasTitle:
      write books.put(Book(id=b.id, title=draft, read=b.read, addedAt=b.addedAt))
  action remove(id: string):
    write books.remove(id)
  view:
    column gap=8:
      if failed(books):
        text "Books are unavailable." role="status"
      input value=draft input=typeTitle aria-label="Title"
      button "Add book" press=add
      if failed(added):
        text `The book couldn't be added: ${addWhy}` role="status"
      list virtualized=true height=384 estimated-item-height=48:
        for b in books:
          row height=48 gap=8:
            text b.title
            if !b.read:
              button "Mark read" press=markRead(b) aria-label=`Mark ${b.title} read`
            button "Rename" press=rename(b) disabled=(!hasTitle) aria-label=`Rename ${b.title}`
            button "Remove" press=remove(b.id) aria-label=`Remove ${b.title}`
```

### Declare a collection

`collection books: Book key id origin:` names the collection, its record type and its key field. `origin` means that the app itself creates the records.

- The key field is a `string`. The other fields each hold a `string`, a `number`, a `bool` or a string enum such as `enum<"low", "high">`. A named enum with cases, an option, a list or a record field gets `type-collection-field`.
- `order (addedAt desc)` sorts the records by one `string` or `number` field, `asc` or `desc`. Without `order`, the records are sorted by key.
- An app declares at most one collection. A second one is refused with `type-collection-count`.

### Change records

Each `write` goes in an action, as one of four operations. A `write` in a view is refused with `syntax-write-outside-action`.

| Write | What it does |
| --- | --- |
| `write books.add(Book(...))` | Adds a record with a new key: 32 lowercase hexadecimal characters that the host chooses. Leave the key out, or the compiler refuses the write with `type-write-add-key`. |
| `write books.put(Book(id=key, ...))` | Adds the record, or replaces every field of the record with the same key. |
| `write books.set(key, read=true)` | Changes the named fields of the record with that key. It fails when no record has the key. |
| `write books.remove(key)` | Removes the record with that key. Removing a key that no record has succeeds. |

- Name a write to follow it, as in `write added = books.add(...)`. Later in the same action, `added.id` is the new record's key. `pending(added)` is true until the store finishes the write, and `failed(added)` and `failure(added)` report a failed one.
- The writes of one action make one change, which the store applies whole or not at all. One path through an action can make at most 8 writes (`lower-collection-write-limit`).
- The store syncs each change to disk before it acknowledges the write.

### Read records

A `for` placed directly in a `list virtualized=true` reads the collection, in the collection's order. The list needs a fixed `height` and an `estimated-item-height`, and the loop takes no `key=`: each record's key identifies its row.

That loop is the only way to read a collection. Reading it anywhere else, such as `books.length`, a `derive` over it or a second loop, is refused with `type-collection-window`, and an `if` around a row is refused with `lower-collection-template`. A collection has no lookup by key, filter or count.

`pending(books)` is true while the store opens, and `failed(books)` is true when it cannot open.

### Check which hosts run it

`contract build` refuses any app with a collection (`lower-collection-port`). Check one with `exact check <host> app.contract` instead.

- **macOS** runs the app above when `app.json` has an `app.id`, and the app has no `app.ts`, no `store.rs`, no app-owned Swift calls and no `copyText` command.
- **Linux** requires an `app.id` in `app.json`. A device-local collection can use local routes and `exactTime()`. It cannot use other sources, network requests, `app.ts`, `command` or `href`. It accepts `press`, `input`, `change` and `scroll`, plus `focus` and `blur` on text fields and `submit` on single-line fields. [Sign-in and secrets](sign-in.md) covers the Linux account provider.
- **iOS** opens a collection only when it keeps separate records for each signed-in account, with `partition account keep-sealed`. See [Keep records per account](sign-in.md#keep-records-per-account). For any other collection, it reports "Ordinary Apple builds do not yet carry origin collections".
- **The web** refuses a collection with `web.input-invalid` and publishes no site. To keep many records in a browser, store them in IndexedDB from an app-owned view, as [Offline data on the web](../../@main/web/DATA.md#offline-data-on-the-web) describes.
- **Android** refuses a collection with `lower-collection-port`.

## Where the records are stored

Exact keeps a collection in its own store, a folder of files in the app's data folder. Exact does not offer SQLite to apps.

- macOS: the `<bundle id>/Origin` folder in the app's Application Support folder.
- Linux: `$XDG_DATA_HOME/exact/apps/<app id>/Origin`, or `$HOME/.local/share/exact/apps/<app id>/Origin` when `XDG_DATA_HOME` is not set.
- With an account partition, each account's records are in a folder of their own.

The store files the records under the app id and the collection's name. With a new `app.id` or a new collection name, the app no longer reads the earlier records.

## Change the record type

Changing the key or sort order stops the collection from opening. The same applies if you add, remove, rename or reorder a field or change its type. For the reading list, the message is "the collection `books` was written by another declaration of its shape, and this build has no migration yet".

The records stay on the device, and the collection opens again when a build restores the earlier declaration. Exact has no migrations yet, so settle the record type before people keep data in the app.
