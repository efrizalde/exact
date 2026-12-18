# Run your first Exact app

The [Hello example](https://github.com/expo/exact/tree/main/apps/hello) displays a single line of text. Use it to check your setup before starting a new app.

If you already use Exact 2, keep that checkout and [start in a separate directory](migrate.md).

## Get the source

Use Git and [rustup](https://rustup.rs/) to build from source. The checkout pins Rust in [rust-toolchain.toml](https://github.com/expo/exact/blob/main/rust-toolchain.toml). For JavaScript tools, install the version of [Bun](https://bun.com/) in [package.json](https://github.com/expo/exact/blob/main/package.json).

```sh
git clone https://github.com/expo/exact.git
cd exact
```

## Build Hello

From the repository root, run the following command. The first build compiles the CLI and its dependencies.

```sh
cargo run --locked -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/hello
```

Open `target/site/hello/index.html` in a browser. You should see **Hello world**. The output directory must be new each time you build.

## Change the message

Open `apps/hello/app.contract`. The component declares the view that Exact renders.

```contract
component Hello:
  view:
    text "Hello world"
```

Change the quoted text and use the CLI you just built to write a second copy.

```sh
target/debug/exact --static-web build apps/hello --out target/site/hello-edited
```

Open `target/site/hello-edited/index.html` and compare the two pages.

## Where to go next

The other guides use `exact` for the executable. From the checkout you can substitute `target/debug/exact`, or add its directory to your shell path. A desktop or mobile build may also require platform tools and a matching release pack.

- [Learn Contract: a guide for humans](contract.md)
- [Build a website with multiple pages](../../@main/web/AUTHORING.md)
- [Browse the command reference](../../@main/cli/REFERENCE.md)
- [Explore the Notes app](../../@main/apps/notes/README.md)
