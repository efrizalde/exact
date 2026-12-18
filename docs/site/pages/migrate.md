# Moving from Exact 2

Exact 3 is the default version of [expo/exact](https://github.com/expo/exact). The two versions have separate Git histories. Keep local edits and uncommitted work in your existing checkout.

## Keep an app on Exact 2

Use the [archived Exact 2 guides](https://exact.expo.dev/docs/exact2/start) and [final source release](https://github.com/expo/exact/releases/tag/exact2-final). To make a separate copy of that release, run this from the parent directory.

```sh
git clone --branch exact2-final https://github.com/expo/exact.git exact2
```

Keep the app pointed at its Exact 2 checkout. The development branch for that history is [exact2-release](https://github.com/expo/exact/tree/exact2-release).

## Try Exact 3 alongside it

Choose a new directory for Exact 3. From the same parent directory, run the following commands. Replace `../my-app` with the path from `exact3` to your Exact 2 app.

```sh
git clone https://github.com/expo/exact.git exact3
cd exact3
cargo run --locked -p exact-cli --bin exact -- migrate ../my-app --from-exact2
```

This prints a migration checklist and leaves your app unchanged. Without a path, the command checks the current directory, which is the `exact3` checkout. [Run Hello](start.md) in the new checkout, then try a small part of your app with a copy of its data. Check the [CLI reference](../../@main/cli/REFERENCE.md#migrate) before moving your build or update process.

## Read the checklist

The first lines apply to every app. The lines after them name files in your app, as in this output for an Exact 2 app.

```text
app.json#/rust: Use a value allowed by the manifest schema.
app.contract: ready for `contract migrate`.
```

- **`app.json`.** Each line names a field by its JSON pointer and says what Exact 3 expects there.
- **Contract files.** A file marked `ready for contract migrate` uses spellings that Exact 3 retired. A line that gives a line and column needs a manual edit.

## Check Siri and Shortcuts metadata on iOS

Exact 3 has no manifest equivalent for a custom Siri question when a value is missing or an offer to open the app on failure. For a tool named `addItem`, the migration checklist identifies both fields.

```text
app.json#/intents/tools/addItem/apple/openOnFailure: Remove unknown key `openOnFailure`.
app.json#/intents/tools/addItem/parameters/name/prompt: Remove unknown key `prompt`.
```

Remove the parameter's `prompt` and the tool's `apple.openOnFailure`, along with `apple.systemImage` and `apple.tool` if present. For these keys, `exact check` reports `[app-manifest]` and `exact build ios --plan` stops with `build.stamp-refused`.

If you keep a [tool descriptor](../../@main/contract/reference/APP-JSON.md#system-integration), each entry in `intents.tools` needs a `title`. Explain inputs with parameter `title` and `description`. String parameters can name an `entity` and numbers can specify `"type": "integer"`. The only Apple settings are `apple.phrases` (each phrase includes `${applicationName}`) and `apple.authentication` (`required`, `local` or `always`).

The prebuilt iOS host cannot run these tools through Siri or Shortcuts. Run `exact build ios --plan --json` in the app directory. Even with a valid descriptor, the plan reports `stampable: false` with `/intents` and `table.tools` in `native_reasons`. Removing `intents` alone leaves `table.tools`.

To use that host, remove both `intents` and the Contract `tool` declarations. Keep the actions and call them from the app's controls. Ask for missing values and let the user correct an error and retry in the app.

## Update Contract files

`contract migrate` rewrites one file in place, so run it on a copy or a committed file for each `.contract` file the checklist marks ready. From `exact3`, run the following command.

```sh
cargo run --locked -p contract -- migrate ../my-app/app.contract
```

For an Exact 2 file, it updates retired syntax, such as ending each block's first line with a colon and turning a `shape` into a `type`. This Exact 2 declaration:

```contract
shape Note
  id: string
  title: string
```

becomes:

```contract
type Note = {
  id: string,
  title: string,
}
```

Then check the file. It reports what the migration left, such as an import from a package that Exact 3 does not have. Pass a host (such as `check web` or `check ios`) to also check target support.

```sh
cargo run --locked -p exact-cli --bin exact -- check ../my-app/app.contract
```

Exact 3 has 13 `@exact/*` packages: `auth-session`, `background`, `clipboard`, `device`, `keyboard`, `local-auth`, `local-server`, `media`, `notifications`, `oauth`, `photos`, `sign-in` and `webview`.

## Migrate an SVG chart to iOS

UIKit can update a path's `d` value, but the build fixes the number of shapes in each `svg`. If `exact check ios` reports `host.ios.vector` for a loop of independent paths, move the loop outside the `svg`. Give each series a stable ID so it keeps its identity when paths change or coincide.

```contract
type Series = { id: string, d: string }
component App:
  state series = [Series(id="sales", d="M0 0L10 10"), Series(id="costs", d="M0 10L10 0")]
  view:
    column width=20 height=20 position="relative":
      for s in series key=s.id:
        svg position="absolute" inset=0 width=20 height=20 viewBox="0 0 20 20":
          path d=s.d stroke="#127654" fill="none"
```

The column keeps the chart's size even when the list is empty. Give every SVG the original dimensions, `viewBox` and `preserveAspectRatio` so the paths line up in list order. Keep paths that share a clip, blending or group opacity in one drawing. Splitting them can change how overlaps look.

## Move app logic and data

Exact 3 gives each Contract source its own named export in `app.ts`, in place of the single `answer` dispatcher. Declare HTTP reads and writes as Contract `source` blocks, declare persisted settings explicitly with `state ... persist`, and keep durable local rows in a Contract `collection`. On mobile, `app.ts` compiles to `.ibc` for ibex3, not Hermes bytecode. See [Data on the web](../../@main/web/DATA.md) for the TypeScript exports, which hosts admit collections and the web storage alternatives. Before moving over-the-air updates, follow [Build an app and check a mobile update](../../@main/toolchain/guides/app.md) and ship a store binary built with Exact 3's update trust root.

## Read the host kind in TypeScript

Exact 3 has no `exactHost()` global in `app.ts`. In `app.contract`, declare `type Page = { platform: string }` above your component. Inside it, use `exactPage()` to pass the platform to a [TypeScript source](typescript.md#export-a-function).

```contract
  resource page = exactPage() as shape Page
  resource host = readHost(page.platform) as shape string
```

`page.platform` is `"web"` in a browser. Native hosts report names such as `"ios"`, `"android"` and `"macos"`. To keep the two values that `exactHost()` returned, add this function to `app.ts`.

```ts
export function readHost(platform: string): string {
  return platform === "web" ? "web" : "native";
}
```

The host kind alone cannot tell you whether on-device speech recognition is available. Check that separately with your speech recognizer.
