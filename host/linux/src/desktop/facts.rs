use super::*;

pub fn run_facts(provider: api::Provider) -> Result<(), String> {
    let Some((bytes, dev)) = package(provider)? else {
        return Ok(());
    };
    let (app, plan) = api::delivery::decode_for(&bytes, provider)?;
    if dev && !app.dev {
        return Err("wrong Linux launch mode".into());
    }
    let catalogue = vector::decode(&app)?;
    resource_window(app, plan, dev, catalogue, ())
}

pub(super) fn resource_window(
    app: api::App,
    plan: exact_plan::Plan,
    dev: bool,
    catalogue: vector::Catalogue,
    calls: impl crate::Calls + Send + 'static,
) -> Result<(), String> {
    let installed = api::delivery::installed(&app).map(|v| v.facts());
    show(
        app,
        plan,
        catalogue,
        calls,
        installed,
        Options {
            dev,
            ..Default::default()
        },
    )
}

pub(super) fn show(
    app: api::App,
    plan: exact_plan::Plan,
    catalogue: vector::Catalogue,
    calls: impl crate::Calls + Send + 'static,
    installed: Option<exact_core_plan::host_facts::DeliveryFacts>,
    options: Options,
) -> Result<(), String> {
    window(app.name, options, move |font, channels| {
        worker::work_session::<false, _>(
            plan,
            false,
            (calls, ()),
            catalogue,
            app.images,
            font,
            channels,
            installed,
            #[cfg(feature = "activities")]
            None,
        )
    })
}
