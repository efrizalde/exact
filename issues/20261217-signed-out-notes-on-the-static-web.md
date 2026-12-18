# Signed-out Notes cannot run on the static web

**Status** Open · 2026-12-17

**Systems** Web, Notes

**Related** LLP 1172.026.006, [web publication census](../web/src/census_tests.rs)

Moved from the public web data guide (`web/DATA.md`), which now states the
limitation for readers.

**Blocked on web support for one local collection.** The first milestone is to run [the local Notes fixture](../apps/notes/fixtures/local/app.contract) unchanged while signed out. The storage backend is still open. Account storage, multiple collections and aggregate queries are separate work.

In a clean copy of `apps/notes/fixtures/local`, run both commands with a fresh output path.

```sh
exact check web app.contract --json
exact --static-web build . --out ../site
```

Today both commands report `web.input-invalid` at the `notes` declaration and the build writes no site. Use the following checks to track the port.

- [ ] Both commands succeed. Serve the published site in a fresh browser profile.
- [ ] Add two notes with distinct titles. Verify that the newer note appears first and record both IDs.
- [ ] Edit and save the older note. Verify that it moves to the top by `updatedAt desc`, retains its ID and leaves exactly two notes.
- [ ] Reload on the same origin. Verify both IDs, the edited title and the order.
- [ ] Serve a second publication with a changed plan digest on the same origin. Reopen it in the same profile without clearing storage and verify the same two notes and order.
