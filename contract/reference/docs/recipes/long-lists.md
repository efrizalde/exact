# Recipe: a long list or grid that loads more

Virtualize rows of cards. This example shows two products per row and loads
another page as the reader scrolls. The list has one direct keyed `for`.
Give its template one root in normal flow and put conditions inside that root.

| List input | Repeat |
| --- | --- |
| Paginated resource (LLP 1262) | Flatten the pages into rows. Give each row a key that stays unique across pages. |
| Origin collection (LLP 1172.026.006) | Put `for row in collectionName` directly under one `list virtualized=true` with literal `height` and `estimated-item-height`. The collection declaration supplies the row key. |

On a target with the collection port, use `pending(collectionName)` while
the collection opens and `current(collectionName)` when its current
window is usable. Use `failed(collectionName)` and `failure(collectionName)`
to show an open or read failure. The repeat reads the presented window.

## Load a page by row offset

Put the following in `app.contract`. Reserve the key `status` for the last row.

```contract
type Product = {
  id: string,
  title: string,
}
type GridRow = {
  id: string,
  cards: Product[2],
}
type CatalogPage = {
  rows: GridRow[10],
  hasNext: bool,
}

component Shop:
  resource catalog = loadCatalog(cursor ?? 0)
    pages cursor: number
    next (page, prev) => page.hasNext ? some((prev ?? 0) + page.rows.length) : none
    limit 10
    as shape CatalogPage
  derive loaded = catalog.map(page => page.rows).flat()
  derive loading = pending(catalog) || pendingMore(catalog)
  derive rows = loaded.concat([GridRow(id="status", cards=[])])
  action loadMore:
    more catalog
  action tryAgain:
    retry catalog
  view:
    list id="products" testId="products" virtualized=true listStyle="none"
      height="100%" estimated-item-height=124 reachend=loadMore reach-margin="100%"
      for r in rows key=r.id:
        row gap=12 padding=12:
          if r.id == "status":
            if loading:
              text "Loading…" role="status" testId="loading"
            else:
              if failed(catalog) || failedMore(catalog):
                button "Try again" press=tryAgain
              else:
                if hasMore(catalog):
                  button "Load more" press=loadMore
                else:
                  text "End of list"
          else:
            for p in r.cards key=p.id:
              column flex=1 min-width=0 min-height=100:
                text p.title testId=`product-${p.id}`
```

In `app.ts`, return one page for the requested row offset. Android can start
each call with a fresh module. Contract keeps the pages and passes the next
offset, so the function needs no shared state.

```ts
import type { CatalogPage } from './app.contract.d.ts';

export const grants = '';

export function loadCatalog(offset: number): CatalogPage {
  const rows = Array.from({ length: 10 }, (_, i) => {
    const row = offset + i;
    const cards = [1, 2].map(n => {
      const id = String(row * 2 + n);
      return { id, title: `Product ${id}` };
    });
    return { id: String(row), cards };
  });
  return { rows, hasNext: offset + rows.length < 30 };
}
```

- The example returns three pages of ten rows. The first request starts at
  row zero. The next starts after the rows just received. Returning
  `hasNext: false` ends the list. `limit 10` bounds the number of pages even
  if the server keeps offering more.
- Keep the status row last and give it a stable key. When a page arrives,
  insert its rows before that key. The list can then fire `reachend` again
  even when a fling takes it straight to the new end.
- The button and the scroll handler share `more catalog`. It does nothing
  while a request is pending, after a failure or at the end of the list.
  A failed page leaves earlier rows in place. **Try again** retries the
  failed request.
- `reach-margin` sets how early to request more rows. Give it a nonnegative
  length in pixels or a percentage of the viewport height. The default
  `"100%"` starts loading one viewport ahead. A fling can extend the lead.

For a list that grows at the start, see the [chat pattern](../patterns/chat/app.contract)
or run `contract vocab chat`.
