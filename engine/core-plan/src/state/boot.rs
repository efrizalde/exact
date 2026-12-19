//! Plan admission & boot entrypoints (`Admitted`, `boot_selected`, `boot_product`, `boot_linked`)
//! split from `state.rs` to stay under the 1,500-line source cap.
use super::*;

/// Boot only with the evaluator and launch roots supplied by this product.
pub fn boot_selected(
    p: impl crate::IntoPlan,
    id: impl Into<exact_core::layout_seam::SessionInputs>,
    space: Constraints,
    location: &str,
    now_ms: f64,
    links: crate::Links,
) -> Result<Session, String> {
    boot_product::<true>(p, id, space, location, now_ms, links)
}

/// Boot a product with data selected from the presence of its emitted source link.
pub fn boot_product<const DATA: bool>(
    p: impl crate::IntoPlan,
    id: impl Into<exact_core::layout_seam::SessionInputs>,
    space: Constraints,
    location: &str,
    now_ms: f64,
    links: crate::Links,
) -> Result<Session<DATA>, String> {
    boot_linked::<DATA, { u32::MAX }>(p, id, space, location, now_ms, links)
}

pub fn boot_linked<const DATA: bool, const SELECT: u32>(
    p: impl crate::IntoPlan,
    id: impl Into<exact_core::layout_seam::SessionInputs>,
    space: Constraints,
    location: &str,
    now_ms: f64,
    links: crate::Links,
) -> Result<Session<DATA, SELECT>, String> {
    launchable(now_ms, links)?;
    Admitted::<DATA, SELECT>::new(p, links)?.boot(id, space, location, now_ms)
}

pub(super) fn launchable(now_ms: f64, links: crate::Links) -> Result<(), String> {
    if !(0. ..=MAX_CLOCK).contains(&now_ms) {
        return Err("launch clock must fit the exact nonnegative millisecond range".into());
    }
    if links.style_column.is_none() {
        return Err("supply the host metric column before boot".into());
    }
    Ok(())
}

/// A plan these links admitted under this selection, with the constructs admission
/// counted. It boots that plan alone, under those links: admission is a function of the
/// plan, the links and the selection, so a product that admitted its plan when it was
/// built boots without inspecting it again, and no count is paired with another plan.
/// The plan is shared by reference count with each session it boots.
#[derive(Clone)]
pub struct Admitted<const DATA: bool, const SELECT: u32> {
    pub(super) plan: crate::PlanRef,
    pub(super) links: crate::Links,
    pub(super) used: crate::Counts,
    /// A development reload supplies its visits before guards and initial tasks run.
    #[cfg(not(exact_core_product))]
    pub reload_router: Option<Box<exact_core_eval::routes::Router>>,
    #[cfg(not(exact_core_no_std))]
    pub(super) settings: Option<alloc::sync::Arc<dyn hooks::RootSettings>>,
}

impl<const DATA: bool, const SELECT: u32> Admitted<DATA, SELECT> {
    /// Admit `p` under `links`, refusing a construct the links do not support.
    pub fn new(p: impl crate::IntoPlan, links: crate::Links) -> Result<Self, String> {
        let input = p.into_input();
        let admission = links.inspect_input::<DATA, SELECT>(input.view())?;
        crate::require_supported::<SELECT>(&admission)?;
        Ok(Self {
            plan: crate::IntoPlan::into_plan(input),
            links,
            used: admission.used,
            #[cfg(not(exact_core_product))]
            reload_router: None,
            #[cfg(not(exact_core_no_std))]
            settings: None,
        })
    }
    /// The shared plan and the links that admitted it.
    pub fn selection(&self) -> (crate::PlanRef, crate::Links) {
        (self.plan.clone(), self.links)
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    /// The constructs admission counted.
    pub fn used(&self) -> &crate::Counts {
        &self.used
    }

    /// Boot the admitted plan.
    pub fn boot(
        &self,
        id: impl Into<exact_core::layout_seam::SessionInputs>,
        space: Constraints,
        location: &str,
        now_ms: f64,
    ) -> Result<Session<DATA, SELECT>, String> {
        self.boot_with_facts(id, space, location, now_ms, None)
    }

    /// Boot the admitted plan with initial host-owned facts (`exactTime`, `exactDelivery`,
    /// `exactActivities`, `exactSurface`, and `<time datetime=...>` wall-clock context).
    pub fn boot_with_facts(
        &self,
        id: impl Into<exact_core::layout_seam::SessionInputs>,
        space: Constraints,
        location: &str,
        now_ms: f64,
        host_facts: Option<exact_core_data::host_facts::HostFacts>,
    ) -> Result<Session<DATA, SELECT>, String> {
        let width_px = u32::try_from((space.width / 64).max(0)).unwrap_or(0);
        self.boot_with_options(
            id,
            space,
            location,
            now_ms,
            None,
            exact_core_eval::routes::ViewportGeometry::new(width_px, false),
            host_facts,
        )
    }

    /// Boot the admitted plan with optional rooted secondary-window launcher, initial
    /// adaptive split/foldable geometry (`LLP 1212.003` D1), and host-owned facts.
    pub fn boot_with_options(
        &self,
        id: impl Into<exact_core::layout_seam::SessionInputs>,
        space: Constraints,
        location: &str,
        now_ms: f64,
        launch_rooted: Option<crate::LaunchRoute>,
        split_geom: exact_core_eval::routes::ViewportGeometry,
        host_facts: Option<exact_core_data::host_facts::HostFacts>,
    ) -> Result<Session<DATA, SELECT>, String> {
        self.boot_with_kept(
            id,
            space,
            location,
            now_ms,
            launch_rooted,
            split_geom,
            host_facts,
            None,
        )
    }

    /// Boot the admitted plan with optional commit-0 kept answers (`LLP 1240.002` D4).
    #[allow(clippy::too_many_arguments)]
    pub fn boot_with_kept(
        &self,
        id: impl Into<exact_core::layout_seam::SessionInputs>,
        space: Constraints,
        location: &str,
        now_ms: f64,
        launch_rooted: Option<crate::LaunchRoute>,
        split_geom: exact_core_eval::routes::ViewportGeometry,
        host_facts: Option<exact_core_data::host_facts::HostFacts>,
        kept_seed: Option<&exact_core_data::kept::KeptImage>,
    ) -> Result<Session<DATA, SELECT>, String> {
        crate::theme::in_batch(&self.links, &self.plan, || {
            mount::boot_admitted::<DATA, SELECT, false>(
                self,
                id.into(),
                space,
                location,
                now_ms,
                launch_rooted,
                split_geom,
                host_facts,
                kept_seed,
                None,
            )
        })
    }
}
