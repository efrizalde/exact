# Recipe: finish a pending request once, without a timer

Use readiness as the gate and a request number as the key. Check for pending
work inside the action. Writing a flag used by the gate would create a
change cycle, even if the action only clears it.

```contract
component App
  state ready = false
  state requested = 0
  state completed = 0
  derive pending = requested != completed
  task finishWhenReady when ready key=requested
    change(finishSetup)
  action connect
    requested = requested + 1
  action toggleReady
    ready = not ready
  action finishSetup
    if pending
      completed = requested
  view
    column
      button press=connect testId="connect"
        text "Connect"
      button press=toggleReady testId="ready"
        text "Toggle readiness"
      text (pending ? "Waiting" : `Completed ${completed}`) font-variant-numeric="tabular-nums"
```

Press Connect, then Toggle readiness. The first request completes. Press
Connect again while ready and the new key triggers setup again. Toggling
readiness off and on queues the action again, but the numbers match so it
does nothing. Several requests before readiness collapse into the latest one.

In a connection flow, read readiness from the resource and put the setup
steps inside `if pending` before recording completion. Keep the request
number even if two attempts use the same connection ID.
