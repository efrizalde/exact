# Recipe: a number field

`inputmode="decimal"` is the iPhone's number pad with a decimal point, `"numeric"` digits only;
without one, the full keyboard. `type="number"` gets the number pad when its `step` and `min`
are whole or unsaid (else the decimal pad), and the platform's stepper, which adds `step`: for a
count, or a value in a unit (`step=50` ml). A typed amount is `inputmode` alone, as `Bill` is.
The field holds raw text; a derive parses it.

```contract
fn amount(s: string) -> number = match parseNumber(s) { case some(n) => n, case none => -1 }

component Split
  state billText = ""
  state people = 2
  state peopleText = "2"
  derive bill = amount(billText)
  derive billError = billText != "" && bill < 0 ? "Enter an amount, like 42.50." : ""
  action editBill(v: string)
    billText = v
  action editPeople(v: string)
    peopleText = v
  action commitPeople(v: string)
    let n = round(amount(v))
    let next = n >= 1 ? n : people
    people = next
    peopleText = `${next}`
  action done
    blur()
  view
    list listStyle="inset-grouped" height="100%" testId="app"
      section
        row
          text "Bill"
          input value=billText input=editBill submit=done inputmode="decimal" placeholder="0.00" aria-label="Bill"
            aria-invalid=(billError != "") text-align="end" testId="bill" flex=1 min-width=0
        row
          text "People"
          input value=peopleText input=editPeople change=commitPeople submit=done inputmode="numeric"
            aria-label="People" text-align="end" testId="people" flex=1 min-width=0
        footer
          text billError testId="bill-error"
      section
        row
          text "Each Pays"
          text (bill > 0 ? (bill / people).toFixed(2) : "—") font-variant-numeric="tabular-nums" testId="share"
```

```contract-test
test "The bill shows an error until the amount is valid"
  type "bill" "12.5.0"
  expect text "bill-error" == "Enter an amount, like 42.50."
  type "bill" "84"
  expect text "bill-error" == ""
  expect text "share" == "42.00"
```

On iPhone, enter 84 in Bill and tap **Done**. The keyboard closes and each person
owes 42.00. In People, replace 2 with 0 and tap **Done**. The count returns to 2.
Repeat with 3 and check that each share is 28.00.

- `input` writes the raw text at each keystroke; normalize only in `change` (Enter or blur),
  never as the person types: a rewrite mid-edit misplaces the next keystroke. `parseNumber` answers `none` for `""`, `"12px"`: say so in words (the footer, not red:
  red is a refusal the data sent back) and leave the text as typed.
- On iPhone, `submit=done` adds **Done** above the decimal or number pad for these fields.
  Tapping it runs `done`. The field keeps focus unless the action changes it.
  Here `done` calls `blur()` to dismiss the keyboard. When the text in People changes,
  `commitPeople` runs before `done`.
- The decimal pad has no minus key. For signed amounts, offer a way to change the sign.
- In a form that saves: `submit=save` on the field (Enter saves; no `form`), `aria-invalid`
  while the text is bad, Save disabled until valid, saying why ([grouped form](grouped-form.md)). Money: [money](money.md); a big result: [numeric readout](numeric-readout.md).
