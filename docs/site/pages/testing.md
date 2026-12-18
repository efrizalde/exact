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
  tap "increment"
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

| Step | What it does |
| --- | --- |
| `tap "id"` | Presses the node. A disabled control fails the step. |
| `type "id" "text"` | Sets a field's text. |
| `back` | Goes Back, as the platform's Back does. |
| `reload` | Reloads the app on the same storage. |
| `clock data`, `clock settle`, `clock +5000` | Lands replies, ends transitions, or moves virtual time forward in milliseconds. |
| `at "/notes/1"`, `before data` | Launch lines, first in a test: open at a URL, and stop before the first data lands. |
| `expect text "id" == "…"` | Checks the text the node shows. |
| `expect name "id" == "…"` | Checks a control’s full accessible name in the hostless scene. Supply its test ID and a nonblank name. |
| `expect tree has "id"`, `expect tree missing "id"` | Checks that the node is or is not on screen. |
| `expect state name == value` | Checks a state, derive or resource. `>=` and `<=` also work. |
| `expect disabled "id"`, `expect enabled "id"` | Checks a control's `disabled`. |
| `expect fetch "prefix" method PATCH times == 1` | Counts matching requests since the test began, including across reloads. Omit `method PATCH` to count every method. |
| `expect request PATCH "url" {…}`, `expect no requests` | Checks the request the last input sent, or that it sent none. |
| `fail fetch "url" times 1` | Fails the next matching request, as a lost connection does. |

The [Contract lookup card](../../@main/contract/reference/CARD.md) lists more steps. `exact test` names the step when it cannot run one without a host.

## Answer requests

A test answers no request unless you say so. An `answer fetch` line above the first test answers every matching request as soon as the app sends it. The URL is a prefix.

```contract-test
answer fetch "https://api.example.com/meal" method GET with 200 {"title":"Breakfast"}

test "The meal loads":
  expect text "title" == "Breakfast"
```

Because that answer arrives at once, a `fail fetch` in the same file finds no request left to fail. Put failure tests in their own file:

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

A request counts as soon as the app sends it, even if it gets no answer, fails or is cancelled. You can read the count before or after `expect request` without changing what either check sees.

The [Notes tests](../../@main/apps/notes/app.test.contract) check the body of each save request with `expect request` and retry after a failed read.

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

`exact verify` also runs each test in `app.test.contract` as a separate claim. Each test starts with fresh counts and runs its own steps, even when the walk has a lower depth limit.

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
