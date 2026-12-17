# Recipe: theme: colours, light and dark, icons

A role (`-exact-secondary-label`) follows light, dark and Increased Contrast. A brand
defines its tokens in `app.forma` beside `app.contract`.

```forma
forma brand

theme
  AccentColor = light-dark(#c8102e, #ff453a)
  surface.card = light-dark(#f6f1ea, #1f1b17)
  text.muted = light-dark(#6b5e52, #a89a8c)  pair=surface.card
  brand.fill = #c8102e  scheme=fixed
  ink.on-brand = #ffffff  scheme=fixed

icons
  icon.play = icon(sf "play.fill", svg "icons/play.svg")
```

```contract
component App
  action dark
    setScheme("dark")
  action system
    setScheme("system")
  view
    column padding=16 gap=12
      column background-color="surface.card" padding=12 gap=4 border-radius=12 testId="card"
        text "Tonight" font="-exact-headline"
        text "3 patterns" color="text.muted"
      row background-color="brand.fill" color="ink.on-brand" padding=12 gap=8 border-radius=12
        image "symbol:icon.play" aria-label="Play"
        text "Now playing"
      row gap=8
        button press=dark testId="dark"
          text "Dark"
        button press=system testId="system"
          text "System"
      column color-scheme="dark" background-color="surface.card" padding=12 testId="always-dark"
        text "Always dark"
```

- **Use a role if the platform has one, a token if it is the brand.**
  `contract vocab color` lists the roles. A token can be `color="ink"` or
  `color="var(--ink)"`.
- **Import CSS.** `forma import css <file>` reads `:root` and
  `prefers-color-scheme: dark`. Use `forma import shadcn` (`:root` + `.dark`) or
  `forma import tailwind` (`@theme`) with the file and server URL; shadcn proposes
  `shadcn.*` `light-dark()` pairs and offers role overrides apart
  ([commands and mapping](../contract-for-agents.md#importing-a-shadcn-or-tailwind-theme)).
- **`light-dark(light, dark)`** sets both schemes. A fixed colour says `scheme=fixed`
  (unmarked warns `lower-colour-one-scheme`; a root `theme` cannot mark it).
- **`AccentColor`** tints filled buttons, plain button text and focus rings. Keep
  Neutral `--primary` as a token (`forma-contrast` warns 1.25:1 under white in dark
  when a prominent button uses it as `AccentColor`). `--accent` is shadcn's hover
  ground, not `AccentColor`: leave platform hover unsaid and use
  `-exact-secondary-background` in `:hover` on an app-drawn row.
- **Icons.** `app.forma`'s `icons` names `sf` (Apple) and `svg` under `assets/`
  (the web needs SVG, `forma-icon-missing`). Prefer roles. An `sf/<name>` is blank on the web.
  watchOS needs `sf`. Use `-exact-symbol-rendering="multicolor"` to keep colours.
  `image "symbol:icon.play"` takes `color` and `font` ([symbols](symbols.md)).
- **The scheme.** `setScheme("light" | "dark" | "system")` persists (`system` forgets
  it). Use `color-scheme` to pin a subtree. Modes are axes ([a brand](forma.md)).
- **Check it.** `bun exact.mjs forma check .` (`pair=` warns below 4.5:1). Drive with
  `prefer prefers-color-scheme dark` (then `light`), or `check both`.
