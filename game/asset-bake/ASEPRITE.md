<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Bake an Aseprite animation

Export a PNG and a JSON array with distinct frame filenames, tags, and any gameplay slices. Use unrotated atlas rectangles. Trimming and merged duplicates are supported. Two cels can occupy the same pixels and still have different frame indices and gameplay data. [Aseprite export options](https://www.aseprite.org/docs/cli/)

Declare each PNG as a picture in the game. Put this line in `assets/art/body.png.import`. The quoted export path starts at `assets/`.

```text
aseprite "art/body.json" timeline "hero"
```

For an outfit, put `aseprite "art/coat.json" timeline "hero"` in `assets/art/coat.png.import`. Export the same frame filenames, durations, original canvas sizes, pivots and tags for both layers. Each PNG can pack and trim its pixels differently. A frame named `idle` is also available as the rectangle `art/body.png#idle`.

A tag named `tuck` produces the simulation clip `hero/tuck` in `Baked::clips`. The directory bake writes the canonical clip list to `model-clips`. Sample the clip at a simulation tick. Read `frame` as an `i32` for the zero-based export index, or read `cell` as an `i32` for the catalogue frame to draw on any layer. Forward, reverse and both ping-pong directions use the durations of the cels they visit. At 120 Hz, cels lasting 45, 45 and 90 milliseconds start at ticks 0, 5 and 11. The clip ends at tick 22. If two boundaries round to the same tick, the bake reports the tag and cel.

## Pivots and gameplay slices

All slice coordinates start at the top left of the original canvas, with positive Y downward. A slice key holds until its next key. [Aseprite slices](https://www.aseprite.org/docs/slices/)

- A `pivot` slice adds its pivot offset to its bounds origin. The default is the bottom center of the original canvas. The bake subtracts each layer's trim offset to obtain its catalogue pivot.
- A `hitbox` slice publishes `hitbox-x` and `hitbox-y` relative to the pivot, and `hitbox-width` and `hitbox-height` in source pixels.
- A `lift` slice publishes the distance in pixels from its top edge down to the pivot. Positive `lift` means the top edge is above the pivot.

Read the gameplay channels as `f32` values at the same tick as the frame. One layer can supply the hitbox or lift for a whole outfit. If multiple layers supply it, they must agree at every cel. Before the first key its value is zero. Omit a gameplay slice from every layer to leave its channels out of the clip.
