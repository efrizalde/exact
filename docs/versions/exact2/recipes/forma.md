# Recipe: a brand in Light, Dim and Black

An app's own colours are its design, `app.forma` beside `app.contract` (LLP
1121). Rows name its tokens as they name roles; a mode the person picks (Dim or
Black for dark) is an app axis, set by `setMode` and held by a pin.

```forma
forma brand

axes
  dark-style = black | dim  under scheme=dark

theme
  surface.page = light-dark(#ffffff, #000000)
    when dark-style=dim: light-dark(#ffffff, #15202b)
  surface.card = light-dark(#f1f3f5, #16181c)
    when dark-style=dim: light-dark(#f1f3f5, #1e2732)
  text.primary = light-dark(#0f1419, #e7e9ea)
    when dark-style=dim: light-dark(#0f1419, #f7f9f9)
```

```contract
component App
  action dim
    setMode("dark-style", "dim")
  action black
    setMode("dark-style", "black")
  view
    column background-color="surface.page" color="text.primary" padding=16 gap=12
      row gap=8
        button press=dim testId="dim"
          text "Dim"
        button press=black testId="black"
          text "Black"
      column background-color="surface.card" padding=12 testId="card"
        text "Follows the window"
      column -exact-mode="dark-style=black" color-scheme="dark" background-color="surface.card" padding=12 testId="preview"
        text "Always Black"
```

- **Check.** `bun exact.mjs forma check .`, `forma eval . --mode dark-style=dim`,
  and `forma fmt .`.
- **Axes and pins.** `under scheme=dark` keeps the light side; `when` overrides a
  mode; the first value is default. `-exact-mode="axis=value"` pins a subtree
  (`axis:value` is refused). Add `color-scheme="dark"` for an always-dark preview.
- **Drive it.** `prefer mode dark-style=dim` after `clock data` (a restored mode
  overrides an earlier one). `layout <id>` shows each row's token.
- **Fixed colour.** Use `ink.on-brand = #ffffff  scheme=fixed`. An unmarked one-colour
  token warns once at its line.
- **Import.** Use a role if the platform has one, a token if it is the brand.
  `forma import css <file>` reads `:root` and `prefers-color-scheme: dark`. Use
  `forma import shadcn` (`:root` + `.dark`) or `forma import tailwind` (`@theme`)
  with the file and server URL; shadcn proposes `shadcn.*` `light-dark()` pairs
  and offers role overrides apart. Keep Neutral `--primary` as a token
  (`forma-contrast` warns 1.25:1 in dark when a prominent button uses it as
  `AccentColor`). `--accent` is shadcn's hover ground, not `AccentColor`: leave
  platform hover unsaid and use `-exact-secondary-background` in `:hover` on an
  app-drawn row
  ([commands and mapping](../contract-for-agents.md#importing-a-shadcn-or-tailwind-theme)).
- [The brand's states](../contract-for-agents.md#colours-and-type) include focus,
  selection, hover and sheet corners.
- **Edit live** (development only). The dev loop serves `/__forma`.
  `forma op <url> '{"method":"describe"}'` reads, `history` lists edits, and `revert`
  proposes an undo. `forma tool .` (`--via <url>` for `web` or `forma serve`) opens
  its printed `/__forma/tool/` URL (default 7740; [protocol](../forma-protocol.md)).
