# Recipe: a feature's own data sources

`Sources` in `app.contract.d.ts` covers TypeScript resources and sends, including those in imported Contract files.
Copy the blocks in order into `feature/ui.contract`, `feature/data.ts`, `app.contract`, `app.ts`, and `app.test.contract`.

```contract feature/ui.contract
shape Items
  count: number
component Feature
  resource items = featureItems() as shape Items else empty()
  view
    text `${items.count}` testId="count"
```
```ts feature/data.ts
import type { Sources } from '../app.contract.d.ts';
export const feature: Pick<Sources, 'featureItems'> = { featureItems: () => ({ count: 3 }) };
```
```contract
use Feature from "./feature/ui.contract"
component App
  view
    Feature()
```
```ts
import type { Answer, Sources } from './app.contract.d.ts';
import { feature } from './feature/data.ts';
export const grants = '';
const sources: Sources = { ...feature };
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
```
```contract-test
test "feature data answers its resource"
  clock data
  expect text "count" == "3"
```

- Run `bun exact.mjs contract build app.contract`. It catches a missing source when you omit `...feature` and an unknown source in the feature's `Pick` or table literal.
- Export grant lines as constants from feature files, then import and join them in `app.ts` with `export const grants = [featureGrants].join('\n')`. Exact reads `grants` from `app.ts` only.
- Each source name may be answered once: overlapping spreads in `app.ts` (such as two tables both answering the same source) are refused at build.
