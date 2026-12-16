# Recipe: async work in a Rust data source on the web

`Request::continuation` runs only on native hosts (`exact_runner::HostWork`). Across the Rust Wasm seam (web JS and native `wasmi`, LLP 1029.000 §3), closures cannot cross the ABI or survive replacement, so `Answer::Later(Request::continuation::<Self>(...))` is refused; `wasm_bindgen_futures::spawn_local` is refused because it bypasses grants, `fail fetch`, cancellation, the agent clock, baking and reload.

Chain Exact's portable host requests instead; they work on every host and stay testable with `fail fetch` and `clock settle`.

## Multi-step requests (`answer` → `parse`)

`parse` returns `Result<Answer, DataError>` and can return `Answer::Later(next_request)` to continue:

```rust
impl DataSource for MyApp {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, store: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "sync" => {
                let c = store.get("cursor").unwrap_or_default();
                Ok(Answer::Later(Request::get(&format!("https://api.example.com/items?c={c}"))))
            }
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }

    fn parse(&mut self, store: &mut Store, source: &str, _: &[Value], outcome: Outcome) -> Result<Answer, DataError> {
        match (source, outcome) {
            ("sync", Outcome::Response(res)) if res.status == 200 => {
                let page = decode_page(&res.body)?;
                if let Some(next) = page.next_cursor {
                    store.set("cursor", &next)?;
                    return Ok(Answer::Later(Request::get(&format!("https://api.example.com/items?c={next}"))));
                }
                store.set("rev", &page.revision)?;
                Ok(Answer::Now(page.into_value()))
            }
            _ => Err(DataError::Unavailable("unexpected outcome".into())),
        }
    }
}
```

## Patterns and pitfalls

- **Re-asking dependents:** `store.set` re-asks only resources that read the written secret name (never the writer itself). File and SQLite writes under `exact_data::storage` do not trigger secret invalidation; refresh readers via watched topics (LLP 1030.004 D2), `refresh`, or argument changes. Mutating a Rust field does not notify the session.
- **Parallel items:** declare one resource per item (`Request::get` + decrypt in `parse`); Exact overlaps reads on every host.
- **Sign-in & push:** `Request::auth` for OAuth (`docs/recipes/oauth.md`); `Answer::stream(Request::get("wss://..."))` (or SSE/long-poll) for push.
- **Randomness & time:** Exact links `getrandom` 0.3/0.4 (`exact_data.{random, agent_seed}`, seeded under `--seed`) and `exact_data::time::{monotonic_ms, unix_ms}` (`exact_clock.{now, epoch}`). Drop `wasm_js`/`js`/`wasmbind` and `web-time`; `__wbindgen_*` imports are refused.
- **Native-only continuations:** gate with `#[cfg(not(target_arch = "wasm32"))]`.
