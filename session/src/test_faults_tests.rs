use super::*;
use exact_engine_api::FailureKind;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Counts {
    armed: usize,
    lookups: usize,
    pub seed: bool,
}

impl Counts {
    pub fn arm(&mut self) {
        self.armed += 1;
    }

    pub fn lookup(&mut self) {
        self.lookups += 1;
    }
}

fn work(name: &str) -> Work<CapabilityInfo> {
    Work {
        capability: CapabilityInfo {
            session: 1,
            ticket: 1,
            generation: 1,
            owner: 0,
            kind: serde_json::from_str(r#""OneShot""#).unwrap(),
        },
        target: "item".into(),
        method: "GET".into(),
        url: name.into(),
        headers: vec![],
        body: vec![],
        forced: false,
        cacheable: false,
    }
}

fn check_law(lines: usize, calls: bool, seed: bool) -> Result<(), String> {
    let started = Instant::now();
    let mut table = Table::default();
    table.counts.seed = seed;
    for i in 0..lines {
        let kind = if calls {
            Failure::Call(CallFailureKind::Unavailable)
        } else {
            Failure::Fetch(FailureKind::Timeout)
        };
        assert!(table.arm(&kind.step(format!("source/{i}/"))));
    }
    let name = if calls { "source/0/" } else { "source/0/item" };
    let request = work(name);
    let release = if calls {
        Release::Call(name)
    } else {
        Release::Fetch(&request)
    };
    assert!(table.deliver(release, |_| Ok(Some(work(name)))));
    assert!(!table.deliver(release, |_| panic!("the counted failure ran out")));
    let Counts { armed, lookups, .. } = table.counts;
    let reading = format!(
        "calls={calls}, lines={lines}, armed={armed}, lookups={lookups}, releases=2, elapsed={:?}",
        started.elapsed()
    );
    println!("{reading}");
    if (armed, lookups) != (lines, 2) {
        return Err(reading);
    }
    Ok(())
}

#[test]
fn the_fault_table_writes_one_entry_per_line_and_looks_up_each_release_once() {
    for lines in [1, 64] {
        for calls in [false, true] {
            check_law(lines, calls, false).unwrap();
        }
    }
}

#[test]
fn seeded_an_extra_lookup_breaks_the_fault_table_law() {
    for lines in [1, 64] {
        for calls in [false, true] {
            assert!(check_law(lines, calls, true)
                .unwrap_err()
                .contains("lookups=4"));
        }
    }
}

#[test]
fn a_refused_delivery_leaves_the_count_and_the_longest_live_prefix_wins() {
    let mut table = Table::default();
    let short = Failure::Fetch(FailureKind::Status);
    let long = Failure::Fetch(FailureKind::Decode);
    let name = "https://fixture.example/a";
    assert!(table.arm(&short.step("https://fixture.example/".into())));
    assert!(table.arm(&long.step(name.into())));
    assert!(table.deliver(Release::Fetch(&work(name)), |reply| {
        assert_eq!(reply, long.reply(name));
        Err("stale generation".into())
    }));
    assert_eq!(table.unmet().len(), 2);
    assert!(table.hits.is_empty());
    for kind in [long, short] {
        assert!(table.deliver(Release::Fetch(&work(name)), |reply| {
            assert_eq!(reply, kind.reply(name));
            Ok(Some(work(name)))
        }));
    }
    assert!(table.unmet().is_empty());
    assert_eq!(table.hits.len(), 2);
}

#[test]
fn passing_a_fetch_clears_each_method_at_that_prefix() {
    let mut table = Table::default();
    let url = "/meals/1";
    for (prefix, method, status) in [
        ("/", None, 500),
        ("/meals", None, 201),
        ("/meals", Some("POST"), 422),
    ] {
        table.arm(&Step::AnswerFetch {
            prefix: prefix.into(),
            method: method.map(String::from),
            status,
            headers: vec![],
            body: String::new(),
            span: Default::default(),
        });
    }
    let served = |table: &mut Table, method: &str, expected| {
        let mut request = work(url);
        request.method = method.into();
        assert!(table.deliver(Release::Fetch(&request), |reply| {
            assert!(matches!(reply, Reply::Response {status, ..} if status == expected));
            Ok(Some(request.clone()))
        }));
    };
    served(&mut table, "POST", 422);
    served(&mut table, "GET", 201);
    table.arm(&Step::PassFetch {
        prefix: "/meals".into(),
        span: Default::default(),
    });
    served(&mut table, "POST", 500);
    served(&mut table, "GET", 500);
}
