//! The selected collection envelope (LLP 1172.026.006 §8).
//!
//! A target with the collection port opens the declaration and normalized
//! v6 plan together. A target without the port reads through the declaration
//! and refuses by name, even when the body is absent. The envelope magic and
//! the declared region's guard protect ordinary readers.
//!
//! # Executing a selected action
//!
//! The declaration gives one origin row type, its string key field, its
//! order, and the window's region and estimated row height. Derive the stable
//! collection ID from the app ID and collection name (LLP 1172.026.006 §3).
//!
//! # A served declaration
//!
//! A [`SERVED`] declaration's rows come from a declared source: its
//! [`ServedPart`] names the source's `fetches` row, asked with no arguments.
//! It has no write sites, and its key may be a number, which the store keeps as
//! an exact integer. The part follows the declaration's fields and the
//! envelope is framed under [`SERVED_DIGEST`]; an origin envelope carries
//! neither, so its bytes and digest do not depend on the served form. The
//! reader asks the source when the collection opens, decodes the reply into the
//! row type and replaces the whole collection with its rows in one commit;
//! `pending` holds while the request is out and clears with the window that
//! shows the rows, and a refused reply keeps the rows and sets the failure.
//!
//! Each write placement is an action ID and a byte offset within its body.
//! The offset points to `Unit; Pop` for an unnamed write, `None; Pop` for a
//! named write whose made key is not read later in its block, or
//! `None; BindLocal` for a named `add` whose made key is bound to a local for
//! later expressions in the same action block. Capture the point when execution
//! reaches the first instruction. Calls are expanded at their sites. Branches
//! that jump past a marker capture nothing. The compiler limits each path to
//! eight writes.
//!
//! Run the argument expression with an empty operand stack, the enclosing
//! action's parameters and a copy of the locals at the marker. Slot, derive
//! and status loads see the pre-turn snapshot. Arguments return a keyless
//! record for add, the full row for put, or a string key for remove. Fields
//! follow the declaration's order. A set's argument is a record of the key
//! and the fields it changes, in that order; [`CollectionPlan::set_fields`]
//! gives their numbers in the row. For add, the runner takes a recorded
//! 16-byte draw in execution order and inserts its lowercase hexadecimal key
//! before folding the edit. Check and stage the points in execution order.
//! Admit them as one edit at the accepted turn's commit point.
//!
//! # Presenting status and rows
//!
//! All placements of one named write share its boolean pending slot and
//! optional failure slot. Multiple reached placements of the same authored
//! write participate in the edit with one result. Pending starts false and
//! failure starts none. Pending projects whether any admitted edit from the
//! site awaits outcome. Admission clears failure and adds to the pending
//! set. Reply or reconciliation settles a pending edit. Only the latest
//! attempt sets failure. A covering receipt leaves the pending set alone.
//!
//! The declaration names the collection's opening, usable-current-demand,
//! and optional failure slots. They start true, false and none respectively.
//! Publish their projections after acceptance. Status reads use `LoadSlot`,
//! followed by `None; Ne` for `failed`. Status slots are root session slots.
//!
//! The repeat's subject returns an empty list. Supply the presented window to
//! the repeat identified by the declaration, using its ordinary row and key
//! code. Row handlers see the same projected values as the presented rows.

use crate::bytes::{Reader, Writer, MAX_COUNT};
use crate::{
    table_id, ActionsId, BindingKind, Code, FetchesId, FieldsId, Opcode, Operand, Plan, PlanError,
    RegionKind, RegionsId, SlotsId, Stdlib, StrId, TypeKind, TypesId,
};
use alloc::{
    borrow::ToOwned,
    boxed::Box,
    collections::{BTreeMap as HashMap, BTreeSet as HashSet},
    string::String,
    vec,
    vec::Vec,
};

include!(concat!(env!("OUT_DIR"), "/collection.rs"));

struct OriginOrder {
    field: FieldsId,
    descending: bool,
}

/// Encode the origin's one projection, with ascending key order in its original form.
pub fn encode_origin_order(key: FieldsId, field: FieldsId, descending: bool) -> Vec<u8> {
    if field == key && !descending {
        return vec![KEY_ASCENDING];
    }
    let mut writer = Writer::default();
    OriginOrder { field, descending }.write_fields(&mut writer);
    writer.into_vec()
}

/// The most fields a collection's row holds: every field a `Field`
/// instruction addresses, whose index is a u16. The store's catalog holds
/// more (699,040), so this limit binds.
pub const ROW_FIELDS: usize = 1 << 16;

/// A collection write and the expression that supplies its argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSite {
    /// Action containing the site.
    pub action: ActionsId,
    /// Byte offset of the marker from the start of the action body.
    pub statement_offset: u32,
    /// Operation issued at the site.
    pub operation: Operation,
    /// Whole, independently assembled argument expression in the code pool.
    pub argument: Code,
    /// Arm-independent `option<Failure>` slot shared by placements of the authored write.
    pub result: Option<SlotsId>,
    /// Dedicated pending boolean, paired with `result` on a named write.
    pub pending: Option<SlotsId>,
}

/// What a served declaration adds: source, optional second key, and optional field pointers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedPart {
    /// The source's `fetches` row, asked with no arguments.
    pub source: FetchesId,
    /// Optional second key field for a two-field composite key.
    pub second_key: Option<FieldsId>,
    /// Per-field RFC 6901 JSON Pointers in shape order (`""` = declared name); empty if unused.
    pub field_pointers: Vec<String>,
}

impl ServedPart {
    #[inline]
    fn is_extended(&self, order: &[u8]) -> bool {
        self.second_key.is_some() || !self.field_pointers.is_empty() || order == [SERVED_ORDER]
    }
}

/// Maximum depth of a field pointer, matching the reply reader's container budget.
pub const FIELD_POINTER_DEPTH: usize = 127;

