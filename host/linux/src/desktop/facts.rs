use super::*;

pub fn run_facts(provider: api::Provider) -> Result<(), String> {
    let Some((bundle, dev, entry)) = package_for::<false>(provider)? else {
        return Ok(());
    };
    let (app, plan) = bundle.decode(|data| api::delivery::decode_for(data, provider))?;
    if dev && !app.dev {
        return Err("wrong Linux launch mode".into());
    }
    entry.check(&plan)?;
    let catalogue = vector::decode(&app)?;
    resource_window(app, plan, entry, dev, catalogue, ())
}

pub(super) fn resource_window(
    app: api::App,
    plan: exact_plan::Plan,
    entry: LaunchUrl,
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
            entry,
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
