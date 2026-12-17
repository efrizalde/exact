# Recipe: a chat thread

A transcript at its newest message over a composer.

```contract
routes nav
  home "/"

shape Message
  id: string
  body: string
  mine: bool

shape Reply
  error: string

component Chat
  state draft = ""
  resource thread = loadThread() as shape Message[] else empty()
  mutation sent as shape Reply refreshes thread then toEnd
  derive lastId = match thread.at(-1) { case some(m) => m.id, case none => "" }
  action edit(v: string)
    draft = v
  action post
    if draft.trim() != "" and not pending(sent)
      send sent = sendMessage(draft.trim())
      draft = ""
    focus("composer")
  action toEnd
    scrollIntoView("transcript", lastId, block="end")
  view
    main navigationKey=`${top(nav).id}` interactive-widget="resizes-content" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationScroll="transcript" position="absolute" inset=0
          header
            h2 "Ada"
          list id="transcript" appearance="none" virtualized=true align-content="end" scroll-start="end" scrollFollowEnd=true flex=1 min-height=0 keyboardDismissMode="interactive"
            for m in thread key=m.id
              row justify-content=(m.mine ? "flex-end" : "flex-start") padding="3px 12px"
                text m.body padding="8px 12px" border-radius=18 max-width="75%" white-space="pre-wrap" overflow-wrap="break-word"
                  background-color=(m.mine ? "AccentColor" : "-exact-fill") color=(m.mine ? "AccentColorText" : "-exact-label")
                  testId=`message-${m.id}`
          row align-items="flex-end" margin="6px 12px" padding="0 4px 0 12px" border-radius=20
            border="1px solid -exact-separator"
            textarea id="composer" value=draft input=edit rows=1 field-sizing="content" max-height=140
              placeholder="Message" aria-label="Message" testId="composer" flex=1 min-width=0 padding="12px 0"
              border="none" background-color="transparent"
            button press=post disabled=(draft.trim() == "" or pending(sent)) buttonStyle="filled" margin="4px 0"
              retainFocus=true aria-label="Send" testId="send"
              image "symbol:send"
```

```ts
import type { Answer, Result, Sources } from './app.contract.d.ts';

export const grants = '';

const messages: Result<'loadThread'> = [];
const sources: Sources = {
  loadThread: () => messages,
  sendMessage: ([body]) => (messages.push({ id: String(messages.length + 1), body, mine: true }), { error: '' }),
};
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
```

```contract-test
test "a send lands"
  type "composer" "Yes, at noon"
  tap "send"
  clock data
  expect text "composer" == ""
  expect text "message-1" == "Yes, at noon"
```

- `interactive-widget` keeps the composer on the keys; Send keeps them up.
- `align-content="end"` anchors short threads; `scrollFollowEnd` follows new messages. [Paging](long-lists.md).
- `pre-wrap` keeps line breaks; `break-word` wraps URLs.