/// A GraphQL reply can check errors while selecting a separate named root member.
pub fn served_graphql_pointer(path: &str) -> bool {
    path.strip_prefix('/')
        .and_then(|path| path.split('/').next())
        .is_some_and(|root| {
            !root.is_empty() && root != "errors" && !root.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Unescaped RFC 6901 tokens of a non-empty pointer starting with `/`, or `None` if invalid.
#[inline]
pub fn parse_field_pointer(p: &str) -> Option<Vec<String>> {
    p.strip_prefix('/')?
        .split('/')
        .enumerate()
        .map(|(i, token)| {
            (i < FIELD_POINTER_DEPTH
                && token
                    .match_indices('~')
                    .all(|(at, _)| matches!(token.as_bytes().get(at + 1), Some(b'0' | b'1'))))
            .then(|| token.replace("~1", "/").replace("~0", "~"))
        })
        .collect()
}

/// The first invalid explicit field pointer or conflict, by field place.
pub fn invalid_field_pointer(plan: &Plan, shape: TypesId, pointers: &[String]) -> Option<usize> {
    let mut paths = Vec::new();
    for (slot, (id, ptr)) in plan.type_(shape).fields.iter().zip(pointers).enumerate() {
        let field = plan.field(id);
        let tokens = if ptr.is_empty() {
            vec![plan.str(field.name).to_owned()]
        } else if let Some(tokens) = parse_field_pointer(ptr) {
            tokens
        } else {
            return Some(slot);
        };
        let kind = row_field(plan, field.ty, true)?.0;
        paths.push((tokens, kind, slot));
    }
    paths.sort_by(|a, b| a.0.cmp(&b.0));
    paths.windows(2).find_map(|pair| {
        let [(a, ak, ai), (b, bk, bi)] = pair else {
            return None;
        };
        ((a == b && ak != bk) || (a.len() < b.len() && b.starts_with(a)))
            .then_some(if pointers[*bi].is_empty() { *ai } else { *bi })
    })
}

/// A collection and its one list region.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// Collection name used in refusals.
    pub name: String,
    /// Record type of a row.
    pub shape: TypesId,
    /// Key field of that record.
    pub key: FieldsId,
    /// Authority ordinal: [`ORIGIN`] or [`SERVED`].
    pub authority: u8,
    /// The order payload. [`KEY_ASCENDING`] uses the original one-byte form.
    pub order: Vec<u8>,
    /// Repeated region under the collection list node.
    pub region: RegionsId,
    /// Estimated row height.
    pub pitch: f64,
    /// Opening status, initialized true.
    pub pending: SlotsId,
    /// Usable window for current demand, initialized false.
    pub current: SlotsId,
    /// Collection failure, initialized to `none`.
    pub failure: SlotsId,
    /// Write placements in compiler order.
    pub sites: WriteSites,
    /// For each field of the row shape, in order, the entity an `Id` field names, else
    /// empty: the plan's types carry an id by its carrier alone.
    pub entities: Vec<String>,
    /// The source a [`SERVED`] declaration's rows come from; none for any other. Written
    /// after the declaration's fields, under [`SERVED_DIGEST`], only when served, so an
    /// origin envelope keeps its bytes.
    pub served: Option<ServedPart>,
}

/// The purpose for which the caller reads an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Open the plan with a collection port.
    Open,
    /// The target has no collection port.
    NoPort,
    /// Attempt an in-place structural edit, update validation or rollback.
    InPlace,
}

/// Why a collection declaration was refused.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Count,
    Name,
    Authority,
    Order,
    Pitch,
    Shape,
    Key,
    Region,
    Action,
    Statement,
    Argument,
    ResultSlot,
    StatusSlot,
    BodyGuard,
    TooLarge,
    NoPort,
    ReplaceWhole,
    SetFields,
    AccountPolicy,
    AccountSource,
    AccountProjection,
    AccountFetch(String),
    Declaration(PlanError),
    Source,
}

/// A malformed wire record or a refusal that identifies the collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Bad framing or invalid v6 body.
    Format(PlanError),
    /// Refusal for a named collection.
    Collection {
        /// The declared name.
        name: String,
        /// The invalid field or unavailable operation.
        reason: Refusal,
    },
    /// The product did not select the reader for this collection's declaration.
    ProductLinks {
        /// The name read before the refusal.
        name: String,
    },
}

impl From<PlanError> for Error {
    fn from(error: PlanError) -> Self {
        Self::Format(error)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (name, reason) = match self {
            Self::Format(error) => return error.fmt(f),
            Self::ProductLinks { name } => {
                return write!(
                    f,
                    "collection {name:?}: regenerate its product links from the admitted plan"
                )
            }
            Self::Collection { name, reason } => (name, reason),
        };
        let fix = match reason {
            Refusal::Count => "declare exactly one collection",
            Refusal::Name => "supply a nonempty collection name within the wire limit",
            Refusal::Authority => {
                "use origin authority, or served authority with its source and no writes"
            }
            Refusal::Order => {
                "use `order (field asc)` or `order (field desc)` with one required string or number field on an origin. Use ascending key on a served collection, or `order served` to keep reply order"
            }
            Refusal::Pitch => "use the list's finite positive literal estimated item height",
            Refusal::Shape => "reference a record type in the plan",
            Refusal::Key => {
                "reference an unrestricted string field of the collection record (a served collection's may be a number)"
            }
            Refusal::Region => {
                "reference a repeated region in the same arm as its parent list with virtualized=true"
            }
            Refusal::Action => "reference an action in the plan",
            Refusal::Statement => "supply a distinct write marker within the action body",
            Refusal::Argument => "reference a whole argument expression in the code pool",
            Refusal::ResultSlot => "bind a named write to a dedicated root pending and option<Failure> pair",
            Refusal::StatusSlot => "bind collection status to dedicated root opening, current and option<Failure> slots",
            Refusal::BodyGuard => "re-encode the collection operation with its declaration",
            Refusal::TooLarge => "reduce the declaration or inner plan to fit the envelope",
            Refusal::NoPort => "select a target with a collection port",
            Refusal::ReplaceWhole => "replace the whole collection plan",
            Refusal::AccountPolicy => "use `partition account keep-sealed`",
            Refusal::AccountSource => "declare `resource account = exactAccount() as shape Account` in the root component",
            Refusal::AccountProjection => "give `exactAccount()` a record containing only its public string fields: state, subject and error",
            Refusal::AccountFetch(source) => {
                return write!(f, "collection {name:?}: remove the HTTP source declaration for the host account source `{source}`");
            }
            Refusal::Source => {
                "reference the request of a declared source that answers a list of the collection's rows"
            }
            Refusal::SetFields => {
                "build a set's argument as a record of the key, then one or more other fields of the row in ascending order"
            }
            Refusal::Declaration(error) => {
                return write!(
                    f,
                    "collection {name:?}: re-encode the declaration ({error})"
                );
            }
        };
        write!(f, "collection {name:?}: {fix}")
    }
}

