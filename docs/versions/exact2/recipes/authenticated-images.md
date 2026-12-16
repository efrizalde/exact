# Recipe: authenticated images and expiring presigned URLs

`image` stays a declarative tag without request headers or custom cache keys. On
the web `<img src>` cannot send an `Authorization` header, and a signed URL whose
query string rotates on each fetch misses URL-keyed image caches. Download
protected media into `app:/cache/...` with `exactBodyTo` instead, then bind
`image` to that `app:/` path.

## 1. Fetch into a stable, account-scoped `app:/cache/` path (`app.ts`)

Scope the path by account and asset id (with a version or ETag when mutable) so
account switches never leak media and rotating presigned URLs reuse the cache.

```ts
import type { Sources, Storage } from './app.contract.d.ts';

const ROOT = 'app:/cache/media';
export const grants = `net.fetch https://api.example.com\nfs.read ${ROOT}\nfs.write ${ROOT}`;

const sources: Sources = {
  mediaPath: async ([accountId, assetId, url], store, storage: Storage) => {
    const dir = `${ROOT}/${accountId}`;
    const path = `${dir}/${assetId}`;
    try {
      const info = await storage.fs.stat(path);
      if (info.isFile && info.size > 0) return path;
    } catch {}
    await storage.fs.mkdir(dir);
    // Use `provider.fetch(store, url, { exactBodyTo: path })` with `@exact/oauth`,
    // `headers: { Authorization: ... }`, or plain `fetch` for presigned URLs.
    const res = await fetch(url, { exactBodyTo: path });
    if (!res.ok) throw new Error(`media ${assetId}: HTTP ${res.status}`);
    return path;
  },
  clearAccountMedia: async ([accountId], _store, storage: Storage) => {
    await storage.fs.rm(`${ROOT}/${accountId}`);
    return true;
  },
};
```

`exactBodyTo` streams a 2xx response straight to disk without buffering the
image through the JS runtime and leaves the destination untouched on non-2xx.
Overwriting or removing an `app:/` file invalidates cached image decodes across
Web, Apple, Linux, Windows and Android.

## 2. Render in Contract (`app.contract`)

```contract
component App
  view
    Avatar(accountId="u1", assetId="a1", url="https://api.example.com/media/u1")

component Avatar
  props
    accountId: string
    assetId: string
    url: string
  resource photo = mediaPath(accountId, assetId, url) as shape string else empty()
  view
    column
      if photo != ""
        image photo width=48 height=48 object-fit="cover" border-radius=24 testId="avatar"
```

Call `clearAccountMedia(accountId)` on sign-out so cached files are removed.

## 3. Test with `answer fetch`

`answer fetch` supports `exactBodyTo` on every host:

```text
test "authenticated avatar downloads and renders"
  answer fetch "https://api.example.com/media/u1" with 200 header "content-type" "image/png" "..."
  clock settle
  expect tree has "avatar"
```

## 4. Long lists and grids

Consecutive ready replies to a keyed family (`mediaPath(...) for m in rows key=m.id`) coalesce into one commit per wake (up to 32 per batch), settling only the answering members. For large remote galleries where HTTP fan-out dominates, ask one resource per page.
