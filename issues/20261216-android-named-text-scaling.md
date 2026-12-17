# Android named text sizes diverge from the platform at large font scales

**Status:** Open
**Systems:** android/hybrid, engine/core
**Author:** Exact
**Date:** 2026-12-16

An Android app using a named title or caption can draw at a different size
from the platform under a large text setting. The body alone looks correct.
LLP 1115 D3 calls for platform text styles and LLP 1172.004 E11 covers
relayout when text size changes.

`ExactActivity.sampleWindow` converts 16 sp with `TypedValue.applyDimension`.
The hybrid host passes that single value to the engine with the Web style
column. The named style reader interpolates the shared ramp. One sample
cannot describe the device’s nonlinear conversion at other sizes.

## Reproduce

At revision `43827ca5cc`, use the large-scale fixture from revision
`9e9fdcfd0a`. With the same 28 dp body, look up each row by name in
`exact_schema::TEXT_STYLES`. Call `exact_core::style_ir::named::size` with
the row index and `BodyFont::from_points(28.)`.

| Style | Session reader in dp | Material fixture in dp |
| --- | ---: | ---: |
| body | 28 | 28 |
| title1 | 38 | 37.333332 |
| caption2 | 20 | 22 |

These are measurements of the shared reader against a test fixture. Verify
the full Android path with a native TextView at the same setting. Check
named headings, captions, line height and caps after a settings change.
Keep fixed sizes and rem units on their existing paths.

A fix should let the Android host provide the needed sizes before layout
and measurement. Correcting only the final paint would leave line breaks
and hit targets out of sync. Leave other hosts and apps without named
styles free of this work.
