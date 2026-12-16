# Call TypeScript from Contract

The [data example](https://github.com/expo/exact/tree/main/apps/web-fixture/data) uses a TypeScript function to count the lowercase letters `a` in a string. Contract passes the string to the function and displays the result on the page at `/answer`.

## Export a function

In `apps/web-fixture/data/app.ts`, the function adds one to the total for each character with the code 97, the code for `a`.

```ts
export function countLetters(text: string): number {
  let total = 0;
  for (let index = 0; index < text.length; index++) {
    if (text.charCodeAt(index) === 97) total++;
  }
  return total;
}
```

## Read the result in a view

In [app.contract](https://github.com/expo/exact/blob/main/apps/web-fixture/data/app.contract), the component names the exported function in a resource declaration.

```contract
resource answer = countLetters("aaaaaabc") as shape number
```

The declaration gives the result a name, `answer`, and specifies that the view expects a number. The page displays it with this line.

```contract
text `${answer}` testId="data-answer"
```

## Run the example

After [building the CLI](start.md), run these commands from the repository root.

```sh
target/debug/exact --static-web build apps/web-fixture/data --out target/site/data --json > target/site/data.json
bun web/serve/serve.mjs --publication target/site/data
```

Open the server URL and select **Letter count**. The page at `/answer` should display **6**. Choose **Quiet page** to return to the first page.

See [Data on the web](../../@main/web/DATA.md) for more ways to load data into a view.
