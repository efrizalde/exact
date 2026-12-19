//! Engine selected by a product whose plan the incremental core admits whole (LLP 1190
//! C8): the core, with the links the tool generated for that plan, in place of the current
//! engine. The tool states the choice when it builds the product's archive.
#[cfg(exact_core_no_std)]
use alloc::{
    boxed::Box,
    string::{String, ToString},
};
use exact_core_engine::HostInputs;
use exact_core_plan::StyleColumn as Column;
use exact_engine_api::{Metrics, Platform, Viewport};
use exact_scene::text::{AxisOffer, Measurement, StyledPlatform};

#[cfg(all(not(exact_core_no_std), any(exact_host_appkit, test)))]
#[path = "mac_text.rs"]
mod mac_text;

/// The catalogue shares this record across literal plans. The text stays in the plan.
#[cfg(exact_text_root)]
const LINKS: exact_core_plan::Links = {
    use exact_core_plan::{Bodies, Decoder, Links, Product, TEXT_ROOT};
    // A literal is read directly from the plan. No evaluator body is admissible.
    Links {
        product: Some(&Product {
            flex: false,
            grid: false,
            buttons: false,
            bound_edges: &[],
        }),
        property_mask: TEXT_ROOT,
        decoder: Decoder::new(TEXT_ROOT, false),
        body: Bodies {
            admits: Some(|_| false),
            lower: |_| Err("a literal text root cannot run a body".into()),
        },
        opcodes: |_| true,
        layout: Some(exact_core_layout::driver_text_root),
        clipboard: None,
        style_column: None,
        run: None,
        styles: None,
        routes: None,
        regions: None,
        clips: None,
        data: None,
        fetches: None,
        theme: None,
        columns: None,
        native: None,
    }
};
#[cfg(all(
    exact_core_product,
    not(any(exact_apple_world, exact_core_dynamic, exact_text_root))
))]
const LINKS: exact_core_plan::Links = include!(env!("EXACT_CORE_LINKS"));
#[cfg(all(
    exact_core_product,
    not(exact_apple_world),
    exact_core_dynamic,
    not(exact_canvas_images)
))]
const LINKS: exact_core_plan::Links =
    exact_core_link::dynamic(COLUMN).with_clipboard_writer(cfg!(feature = "clipboard-writer"));
#[cfg(all(
    exact_core_product,
    not(exact_apple_world),
    exact_core_dynamic,
    exact_canvas_images
))]
const LINKS: exact_core_plan::Links = exact_core_link::dynamic_images(COLUMN);
#[cfg(any(not(exact_core_product), exact_apple_world))]
pub(super) const LINKS: exact_core_plan::Links = exact_core_link::dynamic_images(COLUMN)
    .with_wakelock(cfg!(any(exact_wakelock, test)))
    .with_orientationlock(cfg!(test));

/// The session's engine: the core, with what this plan's links select and nothing else.
#[cfg(all(exact_core_product, not(exact_apple_world)))]
pub(super) type Interim = exact_core_engine::CoreEngine<
    { LINKS.data.is_some() },
    { exact_core_engine::edits(&LINKS) },
    { exact_core_engine::routes(&LINKS) },
    { LINKS.selection() },
>;
#[cfg(any(not(exact_core_product), exact_apple_world))]
pub(super) type Interim = exact_core_engine::CoreEngine;

/// Keep per-app and stamped products on the same style metrics.
pub(super) const COLUMN: Column = if cfg!(all(
    not(exact_core_product),
    any(
        exact_button_metrics,
        all(exact_key_routes, not(target_os = "ios"))
    )
)) {
    // The portable worker harness requests the same UIKit admission as a device.
    Column::Ios
} else {
    Column::Web
};