impl core::error::Error for Error {}

/// The repeat key of a window over a two-field key, which no two rows share: the first
/// field's text with its length and `:` before it, then `:` and the second field's text. The
/// compiler emits it and admission compares a window's key with it. `load` pushes part 0 or
/// 1's value and answers whether it is text; a part that is not is made text.
pub fn composite_key<E>(
    asm: &mut crate::asm::Asm,
    colon: StrId,
    mut load: impl FnMut(&mut crate::asm::Asm, usize) -> Result<bool, E>,
) -> Result<(), E> {
    load(asm, 0)?;
    asm.call(Stdlib::ToString)
        .call(Stdlib::Length)
        .call(Stdlib::ToString)
        .str(colon)
        .simple(Opcode::Concat);
    for part in 0..2 {
        if !load(asm, part)? {
            asm.call(Stdlib::ToString);
        }
        asm.simple(Opcode::Concat);
        if part == 0 {
            asm.str(colon).simple(Opcode::Concat);
        }
    }
    Ok(())
}

fn named(name: &str, reason: Refusal) -> Error {
    Error::Collection {
        name: name.to_owned(),
        reason,
    }
}

/// A validated collection declaration and its inner plan.
#[derive(Debug)]
pub struct CollectionPlan {
    plan: Plan,
    declaration: Declaration,
    account: Option<AccountPartition>,
    projected: Option<(FieldsId, bool)>,
    /// The next-page settings of a paged envelope, which only its reader sets.
    paging: Option<Box<Paging>>,
    /// Whether the inner plan's resources need account classification, once
    /// asked ([`CollectionPlan::needs_account_classification`]).
    classification: Classification,
    #[cfg(feature = "account-work")]
    account_work: AccountFrameWork,
}

impl PartialEq for CollectionPlan {
    fn eq(&self, other: &Self) -> bool {
        self.plan == other.plan
            && self.declaration == other.declaration
            && self.account == other.account
            && self.paging == other.paging
    }
}

/// Product entries checked against a collection plan before its writer opens.
pub trait SelectCollection {
    /// What the engine opens with, carrying the plan used to build the catalog.
    type Checked: core::borrow::Borrow<CollectionPlan>;

    /// Check the product's entries against the plan, retaining the checked selection.
    fn select(self, plan: CollectionPlan) -> Result<Self::Checked, String>;
}

impl CollectionPlan {
    /// Validate and encode a plan, retaining the normalized plan and declaration.
    #[inline]
    pub fn from_plan(plan: Plan, declaration: Declaration) -> Result<(Self, Vec<u8>), Error> {
        let bytes = Self::encode(&plan, core::slice::from_ref(&declaration))?;
        let projected = declaration.projected_order();
        Ok((
            Self {
                plan,
                declaration,
                account: None,
                projected,
                paging: None,
                classification: Classification::default(),
                #[cfg(feature = "account-work")]
                account_work: AccountFrameWork::default(),
            },
            bytes,
        ))
    }

    /// Encode one collection around a running GUI plan.
    #[inline]
    pub fn encode(plan: &Plan, declarations: &[Declaration]) -> Result<Vec<u8>, Error> {
        Self::encode_with(plan, declarations, set_check())
    }

    fn encode_with(
        plan: &Plan,
        declarations: &[Declaration],
        sets: SetCheck,
    ) -> Result<Vec<u8>, Error> {
        let first = declarations.first().ok_or(PlanError::BadCount(0))?;
        if declarations.len() != 1 {
            return Err(named(&first.name, Refusal::Count));
        }
        #[cfg(feature = "account-work")]
        first.sites.charge_encode();
        first.validate::<true>()?;
        if !plan.snapshot_entry.is_empty() {
            return Err(PlanError::WrongEntry.into());
        }
        if plan.surface == "terminal" {
            return Err(PlanError::WrongSurface {
                plan: "terminal".into(),
                host: "gui",
            }
            .into());
        }
        let mut body = plan.encode();
        let wire = Body::read(&body)?;
        let at = wire.check::<true, true>(first, RegionKind::Each as u8)?;
        plan.validate()?;
        first.check_decoded::<true>(plan, wire.code, sets)?;
        body[at] = COLLECTION_EACH;

        let mut block = Writer::default();
        block.u8(1);
        block.string(&first.name);
        first.write_fields(&mut block);
        let digest = match &first.served {
            Some(part) => {
                let extended = part.is_extended(&first.order);
                part.write_fields(&mut block, extended);
                if extended {
                    SERVED_EXTENDED_DIGEST
                } else {
                    SERVED_DIGEST
                }
            }
            None if first.order != [KEY_ASCENDING] => ORIGIN_ORDER_DIGEST,
            None => DIGEST,
        };
        let mut envelope = Writer::default();
        envelope.bytes(MAGIC);
        envelope.u64(digest);
        for part in [block.into_vec(), body] {
            envelope
                .u32(u32::try_from(part.len()).map_err(|_| named(&first.name, Refusal::TooLarge))?);
            envelope.bytes(&part);
        }
        Ok(envelope.into_vec())
    }

