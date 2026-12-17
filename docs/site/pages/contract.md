# Your first Contract component

A component describes what to display and how to react to input. In the [counter example](https://github.com/expo/exact/tree/main/apps/web-fixture/counter), each press adds one to the value on screen.

## Read the component

Open `apps/web-fixture/counter/counter.contract`.

```contract
component Counter:
  state count = 0
  action increment:
    count = count + 1
  view:
    column:
      text `${count}` testId="counter-value"
      button press=increment testId="counter-increment":
        text "Add one fold"
```

- `state` stores a number for this instance of the component.
- `action` describes the change. The button calls `increment` on each press.
- `view` displays the current number above the button. The two test IDs give the controls stable names for a driver.

## Try it

After [building the CLI](start.md), run these commands from the checkout.

```sh
target/debug/exact --static-web build apps/web-fixture/counter --out target/site/counter --json > target/site/counter.json
bun web/serve/serve.mjs --publication target/site/counter
```

Open the server URL with `/counter` at the end. Press **Add one fold** twice. The counter should now show **2**. The root URL shows a static page. Compare the two routes in [app.contract](https://github.com/expo/exact/blob/main/apps/web-fixture/counter/app.contract).

Continue with [browser interactions](../../@main/web/INTERACTIONS.md) or [read data in a view](../../@main/web/DATA.md).
