# Exact Documentation

Start with [Hello](start.md) or [build a website](../../@main/web/AUTHORING.md). If you have an existing Exact 2 checkout, read the [migration guide](migrate.md).

## How an Exact app works

### Agent native

Use the CLI to inspect a view, locate its source and verify what happens when you press a button.

### Speed is king

A static page can ship as HTML and CSS alone. The web compiler adds JavaScript as your page needs it.

### Platform native

Use Contract for the view, TypeScript for application logic and native modules for platform features.

## Set up Exact

Give this prompt to a coding agent to build the Hello example and check the result.

```prompt Run Hello with Exact
Help me run the Exact Hello example on the web. Read https://exact.expo.dev/docs/start.md first.

Use a fresh clone of https://github.com/expo/exact.git or a clean Exact 3 checkout. Keep any Exact 2 checkout and local changes intact.

Check the pinned tool versions and ask before installing any missing tools.

Build apps/hello in a new output directory, open the page and confirm it says “Hello world”. Show me the URL or file path and the source file I can edit.
```