    /// Read an origin (including projected order) or flat served envelope: the declaration before admitting or decoding
    /// the body. An envelope that declares a served form (a mapped field, a two-field key or
    /// `order served`) is refused by name: [`CollectionPlan::decode_extended`] reads it, and
    /// a product links that reader only through the collection links its build emitted.
    #[inline]
    pub fn decode(bytes: &[u8], admission: Admission) -> Result<Self, Error> {
        Self::decode_product::<false, true, { crate::code_pool::PAGING_AVAILABLE }>(
            bytes, admission,
        )
    }

    /// [`CollectionPlan::decode`] of any envelope, a served form's included.
    pub fn decode_extended(bytes: &[u8], admission: Admission) -> Result<Self, Error> {
        Self::decode_product::<true, true, { crate::code_pool::PAGING_AVAILABLE }>(bytes, admission)
    }

    /// Read an ascending-key origin or flat served envelope.
    pub fn decode_flat(bytes: &[u8], admission: Admission) -> Result<Self, Error> {
        Self::decode_product::<false, false, { crate::code_pool::PAGING_AVAILABLE }>(
            bytes, admission,
        )
    }

    /// Read any served form without selecting projected origin order.
    pub fn decode_served_extended(bytes: &[u8], admission: Admission) -> Result<Self, Error> {
        Self::decode_product::<true, false, { crate::code_pool::PAGING_AVAILABLE }>(
            bytes, admission,
        )
    }

    /// Decode a collection with the reader and owned code storage selected by its links.
    pub fn decode_product<const EXTENDED: bool, const PROJECTED: bool, const PAGED: bool>(
        bytes: &[u8],
        admission: Admission,
    ) -> Result<Self, Error> {
        let sets = set_check();
        let mut reader = Reader::new(bytes);
        if reader.bytes(4)? != MAGIC {
            return Err(PlanError::BadMagic.into());
        }
        let digest = reader.u64()?;
        if !matches!(
            digest,
            DIGEST | ORIGIN_ORDER_DIGEST | SERVED_DIGEST | SERVED_EXTENDED_DIGEST
        ) {
            return Err(PlanError::FormatDigestMismatch {
                expected: DIGEST,
                actual: digest,
            }
            .into());
        }
        let len = reader.u32()? as usize;
        let declaration =
            Declaration::read_block::<EXTENDED, PROJECTED>(reader.bytes(len)?, digest)?;
        match admission {
            Admission::Open => {}
            Admission::NoPort => return Err(named(&declaration.name, Refusal::NoPort)),
            Admission::InPlace => return Err(named(&declaration.name, Refusal::ReplaceWhole)),
        }
        let len = reader.u32()? as usize;
        let body = reader.bytes(len)?;
        if !reader.is_empty() {
            return Err(PlanError::TrailingBytes(reader.remaining()).into());
        }
        let wire = Body::read(body)?;
        let at = wire.check::<EXTENDED, PROJECTED>(&declaration, COLLECTION_EACH)?;
        let mut ordinary = body.to_vec();
        ordinary[at] = RegionKind::Each as u8;
        // A collection body is lowered with components inline: admit BASE_MASK only (`LLP 1248` D4).
        let plan = Plan::decode_product::<{ table_id::BASE_MASK }, PAGED>(&ordinary)?;
        declaration.check_decoded::<EXTENDED>(&plan, wire.code, sets)?;
        let projected = if PROJECTED {
            declaration.projected_order()
        } else {
            None
        };
        Ok(Self {
            plan,
            declaration,
            account: None,
            projected,
            paging: None,
            classification: Classification::default(),
            #[cfg(feature = "account-work")]
            account_work: AccountFrameWork::default(),
        })
    }

    /// Consume the collection and take its validated inner plan.
    pub fn into_plan(self) -> Plan {
        self.plan
    }

    /// Borrow the validated inner plan. The collection region has the
    /// ordinary `Each` kind here. Route it by the declaration's region ID.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Borrow the validated declaration.
    pub fn declaration(&self) -> &Declaration {
        &self.declaration
    }

    /// The projected order read by the selected envelope reader.
    pub fn projected_order(&self) -> Option<(FieldsId, bool)> {
        self.projected
    }

    /// The next-page settings a paged envelope carries; none for any other form.
    pub fn paging(&self) -> Option<&Paging> {
        self.paging.as_deref()
    }

    /// Partition policy retained by an admitted account envelope.
    pub fn account_partition(&self) -> Option<AccountPartition> {
        self.account
    }

    /// The numbers in the row, ascending, of the fields a `Set` site changes,
    /// or `None` for another operation. Its argument builds a record of the
    /// key, then these fields.
    /// Admission proves the numbers and the draft's declared field types, not
    /// the kinds of the values the argument packs, so the caller checks each
    /// value as it checks a put's row.
    #[inline]
    pub fn set_fields(&self, site: &WriteSite) -> Option<Vec<u32>> {
        (site.operation == Operation::Set)
            .then(|| self.declaration.set_fields(&self.plan, site, &mut 0).ok())
            .flatten()
    }

    /// The write sites admission's pass over the arguments visits. For a
    /// counted check only.
    #[doc(hidden)]
    #[inline]
    pub fn argument_site_visits(&self) -> u32 {
        self.argument_visits().0
    }

