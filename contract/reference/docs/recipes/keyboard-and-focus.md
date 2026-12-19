# Recipe: the keyboard and focus

On iOS, Return and the number pad's **Done** button run the field's `submit` action.
The field keeps focus by default. To dismiss the keyboard, call `blur()` in that
action, as in the [number field](number-field.md) recipe.

Here Return adds a guest and leaves the field ready for another name. The **Done**
button in the header dismisses the keyboard.

```contract
routes nav
  home "/"

type Guest = {
  id: string,
  name: string,
}

component Guests
  state draft = ""
  state adding = false
  state guests: Guest[] = []
  action began
    adding = true
  action ended
    adding = false
  action done
    blur()
  action edit(v: string)
    draft = v
  action add
    if draft.trim() != ""
      guests = guests.concat([Guest(id=(guests.length + 1).toString(), name=draft.trim())])
      draft = ""
  action startAdding
    focus("draft")
  view
    main navigationKey=`${top(nav).id}` testId="app" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationScroll="guests" position="absolute" inset=0
          header display="flex" align-items="center" padding="8px 16px"
            text "Guests" role="heading" aria-level=1 flex=1
            if adding
              button press=done testId="done"
                text "Done"
            else
              button press=startAdding aria-label="Add Guest" testId="start-adding"
                image "symbol:add"
          list id="guests" listStyle="inset-grouped" flex=1 min-height=0
            section
              row
                input id="draft" value=draft input=edit submit=add enterkeyhint="enter" focus=began blur=ended
                  placeholder="Add a guest" aria-label="New guest" testId="draft" flex=1 min-width=0
            section
              for g in guests key=g.id
                row
                  text g.name testId=`guest-${g.id}`
```

```contract-test
test "The header shows Done while the guest field has focus"
  tap "draft"
  expect focused "draft"
  expect tree has "done"
  type "draft" "Guest 1"
  expect text "draft" == "Guest 1"
```

On iPhone, tap **Add Guest**, type a name and press Return. Check that the name
appears once and you can type another name without tapping the field. Tap **Done**
in the header and check that the keyboard closes and **Add Guest** returns.

- Without `submit`, Return normally ends editing in a single-line iOS field.
  The keyboard handles Next and confirmation of marked text.
- `enterkeyhint` labels the key. To move to another field, call `focus("id")` in
  the submit action with that field's `id`. Use `autofocus=true` for a sheet's first field.
- **iOS Back:** The keyboard travels with its screen; `blur()` dismisses it. A returning editor can claim focus; custom animator setup may withdraw an early claim.
- **`focus=` and `blur=`** say when a field is being edited: here the bar shows Done meanwhile.
- **Search** lives in the bar: `contract vocab search`. Native iOS Back commits its edit and blur before removing the route.
- Put live results above the editor.
- **On scroll,** an iOS drag on a `list` or `scroll` that reaches the keyboard pulls it down;
  Android's leaves it. `keyboardDismissMode`: `"on-drag"` puts it away as the drag starts,
  `"interactive"` pulls it down on both, `"none"` keeps it up.
  Composer: [chat thread](chat-thread.md).
