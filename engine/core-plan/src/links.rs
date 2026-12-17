//! Link configuration types, source book selectors, and region/route/clip link presets.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{regions, sites, state, support, theme, StyleUnit};
use exact_plan::Plan;

/// Shared plan reference: `Arc<Plan>` on `std` targets (supporting `ExactApp` multi-window
/// sharing per `LLP 1212.000` D1), `Rc<Plan>` on `no_std` targets.
#[cfg(not(exact_core_no_std))]
pub type PlanRef = alloc::sync::Arc<Plan>;
#[cfg(exact_core_no_std)]
pub type PlanRef = alloc::rc::Rc<Plan>;

/// The plan a session holds for as long as it lives, shared by reference count with the
/// engine and the sites built on it. A caller that hands its plan over, or shares it, is
/// not copied; a caller that only lends its plan keeps it, and the session holds a copy.
pub trait IntoPlan {
    fn into_plan(self) -> PlanRef;
}
impl IntoPlan for PlanRef {
    fn into_plan(self) -> PlanRef {
        self
    }
}
impl IntoPlan for &PlanRef {
    fn into_plan(self) -> PlanRef {
        self.clone()
    }
}
#[cfg(not(exact_core_no_std))]
impl IntoPlan for alloc::rc::Rc<Plan> {
    fn into_plan(self) -> PlanRef {
        alloc::sync::Arc::new((*self).clone())
    }
}
#[cfg(not(exact_core_no_std))]
impl IntoPlan for &alloc::rc::Rc<Plan> {
    fn into_plan(self) -> PlanRef {
        alloc::sync::Arc::new((**self).clone())
    }
}
impl IntoPlan for Plan {
    fn into_plan(self) -> PlanRef {
        PlanRef::new(self)
    }
}
impl IntoPlan for &Plan {
    fn into_plan(self) -> PlanRef {
        PlanRef::new(self.clone())
    }
}

/// The source book and optional current-time scheduler named by a generated product.
#[derive(Clone, Copy)]
pub struct SourceLinks {
    pub(crate) geometry: Option<crate::state::geometry::Project>,
    pub(crate) viewport: Option<exact_core_data::viewport::Project>,
    pub(crate) terminal_surface: Option<exact_core_data::terminal_surface::Project>,
    pub(crate) host_facts: Option<exact_core_data::host_facts::Project>,
    page: bool,
    pub(crate) accounts: bool,
    pub(crate) members: bool,
    pub(crate) paginated: bool,
    pub(crate) lower: exact_core_data::DataLink,
    pub(crate) sends: bool,
    pub(crate) calls: bool,
    pub(crate) schedule: bool,
}

impl SourceLinks {
    /// Select the committed layout reader only for plans with geometry resources.
    pub const fn with_geometry(&self) -> Self {
        Self {
            geometry: Some(crate::state::geometry::project),
            ..*self
        }
    }

    /// Select synchronous projection in the destination's field order.
    pub const fn with_viewport(&self) -> Self {
        Self {
            viewport: Some(exact_core_data::viewport::project),
            ..*self
        }
    }

    /// Select synchronous `exactSurface("terminal")` host surface projection
    /// (LLP 1211 D6; linked only by terminal hosts).
    pub const fn with_terminal_surface(&self) -> Self {
        Self {
            terminal_surface: Some(exact_core_data::terminal_surface::project),
            ..*self
        }
    }

    /// Select synchronous host-owned fact resources (`exactTime`, `exactDelivery`,
    /// `exactActivities`, `exactSurface`) and activity mutations.
    pub const fn with_host_facts(&self) -> Self {
        Self {
            host_facts: Some(if self.page {
                exact_core_data::host_facts::project_with_page
            } else {
                exact_core_data::host_facts::project
            }),
            ..*self
        }
    }

    /// Link the page projector independently of time, delivery, activities and surfaces.
    pub const fn with_page(&self) -> Self {
        if self.page {
            return *self;
        }
        Self {
            page: true,
            host_facts: Some(if self.host_facts.is_some() {
                exact_core_data::host_facts::project_with_page
            } else {
                exact_core_data::host_facts::project_page
            }),
            ..*self
        }
    }

    pub const fn reads_page(&self) -> bool {
        self.page
    }

    /// Select account partition sources (`exactAccount`, `exactSignIn`, `exactSignOut`)
    /// and sealed credential header handles.
    pub const fn with_accounts(&self) -> Self {
        Self {
            accounts: true,
            ..*self
        }
    }