    /// The code-pool instructions admission's pass over the arguments reads,
    /// the set checks' among them. For a counted check only.
    #[doc(hidden)]
    #[inline]
    pub fn argument_instruction_visits(&self) -> u32 {
        self.argument_visits().1
    }

    /// The instructions one set check of `site`'s argument reads. For a
    /// counted check only.
    #[doc(hidden)]
    #[inline]
    pub fn set_check_instruction_visits(&self, site: &WriteSite) -> u32 {
        let mut visits = 0;
        let _ = self.declaration.set_fields(&self.plan, site, &mut visits);
        visits
    }

    #[inline]
    fn argument_visits(&self) -> (u32, u32) {
        self.declaration
            .check_arguments(&self.plan, &self.plan.code.contiguous(), set_check())
            .expect("an admitted plan admits its arguments again")
    }
}

impl Declaration {
    /// Whether an origin uses the projected order encoding.
    pub fn has_projected_order(&self) -> bool {
        self.authority == ORIGIN && self.order != [KEY_ASCENDING]
    }

    /// The origin's non-default order, if declared and admitted.
    #[inline]
    pub fn projected_order(&self) -> Option<(FieldsId, bool)> {
        if !self.has_projected_order() {
            return None;
        }
        let mut reader = Reader::new(&self.order);
        let OriginOrder { field, descending } = OriginOrder::read_fields(&mut reader).ok()?;
        (reader.is_empty() && (field != self.key || descending)).then_some((field, descending))
    }

    /// Whether this plan selects the mapped reply decoder.
    pub fn has_mapped_fields(&self) -> bool {
        self.served
            .as_ref()
            .is_some_and(|part| !part.field_pointers.is_empty())
    }

    /// Whether this plan uses a two-field identity.
    pub fn has_composite_key(&self) -> bool {
        self.served
            .as_ref()
            .is_some_and(|part| part.second_key.is_some())
    }

    /// Whether this plan takes its window in stored reply order.
    pub fn is_in_served_order(&self) -> bool {
        self.order == [SERVED_ORDER]
    }

    fn read_block<const EXTENDED: bool, const PROJECTED: bool>(
        bytes: &[u8],
        digest: u64,
    ) -> Result<Self, Error> {
        let mut reader = Reader::new(bytes);
        let count = reader.u8()?;
        if count == 0 {
            return Err(PlanError::BadCount(0).into());
        }
        let name = reader.str()?;
        if (!PROJECTED && digest == ORIGIN_ORDER_DIGEST)
            || (!EXTENDED && digest == SERVED_EXTENDED_DIGEST)
        {
            return Err(Error::ProductLinks { name: name.into() });
        }
        if count != 1 {
            return Err(named(name, Refusal::Count));
        }
        let mut declaration = Self::read_fields(&mut reader, name, None)
            .map_err(|error| named(name, Refusal::Declaration(error)))?;
        let extended = EXTENDED && digest == SERVED_EXTENDED_DIGEST;
        if digest == SERVED_DIGEST || extended {
            let part = ServedPart::read_fields::<EXTENDED>(&mut reader, extended)
                .map_err(|error| named(name, Refusal::Declaration(error)))?;
            if extended != part.is_extended(&declaration.order) {
                return Err(named(name, Refusal::Authority));
            }
            declaration.served = Some(part);
        }
        if !reader.is_empty() {
            return Err(named(
                name,
                Refusal::Declaration(PlanError::TrailingBytes(reader.remaining())),
            ));
        }
        declaration.validate::<PROJECTED>()?;
        if matches!(digest, DIGEST | ORIGIN_ORDER_DIGEST)
            && (digest == ORIGIN_ORDER_DIGEST) != (declaration.order != [KEY_ASCENDING])
        {
            return Err(named(name, Refusal::Order));
        }
        Ok(declaration)
    }

    fn validate<const PROJECTED: bool>(&self) -> Result<(), Error> {
        let bad = |reason| named(&self.name, reason);
        if self.name.is_empty() || self.name.len() > MAX_COUNT {
            return Err(bad(Refusal::Name));
        }
        match (self.authority, &self.served) {
            (ORIGIN, None) => {}
            (SERVED, Some(part)) if self.sites.is_empty() => {
                let ptrs = &part.field_pointers;
                if ptrs.len() > ROW_FIELDS || ptrs.iter().any(|p| p.len() > MAX_COUNT) {
                    return Err(bad(Refusal::TooLarge));
                }
                if !ptrs.is_empty() && ptrs.iter().all(String::is_empty) {
                    return Err(bad(Refusal::Source));
                }
            }
            _ => return Err(bad(Refusal::Authority)),
        }
        if self.order != [KEY_ASCENDING]
            && !(self.authority == SERVED && self.is_in_served_order())
            && (!PROJECTED || self.projected_order().is_none())
        {
            return Err(bad(Refusal::Order));
        }
        if !self.pitch.is_finite() || self.pitch <= 0.0 {
            return Err(bad(Refusal::Pitch));
        }
        let entity = |name: &String| name.len() > MAX_COUNT;
        if self.sites.len() > MAX_COUNT
            || self.entities.len() > ROW_FIELDS
            || self.entities.iter().any(entity)
        {
            return Err(bad(Refusal::TooLarge));
        }
        Ok(())
    }

