surfaces: web
agent: Claude Code, Opus 5.5
task: cache the content-named root scripts and style sheets as immutable on Pages

### Rough

- `/*.js` also matches `/assets/analytics.js`: a Pages splat matches across `/`. The developer docs say only that it
  "greedily" matches all characters. Taking the `! Cache-Control` rule out of the built `_headers` and running
  `tests/pages.test.ts` showed `analytics.js` with `immutable`.
- Pages joins two values of one header with a comma, so a narrower rule cannot replace a `Cache-Control` that a
  splat set. `! Cache-Control` removes it, and only when it comes after the rule that set it.
- `wrangler pages dev` sends no `Cache-Control` for a file no rule names; production Pages sends `public, max-age=0,
  must-revalidate`. The test checks for no header, which is what `_headers` controls.
- `bun run build:pages` rewrites the routes block in `app.contract` without `/_components`, a hidden page. It is not
  the block to commit: `git checkout` it after the Pages tests.
- `scripts/affected.mjs` failed with `null is not an object (evaluating 'r.stderr.trim')` when `cargo` was not on
  `PATH`. A message that names the missing `cargo` would have saved a step.

### Lean in

- `routes.json`'s `files` lists every content-named file, so a check in `postbuild.ts` can prove that each root
  `.js` and `.css` file is one before `_headers` caches it for a year.

### Needed

none

### Checkpoints

- build: smooth
- Pages tests: rough (see Rough: the local default header)
- affected suites: rough (see Rough: cargo on PATH)
