# Image storage reference

`data/storage.d.ts` declares two image functions on `storage.fs`. No host
implements them at this commit, and app TypeScript receives no `storage` value
to call them on, so this page describes the declared interface only. It names
no host's behavior.

## Shrink a picked image for upload (`storage.fs.compressImage`)

`storage.fs.compressImage(from, to, {maxDimension, maxBytes, type})` is declared
to decode the image at `from`, scale it so its longer side is at most
`maxDimension` pixels, and write a JPEG of at most `maxBytes` bytes at `to`.
With `type: 'image/png'` it writes a PNG instead, which keeps transparency.
Orientation is applied, and none of the source's metadata is written. It
resolves `{path, type, size, width, height}`; `type` is the type it wrote.

| Option | Declared values |
| --- | --- |
| `maxDimension` | An integer from 1 to 8192: the longer side's limit, in pixels |
| `maxBytes` | An integer from 1 to 67108864: the encoded file's limit |
| `type` | `'image/jpeg'` (when absent) or `'image/png'` |
| `rotate`, `flip`, `crop` | `transformImage`'s edit, made before the size search |

Both paths are `app:/` paths, with `fs.read` on `from` and `fs.write` on `to`.
A bad option rejects with a `TypeError`. Any other refusal has a `code`:
`unsupported`, `undecodable`, `too-large` (over 64 MiB, 64 Mi pixels, or more
decoding memory than the host allows), `unfit` (nothing fits `maxBytes`),
`timeout` (20 s), `outside` (a crop that misses the picture) or a filesystem
code.

## Save an edit of a photo (`storage.fs.transformImage`)

`storage.fs.transformImage(from, to, options)` (with `options` optional) is
declared to decode the image at `from` once, make the edit and encode it once
at `to`. The order is fixed:

1. The picture is turned upright.
2. `rotate` turns it in degrees clockwise, about its center. A free angle takes
   the bounding box, clear where the type keeps alpha and white otherwise.
3. `flip` (`'horizontal'` or `'vertical'`) mirrors it in the turned frame.
4. `crop` (`{x, y, width, height}`) cuts it in the turned frame's pixels,
   clipped to the picture with its edges rounded.
5. `resizeWidth` and `resizeHeight` (integers from 1 to 16384; one side keeps
   the aspect) and `resizeQuality` (`'pixelated'`, `'low'`, `'medium'` or
   `'high'`, `'high'` when absent) size it as `createImageBitmap` does.
6. `type` and `quality` (0 to 1, 0.9 when absent) encode it. `type` is the
   source's type when the host writes it, else JPEG.

Unlike `compressImage`, it keeps what the camera made where the host can: the
color space, an HDR gain map, and, by `metadata`, the source's EXIF, TIFF,
GPS, IPTC and XMP. `metadata` is `'keep'` (when absent), `'no-location'` (the
capture's standard tags and the IPTC rights fields, with no GPS, maker note or
XMP) or `'none'`. A `to` with no extension gains the type's. It resolves
`{path, type, size, width, height, colorSpace, hdr, metadata}`, where
`colorSpace` is `'srgb'`, `'display-p3'` or `'other'`, `hdr` is a boolean, and
those last three say what was written.

Its paths, grants and refusals are `compressImage`'s, without `unfit`.
`unsupported` also covers a `type` the host does not write.
