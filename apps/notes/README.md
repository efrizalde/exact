<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Notes

Start in [release](release/app.contract) for the signed-in Notes app. A user
can add a note, open a row at `/notes/:id`, edit its title, and save it in
the account's local collection. Signing out closes that partition. Signing in
again reopens it. Each account has its own notes. The app keeps its existing
bundle identifier and callback so an upgrade reaches the same data.

The manifest points at a loopback identity provider. The account tests start
their own provider. The command below runs the release source against it,
edits the same row after an offline restart and checks a second account.

```sh
cargo test -p exact-apple-account-origin --test lifecycle notes_release_edits
```

The iOS account host admits this app. Android and the static web publisher
still lack the collection connection. A cold detail URL can show the list
and ask the user to select the note again. Opening an arbitrary row by key
on launch and syncing edits to a service remain open.

## Test inputs

- [The remote benchmark](app.contract) drives the cross-host routing and
  request tests. Its `data/` replies and `slice.toml` cover Back, retry,
  draft ownership and PATCH. These fixtures stay independent of sign-in.
- [The local fixture](fixtures/local/app.contract) isolates persistence,
  ordering and restart tests on hosts without an account provider.
