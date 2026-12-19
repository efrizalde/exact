//! Incremental core session for Android products and hostless tests.
use exact_core_engine::HostInputs;
use exact_core_plan::StyleColumn;
use exact_engine_api::{StyledPlatform, Viewport};
use exact_plan::Plan;

#[cfg(exact_core_product)]
const LINKS: exact_core_plan::Links = include!(env!("EXACT_CORE_LINKS"));

#[cfg(all(exact_native, exact_core_product))]
pub(crate) const SNAP: bool = matches!(LINKS.native, Some(tables) if tables.snap.is_some());
#[cfg(all(exact_native, not(exact_core_product)))]
pub(crate) const SNAP: bool = true;

#[cfg(exact_core_product)]
pub(crate) type CoreEngine = exact_core_engine::CoreEngine<
    { LINKS.data.is_some() },
    { exact_core_engine::edits(&LINKS) },
    { exact_core_engine::routes(&LINKS) },
    { LINKS.selection() },
>;

#[cfg(not(exact_core_product))]
pub(crate) type CoreEngine = exact_core_engine::CoreEngine;

/// Fail closed (`P13`) when a non-product build lacks the dynamic-colour or colour-scope
/// feature flags required by `plan`.
#[cfg(not(exact_core_product))]
pub fn check_colour_boot_admission(
    plan: &Plan,
    has_dynamic_colours: bool,
    has_colour_scopes: bool,
) -> Result<(), String> {
    if !has_dynamic_colours && exact_core_link::plan_uses_colour_roles(plan) {
        return Err(
            "plan uses semantic colour roles or accent-color, which requires --cfg exact_dynamic_colours on android/hybrid"
                .into(),
        );
    }
    if !has_colour_scopes
        && (exact_core_link::plan_uses_accent_color(plan)
            || exact_core_link::plan_uses_color_scheme(plan))
    {
        return Err(
            "plan uses accent-color or color-scheme scopes, which requires --cfg exact_native --cfg exact_scene_admission on android/hybrid"
                .into(),
        );
    }
    Ok(())
}

pub(crate) fn boot_with_plan(
    bytes: &[u8],
    session_id: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
) -> Result<(CoreEngine, Plan), String> {
    #[cfg(exact_core_product)]
    let decode = Plan::decode_product::<{ LINKS.admitted_tables_mask() }, { LINKS.paged_code() }>;
    #[cfg(not(exact_core_product))]
    let decode = Plan::decode;
    let plan = decode(bytes).map_err(|e| e.to_string())?;
    let engine = from_plan(&plan, session_id, platform, viewport)?;
    Ok((engine, plan))
}

fn from_plan(
    plan: &Plan,
    session_id: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
) -> Result<CoreEngine, String> {
    // Product links handle admission. The dynamic reader also needs the projections compiled into this host.
    #[cfg(all(not(exact_core_product), not(exact_android_open_url)))]
    if exact_core_plan::open_url_required(plan) {
        return Err("Android openURL requires --cfg exact_android_open_url".into());
    }
    #[cfg(all(not(exact_core_product), not(exact_canvas_images)))]
    if exact_core_link::plan_uses_images(plan) {
        return Err("node.Image requires --cfg exact_canvas_images on Android".into());
    }
    #[cfg(all(not(exact_core_product), exact_canvas_images, not(exact_native)))]
    if exact_core_link::plan_uses_image_events(plan) {
        return Err("Android image handlers require --cfg exact_native".into());
    }
    #[cfg(all(not(exact_core_product), not(exact_video)))]
    if exact_core_link::plan_uses_video(plan) {
        return Err(
            "plan uses node.Video, which requires --cfg exact_video on android/hybrid".into(),
        );
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_date_input))))]
    if exact_core_plan::needs_date_picker(plan) {
        return Err("date inputs require --cfg exact_native --cfg exact_date_input".into());
    }
    #[cfg(not(exact_core_product))]
    if exact_core_plan::any_command(plan, |name, n| {
        name == "scrollIntoView" && (n != 7 || !cfg!(exact_list_reveals))
    }) {
        return Err(
            "Android supports only keyed scrollIntoView with --cfg exact_list_reveals".into(),
        );
    }
    #[cfg(all(not(exact_core_product), not(exact_dialogs)))]
    if exact_core_link::plan_uses_dialogs(plan) {
        return Err(
            "plan uses native dialogs, which requires --cfg exact_native --cfg exact_dialogs on android/hybrid"
                .into(),
        );
    }
    #[cfg(all(not(exact_core_product), not(exact_vectors)))]
    if exact_core_link::plan_uses_vectors(plan) {
        return Err("inline SVG requires --cfg exact_vectors on Android".into());
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_layout_motion))))]
    if exact_core_plan::presentation::uses_layout_motion(plan) {
        return Err("Android layout transitions require the layout motion presenter".into());
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_transforms))))]
    if exact_core_link::plan_uses_android_transforms(plan) {
        return Err("Android transforms require --cfg exact_native --cfg exact_transforms".into());
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_gradients))))]
    if exact_core_link::plan_uses_gradient(plan) {
        return Err(
            "Android linear backgrounds require --cfg exact_native --cfg exact_gradients".into(),
        );
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_hrefs))))]
    if exact_core_link::plan_uses_hrefs(plan) {
        return Err("Android external links require --cfg exact_native --cfg exact_hrefs".into());
    }
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_field_sizing))))]
    if exact_core_link::plan_uses_growing_textarea(plan) {
        return Err(
            "Android field-sizing=\"content\" requires --cfg exact_native --cfg exact_field_sizing"
                .into(),
        );
    }
    #[cfg(not(exact_core_product))]
    check_colour_boot_admission(
        plan,
        cfg!(exact_dynamic_colours),
        cfg!(all(exact_native, exact_scene_admission)),
    )?;
    #[cfg(all(not(exact_core_product), not(all(exact_native, exact_native_views))))]
    if exact_core_link::plan_uses_native_views(plan) {
        return Err(
            "plan uses node.NativeView, which requires --cfg exact_native --cfg exact_native_views on android/hybrid"
                .into(),
        );
    }
    #[cfg(not(exact_local_calls))]
    if plan
        .modules
        .iter()
        .any(|row| plan.str(row.package).starts_with("local/"))
    {
        return Err("Android app-owned operations require exact_local_calls".into());
    }
    let host = HostInputs {
        viewport,
        platform,
        column: StyleColumn::Web,
    };
    #[cfg(exact_core_product)]
    let mut engine = CoreEngine::product(plan.clone(), session_id, host, LINKS)?;
    #[cfg(not(exact_core_product))]
    let mut engine = {
        let mut links = exact_core_link::dynamic(host.column)
            .with_clipboard_writer(cfg!(feature = "clipboard-writer"))
            .with_wakelock(cfg!(exact_wakelock));
        links.property_mask =
            links.property_mask & !exact_core_plan::TABS | exact_core_plan::tabs(plan);
        CoreEngine::selected(plan.clone(), session_id, host, links)?
    };
    #[cfg(all(exact_native, exact_android_placement))]
    engine.set_list_placement(true, 0.);
    engine.set_native_button_sizing(true);
    engine.set_portable_symbols(true);
    engine.set_drawn_bars(true);
    engine.set_back_to_first_tab(cfg!(feature = "back-to-first-tab"));
    if exact_core_plan::back_guards_required(plan) {
        engine.select_back_guards()?;
    }
    #[cfg(exact_native)]
    {
        engine.install_field_policy();
        engine.install_field_submit();
    }
    #[cfg(all(exact_native, exact_native_views))]
    {
        engine.install_key_receiver();
        engine.install_hover_receiver();
    }
    Ok(engine)
}