    fn check_decoded<const EXTENDED: bool>(
        &self,
        plan: &Plan,
        wire_code: &[u8],
        sets: SetCheck,
    ) -> Result<(), Error> {
        let region = || named(&self.name, Refusal::Region);
        let repeat = plan.region(self.region);
        let list = plan.node(repeat.parent.ok_or_else(region)?);
        let mut virtualized = false;
        let mut matching_pitch = false;
        for binding in list.bindings.iter().map(|id| plan.binding(id)) {
            if binding.kind != BindingKind::Prop {
                continue;
            }
            let code = plan.code_at(binding.expr);
            match binding.id {
                VIRTUALIZED_PROP => {
                    virtualized = code == [Opcode::Bool as u8, 1, Opcode::Return as u8];
                }
                ESTIMATED_ITEM_HEIGHT_PROP => {
                    matching_pitch = matches!(&*code, [op, bytes @ .., ret]
                        if *op == Opcode::Number as u8 && *ret == Opcode::Return as u8
                            && bytes == self.pitch.to_le_bytes());
                }
                _ => {}
            }
        }
        if !virtualized || repeat.arm != list.arm {
            return Err(region());
        }
        if !matching_pitch {
            return Err(named(&self.name, Refusal::Pitch));
        }

        let fields_start = plan.type_(self.shape).fields.start;
        let key_index = u16::try_from(self.key.0 - fields_start).map_err(|_| region())?;
        let mut key = crate::asm::Asm::new();
        if let Some(second) = self
            .served
            .as_ref()
            .and_then(|part| part.second_key)
            .filter(|_| EXTENDED)
        {
            let second_index = u16::try_from(second.0 - fields_start).map_err(|_| region())?;
            let colon = StrId(
                plan.strings
                    .iter()
                    .position(|s| s == ":")
                    .ok_or_else(region)? as u32,
            );
            let parts = [(self.key, key_index), (second, second_index)];
            composite_key::<()>(&mut key, colon, |asm, part| {
                let (id, index) = parts[part];
                asm.load_item(0).field(index);
                Ok(plan.type_(plan.field(id).ty).kind == TypeKind::String)
            })
            .map_err(|()| region())?;
        } else {
            key.load_item(0).field(key_index);
        }
        let mut subject = crate::asm::Asm::new();
        subject.list(0);
        if plan.code_at(repeat.subject) != subject.finish()
            || plan.code_at(repeat.key) != key.finish()
        {
            return Err(region());
        }

        let statement = || named(&self.name, Refusal::Statement);
        let mut previous = None;
        for action_sites in self.sites.chunk_by(|a, b| a.action == b.action) {
            let action = action_sites[0].action;
            if previous.is_some_and(|id| action.0 <= id) {
                return Err(statement());
            }
            previous = Some(action.0);
            let body = plan.code_at(plan.action(action).body);
            let mut code = Reader::new(&body);
            // A marker inside an inline callback body would run with the callback in
            // progress; one at the body's end runs after it.
            let mut callback_end = 0;
            for site in action_sites {
                let offset = site.statement_offset as usize;
                while code.position() < offset {
                    let (op, target) = instruction(&mut code, &mut 0).ok_or_else(statement)?;
                    if matches!(op, Opcode::Map | Opcode::Filter) {
                        callback_end = callback_end.max(target.unwrap_or(0) as usize);
                    }
                }
                if code.position() != offset || offset < callback_end {
                    return Err(statement());
                }
                let has_result = match instruction(&mut code, &mut 0).map(|(op, _)| op) {
                    Some(Opcode::Unit) => false,
                    Some(Opcode::None) => true,
                    _ => return Err(statement()),
                };
                match instruction(&mut code, &mut 0).map(|(op, _)| op) {
                    Some(Opcode::Pop) => {}
                    Some(Opcode::BindLocal) if has_result && site.operation == Operation::Add => {}
                    _ => return Err(statement()),
                }
                if has_result != site.result.is_some() {
                    return Err(named(&self.name, Refusal::ResultSlot));
                }
            }
        }

        self.check_arguments(plan, wire_code, sets)?;

        if !is_bool_slot(plan, self.pending, true)
            || !is_bool_slot(plan, self.current, false)
            || !is_outcome_slot(plan, self.failure)
        {
            return Err(named(&self.name, Refusal::StatusSlot));
        }
        for site in &self.sites {
            if let (Some(result), Some(pending)) = (site.result, site.pending) {
                if !is_outcome_slot(plan, result) || !is_bool_slot(plan, pending, false) {
                    return Err(named(&self.name, Refusal::ResultSlot));
                }
            }
        }
        if self.entities.len() != plan.type_(self.shape).fields.len as usize {
            return Err(named(&self.name, Refusal::Shape));
        }
        let served = self.served.is_some();
        let fields = plan.type_(self.shape).fields;
        if (fields.iter()).any(|id| row_field(plan, plan.field(id).ty, served).is_none()) {
            return Err(named(&self.name, Refusal::Shape));
        }
        if let Some(part) = &self.served {
            // The source answers a list of the collection's rows, and nothing else, and its
            // name names this one request: no other fetch row shares it.
            let bad_source = || named(&self.name, Refusal::Source);
            let fetch = plan
                .fetches
                .get(part.source.0 as usize)
                .ok_or_else(bad_source)?;
            if plan.str(fetch.body) == "graphql" && !served_graphql_pointer(plan.str(fetch.pointer))
            {
                return Err(bad_source());
            }
            let source = plan.sources.get(fetch.source.0 as usize);
            let answers = source.and_then(|source| plan.types.get(source.ty.0 as usize));
            if !answers.is_some_and(|ty| ty.kind == TypeKind::List && ty.elem == Some(self.shape)) {
                return Err(named(&self.name, Refusal::Source));
            }
            let name = source.map(|source| plan.str(source.name));
            let named_alike = (plan.fetches.iter())
                .filter_map(|fetch| plan.sources.get(fetch.source.0 as usize))
                .filter(|other| Some(plan.str(other.name)) == name)
                .count();
            if named_alike != 1 {
                return Err(named(&self.name, Refusal::Source));
            }
            let pointers = &part.field_pointers;
            if EXTENDED
                && !pointers.is_empty()
                && (pointers.len() != fields.len as usize
                    || invalid_field_pointer(plan, self.shape, pointers).is_some())
            {
                return Err(bad_source());
            }
        }
        Ok(())
    }
}

