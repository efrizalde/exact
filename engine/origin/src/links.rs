//! Collection entries emitted from the plan's declaration.
use super::*;
use records::origin::EditLink;

/// Whether the admitted resource table reads the wall clock.
pub fn reads_wall_clock(opened: &CollectionPlan) -> bool {
    exact_origin_state::time::reads_wall_clock(opened.plan())
}

/// Whether the origin's executable code units read the elapsed clock.
pub fn reads_elapsed_clock(opened: &CollectionPlan) -> bool {
    use exact_plan::units::Units;
    use exact_plan::Stdlib;
    let plan = opened.plan();
    let mut clock = false;
    opened.each_unit(&mut |code| {
        clock |= exact_plan::bytecode::instructions(&plan.code_at(code)).any(|instruction| {
            let instruction = instruction.expect("the admitted plan reads each instruction");
            instruction.op == Opcode::Call
                && Stdlib::from_wire(instruction.args[0] as u8) == Some(Stdlib::PerformanceNow)
        });
    });
    clock
}

/// The clock entries an origin product links, decided from its admitted plan: the opener's
/// wall and elapsed reads, and the wake a scheduled timer needs. A timer reads the elapsed
/// clock to arm, so a plan with one opens on the live clock whether or not it authors a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockEntries {
    pub wall: bool,
    pub elapsed: bool,
    pub wake: bool,
}

impl ClockEntries {
    /// The entries `opened` needs.
    pub fn for_plan(opened: &CollectionPlan) -> Self {
        let wake = !exact_core_engine::never_wakes(opened.plan());
        Self {
            wall: reads_wall_clock(opened),
            elapsed: wake || reads_elapsed_clock(opened),
            wake,
        }
    }

    /// The byte a generated product passes its collection constructor.
    pub const fn bits(self) -> u8 {
        self.wall as u8 | (self.elapsed as u8) << 1 | (self.wake as u8) << 2
    }

    /// The selection a generated product passed, as [`Self::bits`] wrote it.
    pub const fn from_bits(bits: u8) -> Self {
        Self {
            wall: bits & 1 != 0,
            elapsed: bits & 2 != 0,
            wake: bits & 4 != 0,
        }
    }
}

/// A development host's reader of any admitted envelope: a paged one with its paging in
/// the plan, an account one, or an extended one.
pub fn development_plan(
    bytes: &[u8],
    admission: Admission,
) -> Result<CollectionPlan, exact_plan::collection::Error> {
    CollectionPlan::decode_with_paging(bytes, admission, |bytes, admission| {
        CollectionPlan::decode_with_account(bytes, admission, CollectionPlan::decode_extended)
    })
}

pub(super) type CheckWindow =
    fn(&records::source::Plan, records::CollectionId, &[records::Presented]) -> bool;
pub(super) type ReadPlan =
    fn(&[u8], Admission) -> Result<CollectionPlan, exact_plan::collection::Error>;

pub(super) struct Ranked {
    pub(super) check_window: CheckWindow,
    pub(super) prepare: fn(
        &records::Collection<'_>,
        u32,
    ) -> Result<records::source::Plan, records::source::PlanRefusal>,
    pub(super) convert: served::ConvertRows,
}

pub(super) struct Projected {
    pub(super) runner: &'static ProjectedOrderLinks,
    interim: EditLink,
    /// The stamped capture, for Notebook's increasing write stamps alone.
    capture: Option<hook::CaptureFn>,
    check_stamps: fn(&CollectionPlan) -> bool,
}

/// The optional entries a product with a collection can reach.
#[derive(Clone, Copy)]
pub struct CollectionLinks {
    pub(super) read_plan: ReadPlan,
    pub(super) decode_mapped: Option<served::DecodeMapped>,
    pub(super) window: Option<&'static WindowLinks>,
    pub(super) ranked: Option<&'static Ranked>,
    pub(super) projected: Option<&'static Projected>,
    pub(super) paging: Option<&'static crate::paged::PagingLinks>,
}

/// An admitted collection plan paired with the entries checked against its declaration.
pub struct SelectedCollection {
    pub(super) plan: CollectionPlan,
    pub(super) links: CollectionLinks,
}

impl SelectedCollection {
    /// The plan used to build the catalog and open the engine.
    pub fn plan(&self) -> &CollectionPlan {
        &self.plan
    }

    /// The next-page settings of a paged collection, read from its envelope with the plan;
    /// the selection's links page exactly when these are present.
    pub fn paging(&self) -> Option<&exact_plan::collection::Paging> {
        self.plan.paging()
    }
}

impl std::borrow::Borrow<CollectionPlan> for SelectedCollection {
    fn borrow(&self) -> &CollectionPlan {
        self.plan()
    }
}

impl exact_plan::collection::SelectCollection for CollectionLinks {
    type Checked = SelectedCollection;

    fn select(self, plan: CollectionPlan) -> Result<Self::Checked, String> {
        CollectionLinks::select(self, plan)
    }
}

impl CollectionLinks {
    /// The entries for ordinary origin and flat served collections.
    pub const FLAT: Self = Self {
        read_plan: CollectionPlan::decode_flat,
        decode_mapped: None,
        window: None,
        ranked: None,
        projected: None,
        paging: None,
    };

