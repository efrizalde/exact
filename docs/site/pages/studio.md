# Compare app states with Exact Studio

Exact Studio keeps a board of scenarios. Each scenario describes one state of your app with a URL to open, the inputs that lead to the state, answers for its network requests and the values to read back. You can open a few scenarios side by side, change a design token on all of them at once, and refresh the others in the background. Use `exact studio show` to read the whole board as JSON after an edit or refresh.

The commands need an app session, which runs on macOS and Linux. On Windows, every `exact studio` command refuses.

## Write a scenarios file

A scenarios file is a JSON array with one object per scenario. Save the example as `board.json` next to `app.contract` in a copy of the Notes app. The token edit below changes that copy's `app.forma`.

| Key | Required | Value |
| --- | --- | --- |
| `name` | Yes | A name that no other scenario on the board uses. |
| `host` | Yes | `engine` runs the app in the session's engine, with no window. `web` opens it in Chrome, and `ios` in the iOS Simulator. |
| `url` | Yes | The route to open first, such as `/`. |
| `prefix` | Yes | The inputs to replay after the route opens: `{"press": "<testId>"}`, `{"type": {"test_id": "<testId>", "text": "<text>"}}` or `"back"`. Use `[]` for none. |
| `fixture` | Yes | Answers for the app's network requests, each with `method`, `url` and `reply`. A reply is `{"response": {"status": 200, "body": "<text>"}}` or `{"failed": "<message>"}`. Use `[]` for none. |
| `reads` | Yes | What to read from the running copy: `{"texts": "<testId>"}` reads the text under an element, and `{"style": {"test_id": "<testId>", "property": "text_color"}}` reads one resolved style. |
| `cached` | No | An earlier card's `preview` to show until a live copy or refresh replaces it. |

Each fixture answers the requests that match its method and URL, after the route opens and after each input. A request that no fixture names gets no answer, so the screen stays in its loading state.

The [Notes example](../../@main/apps/notes/README.md) loads its notes from `https://notes.example/notes`. This file declares three of its states: the list, one note, and the list when the request fails.

```json
[
  {
    "name": "list",
    "host": "engine",
    "url": "/",
    "prefix": [],
    "fixture": [
      {"method": "GET", "url": "https://notes.example/notes", "reply": {"response": {"status": 200, "body": "[{\"id\":1,\"title\":\"Groceries\"},{\"id\":2,\"title\":\"Ideas\"}]"}}}
    ],
    "reads": [{"texts": "list"}, {"style": {"test_id": "title-1", "property": "text_color"}}]
  },
  {
    "name": "detail",
    "host": "engine",
    "url": "/",
    "prefix": [{"press": "row-2"}],
    "fixture": [
      {"method": "GET", "url": "https://notes.example/notes", "reply": {"response": {"status": 200, "body": "[{\"id\":1,\"title\":\"Groceries\"},{\"id\":2,\"title\":\"Ideas\"}]"}}},
      {"method": "GET", "url": "https://notes.example/notes/2", "reply": {"response": {"status": 200, "body": "{\"id\":2,\"title\":\"Ideas\"}"}}}
    ],
    "reads": [{"texts": "title"}]
  },
  {
    "name": "offline",
    "host": "engine",
    "url": "/",
    "prefix": [],
    "fixture": [
      {"method": "GET", "url": "https://notes.example/notes", "reply": {"failed": "offline"}}
    ],
    "reads": [{"texts": "list"}]
  }
]
```

A `web` scenario opens the page in Chrome. Set `CHROME` to the Chrome executable before the session starts: a session started without it cannot launch a `web` copy, and setting it later in another shell does not reach the session.

## Declare the board

Run the commands from the app's directory. `declare` adds the file's scenarios to the board and starts a session if none is running. It launches no copy of the app yet.

```sh
exact studio declare board.json --live 2
```

`--live` caps how many copies run at once (4 by default), and `--refreshes` caps how many background refreshes run at once (2 by default). Only the first `studio` command of a session sets them. To change them, run `exact close` and declare the board again. A second `declare` adds more scenarios to the board, and refuses a name the board already has (`studio.declared`).

## Open scenarios side by side

`select` launches a copy of the app for a scenario, replays its prefix with its fixtures, and reads the result. The copy stays live. Each `select` prints the whole board. The second includes the `detail` card shown below.

```sh
exact studio select list
exact studio select detail
```

```json
{
  "name": "detail",
  "host": "engine",
  "live": true,
  "refreshing": false,
  "preview": {
    "preview": {"url": "/notes/2", "seen": [{"texts": {"test_id": "title", "texts": ["Ideas"]}}]},
    "design": "eea6d6b78d31d675"
  },
  "current": true,
  "refused": null
}
```

Selecting a third scenario with `--live 2` refuses with `studio.live-bound`: a live copy is never closed to make room. `deselect` closes a copy and keeps its last preview on the board. `exact studio show` prints the board without changing it.

`input` drives a live copy with the same inputs a prefix uses. An input to a scenario that is not live selects it first.

```sh
exact studio input list press row-2
exact studio input detail type title --text "Ideas, sorted"
exact studio input detail back
```

## Change a token on every live copy

`edit` writes a new value for a token in `app.forma` and sends it to every live copy. The result names each copy and how the edit reached it: `kept` (applied in place), `reopen` or `replayed`.

```sh
exact studio edit note.ink '#b91c1c'
```

```json
{"edited": {"design": "5a296bb9dd58e688", "copies": [["list", "kept"], ["detail", "kept"]]}}
```

The board's `design` is a digest of the app's design and source. A preview read at an earlier design has `current: false`. `tick` starts up to `--refreshes` stale scenarios at once, each in a copy that closes once it has been read, and `--wait` waits up to that many milliseconds for a refresh to finish. Repeat `tick` until `exact studio show` has every card `current: true` (or `refused` set): a single `tick` can finish its batch and report `running: 0` while more stale cards are still waiting.

```sh
exact studio tick --wait 3000
```

```json
{"ticked": {"started": ["offline"], "finished": ["offline"], "running": 0}}
```

The session refreshes nothing by itself: only `tick` starts a refresh. A scenario whose refresh failed at the current design is not tried again until the design changes.

Make design changes with `exact studio edit` while a board is open. The board does not see other changes to `app.forma`, such as an edit in your editor, and keeps showing the old value as current.

## Save and close the board

`exact checkpoint` prints a checkpoint, and `exact reopen <checkpoint>` returns the session and its board to it, with the same scenarios live. `exact close` ends the session and every live copy.

## Refusals

| Id | When |
| --- | --- |
| `session.no-app` | The current directory has no `app.contract`. |
| `session.not-running` | A command other than `declare` ran with no session. Run `exact studio declare` or `exact open /` first. |
| `session.conflicting-arguments` | `studio input` received an invalid combination of `press`, `type`, `<id>` and `--text`. |
| `studio.declared` | A scenario's name is already on the board, or appears twice in the file. |
| `studio.unknown` | No scenario on the board has that name. |
| `studio.no-host` | The session cannot launch the scenario's `host`. |
| `studio.live-bound` | A `select` or `input` would make more copies live than `--live` allows. |
| `studio.not-reproduced` | The copy did not launch, an input in the prefix found no element with that test ID, or the fixture answered 64 requests without settling. |
| `studio.edit` | `edit` names a token that `app.forma` does not have, gives a value of the wrong kind or outside a dial's range, or every live copy refused the edit. |

`exact explain <id>` prints the rule for each.