impl Declaration {
    // The pass over the write sites' arguments. It returns the sites it
    // visited and the instructions it read (the pool walk, the framing check
    // of each argument and each distinct set argument's check: three walks),
    // which the counted checks read; a caller that admits drops the counts.
    fn check_arguments(
        &self,
        plan: &Plan,
        wire_code: &[u8],
        sets: SetCheck,
    ) -> Result<(u32, u32), Error> {
        let (mut visits, mut instructions) = (0, 0);
        let argument = || named(&self.name, Refusal::Argument);
        let mut args = HashMap::new();
        let mut last = 0;
        for site in &self.sites {
            visits += 1;
            let code = site.argument;
            if args
                .insert(code.offset, code)
                .is_some_and(|old| old != code)
            {
                return Err(argument());
            }
            last = last.max(code.offset);
        }
        // The arguments whose value is decided as a scalar.
        let mut scalars = HashMap::new();
        // The envelope still owns the validated bytes while we check unit boundaries.
        let mut pool = Reader::new(wire_code);
        let mut code_reader = crate::code_pool::CodeReader::Flat(wire_code);
        while !args.is_empty() && pool.position() <= last as usize {
            let expected = args.remove(&(pool.position() as u32));
            let before = instructions;
            let (len, scalar) = read_unit(&mut pool, &mut instructions).ok_or_else(argument)?;
            if let Some(code) = expected {
                // An empty action can be just Return. An argument leaves a value.
                if code.len == 1 || len != code.len as usize {
                    return Err(argument());
                }
                plan.check_code_in(&mut code_reader, code)
                    .map_err(|_| argument())?;
                // The framing check walks the unit's instructions a second time.
                instructions += instructions - before;
                if scalar {
                    scalars.insert(code.offset, code);
                }
            }
        }
        if !args.is_empty() {
            return Err(argument());
        }
        // A set's argument is read as its draft before any other shape, once
        // however many set sites share it: the check reads only the argument.
        let mut drafts = HashMap::new();
        for site in &self.sites {
            visits += 1;
            let code = site.argument;
            if site.operation == Operation::Set && drafts.insert(code.offset, code).is_none() {
                sets(self, plan, site, &mut instructions)?;
            }
        }
        // A row argument whose value is decided as a scalar can never be a row.
        for site in &self.sites {
            visits += 1;
            if site.operation != Operation::Remove && scalars.contains_key(&site.argument.offset) {
                return Err(argument());
            }
        }
        Ok((visits, instructions))
    }
}

/// The check of one `Set` site's argument, handed to the shared decode and encode
/// bodies by the public entry points. Those are inlined into their callers, so the
/// check and what it uses are compiled only into a crate that admits a collection.
type SetCheck = fn(&Declaration, &Plan, &WriteSite, &mut u32) -> Result<(), Error>;

#[inline]
fn set_check() -> SetCheck {
    |declaration, plan, site, visits| declaration.set_fields(plan, site, visits).map(drop)
}

impl Declaration {
    // A draft of the row itself holds the row's places: it changes every field
    // after the key, which leads. Another draft names the key, then fields of
    // the row by name and type, each after the one before it in the row; a
    // name then identifies one field only in a row whose names are distinct.
    #[inline]
    fn set_fields(
        &self,
        plan: &Plan,
        site: &WriteSite,
        visits: &mut u32,
    ) -> Result<Vec<u32>, Error> {
        let bad = || named(&self.name, Refusal::SetFields);
        // A site from another plan can name code outside this one.
        let code = plan.code.range(site.argument).ok_or_else(bad)?;
        let ty = built_record(&code, visits).ok_or_else(bad)?;
        let draft = plan
            .types
            .get(ty.0 as usize)
            .filter(|ty| ty.kind == TypeKind::Record)
            .ok_or_else(bad)?;
        let shape = plan.type_(self.shape).fields;
        if ty == self.shape {
            return (self.key.0 == shape.start && shape.len > 1)
                .then(|| (1..shape.len).collect())
                .ok_or_else(bad);
        }
        let name = |id: FieldsId| plan.str(plan.field(id).name);
        let mut names = HashSet::new();
        if !shape.iter().all(|id| names.insert(name(id))) {
            return Err(bad());
        }
        let same =
            |a: FieldsId, b: FieldsId| plan.field(a).ty == plan.field(b).ty && name(a) == name(b);
        let mut fields = draft.fields.iter();
        if !fields.next().is_some_and(|first| same(first, self.key)) {
            return Err(bad());
        }
        let mut rest = shape.iter();
        let mut numbers = Vec::new();
        for field in fields {
            let id = rest.find(|&id| same(id, field)).ok_or_else(bad)?;
            if id == self.key {
                return Err(bad());
            }
            numbers.push(id.0 - shape.start);
        }
        if numbers.is_empty() {
            return Err(bad());
        }
        Ok(numbers)
    }
}

/// The record type a unit builds last: `Record` comes just before its final
/// `Return`, and no branch or earlier `Return` passes it.
#[inline]
fn built_record(code: &[u8], visits: &mut u32) -> Option<TypesId> {
    let mut reader = Reader::new(code);
    let (mut furthest, mut returned, mut last) = (0, false, None);
    loop {
        let pc = reader.position();
        let (op, target) = instruction(&mut reader, visits)?;
        furthest = furthest.max(target.unwrap_or(0) as usize);
        if op == Opcode::Return && pc >= furthest {
            let (at, ty) = last?;
            return (!returned && furthest <= at).then_some(ty);
        }
        returned |= op == Opcode::Return;
        last = (op == Opcode::Record).then(|| (pc, TypesId(word(code, pc + 1))));
    }
}