    /// Select member reconciliation only for a product that declares a family.
    pub const fn with_members(&self) -> Self {
        Self {
            members: true,
            lower: match (self.sends, self.calls) {
                _ if self.paginated => exact_core_data::paginated(self.sends, self.calls, true),
                (false, _) => exact_core_data::MEMBER_READS,
                (true, true) => exact_core_data::MEMBER_SOURCES,
                (true, false) => exact_core_data::MEMBER_HTTP_SENDS,
            },
            ..*self
        }
    }
    /// Link cursor requests only when the plan selects the pagination table.
    pub const fn with_pages(&self) -> Self {
        Self {
            paginated: true,
            lower: exact_core_data::paginated(self.sends, self.calls, self.members),
            ..*self
        }
    }

    pub const fn has_schedule(&self) -> bool {
        self.schedule
    }
}

pub const READS: &SourceLinks = &SourceLinks {
    geometry: None,
    viewport: None,
    terminal_surface: None,
    host_facts: None,
    page: false,
    accounts: false,
    members: false,
    paginated: false,
    lower: exact_core_data::READS,
    sends: false,
    calls: false,
    schedule: false,
};
pub const CALL_SENDS: &SourceLinks = &SourceLinks {
    geometry: None,
    viewport: None,
    terminal_surface: None,
    host_facts: None,
    page: false,
    accounts: false,
    members: false,
    paginated: false,
    lower: exact_core_data::SOURCES,
    sends: true,
    calls: true,
    schedule: false,
};
pub const HTTP_SENDS: &SourceLinks = &SourceLinks {
    geometry: None,
    viewport: None,
    terminal_surface: None,
    host_facts: None,
    page: false,
    accounts: false,
    members: false,
    paginated: false,
    lower: exact_core_data::HTTP_SENDS,
    sends: true,
    calls: false,
    schedule: false,
};
pub const SOURCES: &SourceLinks = &SourceLinks {
    schedule: true,
    ..*CALL_SENDS
};
pub const SCHEDULED_HTTP_SENDS: &SourceLinks = &SourceLinks {
    schedule: true,
    ..*HTTP_SENDS
};

/// Capabilities of generated entries that share the same selection bits.
#[derive(Clone, Copy)]
pub struct Product {
    pub flex: bool,
    pub grid: bool,
    pub buttons: bool,
    pub bound_edges: &'static [u16],
}

/// A repeated row's or an arm's field, published on its node.
pub type Repeated<'a> = dyn Fn(
        exact_core::scene_delta::Field,
        &mut exact_core::Turn<'_>,
        exact_core::SlotId,
        Option<&exact_plan::Value>,
    ) -> Result<(), exact_core::CoreFault>
    + 'a;

/// A theme's fixed colour entry by name; a product whose plan has no theme names none.
#[derive(Clone, Copy)]
pub struct ThemeLink {
    /// A dynamic parser may prepare one table for the declarations in a pass.
    pub batch: Option<fn(&Plan, &mut dyn FnMut())>,
    pub colour: for<'p> fn(&'p Plan, &str) -> Option<&'p str>,
    pub rows: fn(&Plan, &mut [exact_core::keyed::tree::Node<exact_plan::Value>]),
    pub themed: fn(&Plan, exact_core::scene_delta::Field, exact_plan::Value) -> exact_plan::Value,
    pub contextual: bool,
}
pub const THEME: ThemeLink = ThemeLink {
    batch: None,
    colour: theme::colour,
    rows: theme::rows,
    themed: theme::themed,
    contextual: false,
};

pub fn needs_layout(p: &Plan) -> bool {
    !p.nodes.is_empty() || !p.regions.is_empty()
}

pub type LaunchRoute =
    fn(&Plan, &str) -> Result<(exact_core_eval::routes::Routes, exact_plan::Value), String>;
