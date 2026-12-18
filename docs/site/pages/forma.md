# Design tokens with Forma

An app's colours, lengths and other design values can live in `app.forma`, next to `app.contract`. A view names a token instead of writing a value, so one change in `app.forma` reaches every element that uses it. `contract forma check` checks the design, and `exact check <host>` reports styles the host refuses.

Forma's commands are in the `contract` executable. From the checkout, `cargo build --locked -p contract --bin contract` writes `target/debug/contract`.

## Write a design

The first line names the design. Blocks follow it: `theme` for tokens, and optionally `dials`, `axes`, `icons`, `params` and `exports`. Unlike Contract, a Forma block's header has no colon. Indent with spaces.

```forma
forma pulse

dials
  roundness: length = 12px  in 0px..24px  step=1

theme
  AccentColor = light-dark(#c8102e, #ff453a)
  surface.card = light-dark(#f6f1ea, #1f1b17)
  text.muted = light-dark(#6b5e52, #a89a8c)  pair=surface.card
  brand.fill = #c8102e  scheme=fixed
  ink.on-brand = #ffffff  scheme=fixed
  radius.card = roundness
  space.row = 12px
```

A style attribute takes a token's name where it takes a value. `var(--surface.card)` names it too.

```contract
component App:
  action dark:
    setScheme("dark")
  action system:
    setScheme("system")
  view:
    column padding=16 gap="space.row":
      column background-color="surface.card" padding=12 gap=4 border-radius="radius.card" testId="card":
        text "Tonight" font="-exact-headline"
        text "3 patterns" color="text.muted"
      row background-color="brand.fill" color="ink.on-brand" padding=12 border-radius="radius.card":
        text "Now playing"
      row gap=8:
        button press=dark testId="dark":
          text "Dark"
        button press=system testId="system":
          text "System"
      column color-scheme="dark" background-color="surface.card" padding=12:
        text "Always dark"
```

With an `app.json` that sets `app.id` and `app.name`, this app passes `exact check` on the web, iOS, Android, macOS and Linux. Host tables on this page cover those five hosts (Windows is not a target of `exact check` yet).

## Tokens

A token's line is its name, `=`, and its value. A name is words joined by dots, such as `surface.card`. A token can name another token, a dial or a colour role (`text.muted = -exact-secondary-label`). Forma infers the kind from the value. A shadow has to state it: `shadow.card: box-shadow = 0 1px 2px rgb(0 0 0 / 0.2)`.

| Kind | Example | Hosts |
| --- | --- | --- |
| Colour | `#c8102e`, `rgb(200 16 46)`, `light-dark(#ffffff, #000000)` | All |
| Colour that does not reduce to one hex value per scheme | `oklch(…)`, `color-mix(…)`, `color(display-p3 …)`, a relative colour, a role | Web |
| Length | `12px`, `1rem` | All |
| Length that names one base length | `corner.card: length = radius.lg`, `card.inset: length = space.xs` | Web and iOS |
| Number | `0.6` | Web, when a style reads it |
| Box shadow | `box-shadow` | All but Linux |
| Text shadow | `text-shadow` | Refused |
| Duration and easing | `150ms`, `ease-out`, `cubic-bezier(0.2, 0, 0, 1)` | All (in transitions the host accepts) |
| Type | A `font` shorthand, such as `-exact-body/1.35 system-ui` | Web |
| Family | A font stack, such as `"Georgia", serif` | All |

"Web" means that `exact check` refuses the token on iOS, Android, macOS and Linux, and "Refused" means `contract forma check` parses the token while every host refuses the style today. A native release build reads a colour only as one hex value or a `light-dark()` pair of hex values. Duration and easing tokens go in a `transition` or `animation`, as in `transition="opacity duration.fast easing.out"`: their names must contain a dot (`forma-motion-name`), and they cannot have `when` lines (`forma-motion-axis`).

On iOS, `border-radius="corner.card"` uses the same scale as `border-radius="radius.lg"` when `corner.card` names `radius.lg`. If the app defines `radius.lg`, both use that definition. Keep the alias free of axes, `when` lines and role overrides. A token such as `card.inset: length = calc(space.xs * 2)` still fails `exact check ios`.

Two settings can follow a value, after two spaces:

- `scheme=fixed` marks a colour that is the same in light and dark on purpose, such as white text on a brand fill. Without it, `exact check` warns about a colour that is the same in both (`lower-colour-one-scheme`).
- `pair=<token>` names the background a text colour sits on. `contract forma check` warns when the pair's contrast is below 4.5:1 in either scheme.

A token named for a colour role replaces the role in the app, as `AccentColor` does above. `exact check` warns when `AccentColor` is below 3:1 under the white label of a prominent button.

## Light and dark

`light-dark(light, dark)` gives a colour for each scheme. The app follows the system's scheme until an action calls `setScheme("light")`, `setScheme("dark")` or `setScheme("system")`. On the web, `setScheme` needs `app.id` in `app.json` to name its scheme cookie. `color-scheme="dark"` on an element draws that subtree in dark, whatever the app's scheme. iOS, macOS, Linux and the web apply `setScheme`. Android accepts it and follows the system's setting.

## App modes

An app can offer its own modes, such as a dim and a black dark theme. `axes` declares each mode's values, and the first value is the default. `under scheme=dark` limits an axis to the dark scheme. A `when` line under a token gives its value in a mode.

