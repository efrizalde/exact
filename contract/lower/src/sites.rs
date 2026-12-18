//! The development map's half that only lowering knows (LLP 1035.005 D3,
//! 1035.002 D6): which plan node each element became and, per style row a
//! node binds, whether the binding came from the node's own attribute, from
//! a `class=` style, or from the tag itself. [`lower_all`](crate::lower_all)
//! returns it beside the plan; the plan's bytes never carry any of it.

use contract_syntax::{Component, Expanded, Instance, Node, Span};
use exact_kernel_style::StyleId;
use exact_plan::{BindingKind, BindingsRow};

/// Source information requested by the publication.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CaptureSites {
    /// Lower only the plan.
    None,
    /// Keep mapped sites without collecting omitted style rows.
    Mapped,
    /// Keep mapped sites and omitted style rows.
    WithOmissions,
    /// Keep mapped sites, omitted styles and the source of host admission refusals.
    Admission,
    /// Keep mapped sites without omissions or component caller spans.
    Verification,
    /// Keep mapped sites and omissions and capture attribute arms for their reader.
    Selection,
    /// Keep mapped sites and checked argument types for standalone web drawers.
    Publication {
        /// Include omitted style rows for development provenance.
        omissions: bool,
    },
}

impl CaptureSites {
    /// Whether checking must prepare sites for lowering.
    pub fn is_mapped(self) -> bool {
        self != Self::None
    }
}

