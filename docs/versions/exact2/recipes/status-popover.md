# Recipe: open Settings from a status popover

Keep the [Settings link](settings-window.md) and the Dismiss button separate.
A `press` handler on the link takes over a plain click. If it only hides the
popover, the click never opens Settings.

```contract
routes nav
  home "/"
    settings "/settings"

shape Page
  name: string

component App
  resource page = exactPage() as shape Page
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 padding=16
          if e.name == "home"
            text "Home"
          if e.name == "settings"
            text "Settings" role="heading" aria-level=1
      if page.name == "main"
        button -exact-menu="status" popovertarget="tray" position="absolute" top=12 right=12 testId="status"
          text "Status"
        column id="tray" popover="auto" padding=16 gap=12
          link href="/settings" target="settings" testId="settings"
            text "Settings"
          button popovertarget="tray" popovertargetaction="hide" testId="dismiss"
            text "Dismiss"
```

On macOS, the Status button moves to the menu bar. In a browser it stays
in the page. Put it after the full-size route layers and position it so
they cannot cover it. The page name keeps the trigger out of the Mac
Settings window. A browser tab has its own main session.

Press Status, then Dismiss. Open Status again and choose Settings. The
named target opens or reuses a [second window](second-window.md) on the
Mac or a browser tab on the web. The link leaves dismissal to the host.
If the popover stays open, press Dismiss, click outside or press Escape.