    /// The generated collection entry for Notebook's increasing write stamps.
    pub const NOTEBOOK: Self = {
        let mut links = Self::FLAT.with_projected_order();
        links.projected = Some(&Projected {
            runner: &ProjectedOrderLinks::PROJECTED,
            interim: EditLink::PROJECTED,
            capture: Some(hook::capture::<true>),
            check_stamps: notebook_write_stamps,
        });
        links
    };

    /// Resolve the links from the admitted plan for a build or development host: a plan
    /// read from a paged envelope carries its paging, and selects the page loop.
    pub fn for_admitted_plan(opened: &CollectionPlan) -> Self {
        if notebook_write_stamps(opened) {
            Self::NOTEBOOK
        } else if opened.paging().is_some() {
            Self::for_plan(opened.declaration()).with_paging()
        } else {
            Self::for_plan(opened.declaration())
        }
    }

    /// Select the decoder of a reply with mapped fields.
    pub const fn with_mapped_fields(mut self) -> Self {
        self.read_plan = CollectionPlan::decode_served_extended;
        self.decode_mapped = Some(served::Served::decode_mapped);
        self
    }

    /// Select the page loop of a paged served collection: its envelope's reader, the
    /// single-flight loop over its pages and the window applied a page at a time.
    /// After [`Self::with_mapped_fields`], the pages' decoder reads the mapped fields.
    pub const fn with_paging(mut self) -> Self {
        self.paging = Some(match self.decode_mapped.is_some() {
            true => &crate::paged::PagingLinks::PAGED_MAPPED,
            false => &crate::paged::PagingLinks::PAGED,
        });
        self
    }

    /// Select checked projection of a two-field window.
    pub const fn with_composite_window(mut self) -> Self {
        self.read_plan = CollectionPlan::decode_served_extended;
        self.window = Some(&WindowLinks::EXTENDED);
        self
    }

    /// Select checked projection and port validation of a served-position window.
    pub const fn with_served_order(mut self) -> Self {
        self.ranked = Some(&Ranked {
            check_window: records::source::Plan::served_window,
            prepare: records::source::Plan::with_served_position,
            convert: |plan, rows| plan.convert(rows),
        });
        self.with_composite_window()
    }

    /// Select the fold, window checks, and store edit for a projected origin order.
    pub const fn with_projected_order(mut self) -> Self {
        self.read_plan = CollectionPlan::decode;
        self.projected = Some(&Projected {
            runner: &ProjectedOrderLinks::PROJECTED,
            interim: EditLink::PROJECTED,
            capture: None,
            check_stamps: notebook_write_stamps,
        });
        self
    }

    /// Capture function selected for this collection's write sites.
    pub(super) const fn capture_fn(self) -> hook::CaptureFn {
        match self.projected {
            Some(links) => match links.capture {
                Some(capture) => capture,
                None => hook::capture::<false>,
            },
            None => hook::capture::<false>,
        }
    }

    /// The entry for a host opening the interim store with these collection links.
    pub fn interim_edit(self) -> Option<EditLink> {
        self.projected.map(|links| links.interim)
    }

    /// Decode the collection envelope with this product's reader. A paged product's reader
    /// keeps the envelope's paging in the plan, so [`Self::select`] pairs the two.
    pub fn decode(
        self,
        envelope: &[u8],
        admission: Admission,
    ) -> Result<CollectionPlan, exact_plan::collection::Error> {
        match self.paging {
            Some(paging) => (paging.read)(envelope, admission).map(|(plan, _)| plan),
            None => (self.read_plan)(envelope, admission),
        }
    }

    /// Pair an admitted plan with its product links, refusing a mismatched selection.
    pub fn select(self, plan: CollectionPlan) -> Result<SelectedCollection, String> {
        self.check(&plan)?;
        Ok(SelectedCollection { plan, links: self })
    }

    /// Whether these links decode a reply's mapped fields.
    pub(crate) const fn has_mapped_decoder(self) -> bool {
        self.decode_mapped.is_some()
    }

    /// Whether a host should select its store's projected-order entries.
    pub const fn has_projected_order(self) -> bool {
        self.projected.is_some()
    }

    /// A development host resolves entries as it loads each admitted plan.
    pub fn for_plan(declaration: &Declaration) -> Self {
        if declaration.has_projected_order() {
            return Self::FLAT.with_projected_order();
        }
        let links = if declaration.has_mapped_fields() {
            Self::FLAT.with_mapped_fields()
        } else {
            Self::FLAT
        };
        if declaration.is_in_served_order() {
            links.with_served_order()
        } else if declaration.has_composite_key() {
            links.with_composite_window()
        } else {
            links
        }
    }

    pub(super) fn check(self, plan: &CollectionPlan) -> Result<(), String> {
        let declaration = plan.declaration();
        let served_order = declaration.is_in_served_order();
        if self.decode_mapped.is_some() != declaration.has_mapped_fields()
            || self.window.is_some() != (declaration.has_composite_key() || served_order)
            || self.ranked.is_some() != served_order
            || self.has_projected_order() != declaration.has_projected_order()
            || match (self.paging, plan.paging()) {
                (None, None) => false,
                (Some(paging), Some(_)) => (paging.mismatched)(self, plan),
                _ => true,
            }
            || self
                .projected
                .is_some_and(|links| links.capture.is_some() != (links.check_stamps)(plan))
        {
            return Err(format!(
                "collection {:?}: regenerate its product links from the admitted plan",
                declaration.name
            ));
        }
        Ok(())
    }
}
