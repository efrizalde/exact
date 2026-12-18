# Compress standalone icons in iOS asset catalogs

**Closed · 2026-12-17 · `apple/tool` · LLP 1242 D3–D4**

The device module build passes `--compress-pngs` to `actool` for a declared
1024 × 1024 PNG icon. Catalog optimization remains independent. The portable
stamper still needs no Xcode installation.

The `compress_standalone_icons_for_both_device_families` regression checks
the compression flag and both device arguments. It fails without the flag.

With Xcode 27.3 (27C47), compile `apps/frame/assets/frame.png` as a universal
iOS app icon for iPhone and iPad with a 17.0 deployment target. Compare
each output with and without compression at the same optimization setting.

| Standalone PNG | Original bytes | Compressed bytes |
|---|---:|---:|
| iPhone, 120 × 120 | 14,142 | 10,332 |
| iPad, 152 × 152 | 20,090 | 13,659 |

Both `space` and `time` gave these sizes. ImageIO and Core Graphics decoded
each pair to identical sRGB pixels. The catalog size stayed at 857,528 bytes
for `space` and 966,072 bytes for `time`.

An earlier iOS 27.1 simulator run measured 28,662 → 18,908 bytes for the
pair. Median decode and draw time fell from 161 to 114 µs for the iPhone
icon and from 219 to 129 µs for the iPad icon. Each median covered 108
batches of 60 in-memory decodes across three runs.