// Use the ordinary validator's generated opcode layouts to find boundaries.
// `visits` counts the instructions read, for the counted checks.
fn instruction(reader: &mut Reader<'_>, visits: &mut u32) -> Option<(Opcode, Option<u32>)> {
    *visits += 1;
    let op = Opcode::from_wire(reader.u8().ok()?)?;
    let mut target = None;
    for operand in op.operands() {
        let width = match operand {
            Operand::U8 | Operand::Enum(_) => 1,
            Operand::U16 => 2,
            Operand::U32
                if matches!(
                    op,
                    Opcode::Jump
                        | Opcode::JumpIfFalse
                        | Opcode::JumpIfNone
                        | Opcode::Map
                        | Opcode::Filter
                ) =>
            {
                target = Some(reader.u32().ok()?);
                continue;
            }
            Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
            Operand::F64 => 8,
        };
        reader.bytes(width).ok()?;
    }
    Some((op, target))
}

/// A unit's length, and whether its value is a scalar constant decided from its last
/// instructions: the one before its final `Return` pushes a constant, no `Return` comes
/// earlier, and no branch lands on the final one.
fn read_unit(reader: &mut Reader<'_>, visits: &mut u32) -> Option<(usize, bool)> {
    let start = reader.position();
    let mut furthest_target = 0;
    let (mut last, mut returned) = (None, false);
    loop {
        let pc = reader.position() - start;
        let (op, target) = instruction(reader, visits)?;
        if let Some(target) = target {
            furthest_target = furthest_target.max(target as usize);
        }
        // A branch or inline body can carry the unit past an earlier Return.
        if op == Opcode::Return && pc >= furthest_target {
            let constant = matches!(
                last,
                Some(Opcode::Number | Opcode::Bool | Opcode::Str | Opcode::Unit)
            );
            let scalar = constant && !returned && furthest_target < pc;
            return Some((reader.position() - start, scalar));
        }
        returned |= op == Opcode::Return;
        last = Some(op);
    }
}

/// A collection row field's scalar kind, and whether it is an option of it: a string, a
/// number or a bool, or in a served collection's row an option of one; any other kind is
/// none. The one rule the plan's check and the engine that opens the rows apply.
pub fn row_field(plan: &Plan, ty: TypesId, served: bool) -> Option<(TypeKind, bool)> {
    let scalar = |ty: TypesId| {
        let kind = plan.types.get(ty.0 as usize)?.kind;
        matches!(kind, TypeKind::String | TypeKind::Number | TypeKind::Bool).then_some(kind)
    };
    if let Some(kind) = scalar(ty) {
        return Some((kind, false));
    }
    let row = plan.types.get(ty.0 as usize)?;
    let inner = row
        .elem
        .filter(|_| served && row.kind == TypeKind::Option)?;
    Some((scalar(inner)?, true))
}

fn is_bool_slot(plan: &Plan, id: SlotsId, initial: bool) -> bool {
    let slot = plan.slot(id);
    !slot.persist
        && !slot.late
        && plan.type_(slot.ty).kind == TypeKind::Bool
        && plan.code_at(slot.init) == [Opcode::Bool as u8, u8::from(initial), Opcode::Return as u8]
}

fn is_outcome_slot(plan: &Plan, id: SlotsId) -> bool {
    let slot = plan.slot(id);
    if slot.persist
        || slot.late
        || plan.code_at(slot.init) != [Opcode::None as u8, Opcode::Return as u8]
    {
        return false;
    }
    let option = plan.type_(slot.ty);
    let Some(failure) = option.elem.map(|id| plan.type_(id)) else {
        return false;
    };
    option.kind == TypeKind::Option
        && failure.kind == TypeKind::Record
        && plan.str(failure.name) == "Failure"
        && failure.fields.len == 3
        && failure
            .fields
            .iter()
            .zip(["code", "message", "reason"])
            .all(|(id, name)| {
                let field = plan.field(id);
                let ty = plan.type_(field.ty);
                plan.str(field.name) == name && ty.kind == TypeKind::String && ty.fields.len == 0
            })
}

fn read_sites(reader: &mut Reader<'_>) -> Result<WriteSites, PlanError> {
    let count = reader.count()?;
    if count > reader.remaining() / SITE_WIDTH {
        return Err(PlanError::BadCount(count as u32));
    }
    let mut sites = Vec::with_capacity(count);
    for _ in 0..count {
        sites.push(WriteSite::read_fields(reader)?);
    }
    Ok(sites.into())
}

mod account;
mod body;
mod paging;
#[cfg(feature = "account-work")]
mod write_sites;
pub use account::*;
use body::Body;
pub use paging::*;
#[cfg(feature = "account-work")]
pub use write_sites::WriteSites;

fn word(row: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(row[offset..offset + 4].try_into().unwrap())
}

/// Whether an admitted plan selects Notebook's increasing write stamps.
pub fn notebook_write_stamps(opened: &CollectionPlan) -> bool {
    let plan = opened.plan();
    let declaration = opened.declaration();
    let Some((field, true)) = declaration.projected_order() else {
        return false;
    };
    let field = plan.field(field);
    plan.app_id == "com.exact.notebook"
        && declaration.name == "notes"
        && declaration.authority == ORIGIN
        && plan.str(field.name) == "updatedAt"
        && row_field(plan, field.ty, false) == Some((TypeKind::Number, false))
        && !declaration.sites.is_empty()
        && declaration
            .sites
            .iter()
            .all(|site| matches!(site.operation, Operation::Add | Operation::Put))
        && plan
            .resources
            .iter()
            .any(|row| plan.str(row.source) == "exactTime")
}

/// The write sites in a collection declaration.
#[cfg(not(feature = "account-work"))]
pub type WriteSites = Vec<WriteSite>;
