# Recipe: content owners and local safe areas

Native routes clear their safe areas. Their backgrounds fill under bars.

## Migrating older forms

`bun exact.mjs contract migrate app.contract` rewrites retired forms.

| Earlier form | Now |
|---|---|
| `-exact-safe-area="none"` | `-exact-safe-area-ignore="container"` |
| `-exact-safe-area="left right"` | `-exact-safe-area-ignore="container left right"` |
| `env(-exact-<region>-inset-<edge>)` | `var(--exact-<region>-inset-<edge>)` |
| `-exact-scroll-edge-effect="soft"` | `-exact-scroll-edge-effect-style="top right bottom left soft"` |
| `-exact-scroll-edge-effect="none"` | `-exact-scroll-edge-effect-hidden="top right bottom left"` |

Replace `--exact-safe-area-inset-*` overrides with `-exact-safe-area-ignore`,
`-exact-additional-safe-area` or a custom property.

## What reads differently

- On native, `env(safe-area-inset-*)` is the document's inset, 0 under `viewport-fit="auto"`.
- A native edge scroller already clears the band at its last row.
- For a hero under a bar, ignore `container top` on the scroller and pad the hero by its top
  inset. Use `-exact-safe-area-bar` for a bar a list scrolls under.
- A `top` or margin that reads its own inset can move the edge it measures. Capture on the
  parent.
- Margins and readable content are local. On web, use a fallback such as
  `var(--exact-readable-content-inset-left, 16px)`. Corner variants use the frame at scroll
  offset 0.

## A reply bar above the home indicator

On native hosts a route or child whose border box clears an edge's band reads 0 from
`var(--exact-safe-area-inset-<edge>)`. Pad the reply bar by
`max(6px, calc(40px - var(--foot, 0px)))` when `--foot` measures the band already cleared.

- Set `--foot="var(--exact-safe-area-inset-bottom)"` on an ancestor whose border box reaches
  the band's outer edge and receives the inset. For the session's band, capture outside every
  owner, such as on a full-height `main` or stack-holding `tabpanel`. A scroller can capture
  only if its border box reaches that edge. Its native view can reach farther.
- To reserve and capture the route's band, add `bottom` to its ignored edges
  (`-exact-safe-area-ignore="container top bottom"` keeps `top`). Set the same `--foot` and
  `padding-bottom="var(--exact-safe-area-inset-bottom)"` on the route. Use
  `box-sizing="border-box"` with an explicit height or `position="absolute" inset=0`
  with automatic height.
- On Apple hosts, `var(--exact-owner-safe-area-inset-bottom, var(--foot, 0px))` reads the
  owner view's raw bottom inset. Other hosts use the fallback. Use this in place of
  `var(--foot, 0px)` where it measures the cleared band.

On web, use that padding if a full-height route has yet to clear the band, under either
viewport policy. To extend the bar into the band, see the
[safe-area reference](../contract-for-agents.md#length-calculations-and-safe-areas).

## Checking a screen

Check side bands on a Duo or in landscape with `bun exact.mjs agent ios tree "screenshot out.png"`
or `bun exact.mjs verify ios`.
