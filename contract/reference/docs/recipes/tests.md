# Recipe: tests

`app.test.contract` drives `testId`s in fresh hostless sessions (`exact test`,
`exact verify`). Each test starts with empty storage after its
first data lands. Against
[Start here](../start-here.md)'s Groceries:

```contract-test
test "a repeat is refused and keeps its text; the list survives a relaunch"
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
| `expect refusal "saved"` | Checks that a send to the mutation `saved` failed since launch or the last check for that name. A successful retry leaves the failure available to this check. |
| `tap "id"` (`… contextmenu`) | Presses (long-presses) it; `tap "Milk"`: by text or label. A refused or disabled tap fails unless `expect refusal` follows. |
| `type "id" "text"`, `type "id" key "Enter"` | Sets a value (a `select`'s, a date `"2026-10-10"`, a checkbox `"true"`; add `expect refusal` when it must be refused or dropped); presses a key. |
| `expect text "id" == "…"` | The displayed text and field values under the target, in order. Only spaces written in the app appear between runs. |
| `expect name "id" == "…"` | Checks the control's full accessible name in the hostless scene. Supply its test ID and a nonblank name. |
| `expect tree has "id"` (`missing`) · `expect disabled "id"` (`enabled`) · `expect focused "id"` · `expect state draft == ""` | In the tree or not · its `disabled` · focused · a state, derive or resource. |
| `clock data` · `clock settle` · `clock +5000` · `reload` | Lands replies · ends transitions · moves virtual time · reloads on the same storage and date: web at its URL, native at a path or scheme `--url`, else its cold launch location. |
| `expect layout "row" top == layout "header" bottom + 8 within 0.5` | Compares two boxes from the same hostless scene in viewport points. Each measurement can name an edge, size, center or reported text baseline. A numeric right side also works. |
| `size 320x480`, `resize 500x600` | Set the opening viewport or change its size during the test. |
| `back` | The platform's Back: cancels a dialog, else dismisses a sheet, else pops the route. |
| `fail fetch "<prefix>"`, `pass fetch …` | A lost connection there, then none. |
| `request POST "/items" {…} as grace expect 409` | Writes as another person through [the app's server](rest-backend.md#where-the-server-lives), empty per test; a status not 2xx fails, or with `expect 409` any other. |
| `at "/item/7#moves"`, `epoch`, `time-zone`, `locale`, `seed`, `before data` | Launch lines, first in a test or atop the file. |

To share a response across `exact test` cases, place it before the first test.
This fixture serves every matching GET as soon as the app issues it.

```contract-test
answer fetch "https://api.example.com/meals" method GET with 200 {"title":"Breakfast"}

test "shows the saved meal":
  expect request GET "https://api.example.com/meals"
  expect text "title" == "Breakfast"
```

Omit `method GET` to match any method. After the status, add
`header "name" "value"` for each header, followed by optional quoted text or
a JSON value. A leading line in one test can override the shared response for
the same prefix and method. A line after an interaction changes future replies.
`pass fetch` clears the rules at its prefix.

Run a typed failure test with `exact test`. Use `fail fetch "<prefix>" as <kind> times N`
with `timeout`, `refused`, `status` or `decode`. Use `fail call "<source>" as <kind> times N`
with `unknown-source`, `bad-arguments` or `unavailable` for a declared app source.

Every other form (drags, `perf`, `on web`): [the grammar](../contract-grammar.md#authored-tests).

Use `expect state` with `==`, numeric bounds such as `>= 1` and `<= 3`,
or alternatives such as `in 0 1`. Compare a whole list in order with
`expect state tags == ["blue", "red"]`. To check that a value is optional,
write `expect state score == some(5)`. A bare `5` accepts either form.

On iOS, use `clock data` after an input if the next assertion reads its reply.
Use `clock settle` after a sheet, alert or push. Test the refusal too. Pin
`epoch` and `time-zone` so the test can advance the clock deterministically.
Give every screen its own IDs. Tap a tab before reading its contents.

## Before you call it done

`exact verify` runs authored tests and bounded hostless walks over the app's screens,
URLs, controls, and reply orders, printing a structured receipt (pass `--depth`, `--states`,
or `--merge` to configure the walk). A clean `exact verify` checks every reachable state
against the authored assertions. A finding that is the design is listed, not counted, with
`"verify": {"accept": [{"finding": "contrast", "node": "<testId>", "why": "…"}]}` in
`app.json`. Drive a failing flow step by step in a session with `exact open /`,
`exact press <test-id>`, `exact type <test-id> --text <value>`, `exact requests`,
`exact answer`, and `exact show` (or pass `web` / `ios` as the host).
