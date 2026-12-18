//! The Caltrain app as a host sees it: compile, bake, boot.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Calls, Engine, StyledPlatform, Verdict, Viewport};
use exact_engine_carrier::Adapter;
use exact_plan::Plan;
use exact_scene::{Acknowledgement, Metrics};

#[path = "../projector/src/stack.rs"]
pub mod stack;

/// The app's Contract source.
pub const SOURCE: &str = include_str!("../app.contract");

/// Deterministic monospace text measurer for headless tests and hosts.
pub struct MonospacePlatform;

impl StyledPlatform for MonospacePlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.0,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let advance = size * 0.5;
        let per_line = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0usize, 0usize);
        for line in text.split('\n') {
            let chars = line.chars().count();
            widest = widest.max(chars.min(per_line));
            lines += chars.max(1).div_ceil(per_line);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * 1.25 * lines as f32,
            size * 0.75,
        )
    }
}

/// Compile the app.
pub fn compile() -> Result<Plan, contract::CompileError> {
    // By path, so a `use … from "./other.contract"` resolves (LLP 1017 P8).
    contract::compile_path(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/app.contract"
    )))
}

/// Compile and bake: every resource's boot value becomes compiled data.
pub fn build() -> Result<Plan, Box<dyn std::error::Error>> {
    let plan = compile()?;
    let entries = contract::snapshot::entries(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))?;
    contract::snapshot::bake_app(
        &entries,
        plan,
        caltrain_data::Caltrain,
        caltrain_data::Caltrain,
    )
    .map_err(|e| format!("{e:?}").into())
}

/// Default headless host inputs for Caltrain (`390×844` mobile viewport).
pub fn host_inputs() -> HostInputs {
    HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(MonospacePlatform),
        column: StyleColumn::Web,
    }
}

/// Answer all outstanding app calls using `data` until the engine asks for nothing more.
pub fn drain_calls<D: exact_data_seam::DataSource>(engine: &mut CoreEngine, data: &mut D) -> usize {
    struct RefSource<'a, D>(&'a mut D);
    impl<D: exact_data_seam::DataSource> exact_data_seam::DataSource for RefSource<'_, D> {
        fn query(
            &mut self,
            source: &str,
            args: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_data_seam::DataError> {
            self.0.query(source, args)
        }
    }
    let mut adapter = Adapter(RefSource(data));
    let mut asked = 0;
    loop {
        let calls = engine.take_calls();
        if calls.is_empty() {
            return asked;
        }
        asked += calls.len();
        for call in calls {
            let reply = adapter.answer(&call.source, &call.args);
            let verdict = engine.deliver(&call.capability, reply);
            debug_assert!(
                matches!(verdict, Verdict::Accepted | Verdict::Cancelled),
                "unexpected deliver verdict: {verdict:?}"
            );
        }
        let _ = engine.run();
    }
}

/// Acknowledge the next pending scene revision, if any.
pub fn present(engine: &mut CoreEngine) -> Option<exact_scene::Revision> {
    let rev = engine.take_revision().ok()??;
    let verdict = engine.acknowledge(Acknowledgement {
        session: rev.header.session,
        generation: rev.header.generation,
        revision: rev.header.revision,
    });
    debug_assert_eq!(verdict, Verdict::Accepted);
    Some(rev)
}

/// Boot a [`CoreEngine`] for `plan` at `url` and answer any boot calls against Caltrain's data source.
pub fn boot_at(plan: Plan, url: &str) -> Result<CoreEngine, String> {
    let mut engine = CoreEngine::new(plan, 1, host_inputs())?;
    engine.open(url).map_err(|e| format!("{e:?}"))?;
    let mut data = caltrain_data::Caltrain;
    drain_calls(&mut engine, &mut data);
    present(&mut engine);
    Ok(engine)
}

/// Boot a [`CoreEngine`] for `plan` at `"/"` against Caltrain's data source.
pub fn boot(plan: Plan) -> Result<CoreEngine, String> {
    boot_at(plan, "/")
}
