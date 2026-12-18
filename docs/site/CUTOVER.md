# Exact Docs major-version cutover

Use this checklist when the root `package.json` name changes for a major release, or when `tools/gen.ts` reports a version mismatch. Read the [site guide](AGENTS.md) and [repository rules](../../rules/RULES.md) first. Run commands from the repository root. Paths such as `constants/navigation.ts` and `tools/gen.ts` refer to files in `docs/site/`.

## 1. Prepare the cutover

1. Identify the outgoing version (`<old>`) from `CURRENT_DOCS_VERSION` in `constants/versions.ts` and the incoming name from the planned change to `package.json`. The examples use `exact3` and `exact4`. If the mismatch is accidental, correct it without creating an archive.
2. Keep the site, guides and [docs workflow](../../.github/workflows/docs.yml) together on `main`. Test the new compiler on a short-lived branch. Only `main` publishes to production.
3. Record the last commit with the outgoing guides and navigation. For Exact 3, check that `tools/snapshot-version.ts` copies both `site/pages/` and `@main/` sources and that `tools/gen.ts` reads the frozen copies. Stop if the tool only copies top-level `docs/*.md`, recipes and prompts. That leaves the archive without a start page and its guides tied to live files.
4. Pause `exact-docs-watcher` before replacing Latest. Keep the outgoing revision available until you verify the archive.

## 2. Archive the outgoing version

Check `docs/versions/<old>/` and `archivedVersions` first. If the archive already exists, verify its files and recorded commit below. Skip the snapshot and set `CURRENT_DOCS_VERSION` to the new package name when the new guides are ready. Investigate a partial archive before proceeding.

For a new archive, use lowercase letters, digits and hyphens in the ID, starting with a letter. Avoid `latest`, `versions`, `site`, `assets`, and the first segment of any Latest route under `/docs/`. IDs such as `exact3` and `exact-3` produce the same route prefix and cannot coexist.

Install the pinned dependencies and snapshot once. Use the same change for the archive, the new Latest guides, the package name and the version registry.

```bash
bun install --frozen-lockfile
bun install --frozen-lockfile --cwd docs/site
bun run --cwd docs/site snapshot-version exact3 --from-git --next exact4
```

`--from-git` uses the last commit with the outgoing package name, including `HEAD` if it still matches. If the guides changed before the package name, replace `--from-git` with `--from-ref <commit>` to select the recorded revision. Use `--label "Exact 3"` to supply a display label if needed. `--next` sets `CURRENT_DOCS_VERSION`. The generator checks that value against the root package name even if the old version is archived.

- Verify the full commit in `constants/versions.ts`. Check that the frozen `navigation.ts` includes `/docs/start` and that each source exists inside `docs/versions/<old>/`, including the copies under `@main/`. Check local images and links to repository files at the recorded revision.
- Preserve any archived recipes and prompts. For releases with top-level `docs/*.md`, expect copies of those guides except `diary.md` and `issues.md`. Compare the archive with the outgoing navigation before replacing Latest. Landing pages and hidden fixtures stay out of the archive.

## 3. Update the guides and navigation

- Use **Exact** in general copy, page titles, descriptions, share tags and JSON-LD. Use version numbers where readers need to distinguish releases, including the switcher, archive banner, archive indexes and migration guide.
- Update `constants/navigation.ts`. Group Learn and Reference by topic and refresh `homeCards`, `searchSuggestions` and `headTitles`. Register each section in `SITEMAP_SECTION_TYPES` in `tools/page-lists.ts`. Review `WEB_GUIDE_PAGES` and `prerequisites()` in `tools/postbuild.ts`, then check page types and prerequisites in `sitemap.md`.
- Review each published guide, including any README, for contributor notes, LLPs and internal checklists. Start Markdown with its H1. A leading HTML comment can prevent `tools/postbuild.ts` from inserting `<AgentInstructions>` below the heading.
- Match every `@main/` path to both the push and pull request filters in the docs workflow. Check the docs entry in the repository's `copied/contract.toml` and any units in `loop/tables/units/` that read the changed paths.
- Compare the two versions' navigation with `modules/registry/declarations/*.json` and `cli/tables/operations.toml`. Account for shipped modules, language features, commands, testing and delivery. Check `cli/REFERENCE.md`, `diag/REFERENCE.md` and generated Contract references for retired commands. Fix their sources and regenerate.
- Run the commands in `pages/migrate.md` using separate checkouts of the outgoing release and the incoming version. Verify that the guide says which checkout to use for each command.

## 4. Keep published URLs working

Run `bun run --cwd docs/site gen` against the committed routes in `app.contract`. Fix each missing route in `constants/redirects.ts`. Point a renamed page at its replacement under `/docs/`. Point a removed page at its archived copy if it has no replacement. Include pages split from renamed headings. Every archived path must also have a page or redirect at its unversioned path.

Check for route collisions, invalid redirect sources and targets, and broken links and anchors. Inspect links outside the generated pages separately. Verify that `/docs/<old>` and `/docs/<old>/` both redirect once to `/docs/<old>/start` with status 301. Check that `/docs/<old>.md` and requests for the archive root with `Accept: text/markdown` redirect to `/docs/<old>/start.md`. Check the Markdown redirects for moved pages too.

## 5. Update the version switcher and agent tools