/// Share `app.plan()` across multiple Android Activities in one process (`LLP 1212.003` D3).
pub(crate) fn boot_in_app(
    app: std::sync::Arc<exact_core_engine::ExactApp>,
    session_id: u64,
    is_primary: bool,
    rooted: bool,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<CoreEngine, String> {
    let mut engine = from_plan(app.plan(), session_id, platform, viewport)?;
    engine.set_rooted(rooted);
    engine.attach_app(app, is_primary, wake);
    Ok(engine)
}

#[cfg(feature = "ibex-carrier")]
pub(crate) fn open_ibc_carrier(
    engine: &CoreEngine,
    ibc: Option<Vec<u8>>,
) -> Result<Option<exact_core_engine::ibex_carrier::IbexAppCarrier>, String> {
    let needs_ibc = exact_core_plan::has_app_sources(engine.plan());
    match ibc {
        Some(bytes) if bytes.is_empty() => Err("empty app.ibc bytecode is not allowed".into()),
        Some(bytes) => Ok(Some(
            engine
                .open_ibex_carrier(bytes, exact_js_api::EngineConfig::default())
                .map_err(|e| format!("open_ibex_carrier: {e}"))?,
        )),
        None if needs_ibc => {
            Err("plan declares app sources but app.ibc bytecode was not provided".into())
        }
        None => Ok(None),
    }
}

#[cfg(not(feature = "ibex-carrier"))]
pub(crate) fn refuse_unlinked_ibc(engine: &CoreEngine, ibc: Option<Vec<u8>>) -> Result<(), String> {
    if ibc.is_some() {
        return Err("app.ibc requires exact-android built with --features ibex-carrier".into());
    }
    if exact_core_plan::has_app_sources(engine.plan()) {
        return Err(
            "plan declares app sources and requires exact-android built with --features ibex-carrier"
                .into(),
        );
    }
    Ok(())
}

#[cfg(all(feature = "ibex-carrier", not(exact_local_calls)))]
pub(crate) fn pump_loader_with_ibex<T: exact_loader::Transport>(
    engine: &mut CoreEngine,
    loader: &mut exact_loader::Loader<<CoreEngine as exact_engine_api::Engine>::Capability>,
    transport: &mut T,
    ibex: &mut Option<exact_core_engine::ibex_carrier::IbexAppCarrier>,
    now_ms: u64,
) {
    const MAX_PUMP_ROUNDS: usize = 16;
    for round in 0..MAX_PUMP_ROUNDS {
        let _ = engine.sync_auth_fence();
        let _ = loader.pump(engine, transport, now_ms);
        let progressed = ibex.as_mut().is_some_and(|carrier| {
            let (verdicts, fenced) =
                exact_core_engine::ibex_carrier::drive_ibex_calls_with_fence(engine, carrier);
            !verdicts.is_empty() || fenced
        });
        if !progressed {
            break;
        }
        if round + 1 == MAX_PUMP_ROUNDS {
            let _ = engine.sync_auth_fence();
            let _ = loader.pump(engine, transport, now_ms);
        }
    }
}