impl From<bool> for CaptureSites {
    fn from(mapped: bool) -> Self {
        if mapped {
            Self::WithOmissions
        } else {
            Self::None
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct BindingSpans {
    literal_props: bool,
    pub props: std::collections::BTreeMap<(u32, u16), Span>,
    pub events: std::collections::BTreeMap<(u32, u32), Span>,
}

/// Where every row the map describes came from, in plan order.
#[derive(Debug, Clone)]
pub struct Sites {
    pub(crate) capture_omissions: bool,
    pub(crate) capture_uses: bool,
    /// Checked argument types keyed by the plan's surface row index.
    pub surface_signatures: Option<std::collections::BTreeMap<u32, Vec<crate::SurfaceType>>>,
    /// Declaration choices, compiled separately from the release plan.
    pub selections: Vec<crate::Selection>,
    /// The development evaluator's plan, absent when no choice needs it.
    pub selection_program: Option<exact_plan::Plan>,
    pub(crate) pending: Vec<crate::selection::Pending>,
    #[cfg(test)]
    pub(crate) authored_attribute_entries: usize,
    /// Authored attribute arms, independent from declaration choices.
    pub attribute_arms: Vec<crate::AttributeArms>,
    /// Arm evaluator code appended to the declaration evaluator or the release plan.
    pub arm_program: Vec<u8>,
    /// Last authored tokens keyed by diagnostic declaration spans.
    pub extents: std::collections::BTreeMap<Span, Span>,
    /// The expanded app followed by each shared body, whose root has no caller.
    pub instances: Vec<Instance>,
    /// Calls finish after their slot fills. Keep the plan ID beside each call site.
    pub component_uses: Vec<(Span, exact_plan::ComponentUsesId)>,
    /// The declaring instance of each plan region.
    pub regions: Vec<u32>,
    /// Each plan region's `if`, `for` or `match` declaration: its first token and its last.
    pub region_spans: Vec<(Span, Span)>,
    region_tags: std::collections::BTreeMap<u32, u32>,
    /// One per plan node, in the `nodes` table's order.
    pub nodes: Vec<NodeSite>,
    /// The plan's slots: the declaring `state` or `mutation`.
    pub slots: Vec<Declared>,
    /// The plan's settled derives and executable instance expressions.
    pub derives: Vec<Declared>,
    /// The plan's resources, including a placeholder's owner declaration.
    pub resources: Vec<Declared>,
    /// The plan's actions, a child's lifted `name#N` included.
    pub actions: Vec<Declared>,
    pub(crate) timers: Vec<Span>,
    pub(crate) sequences: Vec<Span>,
    /// Authored property and event tokens used by host diagnostics.
    pub binding_spans: Option<BindingSpans>,
    /// Names of root tool declarations, in plan order, for host admission.
    pub tool_names: Box<[Span]>,
    /// First read of the click count, for hosts that cannot supply it.
    pub mouse_detail: Option<Span>,
    /// Authored translation calls that contribute keys to the locale tables.
    pub translations: Option<std::collections::BTreeSet<Span>>,
    /// Authored commands and sends keyed by action and instruction offset.
    pub commands: Option<std::collections::BTreeMap<(exact_plan::ActionsId, usize), Span>>,
    /// Authored writes keyed by action index (high 32 bits) and instruction offset.
    pub writes: Vec<(u64, Span)>,
}

/// One plan node's declaration.
#[derive(Debug, Clone)]
pub struct NodeSite {
    /// The element in its component's view.
    pub span: Span,
    /// The last authored token of the whole declaration.
    pub end: Span,
    /// The instantiation it was expanded in (`Sites::instances`).
    pub instance: u32,
    /// The shared definition a node belongs to, when it was compiled once.
    pub component_def: Option<exact_plan::ComponentDefsId>,
    /// The plan node it is placed under (its parent in the plan's tree), none for a root: the walk a page makes
    /// up from a selection, a slot's host on it (stage 15 D3).
    pub parent: Option<u32>,
    /// Enclosing compiled-once `slot` host instances (`Sites::instances` indices, outermost first)
    /// when this node was lowered inside a `component_use_frames.slot_arm` (`LLP 1243.002` D4).
    pub slot_hosts: Vec<u32>,
    /// Every style row the node binds, with where the binding came from —
    /// the winner when two bindings named one row.
    pub rows: Vec<(StyleId, Origin)>,
    /// Compatible author bindings removed before plan construction.
    pub omitted: Vec<(StyleId, Span, String)>,
    /// Each host-known state's look rows (`hover`, `focus-visible`), each an
    /// [`Origin::State`] at its part's row (LLP 1122).
    pub looks: Vec<(&'static str, Vec<(StyleId, Origin)>)>,
    /// The button's compile-time appearance decision, absent on other tags.
    pub button: Option<ButtonSite>,
    /// The part its element is named as (LLP 1139 D2, D5): what the
    /// selection report's `library` joins, since `part=` reaches no host.
    pub part: Option<String>,
    /// The declaring identity of the exported library component whose own
    /// view the element is of (LLP 1139 D0, D5); a slot fill's nodes are
    /// their caller's.
    pub library: Option<String>,
}

/// Development-only button admission and migration facts (LLP 1104 D2, D9).
#[derive(Debug, Clone)]
pub struct ButtonSite {
    /// Whether lowering chose the platform's control.
    pub native: bool,
    /// The first reason a default button became bare; explicit `none` has none.
    pub bare_reason: Option<String>,
    /// A default native button with authored rows beyond layout needs `none`
    /// to preserve its previous appearance during D9's source migration.
    pub migrate: bool,
}

/// A named declaration's site.
#[derive(Debug, Clone)]
pub struct Declared {
    /// The plan's name for it.
    pub name: String,
    /// Where it is declared.
    pub span: Span,
    /// The instantiation whose component declared it.
    pub instance: u32,
    /// Device facts hoisted once for a component, independent of its uses.
    pub component: Option<String>,
}

/// The attribute an author wrote that a row came from (LLP 1122 D6): its
/// span, and its name as written (a shorthand's for an expansion).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The attribute's span.
    pub span: Span,
    /// Its name as written.
    pub name: String,
}

/// Where a bound row came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The node's own attribute; none where the compiler derived the row.
    Own(Option<Written>),
    /// A `class=Name` style's row, and the style's attribute.
    Class(String, Option<Written>),
    /// The tag's fixed row (`row` sets `flex_direction`).
    Tag,
    /// A state part's row: `:active`'s lowered onto the node as its press
    /// paint (LLP 1121 D8), or a `:hover` or `:focus-visible` look's row;
    /// the node's or its class's, and where it is written.
    State {
        /// The node's or its class's.
        of: Box<Origin>,
        /// The state, as written after its colon.
        state: &'static str,
        /// The state part's row.
        span: Span,
    },
    /// A row a `:disabled` or `:checked` part folds into one value over its base (LLP
    /// 1122): the base's attribute where an author wrote it, none for one the node takes
    /// unwritten, and each part folded over it (each an [`Origin::State`]).
    Folded {
        /// The base's origin and attribute; none where no author wrote it.
        base: Option<Box<Origin>>,
        /// Each part folded over it.
        parts: Vec<Origin>,
    },
}

impl Origin {
    /// The map's spelling: `own`, `class:<Name>`, `tag` (a state part's row,
    /// its node's or class's).
    pub fn label(&self) -> String {
        match self {
            Origin::Own(_) => "own".into(),
            Origin::Class(name, _) => format!("class:{name}"),
            Origin::Tag => "tag".into(),
            Origin::State { of, .. } => of.label(),
            Origin::Folded { base, .. } => {
                base.as_ref().map_or_else(|| "own".into(), |b| b.label())
            }
        }
    }

    /// The attribute the author wrote for it, where there is one: an own
    /// row's or its class's (LLP 1122 D6). A state part's row says its own
    /// place (`State::span`).
    pub fn written(&self) -> Option<&Written> {
        match self {
            Origin::Own(w) | Origin::Class(_, w) => w.as_ref(),
            Origin::Tag | Origin::State { .. } => None,
            Origin::Folded { base, .. } => base.as_ref().and_then(|b| b.written()),
        }
    }
}

impl Sites {
    pub(crate) fn record_bindings(
        &mut self,
        node: exact_plan::NodesId,
        plan: &exact_plan::Plan,
        attrs: &[contract_syntax::Attr],
        bindings: &[BindingsRow],
        origins: &[Origin],
    ) {
        let Some(spans) = &mut self.binding_spans else {
            return;
        };
        for (binding, origin) in bindings.iter().zip(origins) {
            if binding.kind == BindingKind::Prop
                && (spans.literal_props
                    || !exact_plan::bytecode::is_literal(plan, plan.code(binding.expr)))
            {
                if let Some(written) = origin.written() {
                    spans.props.insert((node.0, binding.id), written.span);
                }
            }
        }
        if !plan.node(node).handlers.is_empty() {
            for attr in attrs.iter().filter(|attr| attr.written) {
                if let Some(event) = exact_plan::EventKind::from_name(&attr.name) {
                    spans.events.insert((node.0, event as u32), attr.span);
                }
            }
        }
    }

    /// Append the body's local instance tree once. A shared declaration has no single outer call.
    pub(crate) fn shared_body(&mut self, body: &Component, instances: Option<&[Instance]>) -> u32 {
        let base = self.instances.len() as u32;
        if let Some(instances) = instances {
            self.instances
                .extend(instances.iter().cloned().map(|mut instance| {
                    instance.parent = instance.parent.map(|parent| base + parent);
                    instance
                }));
        } else {
            self.instances.push(Instance {
                component: body.name.clone(),
                parent: None,
                span: None,
            });
            let capture = self.capture_uses;
            self.instances
                .extend(Node::walk(&body.view).filter_map(|node| {
                    let Node::Use { name, span, .. } = node else {
                        return None;
                    };
                    Some(Instance {
                        component: name.clone(),
                        parent: Some(base),
                        span: capture.then_some(*span),
                    })
                }));
        }
        base
    }

    /// Whether this compile captures development caller locations.
    pub fn captures_callers(&self) -> bool {
        self.capture_uses
    }

    pub(crate) fn region(&mut self, tag: u32, span: Span, active: Option<u32>) {
        self.regions.push(
            active
                .or_else(|| self.region_tags.get(&tag).copied())
                .unwrap_or(0),
        );
        let end = self.extents.get(&span).copied().unwrap_or(span);
        self.region_spans.push((span, end));
    }

    /// Every plan region has its declaring instance and span, in plan order.
    /// A region lowered without its site shifts every later region's owner
    /// onto the wrong declaration, so the map is refused instead.
    pub(crate) fn check_regions(&self, regions: usize, at: Span) -> Result<(), crate::LowerError> {
        if self.regions.len() == regions && self.region_spans.len() == regions {
            return Ok(());
        }
        Err(crate::LowerError {
            id: "lower-region-sites",
            message: format!(
                "the plan has {regions} regions but lowering recorded {} region owners and {} \
                 region spans; record `Sites::region` beside each region the lowering creates",
                self.regions.len(),
                self.region_spans.len()
            ),
            span: at,
        })
    }

    /// The declarations' sites from the expansion; nodes are pushed as the
    /// lowering emits them.
    pub(crate) fn declared(
        file: &contract_syntax::File,
        ex: &Expanded,
        capture: CaptureSites,
    ) -> Sites {
        let root = &ex.root;
        let declared = |name: &str, span: Span, instance: u32| Declared {
            name: name.to_string(),
            span,
            instance,
            component: None,
        };
        let resource = |name: &str, r: &contract_syntax::ResourceDecl| {
            let mut site = declared(name, r.span, 0);
            site.component = r
                .name
                .rsplit_once('@')
                .map(|(_, component)| component.to_string());
            site
        };
        Sites {
            capture_omissions: matches!(
                capture,
                CaptureSites::WithOmissions
                    | CaptureSites::Admission
                    | CaptureSites::Selection
                    | CaptureSites::Publication { omissions: true }
            ),
            capture_uses: capture != CaptureSites::Verification,
            surface_signatures: matches!(capture, CaptureSites::Publication { .. })
                .then(Default::default),
            binding_spans: matches!(
                capture,
                CaptureSites::Admission | CaptureSites::Publication { .. }
            )
            .then(|| BindingSpans {
                literal_props: capture == CaptureSites::Admission,
                ..Default::default()
            }),
            tool_names: if capture == CaptureSites::Admission {
                root.tools
                    .iter()
                    .map(|tool| file.names.name(tool.span))
                    .collect()
            } else {
                Box::default()
            },
            mouse_detail: None,
            translations: (capture == CaptureSites::Admission).then(Default::default),
            commands: matches!(
                capture,
                CaptureSites::Admission | CaptureSites::Publication { .. }
            )
            .then(Default::default),
            selections: Vec::new(),
            selection_program: None,
            attribute_arms: Vec::new(),
            arm_program: Vec::new(),
            pending: Vec::new(),
            #[cfg(test)]
            authored_attribute_entries: 0,
            extents: file.names.extents.clone(),
            instances: ex.instances.clone(),
            component_uses: Vec::new(),
            regions: Vec::new(),
            region_spans: Vec::new(),
            region_tags: ex.region_instances.clone(),
            nodes: Vec::new(),
            writes: Vec::new(),
            timers: root.tasks.iter().map(|task| task.span).collect(),
            sequences: root
                .sequences
                .iter()
                .map(|sequence| sequence.span)
                .collect(),
            slots: root
                .states
                .iter()
                .zip(&ex.state_instances)
                .map(|(s, i)| declared(&s.name, s.span, *i))
                .chain(root.mutations.iter().map(|m| declared(&m.name, m.span, 0)))
                .collect(),
            derives: root
                .derives
                .iter()
                .map(|d| declared(&d.name, d.span, 0))
                .collect(),
            resources: root
                .resources
                .iter()
                .map(|r| resource(&r.name, r))
                .chain(root.resources.iter().filter_map(|r| {
                    r.placeholder
                        .as_ref()
                        .filter(|p| p.source != contract_types::placeholder::EMPTY)
                        .map(|_| resource(&format!("{}#else", r.name), r))
                }))
                .collect(),
            actions: root
                .actions
                .iter()
                .zip(&ex.action_instances)
                .map(|(a, i)| declared(&a.name, a.span, *i))
                .collect(),
        }
    }
}

/// A node's site: its element, every style row it binds, by origin, and
/// its looks' rows.
pub(crate) fn node_site(
    span: Span,
    instance: u32,
    parent: Option<u32>,
    button: Option<ButtonSite>,
    bindings: &[BindingsRow],
    origins: &[Origin],
    looks: Vec<(&'static str, Vec<(StyleId, Origin)>)>,
) -> NodeSite {
    NodeSite {
        span,
        end: span,
        instance,
        component_def: None,
        parent,
        slot_hosts: Vec::new(),
        rows: style_rows(bindings, origins),
        omitted: Vec::new(),
        looks,
        button,
        part: None,
        library: None,
    }
}

/// The style rows of `bindings`, each with its origin.
pub(crate) fn style_rows(bindings: &[BindingsRow], origins: &[Origin]) -> Vec<(StyleId, Origin)> {
    bindings
        .iter()
        .zip(origins)
        .filter(|(b, _)| b.kind == BindingKind::Style)
        .filter_map(|(b, o)| StyleId::from_bit(b.id as u32).map(|row| (row, o.clone())))
        .collect()
}

#[cfg(test)]
#[path = "sites/region_tests.rs"]
mod region_tests;