```forma
forma modes

axes
  dark-style = black | dim  under scheme=dark

theme
  surface.page = light-dark(#ffffff, #000000)
    when dark-style=dim: light-dark(#ffffff, #15202b)
  text.primary = light-dark(#0f1419, #e7e9ea)
```

`setMode("dark-style", "dim")` sets the window's mode. `-exact-mode="dark-style=black"` pins a subtree to a mode. A pin sets the mode, not the scheme, so a preview that is always dark also needs `color-scheme="dark"`.

```contract
component App:
  action dim:
    setMode("dark-style", "dim")
  action black:
    setMode("dark-style", "black")
  view:
    column background-color="surface.page" color="text.primary" padding=16 gap=12:
      row gap=8:
        button press=dim testId="dim":
          text "Dim"
        button press=black testId="black":
          text "Black"
      column -exact-mode="dark-style=black" color-scheme="dark" background-color="surface.page" padding=12:
        text "Always Black"
```

Modes run on the web only. `exact check` refuses `axes`, `setMode` and `-exact-mode` on iOS, Android, macOS and Linux. An axis cannot be named `scheme`, `contrast` or `color-scheme`, because the host sets those.

## Dials

A dial lets you tune a value that tokens read, such as a corner radius or an accent colour. When you give a length or number dial a numeric value, declare its range, as in `roundness: length = 12px  in 0px..24px  step=1`. Forma refuses values outside the range. A colour dial has no range. Every dial must be read by at least one token.

A dial set to `inherit` leaves the host's own value in place: an attribute that reads it is left out, so a native control keeps its platform look until the dial gets a value.

```forma
forma starter

dials
  accent: color = inherit
  roundness: length = inherit

theme
  control.accent = accent
  control.radius = roundness
```

## Component parameters

A component can declare design parameters under `params:`, each with a token as its default, and read them as `param.<name>`. This component uses two tokens from the `pulse` design above.

```contract
component App:
  view:
    PostButton(label="Post")

component PostButton:
  props:
    label: string
  params:
    fill: color = "brand.fill"  control="color"  priority=1
    radius: length = "radius.card"  range="0..40"  step=1  control="slider"
  view:
    button background-color="param.fill" border-radius="param.radius" testId="post":
      text label
```

Append this block to `app.forma` to give `PostButton` a 20 px radius while other elements keep using `radius.card`.

```forma
params
  PostButton.radius = 20px
```

## Check a design

Run `contract forma check .` in the app directory. The original `pulse` design gives this summary.

```text
./app.forma: 7 tokens, 0 axes (1 tuple): checked
```

If you change the dark value of `text.muted` to `#333333`, the checker prints a warning before the summary.

```text
./app.forma:9:3: forma-contrast: `text.muted` on `surface.card` is 1.35:1 in dark: below 4.5:1, WCAG's ratio for text
```

A refusal has the same form and exits with status 1. Run `exact check <host>` as well to catch styles the host refuses.

## Commands

For `<app>`, give an app directory, an `app.contract` or a `.forma` file.

| Command | What it does |
| --- | --- |
| `contract forma check <app>` | Checks the design. |
| `contract forma eval <app> [--mode axis=value]` | Prints each token's value, in a mode if you name one. |
| `contract forma ir <app> [-o file]` | Prints the design as JSON: axes, dials, tokens, icons and exports. |
| `contract forma fmt <app> [--check]` | Formats `app.forma`. `--check` exits with status 1 when the file is not formatted. |
| `contract forma gen ts\|rust\|swift\|kotlin <app> [-o dir]` | Writes token names for code in another language, in `.exact/forma/` by default. With an `exports` block, only the tokens it lists. |
| `contract forma export dtcg <app> [-o file]` | Writes the design as [Design Tokens](https://www.designtokens.org/tr/2025.10/format/) JSON. |
| `contract forma import css <file> [--app dir]` | Copies a stylesheet's custom properties into the design, between `// forma:import <file>` and `// forma:end`. A second import rewrites that block. |
| `contract forma import shadcn\|tailwind <file>`, `dtcg <file or dir>`, `pen <file>`, `astryx <file>` (`[--app dir] [--prefix prefix]`) | Prints the tokens it would add as JSON, without writing the design. |
| `contract forma serve --stdio <app dir>` | Serves the design to an editor as JSON lines on standard input and output. |

`eval` prints the folded values:

```text
AccentColor = light-dark(#c8102eff, #ff453aff)
surface.card = light-dark(#f6f1eaff, #1f1b17ff)
text.muted = light-dark(#6b5e52ff, #a89a8cff)
brand.fill = #c8102eff
ink.on-brand = #ffffffff
radius.card = 12px
space.row = 12px
```

## Edit a running app

`exact set-style` and `exact set-token` change a running app's source and print the changed lines. Run these commands in the directory of the [first example](#write-a-design). In the engine session, edit the card's padding first. Editing the dial first can cause the style edit to fail with `session.refused` during replay.

```sh
exact open /
exact set-style card --property padding --value 16
exact set-token roundness --value 16px
```

`set-style` adds or replaces a literal on the element with that test ID in `app.contract`. Omit the test ID to edit the held selection. Use `--remove` to delete an attribute or `--expect` to check its current spelling. To change a token, use `set-token`.

`set-token` writes a token's or a dial's new value in `app.forma`. A dial's value must fit its range. On the web, `--in low..high` (with optional `--step`) supplies a range when giving an `inherit` numeric dial its first value.

Both commands take `web` or `ios` to edit the app on that host, or no host for the session's engine. To change a token in several states of an app at once, use [Exact Studio](studio.md).