/// The router's launch and its check of a written router value; a product without a
/// router names neither.
#[derive(Clone, Copy)]
pub struct RouteLinks {
    pub launch: LaunchRoute,
    /// Whether a turn may commit this router value.
    pub router: RouterCheck,
    /// An engine's check of the same value by its location table. It stands beside the
    /// product's and replaces nothing: a turn commits a router both admit.
    pub location: Option<RouterCheck>,
}
pub type RouterCheck = fn(&Plan, &exact_core_eval::routes::Routes, &exact_plan::Value) -> bool;
pub const ROUTES: RouteLinks = RouteLinks {
    launch: exact_core_eval::routes::Routes::from_launch,
    router: |_, routes, value| routes.router(value).is_some(),
    location: None,
};
/// Secondary-window launcher booting solely at the target route without ancestor or
/// sibling tab history (`LLP 1212.003` D1).
pub const LAUNCH_ROOTED: LaunchRoute = exact_core_eval::routes::Routes::from_launch_rooted;
impl RouteLinks {
    pub(crate) fn admits(
        &self,
        plan: &Plan,
        routes: &exact_core_eval::routes::Routes,
        value: &exact_plan::Value,
    ) -> bool {
        (self.router)(plan, routes, value)
            && self.location.is_none_or(|check| check(plan, routes, value))
    }
}

/// Scroll ports and overflow declarations select the kernel's two-axis clip rule.
/// Only a bound horizontal axis also selects the port check.
#[derive(Clone, Copy)]
pub struct ClipUnit {
    pub horizontal_ports: Option<fn(&Plan, &[usize]) -> Vec<bool>>,
    pub axes: fn(&Plan, &exact_plan::NodesRow) -> [bool; 2],
}
pub const CLIPS: &ClipUnit = &ClipUnit {
    axes: sites::clip_axes,
    horizontal_ports: None,
};

pub const fn bound_clips<const LISTS: bool>() -> &'static ClipUnit {
    const {
        &ClipUnit {
            horizontal_ports: Some(sites::horizontal_ports::<LISTS>),
            ..*CLIPS
        }
    }
}

