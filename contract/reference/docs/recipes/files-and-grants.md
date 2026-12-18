# Recipe: files and grants

A named function in `app.ts` receives exactly the arguments in its Contract
call. To keep a small value across launches, mark root state with `persist`
and pass the value to the function. On iOS and Android, set `app.id` in
`app.json` and keep each encoded value within 16 KiB.

```contract
component Journal:
  state draft = "" persist
  resource summary = summarize(draft) as shape string else empty()
  action edit(value: string):
    draft = value
  view:
    column:
      input value=draft input=edit aria-label="Draft" testId="draft"
      text summary testId="summary"
```

```ts
export function summarize(draft: string): string {
  return draft.trim() || "No draft";
}
```

This example needs no grant. Use a literal `export const grants` in
`app.ts` for capabilities the host supplies, such as `clock` for
`Date.now()` on native hosts. Put each grant on its own line.

## Choose where to keep data

- For settings and short drafts, see [a remembered setting](persisted-setting.md).
- For read-only JSON, Markdown or text bundled with the app, use
  [shipped data](shipped-data.md). A native module can also read files
  packaged as resources.
- For records, check [which hosts support collections](../../../../docs/site/pages/data.md#check-which-hosts-run-it).
- For a SQLite database on iOS, an [app-owned module](../../../../modules/AUTHORING.md)
  must provide the database operations. Keep the connection in the module
  and expose each transaction as one async operation. On iOS and in the
  hostless runner, each named call starts with fresh TypeScript module state.

`Storage` and `Database` in `app.contract.d.ts` describe interfaces. The host
does not pass a `Storage` object to a named source. Native builds and the
hostless runner refuse `sqlite.open` in `app.ts`. Export the function
Contract calls by name. An `answer` dispatcher cannot supply `summarize`.
