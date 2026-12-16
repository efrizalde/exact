surfaces: web
agent: Claude Code, Opus 5.5
task: make the symbol masks on each served page smaller

### Rough

- The queued fix, each distinct mask defined once per page on `:root` and named by `var()` at each use, was measured
  on pages with the masks taken out, not with their definitions put back. Built in both renderers and both runtimes,
  it made the docs pages 1.7% larger gzipped: compression already shares a mask's repeats, and the definitions are
  each mask's first copy. Measuring the whole page before building it would have saved that implementation.
- What compression does not share is `encodeURIComponent`'s escape of every space, quote, `=` and `/`. Quoting the
  mask's SVG with `'` and escaping only what a data URL, a CSS string or HTML would otherwise read is 6.7% less
  gzipped and 4.8% less under brotli.
- Two cells side by side, holding the same mask, differ by a few pixels at some sizes: Chrome rasterizes a centred,
  non-square mask by where it sits. Painting both forms in one cell, one after the other, compares them.
- The docs workflow builds a pull request's preview only when the pull request changes `docs/**`
  (`.github/workflows/docs.yml`). A host change that alters every page has no preview, and production takes it with
  the next docs change on main.

### Lean in

- `document-adoption.test.mjs` checks that adoption writes only the fit, which holds only while `symbolMask` and
  `document_symbol` spell the mask alike, so changing the spelling needed two small edits and the strings of four test files.

### Needed

none

### Checkpoints

- build: smooth
- tests: smooth; three suites fail on main the same way
- preview: rough (see Rough: the docs workflow's paths)
