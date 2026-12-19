//! Regression tests for `CoreEngine::deliver_batch`.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    Acknowledgement, Engine, FailureKind, Metrics, Reply, StyledPlatform, Verdict, Viewport,
};
use exact_scene::Snapshot;

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0, 0);
        for line in text.split('\n') {
            let n = line.chars().count();
            widest = widest.max(n.min(wrap));
            lines += n.max(1).div_ceil(wrap);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * lines as f32,
            size - size / 4.,
        )
    }
}

fn make_engine(plan: &exact_plan::Plan, id: u64) -> CoreEngine {
    CoreEngine::new(
        plan,
        id,
        HostInputs {
            viewport: Viewport {
                width: 960.0,
                height: 720.0,
                font: 15.0,
            },
            platform: Box::new(FixedMeasure),
            column: exact_kernel_style::style::metrics::Column::Web,
        },
    )
    .expect("core engine")
}

fn receipt(rev: &exact_scene::Revision) -> Acknowledgement {
    let h = &rev.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[test]
fn deliver_batch_of_25_replies_is_bit_identical_to_serial_delivery_with_one_projection() {
    let mut src = String::from(
        "type Section = { title: string, count: number }\n\
         type Follow = { note: string }\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "source sec{i}() -> Section:\n  url \"https://api.example/s/{i}\"\n"
        ));
    }
    src.push_str(
        "source afterSec(k: string) -> Follow:\n  url \"https://api.example/after/{k}\"\n\
         component App:\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "  resource r{i} = sec{i}() as shape Section else empty()\n"
        ));
    }
    src.push_str(
        "  resource follow = afterSec(r7.title) when r7.count > 0 as shape Follow else empty()\n\
         \x20 view:\n\
         \x20   column:\n\
         \x20     text follow.note\n",
    );
    for i in 0..25 {
        src.push_str(&format!(
            "      text (failed(r{i}) ? `err:{i}` : `${{r{i}.title}}:${{r{i}.count}}`)\n"
        ));
    }
    let plan = contract::compile(&src).unwrap();

    let reply_for = |i: usize| {
        if i == 11 {
            Reply::Failed {
                kind: FailureKind::Timeout,
                message: "timed-out".into(),
            }
        } else {
            Reply::Response {
                status: 200,
                headers: vec![],
                body: format!(r#"{{"title":"Sec{i}","count":{}}}"#, i + 1).into_bytes(),
            }
        }
    };

    // Serial per-reply delivery + projection.
    let mut serial = make_engine(&plan, 1);
    serial.open("/").unwrap();
    let s_init = serial.take_revision().unwrap().unwrap();
    let mut s_snap = Snapshot::default();
    s_snap.apply(&s_init).unwrap();
    serial.acknowledge(receipt(&s_init));
    let s_work = serial.take_work();
    let mut s_follow = Vec::new();
    let mut s_projections = 0usize;
    for (i, w) in s_work.into_iter().enumerate() {
        assert_eq!(
            serial.deliver(&w.capability, reply_for(i)),
            Verdict::Accepted
        );
        s_follow.extend(serial.take_work());
        if let Some(rev) = serial.take_revision().unwrap() {
            s_projections += 1;
            s_snap.apply(&rev).unwrap();
            serial.acknowledge(receipt(&rev));
        }
    }
    assert_eq!(s_projections, 25);

    // Batched delivery + single projection.
    let mut batched = make_engine(&plan, 1);
    batched.open("/").unwrap();
    let b_init = batched.take_revision().unwrap().unwrap();
    let mut b_snap = Snapshot::default();
    b_snap.apply(&b_init).unwrap();
    batched.acknowledge(receipt(&b_init));
    let b_work = batched.take_work();
    let verdicts = batched.deliver_batch(
        b_work
            .into_iter()
            .enumerate()
            .map(|(i, w)| (w.capability, reply_for(i))),
    );
    assert_eq!(verdicts, vec![Verdict::Accepted; 25]);
    let b_follow = batched.take_work();
    let b_rev = batched.take_revision().unwrap().expect("single projection");
    b_snap.apply(&b_rev).unwrap();
    batched.acknowledge(receipt(&b_rev));
    assert!(batched.take_revision().unwrap().is_none());

    assert_eq!(b_follow.len(), 1);
    assert_eq!(b_follow[0].url, s_follow[0].url);
    assert_eq!(
        b_snap.tables(),
        s_snap.tables(),
        "deliver_batch must yield bit-identical final scene tables"
    );
}