fn product(
    plan: impl exact_core_plan::IntoPlan,
    id: u64,
    mut host: HostInputs,
) -> Result<Interim, String> {
    let links = LINKS.in_column(host.column);
    if cfg!(target_os = "ios") {
        host.column = Column::Ios;
    }
    let plan = plan.into_input();
    #[cfg(exact_switch_control)]
    let switches = cfg!(all(exact_core_product, not(exact_core_dynamic)))
        || exact_core_plan::needs_switch(plan.plan());
    #[cfg(all(target_vendor = "apple", any(exact_root_settings, exact_core_dynamic)))]
    let settings = !cfg!(exact_core_dynamic) || plan.plan().root_settings_required();
    #[cfg(any(
        all(exact_core_product, not(exact_apple_world)),
        all(feature = "tier2-text", exact_tier2_text)
    ))]
    let shared = plan.plan().clone();
    let mut engine = Interim::product(plan, id, host, links)?;
    prepare_apple(&mut engine);
    #[cfg(exact_switch_control)]
    if switches {
        unsafe extern "C" {
            fn exact_uikit_switch_metrics(out: &mut Metrics);
        }
        let mut frame = Metrics::default();
        // Switch products construct sessions on the main actor. Only the size enters layout.
        unsafe { exact_uikit_switch_metrics(&mut frame) };
        engine.set_switch_size(frame.width, frame.height)?;
    }
    #[cfg(all(target_vendor = "apple", any(exact_root_settings, exact_core_dynamic)))]
    if settings {
        crate::settings::install(&mut engine);
    }
    #[cfg(all(exact_core_product, not(exact_apple_world)))]
    maybe_enable_row_pairs(&mut engine, &shared);
    #[cfg(all(feature = "tier2-text", exact_tier2_text))]
    crate::tier2_text::install(&mut engine, &shared);
    Ok(engine)
}

/// The platform's plain measurer answering the core's styled request as the current
/// engine's plain constructors have it answered: the runs' text at the first run's size.
struct Plain(Box<dyn Platform>);
impl StyledPlatform for Plain {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let text: String = request
            .runs
            .iter()
            .map(|run| AsRef::<str>::as_ref(&run.text))
            .collect();
        let width = match request.width {
            AxisOffer::Definite(width) => width,
            AxisOffer::MinContent => 0.,
            AxisOffer::MaxContent => f32::INFINITY,
        };
        self.0
            .measure(&text, request.runs[0].style.font_size, width)
    }
}

#[cfg(all(exact_core_product, not(exact_apple_world)))]
fn maybe_enable_row_pairs(engine: &mut Interim, plan: &exact_plan::Plan) {
    #[cfg(not(exact_core_dynamic))]
    {
        let _ = plan;
        if const { LINKS.selection() & exact_core_plan::WINDOWS != 0 } {
            engine.set_row_pairs(Some(crate::default_row_pairs()));
        }
    }
    #[cfg(exact_core_dynamic)]
    {
        if crate::plan_has_list(plan) {
            engine.set_row_pairs(Some(crate::default_row_pairs()));
        }
    }
}

pub(super) fn decode<const TABLES: u128>(
    bytes: &[u8],
) -> Result<exact_core_plan::PlanInput, String> {
    use exact_core_plan::PlanInput;
    match crate::bundled_plan(bytes) {
        Some(bundle) => PlanInput::decode_mapped::<TABLES>(bundle),
        None => PlanInput::decode_product::<TABLES, { LINKS.paged_code() }>(bytes),
    }
    .map_err(|e| e.to_string())
}

pub(super) fn engine(
    bytes: &[u8],
    id: u64,
    measure: Box<dyn Platform>,
    viewport: Viewport,
    column: Column,
) -> Result<Interim, String> {
    #[cfg(not(exact_core_dynamic))]
    const TABLES: u128 = LINKS.admitted_tables_mask();
    #[cfg(exact_core_dynamic)]
    const TABLES: u128 = LINKS.inspection_tables::<{ LINKS.selection() }>();
    let input = decode::<TABLES>(bytes)?;
    let host = HostInputs {
        viewport,
        platform: Box::new(Plain(measure)),
        column,
    };
    product(input, id, host)
}

/// Share `app.plan()` across multiple windows in one process (`LLP 1212.000` D1).
#[cfg(all(exact_core_product, not(exact_core_no_std)))]
pub(super) fn engine_in_app(
    app: alloc::sync::Arc<exact_core_engine::ExactApp>,
    id: u64,
    measure: Box<dyn Platform>,
    viewport: Viewport,
    column: Column,
) -> Result<Interim, String> {
    let host = HostInputs {
        viewport,
        platform: Box::new(Plain(measure)),
        column,
    };
    product(app.plan(), id, host)
}

