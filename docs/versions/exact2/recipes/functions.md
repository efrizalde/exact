# Recipe: the standard functions

Every expression function; `bun exact.mjs contract vocab <name>` has rules or replacements.
Call web methods on their value (`s.trim()`, `xs.length`), the rest as functions (`first(xs)`).

- **Text:** `s.trim()` · `s.toLowerCase()` · `s.toUpperCase()` · `foldAccents(s)` ·
  `s.includes(t)` · `s.startsWith(t)` · `s.endsWith(t)` · `s.indexOf(t)` ·
  `s.slice(start, end?)` · `s.split(sep)` · `s.replaceAll(find, with)` ·
  `x.toString()` · `parseNumber(s) -> option<number>` · `encodeURIComponent(s)`.
- **Lists:** `x.length`, `x.isEmpty()` (text too) · `xs.map((x, i) => y)` ·
  `xs.filter(x => bool)` · `first(xs) -> option<T>` · `xs.at(i) -> option<T>` ·
  `xs.slice(start, end?)` · `xs.concat(ys)` · `xs.flat()` · `xs.includes(x)` ·
  `xs.indexOf(x) -> number` · `xs.join(sep)` · `sum(xs)` · `sortBy(xs, x => key)`, stable ·
  `range(n)`.
- **Numbers:** `floor(n)` · `ceil(n)` · `round(n)` · `min(a, b)` · `max(a, b)` ·
  `sin(rad)` · `cos(rad)` · `sqrt(x)` · `cbrt(x)` · `exp(x)` · `atan2(y, x)` · `+ - * / %`.
- **Formatting:** `formatNumber(n, "decimal"|"percent"|"compact")`, `(n, "decimal", 1)`,
  `(n, "currency", "USD")` · `n.toFixed(d)` · `formatDecimal(cents, 2)` ·
  `formatDate(msOrDayKey, offset, "medium"|"month-year"|"month-day"|"weekday"|"weekday-short"|"weekday-narrow"|"month"|"month-short"|"iso")` ·
  `formatTime(ms, offset, "short"|"2-digit"|"iso")` ·
  `formatDay(then, now, offset, "day"|"list"|…)` ·
  `calendarDiff(from, to, "years"|"months")` · `t("key", name=value)`.
- **Time:** `performanceNow()` (ms since launch); date is
  `time.epochAtZero + performanceNow()` ([dates](dates-and-days.md)).
- **Routes:** `push(nav, location)` · `replace(nav, location)` · `back(nav)` ·
  `go(nav, location)` · `open(nav, location)` · `select(nav, tab)` · `stack(nav) -> Entry[]` ·
  `top(nav) -> Entry` · `depth(nav)` · `params(nav, name) -> string[]` ·
  `searchParam(entry, name)` · `path("route", args…)` · `encodeRouteSegment(s)`.
- **Requests:** `pending(x)` · `failed(resource)` ·
  `failure(resource) -> option<Failure>`.
- **Values:** `some(x)`, `none` · `Shape(field=value, …)` · `Shape(base, field=value)` ·
  `empty(field=value)` (a resource placeholder).

Host commands are statements: `focus(id)`, `blur()`, `showModal(id)`,
`close(id)`, `copyText(s)`, `openURL(url)`, `share(…)`, `haptic(…)`, `scrollIntoView(id)`
([grammar](../contract-grammar.md#host-commands)); in actions, `frame(id)`, `measure("id")` too.

Omitted: compose or put in the data module:

- For predicate `p`: `find` = `first(xs.filter(p))`, `some` = `xs.map(p).includes(true)`,
  `every` = `not xs.map(p).includes(false)`, `findIndex` = `xs.map(p).indexOf(true)`.
- A count's noun follows the number: `${n} ${n == 1 ? "book" : "books"}`, never "1 books"
  (`lower-count-plural`).
- Grouping, folds and other maths (`reduce`, `pow`, `abs`) belong in data.
  On screen, use `text-transform="uppercase"`; `s.toUpperCase()` is for strings sent out
  (`share`, data).
