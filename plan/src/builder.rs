//! Builds a plan row by row: string interning, code and data pools, and typed
//! row insertion returning validated ids.
//!
//! The compiler's lowering and the hand-built test plans both go through
//! this, so a plan is constructed in exactly one way and `Plan::validate`
//! is the one gate before encoding.

use crate::asm::Asm;
use crate::generated::*;
use crate::value::Value;
use crate::{Bytes, Code, Plan, PlanError, StrId};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

mod runs;
use runs::Runs;

/// One face of a declared family, as [`PlanBuilder::font_family`] takes it:
/// `@font-face`'s descriptors (LLP 1019 D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face<'a> {
    /// App-relative TTF/OTF source.
    pub source: &'a str,
    /// CSS weights, low and high; one weight is both.
    pub weight: [u16; 2],
    /// Widths in tenths of a percent, low and high; `[1000, 1000]` is normal.
    pub stretch: [u16; 2],
    /// Italic, rather than normal.
    pub italic: bool,
}

/// A plan under construction.
#[derive(Debug, Default)]
pub struct PlanBuilder {
    plan: Plan,
    interned: HashMap<String, StrId, BuildHasherDefault<BodyHasher>>,
    /// Every code body appended so far, by content: an identical body is
    /// shared. Each reference is validated on its own (`check_code`), so a
    /// shared body is indistinguishable from a copy to every reader.
    bodies: HashMap<Vec<u8>, Code, BuildHasherDefault<BodyHasher>>,
    /// The design's values (`theme` rows' and slices'), interned at
    /// [`finish`](Self::finish) after bytecode strings, so a value-only edit
    /// keeps bytecode string ids stable. [`Plan::structure`] sorts the retained
    /// strings and remaps their references, including strings the app pass
    /// adds later (LLP 1121 stage 4).
    values: Vec<(ValueAt, String)>,
    /// Equal type rows in insertion order, including a resumed plan's duplicates.
    types_by: HashMap<TypeKey, Vec<TypesId>, BuildHasherDefault<BodyHasher>>,
    types_indexed: usize,
    /// Equal `args` and `params` runs share one span (see [`Runs`]).
    args_by: Runs,
    params_by: Runs,
}

/// A `types` row's structure: what makes two rows equal.
type TypeKey = (TypeKind, Option<TypesId>, u32, u32, StrId, u32);

fn type_key(row: &TypesRow, maximum: u32) -> TypeKey {
    (
        row.kind,
        row.elem,
        row.fields.start,
        row.fields.len,
        row.name,
        maximum,
    )
}

/// Where a design value interned at finish goes.
#[derive(Debug)]
enum ValueAt {
    Theme(usize),
    Slice(usize),
}

/// A multiply-rotate hash for the pools' dedup tables: code bodies this
/// builder assembled and the plan's own strings, so no key is adversarial
/// and SipHash's cost buys nothing.
#[derive(Default)]
struct BodyHasher(u64);

