# diag/: the diagnostic record

Budget: 400 tokens. Governs: LLP 1172.025 A5, P13, P15, P17, P19.

- One record type, `Diagnostic`, for every layer. Its JSON form is `tables/record.schema.json`; change both together (the CLI's tests check every record against it).
- `tables/diagnostics.toml` is the one list of ids. `build.rs` generates `exact_diag::ids` from it, so a producer cannot name an id the table lacks, and refuses a row without a fixture.
- **Add an id:** a row (id `<layer>.<name>`, layer, class, severity, title, rule) and `fixtures/<id>/`: `input/` (the failing input), `record.json` (what it produces) and, when a fix is machine-applicable, `repaired/` (the input after it). Raise `budget.ids` with the reason. An id with a new prefix needs that prefix in a `[[section]]`, its group on the reference page. The producing layer's tests check `record.json` against what it emits; `tests/fixtures.rs` applies every fix.
- Every record carries at least one fix. An edit names the revision (`sha256:`) of the file it applies to; `plan_edits` checks every edit before anything is written.
- Regenerate `REFERENCE.md` with `EXACT_BLESS=1 cargo test -p exact-diag --test reference`.
- This crate depends on no layer above it, and is a developer tool's: nothing links into an app.
