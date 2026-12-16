# Recipe: dragging items between parts of the app

A card dragged into a collection carries a custom value beside what other
apps read, and the target says which drags it takes, so the platform shows
copy or forbidden as the drag moves ([grammar](../contract-grammar.md#pointer)).

```text
// The source: Notes reads the name; the app reads the id. Still one item on Apple's platforms.
link href=path("landmark", l.id) draggable=true
  dataTransfer=DataTransfer(text=l.name, type="x-exact/landmark", data=l.id)
  text l.name

// The target: landmarks it does not hold yet; it opens if a drag rests on it.
link href=path("collection", c.id) press=open(path("collection", c.id)) testId=`tile-${c.id}`
  drop=addLandmarks(c.id) dropAccept="x-exact/landmark" dropReject=c.landmarkIds
  dragenter=hover(c.id) dragleave=unhover(c.id) springload=true
  text c.name
```

The action reads `e.items`, one `{ index, type, data }` per item that
carried an accepted value:

```text
action addLandmarks(id: string, e: DragEvent)
  hovered = ""
  send added = addMembers(id, e.items.map((it) => it.data))
```

- **Clear the highlight in `drop` too.** A drop the target takes sends it no
  `dragleave`; the other nodes the drag entered hear one.
- **A target with `dropAccept` hears the drag only while it takes it**, so it
  never highlights for a drag the platform shows as forbidden. Left out,
  `dropAccept` takes files, text and links, never custom data alone.
- **`dropReject` compares byte for byte**, and for the app's own drags holds
  even after the source's route is gone.
- **`springload`** belongs on a `link`, a `button` or a `tab`, and works
  through UIKit's and AppKit's spring loading; elsewhere it does nothing. The
  tile above paints its own hover from `dragenter`, so the platform adds no
  spring-loading highlight over it (the grammar says where this holds).
- **A browser's drag holds one value per type**, so on the web the first
  type `dropAccept` lists wins its one item, at `index` 0, and a test there
  gives each item its own type and runs in Chrome. Android, Linux and
  Windows read none of this: a `drop` node there takes files, text and links.

## Testing it

`item "<type>" "<value>"` is a custom value, an item of its own on iOS and
macOS; `dragenter` holds the drag over a node until the next drag step;
`refused` expects the host to refuse the drop. Here `favorites` is a
collection the fixture's data holds.

```contract-test
test "a collection takes a new landmark and refuses one it holds" on ios, macos, web
  tap "tile-favorites" dragenter item "x-exact/landmark" "fuji"
  expect state hovered == "favorites"
  tap "tile-favorites" drop item "x-exact/landmark" "fuji"
  clock settle
  expect state hovered == ""
  tap "tile-favorites" drop item "x-exact/landmark" "fuji" refused
```

The driver: `tap tile-favorites drop --item x-exact/landmark=fuji`.