- In `components/version.contract`, change the Latest label, accessible name, menu options and “Switch to Exact 3” banner link. The switcher appears when `archivedVersions` has entries.
- Keep the archived page groups in `tools/gen.ts` aligned with the lookups in `app.contract`. Check the `docsExact2Learn`, `docsExact2Recipes`, `exact2Recipe` and `docsExact2Reference` prefixes and the fallback for other archives. Load a page from each group to catch an empty article.
- Update `ARCHIVED_VERSIONS` in `assets/webmcp.source.js` and check the archive notice returned by `get_page_markdown`. Match the feedback command in `agentInstructions()` in `tools/postbuild.ts` and its check in `tools/markdown-check.ts` to each version. Exact 2 uses `bun exact.mjs feedback` and Exact 3 uses `exact feedback`.
- Check representative queries in `tools/postbuild.ts` for `/.well-known/ard.json` and `/.well-known/ai-catalog.json`. Refresh `INSTRUCTIONS`, example paths and error messages in `worker/mcp.ts`.
- Update [AGENTS.md](AGENTS.md) and the affected tests. Extend `tests/versioning.mjs` and `tests/pages.test.ts` to exercise the new archive as well as the first registered archive. Review `tests/browser.test.mjs` and the last Home page's navigation in `tests/article-layout.mjs`.

## 6. Verify the build and publication workflow

Check that the docs workflow builds `exact-cli` with `--profile host-dev` on a cache miss. Verify that `tools/cli-cache-key.ts` allows fallback for docs-only pull requests and rejects it for compiler changes. Check that the preview publish and cleanup workflows use `CLOUDFLARE_PAGES_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`. Keep deployment credentials out of the build job.

Regenerate, review and stage the routes block in `docs/site/app.contract`. The following checks assume the intended routes are staged or committed. Set `EXACT_BIN` to the absolute path of the new compiler to avoid picking up a stale release or debug binary.

```bash
cargo build --profile host-dev --locked -p exact-cli --bin exact
export EXACT_BIN="$PWD/target/host-dev/exact"
bun run --cwd docs/site gen
git diff --exit-code -- docs/site/app.contract
bun run --cwd docs/site build:pages
bun test --timeout 30000 docs/site/tests/*.test.ts
bun run --cwd docs/site test:browser
git diff --exit-code -- docs/site/app.contract
scripts/gate --base origin/main
```

`build:pages` sets `SITE_PUBLISH=1` and omits the hidden `/dev-components` route. The browser build restores it. If you stop after the Pages build, run `bun run --cwd docs/site gen` before committing. Include the archive, version registry and regenerated routes. Check ownership and source limits in `owners.toml` and `pieces.toml`. Run the [queue preview](../../loop/README.md#queue) with the squash message and confirm all privacy categories were checked.

## 7. Inspect the published files and browser behavior

- Check `dist.pages/_redirects` and `dist.pages/_headers` against the limits in `tools/pages.ts` (2,000 redirect rules and 100 header rules).
- Keep static `render=build` routes free of runtime JavaScript from the framework. Inline `tokens.css` before `assets/site.css` with no blocking stylesheet. Check font preloads, `font-display: optional` and one-year immutable caching for content-hashed fonts.
- Keep `site.js`, `analytics.js` and the hashed WebMCP script deferred. Check the static `mc.registerTool` calls and the prepaint script that passes `window.exact.webmcpReady` to `document.modelContext.waitForToolsUntil`.
- Check canonical URLs, Markdown alternates and JSON-LD for articles, breadcrumbs, the site and the organization. Archived HTML needs `noindex, follow`. Verify the `X-Robots-Tag: noindex` rule for `/docs/<old>/*` and the `version` and `archived: true` fields on archived Markdown.
- In Chrome, test light and dark themes on desktop and at 390 px. Check inline code and tables for horizontal overflow, native selects for redundant roles, the mobile drawer and keyboard search. Switch versions in both directions. Shared paths should stay on the same guide. Missing paths should fall back to the destination's start page. Check the accessible label and archive banner.

## 8. Check production

After the docs workflow's `Publish` step succeeds on `main`, check [the live site](https://exact.expo.dev).

1. Verify the content signals and sitemap URL in `/robots.txt`. Both `/sitemap.xml` and `/sitemap.md` should list only Latest. Follow every link in `/llms.txt`. Its single archive footnote should link to every version's index.
2. Repeat the redirect checks. Confirm that `/docs/<old>/start` and `/docs/<old>/llms.txt` return 200 with `X-Robots-Tag: noindex`. Request both Latest and archived pages with `Accept: text/markdown` and with a client listed in `AI_USER_AGENTS`. Compare each response with its `.md` copy and check that both name the HTML page in their canonical `Link` header.
3. Check both agent catalogs, `/mcp/server-card` and `POST /ask`. On `POST /mcp`, list the tools and call `search_docs`, `get_page_markdown` and `get_site_overview`.
4. Add `!https://exact.expo.dev/docs/<old>/**` to the Algolia Crawler's `pathsToMatch` exclusions for `exact_docs`. Start a fresh crawl. Confirm that keyboard search, `/ask` and `search_docs` return Latest results and no archived hits.
5. Annotate the cutover date in the site's GA4 property. Reset the `exact-docs-watcher` cursor to the cutover on `main` and resume it. Remove any temporary migration branch once production checks pass.
