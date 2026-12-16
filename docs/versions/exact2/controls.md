# Controls and themes

Exact does not ship a DOM component runtime or wrap native widgets in JavaScript behavior layers. Write standard HTML tags and WAI-ARIA roles; each platform draws its own control with its own keyboard, focus, motion, and accessibility semantics, while what you write explicitly wins.

## Control coverage

Across the 51 headless primitives common in modern web component kits (such as `shadcn/ui` and `ui-sdk`), Exact's built-in coverage splits into three groups:

| How Exact covers it | Controls |
| --- | --- |
| **Platform control from a tag or role** | `alert-dialog` (`dialog role="alertdialog"`), `button`, `checkbox`, `date-input`, `date-picker`, `dialog`, `drawer` (sheet with detents), `file-input`, `input`, `menu`, `menubar` (macOS), `number-input`, `password-input`, `popover`, `progress`, `radio`, `scroll-area`, `segmented-control`, `select`, `separator`, `slider`, `switch`, `tabs` (`tablist`), `textarea`, `tooltip` (`title`), `trigger-menu` |
| **Composed from existing tags and roles** | `accordion` (`details`/`summary`), `collapsible`, `avatar`, `field`, `label` (`aria-labelledby`), `meter`, `navigation-menu` (flat), `otp-input`, `pagination`, `rating`, `timeline`, `toast` (`role="status"`), `toggle` (`aria-pressed`) |
| **App-composed with keys, focus, or gestures** | `autocomplete`, `combobox` ([combobox recipe](recipes/combobox.md)), `command`, `listbox`, `tree`, `toolbar` (in-page), `toggle-group` (multiple), `calendar` (`grid`), `carousel`, `color-picker`, `hover-card`, `image-cropper`, `resizable`, `token-input` |

Virtualized masonry and waterfall grids are deferred.

Where Exact paints a composite group itself (for example `appearance="none"`, vertical tablists, painted presenters, or the web), `radiogroup`, `tablist`, and `menu` (with type-ahead on `menu`) share one kernel role-key table (`kernel/tables/schema.json#roles`) verified against the same conformance cases (`kernel/tables/role-key-cases.json`) across hosts. Native controls (`UISegmentedControl`, `NSSegmentedControl`, `NSMenu`, `UIMenu`, and native bars) keep their platform keys.

For `combobox` and `command` lists where a text field keeps keyboard focus while arrows move a highlight, Exact carries `aria-activedescendant` on the web (`role="combobox"`, `aria-controls`, `role="listbox"`, `role="option"`, `retainFocus=true`; see the [combobox recipe](recipes/combobox.md)). Every build validates WAI-ARIA role spellings at compile time, and `verify` reads the accessibility tree (`tree --ax`) to catch unnamed controls, exposed hidden elements, and elements reachable behind modals.

## Machine-readable vocabulary

Agents and tools can read the exact set of admitted tags, ARIA roles, attributes, style properties, event handlers, and host commands as JSON without scraping guides:

```sh
bun exact.mjs contract vocab --json
```

For targeted lookups from an app directory:

```sh
bun exact.mjs contract vocab input select popover combobox
```

Per-host support for Forma control parameters (`accent-color`, `Field`, `FieldText`, and `placeholder`) is recorded in `kernel/tables/schema.json#controls` and measured in `docs/control-roles-measured.md`.

## Importing a shadcn or Tailwind theme

To apply a `shadcn/ui` or Tailwind theme across native iOS, Android, macOS, and web hosts without copying DOM components, import its CSS variables into your app's Forma design file (`app.forma`):

```sh
bun exact.mjs forma serve .
bun exact.mjs forma import shadcn globals.css <server url> --app .
```

Use `forma import tailwind theme.css <server url> --app .` for Tailwind v4 `@theme` blocks, then review and accept the held proposal in the design tool (`bun exact.mjs forma tool . --via <server url>`).

The importer maps `:root` and `.dark` variables (`oklch()` or v3 HSL channels) into `light-dark()` Forma tokens (`shadcn.*`), turns additional theme classes into Forma axes, extracts `--radius`, and offers optional platform role overrides separately so you can keep platform defaults where you want them. See [Importing a shadcn or Tailwind theme](contract-for-agents.md#importing-a-shadcn-or-tailwind-theme) and the [Forma recipe](recipes/forma.md) for details.

## Reusable components

- **Platform controls:** Write HTML tags directly (`button`, `input`, `select`, `dialog`, `popover`), styled through Forma roles and tokens.
- **Built-in content helpers:** Import `SummaryCard`, `StatBar`, `RingProgress`, `DoneMark`, `EmptyState`, `RowText`, `Badge`, `RoundButton`, or `AnswerTile` from `"exact:content"` ([content design recipe](recipes/content-design.md)).
- **Themeable packages:** Library components declare `parts` and `params` bound to Forma tokens so apps restyle them without editing component source, while the compiler enforces native-first controls (`control` parts) and slot visibility.
- **Bespoke composites:** Start from a tested recipe such as the [combobox recipe](recipes/combobox.md) when you need custom interaction logic.
