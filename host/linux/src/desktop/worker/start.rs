use super::*;

pub(in crate::desktop) fn work<const MOTION: bool, C: crate::Calls + 'static, H: Http + 'static>(
    plan: exact_plan::Plan,
    reorder: bool,
    catalogue: vector::Catalogue,
    open: impl FnOnce(&exact_plan::Plan) -> Result<(api::Images, C, H), String> + Send + 'static,
) -> impl FnOnce(text::Font, Channels) -> Result<(), String> + Send + 'static {
    move |font, channels| {
        let (images, calls, http) = open(&plan)?;
        work_session::<MOTION, H>(
            plan,
            reorder,
            (calls, http),
            catalogue,
            images,
            font,
            channels,
            #[cfg(feature = "facts")]
            None,
            #[cfg(feature = "activities")]
            None,
        )
    }
}

pub(in crate::desktop) fn work_session<const MOTION: bool, H: Http>(
    plan: exact_plan::Plan,
    reorder: bool,
    (calls, http): (impl crate::Calls, H),
    catalogue: vector::Catalogue,
    images: api::Images,
    font: text::Font,
    channels: Channels,
    #[cfg(feature = "facts")] installed: Option<exact_core_plan::host_facts::DeliveryFacts>,
    #[cfg(feature = "activities")] activities: Option<Box<activity::Service>>,
) -> Result<(), String> {
    #[cfg(feature = "commands")]
    let mut focused = channels.port.as_ref().is_none_or(|p| !p.page);
    #[cfg(feature = "commands")]
    let mut early = Vec::new();
    // Resolve fonts and fixed image reductions while GTK opens the window.
    let measure = font.prepare(&plan);
    let images = raster::Opening::prepare(images, &plan, channels.scale);
    let (w, h) = loop {
        match channels.events.recv() {
            Ok(Action::Size(w, h)) => break (w, h),
            // A sibling may finish a submission before this window maps.
            Ok(Action::Wake) => continue,
            #[cfg(feature = "commands")]
            Ok(Action::Active(value)) => focused = value,
            #[cfg(feature = "commands")]
            Ok(Action::Open(epoch, url)) => early.push((epoch, url)),
            _ => return Ok(()),
        }
    };
    #[cfg(feature = "commands")]
    let ticket = windows::Ticket::for_port(channels.port.as_ref());
    #[cfg(feature = "commands")]
    let start = windows::start(
        channels.port.as_ref(),
        focused,
        channels.entry.url(),
        &channels.input,
    );
    #[cfg(not(feature = "commands"))]
    let start = (
        1,
        channels.entry.url(),
        |_: &mut exact_core_engine::CoreEngine| {},
    );
    #[cfg(feature = "wall-clock")]
    let wall = wall::Clock::new(&plan)?;
    #[cfg(feature = "facts")]
    let start = (
        start.0,
        start.1,
        |engine: &mut exact_core_engine::CoreEngine| {
            (start.2)(engine);
            if let Some(facts) = installed {
                engine.set_delivery(facts);
            }
            #[cfg(feature = "wall-clock")]
            if let Some(clock) = &wall {
                clock.boot(engine);
            }
            #[cfg(feature = "activities")]
            if activities.is_some() {
                engine.set_activities(true, None);
            }
        },
    );
    let mut interactions = Interactions {
        routed: plan.router.is_some(),
        reorder,
        first: None,
    };
    #[cfg(feature = "clipboard")]
    let links = api::providers::links(&plan);
    #[cfg(not(feature = "clipboard"))]
    let links = api::desktop_links();
    let symbol_size = font.row;
    #[cfg(feature = "commands")]
    let Some(turn) = ticket.enter()?
    else {
        return Ok(());
    };
    let mut host: Host<_, H> = Host::start_measured(
        plan,
        start,
        calls,
        http,
        dimensions(w, h)?,
        links,
        Box::new(measure.unwrap_or_else(|| font.measurer())),
    )?;
    #[cfg(feature = "activities")]
    {
        host.activities = activities;
    }
    host.take_native_aim();
    // GTK may have replaced its requested size while the session opened.
    // Stop at the first other input and never wait for another allocation.
    let mut size = host.size();
    for action in channels.events.try_iter().take(8) {
        let Action::Size(w, h) = action else {
            interactions.first = Some(action);
            break;
        };
        size = dimensions(w, h)?;
    }
    if size != host.size() {
        host.set_viewport(size, 1.);
    }
    host.settle()?;
    #[cfg(feature = "commands")]
    for (epoch, url) in early {
        if ticket.accepts(epoch) {
            host.input(Action::Open(epoch, url))?;
        }
    }
    #[cfg(feature = "wall-clock")]
    let origin = {
        host.wall = wall;
        host.wall
            .as_ref()
            .map_or_else(Instant::now, |clock| clock.poll.origin)
    };
    #[cfg(not(feature = "wall-clock"))]
    let origin = Instant::now();
    #[cfg(feature = "activities")]
    if let Some(service) = host.activities.as_mut() {
        service.origin = origin;
    }
    let clock = move || origin.elapsed().as_secs_f64() * 1000.;
    host.lend_clock(Box::new(clock))?;
    let notify = channels.input.clone();
    host.wake_with(Box::new(move || {
        let _ = notify.send(Action::Wake);
    }));
    // A request can finish between boot and installing the mailbox wake.
    host.settle()?;
    let _ = host.project_positions();
    #[cfg(feature = "commands")]
    drop(turn);
    drive::<MOTION, _>(
        host,
        interactions,
        catalogue,
        images,
        symbol_size,
        origin,
        channels,
        #[cfg(feature = "signed-live")]
        None,
    )
}
