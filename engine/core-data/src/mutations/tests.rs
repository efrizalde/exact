use super::*;
use exact_plan::builder::PlanBuilder;

/// Checking one declared refresh reads one count, independent of the number
/// of retained writers. The seed searches all counts before the same check.
#[test]
fn failed_reply_reads_only_its_refresh_targets() {
    for n in [8, 64] {
        let mut builder = PlanBuilder::default();
        let ids: Vec<_> = (0..n)
            .map(|i| builder.resource(&format!("r{i}"), "read", &[], TypesId(0), None))
            .collect();
        let mutation = builder.mutation("save", SlotsId(0), TypesId(0));
        builder.mutation_refreshes(mutation, &ids[..1]);
        let data: Data = Data {
            refresh_writers: vec![1; n],
            ..Data::default()
        };
        for seed in [false, true] {
            data.refresh_reads.set(0);
            let mut changes = MutationChanges::default();
            let start = std::time::Instant::now();
            if seed {
                for id in &ids[1..] {
                    assert_eq!(data.refresh_count(id.0 as usize), 1);
                }
            }
            changes
                .adjust_refreshes(&data, builder.plan(), 0, -1, Some(false))
                .unwrap();
            let elapsed = start.elapsed();
            let reads = data.refresh_reads.get();
            let bound = |reads| (reads == 1).then_some(()).ok_or(reads);
            assert_eq!(changes.refresh, [0]);
            assert_eq!(bound(reads), if seed { Err(n) } else { Ok(()) });
            println!("{n} retained writers, seed={seed}: {reads} refresh reads in {elapsed:?}");
        }
    }
}

/// Five repeated refreshes and five sends all install into the same two outboxes.
#[test]
fn prepare_reserves_the_entire_release_and_cancellation_batch() {
    let mut builder = PlanBuilder::default();
    let feed = builder.resource("feed", "read", &[], TypesId(0), None);
    let m = builder.mutation("save", SlotsId(0), TypesId(0));
    builder.mutation_refreshes(m, &[feed]);
    let plan = builder.plan();
    let call = || {
        Work::Call(Call {
            forced: false,
            target: "save".into(),
            source: "read".into(),
            args: vec![],
        })
    };
    let mut data: Data = Data {
        resources: vec![Resource {
            name: "feed".into(),
            source: "read".into(),
            ty: TypesId(0),
            context: 0,
            placeholder: Value::NONE,
            baked: None,
            args: vec![],
            gate: None,
            mount: None,
            held: Default::default(),
            family: None,
            binding: 0,
            sample: SampleKind::None,
            fetch: None,
        }],
        mutations: vec![Mutation::default()],
        next: 1,
        ..Data::default()
    };
    let mut changes = MutationChanges {
        refresh: vec![0; 5],
        ..MutationChanges::default()
    };
    changes.rows.insert(0, Mutation::default());
    for seq in 1..=5 {
        changes.opens.push((
            0,
            Pending {
                source: exact_plan::StrId(0),
                fetch: None,
                work: Ok(call()),
                seq,
            },
        ));
    }
    let mut core = exact_core::CoreSession::new(7);
    let questions = [(
        0,
        Question::Ask {
            args: Items::default(),
            work: call(),
        },
    )]
    .into();
    let prepared = core
        .turn(|t| data.prepare(plan, t, questions, changes, &|_| unreachable!()))
        .unwrap();
    assert!(
        data.issued.capacity() >= 10,
        "only {} of ten releases reserved",
        data.issued.capacity()
    );
    assert!(data.events.released.capacity() >= 10);
    assert!(data.cancelled.capacity() >= prepared.cancelled.len());
    assert!(data.events.cancelled.capacity() >= prepared.cancelled.len());
    data.install(prepared, 0.);
    assert_eq!(data.issued.len(), 10);
}
