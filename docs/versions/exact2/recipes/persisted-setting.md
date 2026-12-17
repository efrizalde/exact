# Recipe: a remembered setting

A setting the app keeps across launches — a tip percentage, °C or °F — is a root
`state` that ends in `persist` (LLP 1116 D5). The host reads the stored choice
before the first frame. An unsaved setting starts writing to storage when a
standing commit first leaves it at another value (LLP 1018 D2).

```contract
component App
  state tipPercent = 18 persist
  state units = "C" persist
  action tip(p: number)
    tipPercent = p
  action unit(u: string)
    units = u
  view
    column padding=16 gap=12
      text "Tip" role="heading" aria-level=2
      row role="radiogroup" aria-label="Tip"
        for p in [15, 18, 20, 25] key=p
          button role="radio" aria-checked=(tipPercent == p) press=tip(p) testId=`tip-${p}` flex=1
            text `${p}%`
      text "Temperature" role="heading" aria-level=2
      row role="radiogroup" aria-label="Temperature"
        button role="radio" aria-checked=(units == "C") press=unit("C") testId="unit-c" flex=1
          text "°C"
        button role="radio" aria-checked=(units == "F") press=unit("F") testId="unit-f" flex=1
          text "°F"
```

Each test in `app.test.contract` has its own store. `stored` seeds a JSON
value before the first frame. `reload` reads the saved value.

```contract-test
test "an upgrade keeps the earlier choice"
  stored units "F"
  expect state units == "F"
  tap "unit-c"
  tap "tip-20"
  reload
  expect state units == "C"
  expect state tipPercent == 20

test "a fresh install starts from the declared values"
  expect state tipPercent == 18
  expect state units == "C"
```

Run `bun exact.mjs test web` (or `test ios`, `test linux`). To drive by hand,
use `bun exact.mjs agent web --storage s1 "tap tip-20"` followed by
`bun exact.mjs agent web --storage s1 --keep-storage state`. A drive without
`--storage` starts from the initial values.

What to know:

- **The first frame.** A compatible saved value replaces the initial value.
  If the value has the wrong type or names a dropped enum member, `logs` says so.
- **Where.** The page's `localStorage`, Apple's `UserDefaults`, or a file on
  Linux, Windows and Android. Renaming the state forgets its value.
- **Reset a choice.** `forget units` in an action removes the stored value and
  restores the initial value in the same commit (not in a terminal). Other open
  tabs or windows restore their own initial values when they see the removal.
- **Only small settings.** A number, string, `enum<…>` or bool, or an
  option or list of one, at most 16 KB as JSON. `persist` on a record or a list
  of records is refused (`type-persist-type`): keep app data in a source. A child
  component's state cannot persist (`type-persist-child`): keep the setting in the
  root and pass it down as a prop.
- **A derive is never persisted.** Persist what it reads (`syntax-persist-derive`).
- **A choice of one value** is a `radiogroup` of radios, each `aria-checked` when it is
  the value: the platform's segmented control, the arrows moving it on the web. A
  `tablist` is for switching panels.
