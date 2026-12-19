# Test and verify an app

Exact checks an app without a device or a browser. `exact test` runs the tests you write, `exact verify` walks the app's screens and requests on its own, and `contract verify` checks the properties you state across many generated runs.

## Write a test

Put tests in `app.test.contract`, next to `app.contract`. Each `test` block starts a fresh session with empty storage at the app's launch URL. Its steps are indented two spaces under its name.

This counter keeps its count when the app reloads.

```contract
component Counter:
  state count = 1 persist
  action increment:
    count = count + 1
  action reset:
    count = 1
  view:
    column:
      text(`${count}`, testId="count")
      button("Add one", press=increment, testId="increment")
      button("Reset", press=reset, disabled=count == 1, testId="reset")
```

Its tests press the buttons and read the result.

```contract-test
test "Add one raises the count":
  expect text "count" == "1"
  expect disabled "reset"
  expect name "increment" == "Add one"
  tap "increment"
  expect no requests
  expect text "count" == "2"
  expect enabled "reset"

test "The count survives a reload":
  tap "increment"
  tap "increment"
  reload
  expect text "count" == "3"
```

A step finds a node by its `testId`. Give each control and each value you check its own test ID.

## Steps

Put `prefer` lines first to set preferences before the app opens, or between steps to change them while it runs. A reload keeps the latest preferences and viewport.

| Step | What it does |
| --- | --- |
| `at "/notes/1"`, `before data` | Sets the launch URL or skips the wait for initial data. Put these lines at the start of the test. |
| `prefer prefers-reduced-motion reduce` | Requests reduced motion. Use `no-preference` to clear the setting. |
| `prefer prefers-color-scheme dark` | Sets the color scheme to `dark` or `light`. |
| `prefer root-font-size "24px"` | Sets the size of `1rem`. Quote a positive number with or without `px`. |
| `prefer visibility-state hidden` | Hides the page and clears its focus. Use `visible` to show it and restore focus. |
| `prefer safe-area "47 0 34 0"` | Sets the top, right, bottom and left insets in logical points. Use four nonnegative numbers. |
| `rotate landscapeLeft` | Turns the viewport and its safe area to `landscapeLeft`, `landscapeRight`, `portrait` or `portraitUpsideDown`. |
| `tap "id"` | Presses the node. A disabled control fails the step. |
| `type "id" "text"` | Sets a field's text. |
| `pick "photo" "photo.jpg"` | Selects a nonempty JPEG or PNG for a file input. Give a path under the test file's directory. |
| `pick "album" "cover.png" "photo.jpg"` | Selects files in the order given. The input must have `multiple=true`. |
| `pick "photo" cancel` | Cancels the picker and keeps the previous selection. |
| `back` | Goes Back, as the platform's Back does. |
| `reload` | Reloads the app on the same storage. |
| `clock data`, `clock settle`, `clock +5000` | Lands replies, ends transitions, or moves virtual time forward in milliseconds. |
| `expect text "id" == "…"` | Checks the text the node shows. |
| `expect name "increment" == "Add one"` | Checks a control's full accessible name by test ID. Both strings must be nonblank. |
| `expect focused "search"` | Checks that the node with this test ID has keyboard focus. |
| `expect tree has "id"`, `expect tree missing "id"` | Checks that the node is or is not on screen. |
| `expect state count == 2` | Checks a state, derive or resource. `>=` and `<=` also work. |
| `expect disabled "id"`, `expect enabled "id"` | Checks a control's `disabled`. |
| `expect fetch "https://api.example.com/" times == 1` | Counts requests with this URL prefix since the test began, including across reloads. Add `method GET` before `times` to count only GETs. |
| `expect fetch "https://notes.example/" method PATCH has header "Content-Type"` | Checks the last matching request for that header name, ignoring case. Omit `method PATCH` to include every method. |
| `expect request GET "https://api.example.com/meal"` | Requires a batch of exactly one request. Match its method and full URL, then its JSON body if present. |
| `expect no requests` | Checks that the latest batch is empty. |
| `fail fetch "url" times 1` | Fails the next matching request, as a lost connection does. |

For each photo, `pick` supplies a file handle, name, media type and byte count. Opening or decoding the photo requires a host.

The [Contract lookup card](../../@main/contract/reference/CARD.md) lists more steps. `exact test` names the step when it cannot run one without a host.

## Answer requests

A test answers no request unless you say so. An `answer fetch` line above the first test answers every matching request as soon as the app sends it. The URL is a prefix.

```contract-test
answer fetch "https://api.example.com/meal" method GET with 200 {"title":"Breakfast"}

test "The meal loads":
  expect text "title" == "Breakfast"
  expect request GET "https://api.example.com/meal"
  expect fetch "https://api.example.com/" times == 1
```

Each launch, reload or user input starts a new batch of HTTP requests. `expect request` and `expect no requests` read and clear that batch, including requests a fixture answered.