pub type BodyLink = fn(&[u8]) -> Result<Vec<exact_core_eval::Step>, String>;
/// The evaluator entry; a product whose plan needs no session names none.
pub type RunLink = fn(
    &[exact_core_eval::Step],
    &Plan,
    &mut dyn exact_core_eval::Scope,
) -> Result<exact_plan::Value, exact_core_eval::Trap>;
pub type RegionShape =
    fn(&Plan, Option<&StyleUnit>, Option<&'static crate::ColumnLink>) -> Result<(), &'static str>;

/// The entries that keep a keyed region's rows one occurrence at a time.
#[derive(Clone, Copy)]
pub struct KeptLinks {
    pub(crate) fns: state::rows::Fns,
    /// The root's keyed region, when it is the root's only content.
    pub rows: fn(&dyn core::any::Any) -> Option<u32>,
    pub occurrences: RegionOccurrences,
    pub occurrence: RegionOccurrence,
}
pub type RegionOccurrences =
    fn(
        &dyn core::any::Any,
        &Plan,
        u32,
        &mut dyn exact_core_eval::Scope,
        &dyn exact_core_regions::template::Kept,
    ) -> Result<exact_core_regions::template::Occurrences, exact_core_eval::Trap>;
pub type RegionOccurrence =
    fn(
        &dyn core::any::Any,
        &Plan,
        u32,
        &str,
        &exact_core::keyed::instances::Context<exact_plan::Value>,
        &mut dyn exact_core_eval::Scope,
        &exact_core::keyed::instances::Instances<exact_plan::Value>,
        &exact_core::keyed::instances::LocalWrites<exact_plan::Value>,
        &mut exact_core::keyed::instances::Instances<exact_plan::Value>,
        &exact_core_regions::template::Keyed,
        usize,
        &mut exact_core_regions::template::Hook<'_>,
    ) -> Result<exact_core_regions::template::Rendered, exact_core_eval::Trap>;

pub(crate) fn forest(
    program: &dyn core::any::Any,
) -> Result<&exact_core_regions::template::Forest, exact_core_eval::Trap> {
    program
        .downcast_ref()
        .ok_or(exact_core_eval::Trap::Malformed { pc: 0 })
}

pub type RegionRender = fn(
    &dyn core::any::Any,
    &Plan,
    &mut dyn exact_core_eval::Scope,
    &exact_core::keyed::instances::Instances<exact_plan::Value>,
    &exact_core::keyed::instances::LocalWrites<exact_plan::Value>,
    &mut exact_core_regions::template::Hook<'_>,
) -> Result<
    (
        Vec<exact_core::keyed::tree::Node<exact_plan::Value>>,
        exact_core::keyed::instances::Instances<exact_plan::Value>,
    ),
    exact_core_eval::Trap,
>;

/// A row's field as its cache holds it is the field rendered again: equal as an operator
/// compares the two, or the same bits, since the cache holds a NaN as the wire does, as the
/// one NaN, which no operator finds equal to itself.
pub(crate) fn held(a: &exact_plan::Value, b: &exact_plan::Value) -> bool {
    a == b || exact_core_eval::equivalent(a, b)
}

pub(crate) const REGION_ROWS: u32 = UNREAD_ROWS | GUARD_CALLS | COMPONENTS | HIDDEN_TEXT;

pub const REGIONS: regions::RegionLinks = regions::RegionLinks {
    tree: &regions::RegionTree {
        attach: exact_core::keyed::tree::attach,
        reconcile: |turn, parent, rows, old, live, publish| {
            exact_core::keyed::tree::reconcile(
                turn,
                parent,
                rows,
                old,
                live,
                exact_plan::Value::text,
                held,
                publish,
            )
        },
    },
    shape: regions::check::<false, REGION_ROWS>,
    interval: exact_core_regions::template::interval,
    lower: regions::lower::<REGION_ROWS>,
    render: |program, p, scope, live, locals, hook| {
        let forest: &exact_core_regions::template::Forest = program
            .downcast_ref()
            .ok_or(exact_core_eval::Trap::Malformed { pc: 0 })?;
        forest.render(p, scope, live, locals, hook)
    },
    descriptions: None,
    kept: None,
};
/// The region link with kept rows, for a plan with a keyed region.
pub const KEYED_REGIONS: regions::RegionLinks = regions::RegionLinks {
    kept: Some(KeptLinks {
        fns: state::rows::FNS,
        rows: |program| forest(program).ok()?.rows_region(),
        occurrences: |program, p, region, scope, kept| {
            forest(program)?.occurrences(region, p, scope, kept)
        },
        occurrence: |program,
                     p,
                     region,
                     path,
                     context,
                     scope,
                     previous,
                     writes,
                     live,
                     keyed,
                     index,
                     hook| {
            forest(program)?.occurrence(
                region, path, context, p, scope, previous, writes, live, keyed, index, hook,
            )
        },
    }),
    ..REGIONS
};
/// [`REGIONS`] with the plan's [`crate::unread_rows`] and the bits for
/// guard calls, images, hidden labels and component calls that its arms can use.
pub const fn regions_with<const ROWS: u32>() -> regions::RegionLinks {
    REGIONS.with_rows::<ROWS>()
}
/// [`KEYED_REGIONS`] with the same selection as [`regions_with`].
pub const fn keyed_regions_with<const ROWS: u32>() -> regions::RegionLinks {
    KEYED_REGIONS.with_rows::<ROWS>()
}

/// Bits of the generated product's entry, shared by admission, mount and settlement.
pub const CARRIED: u32 = 1;
pub const SCHEDULED: u32 = 2;
pub const STATEFUL: u32 = 4;

pub const STYLED: u32 = 8;
pub const BOUND_STYLE: u32 = 16;
pub const MOUNTED_STYLE: u32 = 32;
pub const BORDERS: u32 = 64;
pub const PROPERTY_WORDS: u32 = 128;
pub const LISTS: u32 = 256;
/// A list whose plan declares a virtual window.
pub const WINDOWS: u32 = 1 << 16;
/// A product whose scene catalogue carries image nodes and sources.
pub const IMAGES: u32 = 1 << 17;
/// A product whose plan declares interval timers.
pub const TIMERS: u32 = 1 << 18;
/// A product with cursor resources and tail status readers (LLP 1262).
pub const PAGINATED: u32 = 1 << 19;
/// A product whose plan decodes Format-7 optional component/typed-route tables
/// (`COMPONENT_MASK | FRAMES_MASK`). Decoupled from [`COMPONENTS`] so typed-route
/// plans with zero component defs decode cleanly without linking component execution
/// (`LLP 1243.002` D2, `LLP 1248` D4).
/// This position in `Links::property_mask` controls decoding only. The executable
/// selection obtains it from the scheduler link.
pub const DECODE_COMPONENTS: u32 = 2;
/// The product links a module writer for committed clipboard calls. The
/// run link independently selects STATEFUL at this position in the engine mask.
pub const CLIPBOARD_WRITER: u32 = 4;
/// The product links a consumer of the session's wake result: a UIKit host, or a hostless
/// test that asserts it (LLP 1172.008.001 D2). Admission-only; the style link selects
/// STYLED at this position in the engine mask.
pub const WAKELOCK: u32 = 8;
/// A product whose plan executes compiled-once `component_defs`/`component_uses`.
pub const COMPONENTS: u32 = 1 << 20;
/// Opt-in hostless/SSR control admission (checkbox, switch, radio, range, select, date/time).
pub const CONTROLS: u32 = 1 << 21;
/// Opt-in host command draining (`setScheme`, `focus`, `blur`) so `apps/hello` pays `+0 B` (`LLP 1258.001` D3).
pub const HOST_COMMANDS: u32 = 1 << 22;
/// A session that can override the host's root font size.
pub const ROOT_FONT: u32 = 1 << 30;
/// Send a changed native scroll position to an authored action.
pub const SCROLL_ACTIONS: u32 = 1 << 31;
/// Admission-only bit in `Links::property_mask` for a literal-colour target (LLP 1252 D2.2).
/// The product's selection obtains this position from its column link.
pub const LITERAL_COLOURS: u32 = 1;
/// A native button inherits a direction and its only caption declares centre alignment.
pub const CENTERED_CAPTION: u32 = 1 << 28;
/// Measure hidden labels and project their frames as inert boxes.
pub const HIDDEN_TEXT: u32 = 1 << 23;
/// The bits of the admission table's rows with no unit, one a row. A product's links hold
/// the bit of each row its plan declares ([`crate::unread_rows`]), and the dynamic loader's hold
/// them all; an entry compiled without a row's bit holds nothing of the row.
pub const UNREAD_ROWS: u32 = support::UNREAD_ROWS;
/// The bit of the admission table's `guards` block: a guard that chooses between a style's
/// two closed values may make the calls the block names. A product's links hold it where
/// its plan has such a guard ([`crate::guard_calls`]), and the dynamic loader's hold it; an entry
/// compiled without it refuses the guard and holds nothing that reads one.
pub const GUARD_CALLS: u32 = 1 << 15;
/// A display slot takes its values from a conditional store in an action.
pub const DISPLAY_TOGGLE: u32 = 1 << 24;
/// A display binding matches an optional slot to choose between literal keywords.
pub const OPTIONAL_DISPLAY: u32 = 1 << 25;
/// The bit of a plan that sets a navigation key, bar mode or bar scroller, from which a
/// native host draws a bar. An entry compiled without it never asks what a bar covers.
pub const NATIVE_BAR: u32 = 1 << 14;
/// The bit of a plan that declares a tab among its routes. An entry compiled without it reads
/// no route declaration to learn which entries its scrollers are under.
pub const TABS: u32 = 1 << 13;
/// The plan needs subtree stacking ranks in the scene.
pub const PAINT_ORDER: u32 = 1 << 12;
/// Absolute children of a full viewport root with zero minimum dimensions.
pub const VIEWPORT_MINIMA: u32 = 1 << 29;

/// Bits copied from the plan's property mask into its executable selection.
/// Other selection bits are derived from the linked units in `Links::selection`.
pub(crate) const PROPERTY_SELECTION: u32 = {
    let properties = [
        PROPERTY_WORDS,
        LISTS,
        UNREAD_ROWS,
        crate::DELIVERED,
        PAINT_ORDER,
        TABS,
        NATIVE_BAR,
        GUARD_CALLS,
        WINDOWS,
        IMAGES,
        TIMERS,
        PAGINATED,
        COMPONENTS,
        CONTROLS,
        HOST_COMMANDS,
        HIDDEN_TEXT,
        DISPLAY_TOGGLE,
        OPTIONAL_DISPLAY,
        CENTERED_CAPTION,
        VIEWPORT_MINIMA,
        ROOT_FONT,
        SCROLL_ACTIONS,
    ];
    let mut mask = 0;
    let mut i = 0;
    while i < properties.len() {
        assert!(mask & properties[i] == 0);
        mask |= properties[i];
        i += 1;
    }
    assert!(LITERAL_COLOURS & DECODE_COMPONENTS == 0);
    assert!(mask & (LITERAL_COLOURS | DECODE_COMPONENTS | CLIPBOARD_WRITER | WAKELOCK) == 0);
    assert!(
        mask & (CARRIED | SCHEDULED | STATEFUL | STYLED | BOUND_STYLE | MOUNTED_STYLE | BORDERS)
            == 0
    );
    mask
};
