# Moving from Exact 2

Exact 3 is the default version of [expo/exact](https://github.com/expo/exact). The two versions have separate Git histories. Keep local edits and uncommitted work in your existing checkout.

## Keep an app on Exact 2

Use the [archived Exact 2 guides](https://exact.expo.dev/docs/exact2/start) and [final source release](https://github.com/expo/exact/releases/tag/exact2-final). To make a separate copy of that release, run this from the parent directory.

```sh
git clone --branch exact2-final https://github.com/expo/exact.git exact2
```

Keep the app pointed at its Exact 2 checkout. The development branch for that history is [exact2-release](https://github.com/expo/exact/tree/exact2-release).

## Try Exact 3 alongside it

Choose a new directory for Exact 3. From the same parent directory, run the following commands.

```sh
git clone https://github.com/expo/exact.git exact3
cd exact3
cargo run --locked -p exact-cli --bin exact -- migrate --from-exact2
```

This prints a migration checklist and leaves your app unchanged. [Run Hello](start.md) in the new checkout, then try a small part of your app with a copy of its data. Check the [CLI reference](../../@main/cli/REFERENCE.md#migrate) before moving your build or update process.
