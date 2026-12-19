//! The slice runner's verdict on one step, against what the slice records for it.
use exact_engine_slice::Outcome;

fn outcome(holds: bool, fails: &str, failed: &[&str]) -> Outcome {
    Outcome {
        name: "step".into(),
        awaits: "a.rs:1".into(),
        holds,
        fails: fails.into(),
        failed: failed
            .iter()
            .map(|o| (o.to_string(), "seen".into()))
            .collect(),
    }
}

#[test]
fn a_holding_step_that_holds_is_right() {
    assert_eq!(outcome(true, "", &[]).wrong(), None);
}

#[test]
fn a_holding_step_that_fails_is_wrong() {
    assert!(outcome(true, "", &["url"]).wrong().is_some());
}

#[test]
fn an_awaiting_step_that_fails_where_recorded_is_right() {
    assert_eq!(outcome(false, "writes", &["writes"]).wrong(), None);
}

#[test]
fn an_awaiting_step_that_passes_says_to_flip_it() {
    let wrong = outcome(false, "writes", &[]).wrong().unwrap();
    assert!(
        wrong.contains("flip it to holds = true") && wrong.contains("a.rs:1"),
        "{wrong}"
    );
}

#[test]
fn an_awaiting_step_that_fails_elsewhere_is_wrong() {
    assert!(outcome(false, "writes", &["url"]).wrong().is_some());
    assert!(outcome(false, "writes", &["writes", "url"])
        .wrong()
        .is_some());
}

#[test]
fn source_cache_reuses_sources_and_invalidates_after_set_token() {
    use exact_engine_api::*;
    use exact_scene::Revision;
    use std::path::PathBuf;

    struct SourceEngine {
        dir: PathBuf,
        sources_queries: usize,
    }
    impl Engine for SourceEngine {
        type Capability = u64;
        fn open(&mut self, url: &str) -> Result<String, Refusal> {
            Ok(url.into())
        }
        fn post(&mut self, _: Event) -> Verdict {
            Verdict::Queued
        }
        fn run(&mut self) -> Verdict {
            Verdict::Idle
        }
        fn deliver(&mut self, _: &u64, _: Reply) -> Verdict {
            Verdict::Accepted
        }
        fn resize(&mut self, _: Viewport) -> Verdict {
            Verdict::Accepted
        }
        fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
            Verdict::Accepted
        }
        fn refuse(&mut self, _: Acknowledgement) -> Verdict {
            Verdict::Accepted
        }
        fn take_revision(&mut self) -> Result<Option<Revision>, String> {
            Ok(None)
        }
        fn take_work(&mut self) -> Vec<Work<u64>> {
            Vec::new()
        }
        fn take_cancelled(&mut self) -> Vec<u64> {
            Vec::new()
        }
        fn info(c: &u64) -> CapabilityInfo {
            CapabilityInfo {
                session: 1,
                generation: 1,
                ticket: *c,
                kind: Kind::OneShot,
                owner: 0,
            }
        }
        fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
            match q {
                Question::Find { .. } => Ok(Answered::Node(Some(1))),
                Question::Sources => {
                    self.sources_queries += 1;
                    Ok(Answered::Texts(vec!["app.contract".into()]))
                }
                Question::Site { .. } => Ok(Answered::Site(Site {
                    declaration: None,
                    source: Source {
                        file: 0,
                        start: 0,
                        end: 7,
                    },
                    tokens: vec![],
                    contract_revision: None,
                    instance: None,
                })),
                Question::SetToken { value, .. } => {
                    std::fs::write(self.dir.join("app.contract"), value).unwrap();
                    Ok(Answered::Texts(vec!["ok".into()]))
                }
                _ => Ok(Answered::Texts(vec![])),
            }
        }
        fn url(&self) -> String {
            "/".into()
        }
        fn next_turn_index(&self) -> u64 {
            0
        }
        fn turns(&self, _: u64) -> Vec<Turn> {
            Vec::new()
        }
    }

    let dir = std::env::temp_dir().join(format!("exact-slice-cache-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.contract"), "#112233").unwrap();
    std::fs::write(
        dir.join("slice.toml"),
        r##"
[[step]]
name = "first inspect"
holds = true
inspect = "t"
site = ["app.contract", "#112233", []]

[[step]]
name = "second inspect hits cache"
holds = true
inspect = "t"
site = ["app.contract", "#112233", []]

[[step]]
name = "set token rewrites file"
holds = true
set_token = ["ink", "#445566"]
diff = ["ok"]

[[step]]
name = "third inspect reads fresh file"
holds = true
inspect = "t"
site = ["app.contract", "#445566", []]
"##,
    )
    .unwrap();

    let mut eng = SourceEngine {
        dir: dir.clone(),
        sources_queries: 0,
    };
    let report = exact_engine_slice::run(&mut eng, &dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    assert_eq!(
        eng.sources_queries, 2,
        "expected one cached lookup before set_token and one refresh after"
    );
}
