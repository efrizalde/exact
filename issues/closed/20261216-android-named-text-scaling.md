# Android named text sizes diverge from the platform at large font scales

**Status:** Closed
**Resolution:** For plans with named styles, Android converts each distinct Material font size and line height from sp to dp at launch and on window changes. The engine applies both before measurement and honours authored caps and line heights. At 200% on API 37 at 420 dpi, the body, title and caption measured 28, 37.33 and 22 dp. The title advanced 114 pixels per line. At 150% the title stayed below the 32 dp cap and wrapped after the same word as a native `TextView`. Taps just inside and outside the resized title confirmed its hit bounds.
**Systems:** android/hybrid, engine/core
**Author:** Exact
**Date:** 2026-12-16

An Android app using a named title or caption can draw at a different size
from the platform under a large text setting. The body alone looks correct.
LLP 1115 D3 calls for platform text styles and LLP 1172.004 E11 covers
relayout when text size changes.

`ExactWindowInsets.sample` converts 16 sp with `TypedValue.applyDimension`.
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

## Resizing an open session

At `233665cb47`, compare the same 11 roles with Android 15 (API 35,
420 dpi). Keep the activity open and set the system font scale to 1,
2, 1.5, 1, 1.3 and 1. For each role, set a native `TextView` to the
Material size in sp and divide its reported pixel size by the density.
Convert the line height separately with `TypedValue.applyDimension`.

Pass the measured 16 sp size to `resize_session` in one Web-column
session. Read the size from each text measurement request. The table
shows Exact and Android in dp, rounded to two decimal places.

| Scale | Body | Title 1 | Caption 2 | Title 1 capped at 32 |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 16 / 16 | 27 / 28 | 11 / 11 | 27 / 28 |
| 1.3 | 20.2 / 20.2 | 31.2 / 28.8 | 14.2 / 14.3 | 31.2 / 28.8 |
| 1.5 | 23 / 23 | 34 / 29.33 | 17 / 16.5 | 32 / 29.33 |
| 2 | 28 / 28 | 38 / 37.33 | 20 / 22 | 32 / 32 |

The fixed 16 dp control stayed at 16. One rem followed the body.
All sizes returned to their starting values. At 1.5, only Exact hit
the title cap. At 2, the cap hid the size difference.

At scale 2, Android converts the title’s 36 sp line height to 43.31 dp.
Using the converted title size times 36/28 gives 48 dp. The session sent
no explicit leading. Check the resulting line spacing, wrapping and hit
targets in the hybrid app. This comparison measured the native view and
the engine separately.

A fix should let the Android host provide the needed sizes before layout
and measurement. Correcting only the final paint would leave line breaks
and hit targets out of sync. Leave other hosts and apps without named
styles free of this work.
