# Recipe: tests

`app.test.contract` drives `testId`s (`bun exact.mjs test web`, `test ios`, `verify`).
Tests clear storage and await data.

```contract-test
test "a duplicate stays a draft and the list survives reload"
  type "draft" "Eggs"
  type "draft" key "Enter"
  clock data
  type "draft" "eggs"
  tap "add"
  clock data
  expect text "add-error" == "Eggs is already on the list."
  expect state draft == "eggs"
  reload
  expect text "left" == "1 item left"
```

| Step | What it does |
| --- | --- |
| `tap "id" [contextmenu/dblclick] [at <x> <y>]` | Press or long-press an enabled target by ID, text or label. |
| `type "id" "text"`, `type "id" key "Enter"` | Set a value or press a key. Use `"2026-10-10"`, checkboxes `"true"`. |
| `tap "@browser" dismissed`, `type "@date" "…"` | Answer a held ticket by capability or target. |
| `expect text "id" == "…"` | Text, value or descendants' text. |
| `expect name "id" == "…"` | Accessible name from `tree --ax`. |
| `expect tree has "id"` (`missing`) · `expect disabled "id"` (`enabled`) · `expect focused "id"` · `expect state draft == ""` | In tree · disabled · focused · state value. |
| `clock data` · `clock settle` · `clock +5000` · `reload` | Land replies · end transitions · add 5 s · reload with same store and date. |
| `tap "intro" drag 0 -170 over 400 hold 200` | Drag on Android and release at 600 ms. |
| `rotate <orientation>` | [Turn the iOS simulator](ios-driving.md). |
| `back` | Cancel a dialog, close a `popover="auto"` (painted) or sheet, pop a route, or return to the first Android tab. |
| `presence allow` (`cancel`, `fail`, `lockout`, `invalidated`) | Answer the user-presence prompt. |
| `fail`, `pass`, `hold`, `release fetch`/`source` · `drop stream` | Fail · clear · park/release · end streams. |
| `answer fetch`, `answer stream`, `pass stream`, `answer source` | HTTP (`with 200 {…}`), streams (`event`/`bytes`/`end`/`fail`), sources. |
| `request POST "/items" {…} as grace expect 409` | Use the [app server](rest-backend.md#where-the-server-lives), empty per test. |
| `size 390x844`, `at "/item/7#moves"`, `epoch`, `time-zone`, `locale`, `seed`, `before data` | Start a test or file. |

[Grammar and limits](../contract-grammar.md#authored-tests).

`expect name` refuses `== ""` at parse time and fails on a blank observed name.
`verify` reports exposed unnamed controls.
`expect state` takes literals and state paths. Pin `epoch` and `time-zone`.
Test refusals. Open a tab first.

Seek in ms since launch after settling motion:

```text
  clock settle
  clock 30000
```

## Before you call it done

`verify` checks launch, test ends and light/dark relaunch on web and iOS
(`verify ios <glob>`, `--duo none`; end full). End a test per screen. Shots go in `.exact/verify/`.
Check alerts at largest text. `squeezed` reports scroller extents.
Web reloads flag changed saved values. `aria-invalid` marks drafts.
`app.json`: `"verify": {"accept": [{"finding": "contrast", "node": "<testId>", "why": "…"}]}`.
`agent web --storage s1 …` keeps its store.