impl Hasher for BodyHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.mix(u64::from_le_bytes(chunk.try_into().unwrap()));
        }
        let mut tail = [0u8; 8];
        tail[..chunks.remainder().len()].copy_from_slice(chunks.remainder());
        self.mix(u64::from_le_bytes(tail) ^ (bytes.len() as u64) << 56);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl BodyHasher {
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl PlanBuilder {
    /// Empty, with the identities every plan must carry.
    pub fn new(kernel_schema_digest: u64, compiler_identity: u64) -> PlanBuilder {
        let mut builder = PlanBuilder {
            plan: Plan {
                kernel_schema_digest,
                compiler_identity,
                ..Plan::default()
            },
            bodies: HashMap::with_capacity_and_hasher(256, Default::default()),
            ..PlanBuilder::default()
        };
        // These eight distinct stack ids are part of the plan vocabulary.
        // A host may resolve several of them to one installed face; their
        // identities never collapse in the plan (LLP 1019 D3).
        for kind in [
            StackMemberKind::SystemUi,
            StackMemberKind::UiSansSerif,
            StackMemberKind::SansSerif,
            StackMemberKind::UiSerif,
            StackMemberKind::Serif,
            StackMemberKind::UiMonospace,
            StackMemberKind::Monospace,
            StackMemberKind::UiRounded,
        ] {
            builder.font_stack(&[(kind, None)]);
        }
        builder
    }

    /// Continue building from an existing plan (the bake rewrites resource data).
    pub fn from_plan(plan: Plan) -> PlanBuilder {
        let interned = plan
            .strings
            .iter()
            .enumerate()
            .map(|(i, s)| (s.to_owned(), StrId(i as u32)))
            .collect();
        PlanBuilder {
            plan,
            interned,
            ..PlanBuilder::default()
        }
    }

    /// Intern a string.
    pub fn str(&mut self, s: &str) -> StrId {
        if let Some(id) = self.interned.get(s) {
            return *id;
        }
        let id = StrId(self.plan.strings.len() as u32);
        self.plan.strings.push(s.to_string());
        self.interned.insert(s.to_string(), id);
        id
    }

    /// Append an assembled code body, or return the identical one already
    /// in the pool.
    pub fn code(&mut self, asm: Asm) -> Code {
        let bytes = asm.finish();
        if let Some(code) = self.bodies.get(&bytes) {
            return *code;
        }
        let pool = self.plan.code_mut();
        let code = Code {
            offset: pool.len() as u32,
            len: bytes.len() as u32,
        };
        pool.extend_from_slice(&bytes);
        self.bodies.insert(bytes, code);
        code
    }

    /// A one-value code body: the value's literal, then `Return`.
    pub fn constant(&mut self, v: &Value) -> Code {
        let mut asm = Asm::new();
        self.push_literal(&mut asm, v);
        self.code(asm)
    }

    fn push_literal(&mut self, asm: &mut Asm, v: &Value) {
        match v {
            Value::Number(n) => {
                asm.number(*n);
            }
            Value::Bool(b) => {
                asm.bool(*b);
            }
            Value::HeapStr(_) | Value::InlineStr(_) => {
                let id = self.str(v.as_str().unwrap_or_default());
                asm.str(id);
            }
            Value::Unit => {
                asm.simple(Opcode::Unit);
            }
            Value::Option(None) => {
                asm.simple(Opcode::None);
            }
            Value::Option(Some(inner)) => {
                self.push_literal(asm, inner);
                asm.simple(Opcode::Some);
            }
            Value::List(items) => {
                for item in items.iter() {
                    self.push_literal(asm, item);
                }
                asm.list(items.len() as u32);
            }
            Value::Record(_) => panic!("a record literal needs its type; use Asm::record"),
        }
    }

    /// Append a value to the data pool.
    pub fn data(&mut self, v: &Value) -> Bytes {
        let bytes = v.to_bytes();
        let offset = self.plan.data.len() as u32;
        self.plan.data.to_mut().extend_from_slice(&bytes);
        Bytes {
            offset,
            len: bytes.len() as u32,
        }
    }

    /// An empty data reference.
    pub fn no_data(&self) -> Bytes {
        Bytes {
            offset: self.plan.data.len() as u32,
            len: 0,
        }
    }

    /// A primitive type row.
    pub fn primitive(&mut self, kind: TypeKind) -> TypesId {
        assert!(matches!(
            kind,
            TypeKind::Number | TypeKind::Bool | TypeKind::String | TypeKind::Unit
        ));
        let name = self.str(kind.name());
        self.push_type(TypesRow {
            kind,
            elem: None,
            fields: FieldsRange::default(),
            name,
        })
    }

    /// A string restricted to these finite members. String rows with fields
    /// carry the members as field names (each field has the primitive string type).
    pub fn string_enum(&mut self, values: &[String]) -> TypesId {
        let string = self.primitive(TypeKind::String);
        let fields: Vec<_> = values.iter().map(|v| (v.as_str(), string)).collect();
        let id = self.record("enum", &fields);
        let before = type_key(&self.plan.types[id.0 as usize], 0);
        self.plan.types[id.0 as usize].kind = TypeKind::String;
        self.retyped(id, before);
        id
    }

    /// `Option<elem>`.
    pub fn option(&mut self, elem: TypesId) -> TypesId {
        let name = self.str("option");
        self.push_type(TypesRow {
            kind: TypeKind::Option,
            elem: Some(elem),
            fields: FieldsRange::default(),
            name,
        })
    }

    /// `List<elem>`.
    pub fn list(&mut self, elem: TypesId) -> TypesId {
        self.list_with_maximum(elem, None)
    }

    /// A list of at most `maximum` elements when a maximum is supplied.
    pub fn list_with_maximum(
        &mut self,
        elem: TypesId,
        maximum: Option<std::num::NonZeroU32>,
    ) -> TypesId {
        let name = self.str("list");
        self.push_type_with_maximum(
            TypesRow {
                kind: TypeKind::List,
                elem: Some(elem),
                fields: FieldsRange::default(),
                name,
            },
            maximum.map_or(0, std::num::NonZeroU32::get),
        )
    }

    /// A record type with named fields in order.
    pub fn record(&mut self, name: &str, fields: &[(&str, TypesId)]) -> TypesId {
        let start = self.plan.fields.len() as u32;
        for (fname, ty) in fields {
            let name = self.str(fname);
            self.plan.fields.push(FieldsRow { name, ty: *ty });
        }
        let name = self.str(name);
        self.push_type(TypesRow {
            kind: TypeKind::Record,
            elem: None,
            fields: FieldsRange {
                start,
                len: fields.len() as u32,
            },
            name,
        })
    }

    fn push_type(&mut self, row: TypesRow) -> TypesId {
        self.push_type_with_maximum(row, 0)
    }

    fn push_type_with_maximum(&mut self, row: TypesRow, maximum: u32) -> TypesId {
        // Structural interning keeps equal types equal by id, which is what
        // `Record` opcodes and `conforms` compare against.
        self.index_types();
        if let Some(rows) = self.types_by.get(&type_key(&row, maximum)) {
            return rows[0];
        }
        self.plan.types.push(row);
        if maximum != 0 || !self.plan.list_maxima.is_empty() {
            self.plan
                .list_maxima
                .resize(self.plan.types.len(), ListMaximaRow { maximum: 0 });
            self.plan
                .list_maxima
                .last_mut()
                .expect("just appended a type")
                .maximum = maximum;
        }
        self.index_types();
        TypesId(self.plan.types.len() as u32 - 1)
    }

    /// Index the `types` rows not indexed yet, each under its structure.
    fn index_types(&mut self) {
        for i in self.types_indexed..self.plan.types.len() {
            let maximum = self.plan.list_maxima.get(i).map_or(0, |row| row.maximum);
            let key = type_key(&self.plan.types[i], maximum);
            self.types_by
                .entry(key)
                .or_default()
                .push(TypesId(i as u32));
        }
        self.types_indexed = self.plan.types.len();
    }

    /// An enum changes kind after insertion; keep the earliest equal row first.
    fn retyped(&mut self, id: TypesId, before: TypeKey) {
        if let Some(rows) = self.types_by.get_mut(&before) {
            rows.retain(|row| *row != id);
            if rows.is_empty() {
                self.types_by.remove(&before);
            }
        }
        let after = type_key(&self.plan.types[id.0 as usize], 0);
        let rows = self.types_by.entry(after).or_default();
        let at = rows.partition_point(|row| row.0 < id.0);
        rows.insert(at, id);
    }

    /// A declared font family and its faces (LLP 1019 D1–D2).
    pub fn font_family(&mut self, name: &str, faces: &[Face<'_>]) -> FamiliesId {
        let start = self.plan.faces.len() as u32;
        for face in faces {
            let source = self.str(face.source);
            self.plan.faces.push(FacesRow {
                source,
                weight: face.weight[0],
                weight_max: face.weight[1],
                stretch_min: face.stretch[0],
                stretch_max: face.stretch[1],
                italic: face.italic,
            });
        }
        let name = self.str(name);
        self.plan.families.push(FamiliesRow {
            name,
            faces: FacesRange {
                start,
                len: faces.len() as u32,
            },
        });
        FamiliesId(self.plan.families.len() as u32 - 1)
    }

    /// A `@keyframes` rule, its body as CSS text (LLP 1055 D5).
    pub fn keyframes(&mut self, name: &str, css: &str) -> KeyframesId {
        let (name, css) = (self.str(name), self.str(css));
        self.plan.keyframes.push(KeyframesRow { name, css });
        KeyframesId(self.plan.keyframes.len() as u32 - 1)
    }

    /// A declared sound (LLP 1096 D1): its path, its length in frames at its
    /// own rate, its channels and its digest.
    pub fn sound(&mut self, src: &str, frames: u32, rate: u32, channels: u8, digest: &str) {
        let (src, digest) = (self.str(src), self.str(digest));
        self.plan.sounds.push(SoundsRow {
            src,
            frames,
            rate,
            channels,
            digest,
        });
    }

    /// A `@color-profile` (LLP 1100 D3): its dashed name, ICC file and
    /// rendering intent.
    pub fn color_profile(&mut self, name: &str, src: &str, intent: &str) -> ProfilesId {
        let (name, src, intent) = (self.str(name), self.str(src), self.str(intent));
        self.plan.profiles.push(ProfilesRow { name, src, intent });
        ProfilesId(self.plan.profiles.len() as u32 - 1)
    }

    /// One colour `theme` entry (LLP 1095 D4): its name, the role it
    /// overrides (`""` for none) and the colour text it stands for.
    pub fn theme_entry(&mut self, name: &str, role: &str, value: &str) -> ThemeId {
        self.theme_token(name, role, value, 0, &[])
    }

    /// A `theme` entry of `kind` (LLP 1121 D3: 0 a colour, 1 a length, 2 a
    /// number) that varies by the app's axes (D5): its value for every full
    /// tuple, in tuple order; `value` is the default's.
    pub fn theme_token(
        &mut self,
        name: &str,
        role: &str,
        value: &str,
        kind: u8,
        slices: &[&str],
    ) -> ThemeId {
        let (name, role) = (self.str(name), self.str(role));
        // The values wait for `finish`; the empty string stands until then.
        let pending = self.str("");
        let start = self.plan.theme_slices.len() as u32;
        for s in slices {
            self.values.push((
                ValueAt::Slice(self.plan.theme_slices.len()),
                (*s).to_string(),
            ));
            self.plan
                .theme_slices
                .push(ThemeSlicesRow { value: pending });
        }
        self.values
            .push((ValueAt::Theme(self.plan.theme.len()), value.to_string()));
        let value = pending;
        let slices = ThemeSlicesRange {
            start,
            len: slices.len() as u32,
        };
        self.plan.theme.push(ThemeRow {
            name,
            role,
            value,
            kind,
            slices,
        });
        ThemeId(self.plan.theme.len() as u32 - 1)
    }

    /// One app axis (LLP 1121 D5): its name and values, the first the default.
    pub fn axis(&mut self, name: &str, values: &[&str]) {
        let (name, values) = (self.str(name), self.str(&values.join("|")));
        self.plan.axes.push(AxesRow { name, values });
    }

    /// An icon token the plan keeps (LLP 1121 D10): its SF Symbol, the
    /// SVG's viewBox and joined `d`, and the SVG's path, each empty for none.
    pub fn icon(&mut self, name: &str, sf: &str, view_box: &str, path: &str, svg: &str) {
        let row = IconsRow {
            name: self.str(name),
            sf: self.str(sf),
            view_box: self.str(view_box),
            path: crate::IconPathId(self.str(path).0),
            svg: self.str(svg),
        };
        self.plan.icons.push(row);
    }

    /// An ordered CSS font fallback list (one to 64 members).
    pub fn font_stack(&mut self, members: &[(StackMemberKind, Option<FamiliesId>)]) -> StacksId {
        let start = self.plan.stack_members.len() as u32;
        for (kind, family) in members {
            self.plan.stack_members.push(StackMembersRow {
                kind: *kind,
                family: *family,
            });
        }
        self.plan.stacks.push(StacksRow {
            members: StackMembersRange {
                start,
                len: members.len() as u32,
            },
        });
        StacksId(self.plan.stacks.len() as u32 - 1)
    }

    /// A state slot.
    pub fn slot(&mut self, name: &str, ty: TypesId, init: Code) -> SlotsId {
        let name = self.str(name);
        self.plan.slots.push(SlotsRow {
            name,
            ty,
            init,
            owner: None,
            late: false,
            persist: false,
        });
        SlotsId(self.plan.slots.len() as u32 - 1)
    }

    /// One app-wide query declaration; the lowerer supplies the sorted set.
    pub fn query_param(&mut self, name: &str) {
        let name = self.str(name);
        self.plan.query_params.push(QueryParamsRow { name });
    }

    /// A route in declaration order. @ref LLP 1038 D2.
    pub fn route(
        &mut self,
        name: &str,
        pattern: &str,
        parent: Option<RoutesId>,
        tab: bool,
        notfound: bool,
    ) -> RoutesId {
        let name = self.str(name);
        let pattern = self.str(pattern);
        self.plan.routes.push(RoutesRow {
            name,
            pattern,
            parent,
            tab,
            notfound,
            render: RenderPolicy::Client,
            activate: ActivatePolicy::Inferred,
            paint: PaintPolicy::Settled,
            pages: StrId(0),
            pages_args: Bytes { offset: 0, len: 0 },
            presentation: RoutePresentation::Push,
            detents: StrId(0),
        });
        let id = RoutesId(self.plan.routes.len() as u32 - 1);
        self.plan.routes[id.0 as usize].pages = self.str("");
        self.plan.routes[id.0 as usize].pages_args = self.no_data();
        self.plan.routes[id.0 as usize].detents = self.str("");
        id
    }

    /// Set a route's presentation and optional comma-separated static sheet detents (`LLP 1209` D2/D3).
    pub fn set_route_presentation(
        &mut self,
        id: RoutesId,
        presentation: RoutePresentation,
        detents: &str,
    ) {
        let detents = self.str(detents);
        let row = &mut self.plan.routes[id.0 as usize];
        row.presentation = presentation;
        row.detents = detents;
    }

    /// Declare one route-scoped typed path or query parameter (`LLP 1209` D2/D4).
    #[allow(clippy::too_many_arguments)]
    pub fn route_param(
        &mut self,
        route: RoutesId,
        name: &str,
        is_query: bool,
        kind: RouteParamKind,
        identity: bool,
        required: bool,
        default_value: &str,
        enum_values: &str,
    ) -> RouteParamsId {
        let name = self.str(name);
        let default_value = self.str(default_value);
        let enum_values = self.str(enum_values);
        self.plan.route_params.push(RouteParamsRow {
            route,
            name,
            is_query,
            kind,
            identity,
            required,
            default_value,
            enum_values,
        });
        RouteParamsId(self.plan.route_params.len() as u32 - 1)
    }

    /// Declare one static acyclic single-hop redirect rule (`LLP 1209` D1/D2/D4).
    pub fn redirect(
        &mut self,
        from_pattern: &str,
        to_route: RoutesId,
        param_map: &str,
        status: u32,
    ) -> RedirectsId {
        let from_pattern = self.str(from_pattern);
        let param_map = self.str(param_map);
        self.plan.redirects.push(RedirectsRow {
            from_pattern,
            to_route,
            param_map,
            status,
        });
        RedirectsId(self.plan.redirects.len() as u32 - 1)
    }

    /// Declare one route guard (`when <pred> else redirect <target>`, `LLP 1212`, `LLP 1212.001`).
    pub fn route_guard(
        &mut self,
        route: RoutesId,
        predicate: Code,
        redirect_to: RoutesId,
        slot_name: &str,
    ) -> RouteGuardsId {
        self.route_guard_full(route, predicate, redirect_to, slot_name, &[], "", None)
    }

    /// Declare one route guard with optional settled-guard resource dependencies,
    /// `pending=` component name, and synthesized `@route_hold` slot (`LLP 1212.001` D2).
    #[allow(clippy::too_many_arguments)]
    pub fn route_guard_full(
        &mut self,
        route: RoutesId,
        predicate: Code,
        redirect_to: RoutesId,
        slot_name: &str,
        resource_indices: &[u32],
        pending_component: &str,
        hold_slot: Option<SlotsId>,
    ) -> RouteGuardsId {
        let slot_name = self.str(slot_name);
        let pending_component = self.str(pending_component);
        let res_str = resource_indices
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let resources = self.str(&res_str);
        self.plan.route_guards.push(RouteGuardsRow {
            route,
            predicate,
            redirect_to,
            slot_name,
            resources,
            pending_component,
            hold_slot,
        });
        RouteGuardsId(self.plan.route_guards.len() as u32 - 1)
    }

    /// Declare an adaptive split column on a parent route (`LLP 1212.000` D2).
    pub fn route_split(&mut self, route: RoutesId, width: u32, min_width: u32) -> RouteSplitsId {
        self.route_split_bounds(route, width, min_width, 0, 0)
    }

    /// Declare an adaptive split column with optional user-resizable pane bounds (`LLP 1212.002` D2).
    pub fn route_split_bounds(
        &mut self,
        route: RoutesId,
        width: u32,
        min_width: u32,
        min_pane: u32,
        max_pane: u32,
    ) -> RouteSplitsId {
        self.plan.route_splits.push(RouteSplitsRow {
            route,
            width,
            min_width,
            min_pane,
            max_pane,
        });
        RouteSplitsId(self.plan.route_splits.len() as u32 - 1)
    }

    /// Allow a child sheet to join the selected detail on a supporting host.
    pub fn route_inspector(&mut self, route: RoutesId) {
        self.plan
            .route_inspectors
            .push(RouteInspectorsRow { route });
    }

    /// Declare a non-default inbound window targeting policy on a route (`LLP 1212.000` D3).
    pub fn route_window(&mut self, route: RoutesId, policy: u32) -> RouteWindowsId {
        self.plan
            .route_windows
            .push(RouteWindowsRow { route, policy });
        RouteWindowsId(self.plan.route_windows.len() as u32 - 1)
    }

    /// The source that lists a parameterized route's pages, with its
    /// arguments (LLP 1048.000 D2).
    pub fn set_route_pages(&mut self, id: RoutesId, source: &str, args: &[Value]) {
        let source = self.str(source);
        let args = self.data(&Value::list(args.to_vec()));
        let row = &mut self.plan.routes[id.0 as usize];
        row.pages = source;
        row.pages_args = args;
    }

    /// A route's declared render, activation and first-paint policies (LLP
    /// 1048.003 D5, LLP 1048.005); a route declares none is `client`,
    /// activation inferred, painted settled.
    pub fn set_route_policy(
        &mut self,
        id: RoutesId,
        render: RenderPolicy,
        activate: ActivatePolicy,
        paint: PaintPolicy,
    ) {
        let row = &mut self.plan.routes[id.0 as usize];
        row.render = render;
        row.activate = activate;
        row.paint = paint;
    }

    /// The root slot filled with the launch location. @ref LLP 1038 D2/D5.
    pub fn set_router(&mut self, slot: SlotsId) {
        self.plan.router = Some(slot);
    }

    /// One locale's texts, `(key, text)` sorted by key, and its format data
    /// (`""` for none); the first locale is the base. @ref LLP 1060 D3;
    /// LLP 1054.000.003 D6.
    pub fn locale(
        &mut self,
        name: &str,
        rtl: bool,
        format: &str,
        texts: &[(&str, &str)],
    ) -> LocalesId {
        let start = self.plan.texts.len() as u32;
        for (key, text) in texts {
            let key = self.str(key);
            let text = self.str(text);
            self.plan.texts.push(TextsRow { key, text });
        }
        let name = self.str(name);
        let format = self.str(format);
        self.plan.locales.push(LocalesRow {
            name,
            rtl,
            format,
            texts: TextsRange {
                start,
                len: texts.len() as u32,
            },
        });
        LocalesId(self.plan.locales.len() as u32 - 1)
    }

    /// The root slot holding the resolved locale. @ref LLP 1060 D4.
    pub fn set_locale(&mut self, slot: SlotsId) {
        self.plan.locale = Some(slot);
    }

    /// The root slot holding the locale the formatters format in.
    /// @ref LLP 1054.000.003 D6.
    pub fn set_format(&mut self, slot: SlotsId) {
        self.plan.format = Some(slot);
    }

    /// A derive.
    pub fn derive(&mut self, name: &str, ty: TypesId, body: Code) -> DerivesId {
        let name = self.str(name);
        self.plan.derives.push(DerivesRow {
            name,
            ty,
            body,
            owner: None,
            unsettled: false,
        });
        DerivesId(self.plan.derives.len() as u32 - 1)
    }

    /// Mark an executable derive row that evaluates at each read in its owner's frame.
    pub fn set_derive_unsettled(&mut self, id: DerivesId, owner: Option<ArmsId>) {
        let row = &mut self.plan.derives[id.0 as usize];
        row.unsettled = true;
        row.owner = owner;
    }

    /// A resource: a data source name, argument expressions, its shape, and
    /// an optional compiled initial value. With non-empty arguments, also call
    /// `set_resource_initial_args` before `finish` (LLP 1038 D5).
    pub fn resource(
        &mut self,
        name: &str,
        source: &str,
        args: &[Code],
        ty: TypesId,
        initial: Option<&Value>,
    ) -> ResourcesId {
        let args = self.args(args);
        let initial = match initial {
            Some(v) => self.data(v),
            None => self.no_data(),
        };
        let initial_args = if initial.len > 0 && args.len == 0 {
            self.data(&Value::list(Vec::new()))
        } else {
            self.no_data()
        };
        let name = self.str(name);
        let source = self.str(source);
        self.plan.resources.push(ResourcesRow {
            name,
            source,
            args,
            context: 0,
            ty,
            initial,
            initial_args,
            reader: false,
            placeholder: None,
            placeholder_value: self.no_data(),
            each: ArgsRange { start: 0, len: 0 },
            transient: false,
            keep: false,
            gate: ArgsRange { start: 0, len: 0 },
        });
        ResourcesId(self.plan.resources.len() as u32 - 1)
    }

    /// A mutation (LLP 1016): the `option<T>` slot its reply fills, and `T`;
    /// the source is named at each `send`.
    pub fn mutation(&mut self, name: &str, slot: SlotsId, ty: TypesId) -> MutationsId {
        let name = self.str(name);
        self.plan.mutations.push(MutationsRow {
            name,
            slot,
            ty,
            refreshes: MutationRefreshesRange { start: 0, len: 0 },
            then: None,
            mode: MutationMode::Newest,
        });
        MutationsId(self.plan.mutations.len() as u32 - 1)
    }

    /// The action run after each of `mutation`'s answers lands.
    pub fn set_mutation_then(&mut self, mutation: MutationsId, action: ActionsId) {
        self.plan.mutations[mutation.0 as usize].then = Some(action);
    }

    /// Bind the private action that receives this send's failure.
    pub fn set_mutation_failure(&mut self, mutation: MutationsId, action: ActionsId) {
        self.plan
            .mutation_failures
            .push(MutationFailuresRow { mutation, action });
    }

    /// `mutation … queue` (LLP 1092 D1), whose sends wait their turn, or
    /// `mutation … parallel` (LLP 1161.000 D1), whose sends run together.
    pub fn set_mutation_mode(&mut self, mutation: MutationsId, mode: MutationMode) {
        self.plan.mutations[mutation.0 as usize].mode = mode;
    }

    /// The resources a send to `mutation` refreshes (LLP 1054.000.000 D1),
    /// once its resources exist.
    pub fn mutation_refreshes(&mut self, mutation: MutationsId, resources: &[ResourcesId]) {
        let start = self.plan.mutation_refreshes.len() as u32;
        for r in resources {
            self.plan
                .mutation_refreshes
                .push(MutationRefreshesRow { resource: *r });
        }
        self.plan.mutations[mutation.0 as usize].refreshes = MutationRefreshesRange {
            start,
            len: resources.len() as u32,
        };
    }

    /// A data-source signature (LLP 1027 D2): the parameter types and the
    /// result type every `resource` and `send` naming `name` agree on.
    pub fn source(&mut self, name: &str, params: &[TypesId], ty: TypesId) -> SourcesId {
        let start = self.plan.source_params.len() as u32;
        for p in params {
            self.plan.source_params.push(SourceParamsRow { ty: *p });
        }
        let name = self.str(name);
        self.plan.sources.push(SourcesRow {
            name,
            params: SourceParamsRange {
                start,
                len: params.len() as u32,
            },
            ty,
        });
        SourcesId(self.plan.sources.len() as u32 - 1)
    }

    /// A native module's name (LLP 1133.002 D13): `source` is answered by
    /// the module through the native slot, not by the app's data.
    #[allow(clippy::too_many_arguments)]
    pub fn module(
        &mut self,
        source: SourcesId,
        interface: (&str, &str),
        declared: &str,
        send: bool,
        live: bool,
        request: &str,
        sync: &str,
        substitute: &str,
    ) {
        let row = ModulesRow {
            source,
            extension: self.str(interface.0),
            package: self.str(interface.1),
            declared: self.str(declared),
            send,
            live,
            request: self.str(request),
            sync: self.str(sync),
            substitute: self.str(substitute),
        };
        self.plan.modules.push(row);
    }

    /// A source declared in Contract (LLP 1162.001): the runner answers
    /// `source` with one HTTP request. `params` are its parameters' names, in
    /// order; `headers` its request headers as written; `body` is empty,
    /// `json` or `graphql`.
    #[allow(clippy::too_many_arguments)]
    pub fn fetch(
        &mut self,
        source: SourcesId,
        method: &str,
        url: &str,
        origin: &str,
        params: &[&str],
        headers: &[(&str, &str)],
        body: &str,
        document: &str,
        pointer: &str,
    ) {
        let range = |b: &mut Self, parts: &mut dyn Iterator<Item = (&str, &str)>| {
            let start = b.plan.fetch_parts.len() as u32;
            for (name, value) in parts {
                let row = FetchPartsRow {
                    name: b.str(name),
                    value: b.str(value),
                };
                b.plan.fetch_parts.push(row);
            }
            FetchPartsRange {
                start,
                len: b.plan.fetch_parts.len() as u32 - start,
            }
        };
        let params = range(self, &mut params.iter().map(|p| (*p, "")));
        let headers = range(self, &mut headers.iter().copied());
        let row = FetchesRow {
            source,
            method: self.str(method),
            url: self.str(url),
            origin: self.str(origin),
            params,
            headers,
            body: self.str(body),
            document: self.str(document),
            pointer: self.str(pointer),
        };
        self.plan.fetches.push(row);
    }

    /// A native module's event the root hears (LLP 1133.004 D6): `action`
    /// runs with its arguments.
    pub fn module_event(
        &mut self,
        interface: (&str, &str),
        declared: &str,
        action: ActionsId,
        raised: &str,
        hold: u32,
        budget: u32,
    ) {
        let row = ModuleEventsRow {
            extension: self.str(interface.0),
            package: self.str(interface.1),
            declared: self.str(declared),
            action,
            raised: self.str(raised),
            hold,
            budget,
        };
        self.plan.module_events.push(row);
    }

    /// A `tool` line (LLP 1111 D2): `[additive, idempotent, closed]`, and
    /// the derives of `[returns, fails, available]`. Its face is the
    /// app pass's (`Plan::set_tool_face`).
    pub fn tool(
        &mut self,
        name: &str,
        consequence: &str,
        [additive, idempotent, closed]: [bool; 3],
        description: &str,
        action: ActionsId,
        [returns, fails, available]: [Option<DerivesId>; 3],
    ) {
        let row = ToolsRow {
            name: self.str(name),
            consequence: self.str(consequence),
            additive,
            idempotent,
            closed,
            description: self.str(description),
            action,
            returns,
            fails,
            available,
            face: self.str(""),
        };
        self.plan.tools.push(row);
    }

    /// A run of argument expressions, shared with an equal run.
    pub fn args(&mut self, exprs: &[Code]) -> ArgsRange {
        let run = exprs.iter().map(|&expr| ArgsRow { expr }).collect();
        let word = |r: &ArgsRow| u64::from(r.expr.offset) << 32 | u64::from(r.expr.len);
        let start = self.args_by.share(&mut self.plan.args, run, word);
        ArgsRange {
            start,
            len: exprs.len() as u32,
        }
    }

    /// An action: parameters, the slots it writes, and its body.
    pub fn action(
        &mut self,
        name: &str,
        params: &[(&str, TypesId)],
        writes: &[SlotsId],
        body: Code,
    ) -> ActionsId {
        let run = (params.iter())
            .map(|&(name, ty)| ParamsRow {
                name: self.str(name),
                ty,
            })
            .collect();
        let word = |r: &ParamsRow| u64::from(r.name.0) << 32 | u64::from(r.ty.0);
        let pstart = self.params_by.share(&mut self.plan.params, run, word);
        let wstart = self.plan.writes.len() as u32;
        for slot in writes {
            self.plan.writes.push(WritesRow { slot: *slot });
        }
        let name = self.str(name);
        self.plan.actions.push(ActionsRow {
            name,
            params: ParamsRange {
                start: pstart,
                len: params.len() as u32,
            },
            writes: WritesRange {
                start: wstart,
                len: writes.len() as u32,
            },
            body,
        });
        ActionsId(self.plan.actions.len() as u32 - 1)
    }

    /// A timer that dispatches `action` at boot+`interval_ms`, then every
    /// `interval_ms` — or, when `once`, never again.
    pub fn timer(&mut self, interval_ms: u32, action: ActionsId, once: bool) -> TimersId {
        self.timer_row(interval_ms, action, once, false)
    }

    /// A frame task (LLP 1073): dispatches `action` once per presented
    /// frame, or per virtual frame on a seek.
    pub fn frame_timer(&mut self, action: ActionsId) -> TimersId {
        self.timer_row(0, action, false, true)
    }

    /// A keyed action queued after a committed change, without a time delay.
    pub fn change_task(&mut self, action: ActionsId) -> TimersId {
        let id = self.timer_row(0, action, true, false);
        self.plan.timers[id.0 as usize].change = true;
        id
    }

    fn timer_row(
        &mut self,
        interval_ms: u32,
        action: ActionsId,
        once: bool,
        frame: bool,
    ) -> TimersId {
        let always = self.constant(&Value::Bool(true));
        let name = self.str("");
        self.plan.timers.push(TimersRow {
            change: false,
            interval_ms,
            wait: 0,
            max_ms: 0,
            tolerance_ms: 0,
            action,
            once,
            frame,
            name,
            gated: false,
            gate: always,
            keyed: false,
            key: always,
        });
        TimersId(self.plan.timers.len() as u32 - 1)
    }

    /// Set the admission kind and optional waiting bound (LLP 1147).
    pub fn set_timer_wait(&mut self, timer: TimersId, wait: u8, max_ms: u32) {
        let row = &mut self.plan.timers[timer.0 as usize];
        row.wait = wait;
        row.max_ms = max_ms;
    }

    /// Allow the host to coalesce the wake within this many milliseconds.
    pub fn set_timer_tolerance(&mut self, timer: TimersId, tolerance_ms: u32) {
        self.plan.timers[timer.0 as usize].tolerance_ms = tolerance_ms;
    }

    /// A task's name, for the agent (LLP 1092 D10).
    pub fn set_timer_name(&mut self, timer: TimersId, name: &str) {
        self.plan.timers[timer.0 as usize].name = self.str(name);
    }

    /// `task … when gate key=key` (LLP 1092 D7, D9): the gate and the key as
    /// plan code; `None` keeps the task ungated or unkeyed.
    pub fn set_timer_gate(&mut self, timer: TimersId, gate: Option<Code>, key: Option<Code>) {
        let row = &mut self.plan.timers[timer.0 as usize];
        if let Some(gate) = gate {
            row.gated = true;
            row.gate = gate;
        }
        if let Some(key) = key {
            row.keyed = true;
            row.key = key;
        }
    }

    /// A `sequence` (LLP 1125 D2): its gate, key and `play` arguments as
    /// plan code, and its `ended=` action.
    pub fn sequence(&mut self, row: SequencesRow) -> SequencesId {
        self.plan.sequences.push(row);
        SequencesId(self.plan.sequences.len() as u32 - 1)
    }

    /// A region under `parent` (or an arm root when `parent` is `None`),
    /// with `arm_count` arms allocated. Returns the region and its arms.
    #[allow(clippy::too_many_arguments)] // mirrors the row: kind, site (parent, arm, order), two codes, arms
    pub fn region(
        &mut self,
        kind: RegionKind,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        subject: Code,
        key: Code,
        arm_count: u32,
    ) -> (RegionsId, Vec<ArmsId>) {
        let region = RegionsId(self.plan.regions.len() as u32);
        let start = self.plan.arms.len() as u32;
        let mut arms = Vec::with_capacity(arm_count as usize);
        for _ in 0..arm_count {
            self.plan.arms.push(ArmsRow { region });
            arms.push(ArmsId(self.plan.arms.len() as u32 - 1));
        }
        self.plan.regions.push(RegionsRow {
            kind,
            parent,
            arm,
            order,
            subject,
            key,
            arms: ArmsRange {
                start,
                len: arm_count,
            },
        });
        (region, arms)
    }

    /// A canvas node's surface binding: the surface's name in the app's GPU
    /// module and its argument expressions (LLP 1009 D3).
    pub fn surface(&mut self, name: &str, args: &[(&str, Code)]) -> SurfacesId {
        let start = self.plan.surface_args.len() as u32;
        for (name, expr) in args {
            let name = self.str(name);
            self.plan
                .surface_args
                .push(SurfaceArgsRow { name, expr: *expr });
        }
        let args = SurfaceArgsRange {
            start,
            len: args.len() as u32,
        };
        let name = self.str(name);
        let mode = if args.len != 0
            && self
                .plan
                .str(self.plan.surface_args[args.start as usize].name)
                .is_empty()
        {
            SurfaceArgsMode::Positional
        } else {
            SurfaceArgsMode::Named
        };
        self.plan.surfaces.push(SurfacesRow { name, args, mode });
        SurfacesId(self.plan.surfaces.len() as u32 - 1)
    }

    /// A node with its bindings, handlers, and (for a canvas) its surface.
    #[allow(clippy::too_many_arguments)]
    pub fn node(
        &mut self,
        node_type: u8,
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        order: u32,
        bindings: &[BindingsRow],
        handlers: &[(EventKind, ActionsId, &[Code])],
        surface: Option<SurfacesId>,
    ) -> NodesId {
        let bstart = self.plan.bindings.len() as u32;
        self.plan.bindings.to_mut().extend_from_slice(bindings);
        let hstart = self.plan.handlers.len() as u32;
        for (event, action, args) in handlers {
            let args = self.args(args);
            self.plan.handlers.push(HandlersRow {
                event: *event,
                action: *action,
                args,
            });
        }
        self.plan.nodes.to_mut().push(NodesRow {
            node_type,
            parent,
            arm,
            order,
            bindings: BindingsRange {
                start: bstart,
                len: bindings.len() as u32,
            },
            handlers: HandlersRange {
                start: hstart,
                len: handlers.len() as u32,
            },
            surface,
        });
        NodesId(self.plan.nodes.len() as u32 - 1)
    }

    /// Node `id`'s host-known state looks (LLP 1121 D8): each `(state,
    /// bindings)`, its rows after every binding so far, in node order (the
    /// node is the last made) and state order, whatever order they came in.
    pub fn set_looks(&mut self, id: NodesId, looks: &[(u8, Vec<BindingsRow>)]) {
        let mut looks: Vec<_> = looks.iter().collect();
        looks.sort_by_key(|(state, _)| *state);
        for (state, bindings) in looks {
            let bstart = self.plan.bindings.len() as u32;
            self.plan.bindings.to_mut().extend_from_slice(bindings);
            self.plan.looks.push(LooksRow {
                node: id,
                state: *state,
                bindings: BindingsRange {
                    start: bstart,
                    len: bindings.len() as u32,
                },
            });
        }
    }

    /// Replace a slot's initializer (declared first, filled once every id exists).
    pub fn set_slot_init(&mut self, id: SlotsId, init: Code) {
        self.plan.slots[id.0 as usize].init = init;
    }

    /// Make a slot owned by an arm's instance — a `for` row, an `if` or
    /// `match` arm: one value per instance, created with it, read and
    /// written through its frame (LLP 1017 P4c).
    pub fn set_slot_owner(&mut self, id: SlotsId, arm: ArmsId) {
        self.plan.slots[id.0 as usize].owner = Some(arm);
    }

    /// Make a root slot initialized at the boot render, after boot
    /// settlement: a child's state used outside every region.
    pub fn set_slot_late(&mut self, id: SlotsId) {
        self.plan.slots[id.0 as usize].late = true;
    }

    /// Mark a root slot persisted (LLP 1116 D5), or not.
    pub fn set_slot_persist(&mut self, id: SlotsId, persist: bool) {
        self.plan.slots[id.0 as usize].persist = persist;
    }

    /// Replace a derive's body.
    pub fn set_derive_body(&mut self, id: DerivesId, body: Code) {
        self.plan.derives[id.0 as usize].body = body;
    }

    /// Replace a resource's arguments.
    pub fn set_resource_args(&mut self, id: ResourcesId, args: ArgsRange) {
        self.plan.resources[id.0 as usize].args = args;
    }

    /// Over a list (LLP 1017.000 P4c): the list and the
    /// key that reads the element, `[list, key]`.
    pub fn set_resource_each(&mut self, id: ResourcesId, list: Code, key: Code) {
        let each = self.args(&[list, key]);
        self.plan.resources[id.0 as usize].each = each;
    }

    /// Declare pagination in resource order. The identity expression has no
    /// parameters and the continuation receives the page and optional cursor.
    pub fn resource_pages(
        &mut self,
        resource: ResourcesId,
        cursor_ty: TypesId,
        query_key_expr: Code,
        next_expr: Code,
        max_pages: u32,
    ) {
        self.plan.resource_pages.push(ResourcePagesRow {
            resource,
            cursor_ty,
            query_key_expr,
            next_expr,
            max_pages,
        });
    }

    /// Set the trailing request-context count, after installing arguments.
    /// @ref LLP 1027.005 D6 — zero by default; validated against `args.len`.
    pub fn set_resource_context(&mut self, id: ResourcesId, context: u16) {
        self.plan.resources[id.0 as usize].context = context;
    }

    /// A declared `else empty(…)`'s constant (LLP 1054.000.002 D3).
    pub fn set_resource_placeholder_value(&mut self, id: ResourcesId, v: &Value) {
        let bytes = self.data(v);
        self.plan.resources[id.0 as usize].placeholder_value = bytes;
    }

    /// Replace a resource's compiled initial value.
    pub fn set_resource_initial(&mut self, id: ResourcesId, v: &Value) {
        let bytes = self.data(v);
        self.plan.resources[id.0 as usize].initial = bytes;
    }

    /// The evaluated arguments beside a compiled value, encoded as a list.
    /// @ref LLP 1038 D5 — bake's cache key, including an empty argument list.
    pub fn set_resource_initial_args(&mut self, id: ResourcesId, args: &[Value]) {
        let bytes = self.data(&Value::list(args.to_vec()));
        self.plan.resources[id.0 as usize].initial_args = bytes;
    }

    /// The row whose value shows while `id`'s source hasn't answered (LLP
    /// 1048.003 D6).
    pub fn set_resource_placeholder(&mut self, id: ResourcesId, placeholder: ResourcesId) {
        self.plan.resources[id.0 as usize].placeholder = Some(placeholder);
    }

    /// Mark a resource as one the bake found consulting the store (LLP 1027
    /// D4): its compiled value is the empty-store placeholder.
    pub fn set_resource_reader(&mut self, id: ResourcesId, reader: bool) {
        self.plan.resources[id.0 as usize].reader = reader;
    }

    /// Mark a resource whose answer is never kept across launches (LLP
    /// 1156.005 D4).
    pub fn set_resource_transient(&mut self, id: ResourcesId) {
        self.plan.resources[id.0 as usize].transient = true;
    }

    /// Keep only successful live publications of this surface reader.
    pub fn set_resource_keep(&mut self, id: ResourcesId) {
        self.plan.resources[id.0 as usize].keep = true;
    }

    /// A resource's `when` (LLP 1161.002 D1): the condition under which it is asked.
    pub fn set_resource_gate(&mut self, id: ResourcesId, gate: Code) {
        let range = self.args(&[gate]);
        self.plan.resources[id.0 as usize].gate = range;
    }

    /// A component-owned resource's gate and what mounts its instance (LLP
    /// 1191 S4b): while `mounts` is false the instance is unmounted, and
    /// the resource drops its value and every request in flight.
    pub fn set_resource_mount(&mut self, id: ResourcesId, gate: Code, mounts: Code) {
        let range = self.args(&[gate, mounts]);
        self.plan.resources[id.0 as usize].gate = range;
    }

    /// Replace an action's body.
    pub fn set_action_body(&mut self, id: ActionsId, body: Code) {
        self.plan.actions[id.0 as usize].body = body;
    }

    /// A compiled-once component declaration (LLP 1191 S4a).
    pub fn component_def(
        &mut self,
        name: &str,
        arm: ArmsId,
        props: DerivesRange,
    ) -> ComponentDefsId {
        let name = self.str(name);
        self.plan
            .component_defs
            .push(ComponentDefsRow { name, arm, props });
        ComponentDefsId(self.plan.component_defs.len() as u32 - 1)
    }

    /// One use site of a compiled component declaration.
    pub fn component_use(&mut self, mut row: ComponentUsesRow, args: &[Code]) -> ComponentUsesId {
        row.args = self.args(args);
        self.plan.component_uses.push(row);
        ComponentUsesId(self.plan.component_uses.len() as u32 - 1)
    }

    /// Closed-interface frame descriptor for a compiled component def (`LLP 1243.002` D1).
    pub fn component_def_frame(
        &mut self,
        def: ComponentDefsId,
        slots: SlotsRange,
        action_props: ActionsRange,
    ) -> ComponentDefFramesId {
        self.plan.component_def_frames.push(ComponentDefFramesRow {
            def,
            slots,
            action_props,
        });
        ComponentDefFramesId(self.plan.component_def_frames.len() as u32 - 1)
    }

    /// Per-use-site action-prop bindings and optional slot arm (`LLP 1243.002` D1).
    pub fn component_use_frame(
        &mut self,
        use_id: ComponentUsesId,
        actions: &[(ActionsId, &[Code])],
        slot_arm: Option<ArmsId>,
    ) -> ComponentUseFramesId {
        let start = self.plan.component_use_actions.len() as u32;
        for &(target, curried) in actions {
            let curried = self.args(curried);
            self.plan
                .component_use_actions
                .push(ComponentUseActionsRow { target, curried });
        }
        let len = self.plan.component_use_actions.len() as u32 - start;
        self.plan.component_use_frames.push(ComponentUseFramesRow {
            use_id,
            action_args: ComponentUseActionsRange { start, len },
            slot_arm,
        });
        ComponentUseFramesId(self.plan.component_use_frames.len() as u32 - 1)
    }

    /// One slot yield site inside a compiled component body (`LLP 1243.002` D1).
    pub fn component_slot(&mut self, row: ComponentSlotsRow) -> ComponentSlotsId {
        self.plan.component_slots.push(row);
        ComponentSlotsId(self.plan.component_slots.len() as u32 - 1)
    }

    /// The plan, validated.
    pub fn finish(mut self) -> Result<Plan, PlanError> {
        for (at, text) in std::mem::take(&mut self.values) {
            let id = self.str(&text);
            match at {
                ValueAt::Theme(i) => self.plan.theme[i].value = id,
                ValueAt::Slice(i) => self.plan.theme_slices[i].value = id,
            }
        }
        if !self.plan.list_maxima.is_empty() {
            self.plan
                .list_maxima
                .resize(self.plan.types.len(), ListMaximaRow { maximum: 0 });
        }
        self.plan.validate()?;
        Ok(self.plan)
    }

    /// Read access while building.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}
