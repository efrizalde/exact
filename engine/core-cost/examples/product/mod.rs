//! Each example uses its own links so the linker sees only its selected product.
use super::LINKS;
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{Engine, Metrics, StyledPlatform, Viewport};
use exact_plan::Plan;

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs[0].style.font_size;
        Metrics::new(size * r.runs[0].text.len() as f32 / 2., size, size * 0.75)
    }
}

pub(super) type Core = CoreEngine<
    { LINKS.data.is_some() },
    { exact_core_engine::edits(&LINKS) },
    { exact_core_engine::routes(&LINKS) },
    { LINKS.selection() },
>;

pub(super) fn open(plan: Plan) -> Core {
    let host = HostInputs {
        viewport: Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        },
        platform: Box::new(Fixed),
        column: exact_kernel_style::style::metrics::Column::Web,
    };
    let mut engine = Core::product(plan, 1, host, LINKS).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    engine
}
