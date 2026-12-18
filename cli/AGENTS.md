# cli/: `exact`, the one command

Budget: 500 tokens. Governs: LLP 1172.025 A4, LLP 1172.010 E6 and E17, P13, P15, P17.

- `tables/operations.toml` is the operation table: one row per verb. `build.rs` generates the rows the parser reads and each row's dispatch; help, schemas and `REFERENCE.md` are rendered from them. No verb is written by hand.
- **Add a verb:** add a row (its `handler`, `hosts`, `target`, `flags`, `side_effects`, `progress`, `cancellation`, `refusals`, `output` schema) and the handler, a `fn(&exact_op::Request) -> exact_op::Outcome`. A handler in another crate is named by its path (`exact_gate::cli::run`); that crate depends on `exact-op` and `exact-diag`, and this crate adds a dependency on it. List the verb in one `[[section]]`, its group on the reference page. Add the ids its handler refuses with to `diag/tables/diagnostics.toml`, each with a fixture; `cli/tests/fixtures.rs` runs the CLI's.
- A row lists only operations whose handler exists. A verb with `hosts` needs one, unless it sets `engine = true` to use the session’s engine or `without_host` to describe what it does when the host is omitted. Any unlisted host is refused by name.
- `governs/` (`exact-governs`) is `exact governs`: it reads the LLP headers (their form is in `llp/AGENTS.md`), the citations under a path, `copied/*.toml` and `owners.toml`. Its `tests/record.rs` holds the repository's record to that form.
- `op/` (`exact-op`) is what handlers see: the request, the outcome, the envelope and its verdict. The verdict and exit code follow from the findings; a handler never sets them.
- Regenerate `REFERENCE.md` with `EXACT_BLESS=1 cargo test -p exact-cli --test table`; the CLI's fixture records with `--test fixtures`. Never edit them by hand.
- The verb count and help bytes have a budget in the table's header, counted by `tests/table.rs`. Raise it only with the reason.
- This binary is a developer tool: nothing here links into an app.