/// Share `app.plan()` across styled multi-window sessions (`LLP 1212.000` D1).
#[cfg(all(exact_core_product, not(exact_core_no_std)))]
pub(super) fn engine_styled_in_app(
    app: alloc::sync::Arc<exact_core_engine::ExactApp>,
    id: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    column: Column,
) -> Result<Interim, String> {
    let host = HostInputs {
        viewport,
        #[cfg(exact_host_appkit)]
        platform: mac_text::for_plan(platform, app.plan()),
        #[cfg(not(exact_host_appkit))]
        platform,
        column,
    };
    product(app.plan(), id, host)
}

/// The core for a styled session: passes the platform's styled measurer directly.
#[cfg(not(exact_core_no_std))]
pub(super) fn engine_styled(
    bytes: &[u8],
    id: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    column: Column,
) -> Result<Interim, String> {
    let input = decode::<{ LINKS.inspection_tables::<{ LINKS.selection() }>() }>(bytes)?;
    let host = HostInputs {
        viewport,
        #[cfg(exact_host_appkit)]
        platform: mac_text::for_plan(platform, input.plan()),
        #[cfg(not(exact_host_appkit))]
        platform,
        column,
    };
    product(input, id, host)
}

#[cfg(exact_host_appkit)]
pub const PAGE_LINKED: bool = match LINKS.data {
    Some(data) => data.reads_page(),
    None => false,
};

#[cfg(any(exact_wall_clock, all(test, unix)))]
#[path = "utc_offset.rs"]
mod local;

#[cfg(any(exact_wall_clock, all(test, unix)))]
fn wall_clock(
    facts: &mut exact_core_plan::host_facts::HostFacts,
) -> Result<(f64, f64), &'static str> {
    let mut now = core::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: clock_gettime initializes the local record on success.
    let now = unsafe {
        if libc::clock_gettime(libc::CLOCK_REALTIME, now.as_mut_ptr()) != 0 {
            return Err("the system date is unavailable");
        }
        now.assume_init()
    };
    let seconds =
        u64::try_from(now.tv_sec).map_err(|_| "the system date precedes the Unix epoch")?;
    let epoch = seconds as f64 * 1_000. + now.tv_nsec as f64 / 1_000_000.;
    let offset = local::utc_offset(seconds)?;
    #[cfg(target_vendor = "apple")]
    {
        let (zone, locale) = clock_place::device();
        clock_place::apply(facts, &zone, &locale);
    }
    #[cfg(not(target_vendor = "apple"))]
    let _ = facts;
    Ok((epoch, offset))
}

#[cfg(any(
    all(exact_wall_clock, target_vendor = "apple"),
    all(target_os = "macos", not(exact_core_product)),
    all(test, unix)
))]
#[path = "clock_place.rs"]
pub(super) mod clock_place;

fn prepare_apple(engine: &mut Interim) {
    #[cfg(any(exact_wall_clock, all(test, unix)))]
    engine.set_wall_clock(wall_clock);
    engine.set_native_button_sizing(true);
    // A newly constructed window is not key yet. Seed before the first open, including
    // secondary windows that run their launch actions inside the constructor.
    #[cfg(exact_host_appkit)]
    if PAGE_LINKED {
        engine.set_window_focus(false);
    }
}

/// # Safety
/// The caller exclusively owns this live standalone session for the turn.
#[cfg(all(any(exact_wall_clock, all(test, unix)), not(exact_apple_canvas)))]
#[no_mangle]
pub unsafe extern "C" fn exact_session_refresh_wall_clock(raw: *mut core::ffi::c_void) -> bool {
    let session = &mut *raw.cast::<crate::Session>();
    let settle = session.settler();
    let result = session.engine().and_then(|loaded| {
        loaded.engine.refresh_wall_clock()?;
        settle(loaded);
        Ok(())
    });
    session.record(result)
}