Both forms of `expect fetch` match requests from the first launch through reloads. A request matches as soon as the app sends it, even if it gets no answer, fails or is cancelled. Neither check clears the batch. Clearing the batch leaves both checks unchanged.

At the same URL prefix, the rule with `method GET` takes precedence over a `fail fetch` that matches any method. Put this failure test in its own file.

```contract-test
test "A lost connection shows the error":
  before data
  fail fetch "https://api.example.com/meal" times 1
  expect tree has "error"
  expect tree missing "title"
```

To check that opening a note sends no PATCH requests, filter by method. The two GETs for the list and the note can still run.

```contract-test
test "Opening a note sends no edits":
  at "/notes/1"
  expect fetch "https://notes.example/notes/1" method PATCH times == 0
```

To check that Save sent one PATCH with a `Content-Type` header, use both forms together.

```contract-test
test "Save sends a content type":
  at "/notes/1"
  before data
  type "title" "Revised"
  tap "save"
  expect fetch "https://notes.example/notes/1" method PATCH times == 1
  expect fetch "https://notes.example/notes/1" method PATCH has header "Content-Type"
```

If several requests match, `has header` checks the last one the app sent, regardless of reply order. It fails if none matched or if that request lacked the header. You can check for `Authorization` without reading or printing its value.

The [Notes tests](../../@main/apps/notes/app.test.contract) also check the body of each save request with `expect request` and retry after a failed read.

## Run the tests

From the app's directory, run `exact test`. It runs `app.test.contract`, or the file you name.

```sh
exact test
exact test failure.test.contract
```

```text
2 tests, 0 failed
```

A failing step names the test and what it found, and the command exits with status 1:

```text
error[verify.false] finding: A fact the app does not hold
  Add one raises the count: expected text "count" to be "2", got Some("3")
```

Add `--json` for each test's inputs, failures, injected replies and checkpoint. The [command reference](../../@main/cli/REFERENCE.md#test) has the full result schema.

## Walk the app with exact verify

`exact verify` opens the app at every route its walk reaches, presses each control, scrolls each list and goes Back. In separate runs it fails each request, and delivers replies late, twice and out of order. It prints one claim for each fact:

- `no-runtime-error`: no input made the engine fail.
- `termination`: every loop the view renders has a bound.
- `urls`: each state the walk reached matches a cold open at its URL.
- `reachability`: the walk reached every declared route.
- `controls`: every control has a role and a name.
- `requests`: each request the walk reaches fails once in a separate run, with each kind of failure.
- `single-results`: replies arrive late, twice and newer first.

Each claim is `held`, `false` or `unknown`. The verdict is `verified (hostless)` only when no claim is false and none is unknown. An unknown claim names what would decide it, and a false one carries a counterexample: the inputs from launch and a failing test you can add to `app.test.contract`. Either one makes the command exit with status 1.

`exact verify` also reports a claim for each test in `app.test.contract`. Each test starts in a fresh session with request counts at zero. It runs the same steps and fixtures as `exact test`, even when the walk has a lower depth limit. A test that needs a host is `unknown`.

The walk stops at 6 inputs after an open and 400 states. Change those bounds with `--depth` and `--states`. A long walk can return a handle at once (`--handle`); take its receipt with `exact wait`.

The walk has no host. It withholds HTTP replies in its main run, holds time still unless the app declares timers (when it may advance to the next timer deadline), and measures text in a monospace font. Apps that declare an origin collection are refused by `exact verify` (run their tests with `exact test` instead). Run the app on a host to check what it looks like.

## State properties

Properties go in the same test file. A property holds after every step of every run, not only in the tests you wrote.

```contract-test
always "the count is at least one":
  expect state count >= 1

after "increment" "increment adds one":
  expect state count == old + 1

after "reset" "reset writes only the count":
  only writes count
```

- `always` checks a state or a derive after every step. A derive it reads must depend only on state and pure functions.
- `after "<action>"` checks each commit of that action. `old` is the value before it.
- `only writes` and `writes none` list the states an action may change.
- `never refuses "<action>"` states that the action is never refused.

`contract verify` checks properties. From the checkout, run:

```sh
cargo run --locked -p contract -- verify path/to/app.contract
```

It runs your tests and 20 random walks of up to 40 events, and prints each property as held or false with the number of steps it checked. It also prints properties it observed, which you can copy into the file if the app means them. `exact verify` proves `only writes` and `writes none` lines from the source without running the app, and checks `expect <expr>` properties (while skipping `expect state` properties). `exact test` does not check properties.

Some walks start from other stored values of each `persist` state, so a property must hold for any value the store could give back. For the counter above, `always "the count is at least one"` is false: one walk starts with a stored count of -1. Without `persist` on `count`, it holds.

## Before you call it done

1. `exact check` reports no errors.
2. `exact test` reports 0 failed.
3. `exact verify` reports `verified (hostless)`, or each unknown claim is one you can explain.
4. `contract verify` reports every property held, when the test file has properties.
5. The app works on each host it ships to. `exact dev` serves it on the web, iOS, macOS and Linux.
