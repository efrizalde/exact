//! Shared input to plan admission. Only a decoder can attest to validation.
use crate::{Plan, PlanError};

pub(crate) enum Lending {
    All(&'static [u8]),
    Pools(&'static [u8]),
}

impl Plan {
    /// This plan's bytes through the decoder of its own surface's hosts
    /// (LLP 1101.003 D9): how a tool that reads a plan of either surface, a
    /// type generator, checks one a caller built.
    pub fn redecode(&self) -> Result<Plan, PlanError> {
        let bytes = self.encode();
        match self.surface.as_str() {
            "terminal" => Plan::decode_terminal(&bytes),
            _ => Plan::decode(&bytes),
        }
    }
}

/// Shared plan reference: `Arc<Plan>` on `std` targets (supporting `ExactApp` multi-window
/// sharing per `LLP 1212.000` D1), `Rc<Plan>` on `no_std` targets.
#[cfg(not(exact_core_no_std))]
pub type PlanRef = alloc::sync::Arc<Plan>;
#[cfg(exact_core_no_std)]
/// Shared plan on targets without atomic reference counting.
pub type PlanRef = alloc::rc::Rc<Plan>;

/// The plan a session holds for as long as it lives, shared by reference count with the
/// engine and the sites built on it. A caller that hands its plan over, or shares it, is
/// not copied; a caller that only lends its plan keeps it, and the session holds a copy.
pub trait IntoPlan {
    /// Obtain the shared plan without a validation guarantee.
    fn into_plan(self) -> PlanRef;

    /// Keep the decoder’s guarantee when this is an immutable input.
    fn into_input(self) -> PlanInput
    where
        Self: Sized,
    {
        PlanInput(self.into_plan(), None)
    }
}

/// A decoded plan keeps its validation mask only while the plan is immutable.
/// Extracting a bare PlanRef loses the proof, even if the caller shares it again.
pub struct PlanInput(PlanRef, Option<u128>);

impl PlanInput {
    /// Decode and validate under exactly the selected format tables.
    pub fn decode<const TABLES: u128>(bytes: &[u8]) -> Result<Self, PlanError> {
        Self::decode_product::<TABLES, true>(bytes)
    }

    /// Keep the validation proof for the product's selected owned decoder.
    pub fn decode_product<const TABLES: u128, const PAGED: bool>(
        bytes: &[u8],
    ) -> Result<Self, PlanError> {
        let plan = Plan::decode_product::<TABLES, PAGED>(bytes)?;
        Ok(Self(PlanRef::new(plan), Some(TABLES)))
    }

    /// Validate a permanent mapping, borrowing node rows, strings, bytecode and data.
    pub fn decode_mapped<const TABLES: u128>(bytes: &'static [u8]) -> Result<Self, PlanError> {
        let plan = Plan::decode_admitted_mapped::<TABLES>(bytes)?;
        Ok(Self(PlanRef::new(plan), Some(TABLES)))
    }

    /// Borrow the shared allocation. A copy-on-write edit detaches the caller.
    pub fn plan(&self) -> &PlanRef {
        &self.0
    }

    /// Lend the plan and its validation guarantee together.
    pub fn view(&self) -> PlanView<'_> {
        PlanView(&self.0, self.1)
    }
}

impl IntoPlan for PlanInput {
    fn into_plan(self) -> PlanRef {
        self.0
    }

    fn into_input(self) -> PlanInput {
        self
    }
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

/// An admission pass can reuse validation only for the same immutable plan
/// and table mask. Page selection also changes instruction operand checks.
pub struct PlanView<'p>(&'p Plan, Option<u128>);

impl<'p> From<&'p Plan> for PlanView<'p> {
    fn from(plan: &'p Plan) -> Self {
        Self(plan, None)
    }
}

impl<'p> PlanView<'p> {
    /// Return the plan after checking all references under the requested mask.
    pub fn validated<const TABLES: u128>(self) -> Result<&'p Plan, PlanError> {
        if self.1 != Some(TABLES) {
            self.0.validate_admitted::<TABLES>()?;
        }
        Ok(self.0)
    }
}
