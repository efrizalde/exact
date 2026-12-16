# Agent resources

Use these instructions for a checkout of [expo/exact](https://github.com/expo/exact) on `main`. For an older project, use the [Exact 2 index](https://exact.expo.dev/docs/exact2/llms.txt).

## Start prompt

```prompt Start with Exact
{{START_PROMPT}}

Build the Hello example in a new directory. Open the generated page and verify that it displays Hello world. Tell me which file to edit and how to rebuild it.
```

## Markdown pages

Add `.md` to a page URL or request Markdown directly.

```sh
curl -fsSL -H 'Accept: text/markdown' https://exact.expo.dev/docs/start
```

## llms.txt

[The guide index](https://exact.expo.dev/llms.txt) links to the latest Markdown pages. Use it to find a guide by topic.

## sitemap.md

[The sitemap](https://exact.expo.dev/sitemap.md) includes summaries, modification dates and prerequisites.

## Terminal lookups

After [building the CLI](start.md), run `target/debug/exact help` in the checkout. Use `exact help build` to inspect build options, `exact ops build --json` for schemas and `exact explain` followed by a diagnostic ID to look up an error.

## Feedback

Check `exact feedback status` before recording any notes. Respect the user's settings. Review notes locally with `exact feedback preview` and ask before sending anything. See the [command reference](../../@main/cli/REFERENCE.md#feedback).
