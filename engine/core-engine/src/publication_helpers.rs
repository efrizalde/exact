//! Navigation-keyed projection helpers, back-guard scans, and scene extent accounting
//! (split from `publication.rs` to stay under the 1,500-line source cap).
use super::*;

// An unpainted box normally has no UIView. Give a local region reader a
// default margin row, replaced below by any authored margin inputs.
#[cfg(exact_native)]
pub(super) fn mount_view_reader(
    core: &exact_core::CoreSession,
    slot: SlotId,
    node: u32,
    sides: &mut exact_scene::Sides,
) {
    let regions = core.layout_driver().and_then(|d| d.view_regions());
    if regions
        .and_then(|v| v.get(&slot))
        .is_some_and(|r| r.edges != 0)
    {
        side(
            sides,
            exact_scene::ViewMargins::new(node, 0, 0, 0, 0., 0., 0., 0.),
        );
    }
}

impl<const SELECT: u32> Sites<SELECT> {
    pub(super) fn repeated_site(&self, declared: exact_plan::NodesId) -> Option<(Kind, Site)> {
        let read = || {
            #[cfg(test)]
            self.repeated_reads.set(self.repeated_reads.get() + 1);
            Self::kind(
                &self.plan,
                Site::with_styles(&self.plan, declared, None, self.clips),
                None,
                self.hidden_text,
            )
            .ok()
        };
        // Only declaration facts are shared. A control's live role and value
        // still select its kind each time the row is projected.
        #[cfg(exact_host_appkit)]
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            return *self
                .repeated
                .borrow_mut()
                .entry(declared.0)
                .or_insert_with(read);
        }
        read()
    }
}

pub(super) fn header_flags<const SELECT: u32>(
    plan: &exact_plan::Plan,
    site: exact_core_plan::Site,
    row: &TextNode,
) -> u32 {
    if SELECT & exact_core_plan::PROPERTY_WORDS != 0
        && row.layout.is_some_and(|layout| layout.sticky_top_edge())
        && site.declaration != exact_core_plan::lists::VIEW
        && exact_core_plan::Site::section_header(plan, exact_plan::NodesId(site.declaration))
    {
        exact_scene::flag::STICKYTOPHEADER
    } else {
        0
    }
}

pub(super) fn custom_radio_group<const SELECT: u32>(role: u32, row: &TextNode) -> bool {
    SELECT & exact_core_plan::PROPERTY_WORDS != 0
        && role == exact_scene::Role::Radiogroup as u32
        && row.layout.is_some_and(|layout| layout.appearance & 3 == 2)
}

pub(super) fn editor_flags(kind: Kind, row: &TextNode) -> u32 {
    #[cfg(all(exact_native, exact_date_input))]
    if kind == Kind::Date && row.properties.flag(PropId::Editable as u16) == Some(false) {
        return exact_scene::flag::FIELDREADONLY;
    }
    if kind != Kind::Field {
        return 0;
    }
    let multiline = row
        .properties
        .string(StringProperty::SemanticTag)
        .is_some_and(|t| t == "textarea");
    // The low two bits hold the computed appearance, including an implied
    // none when an authored background or border resolves to transparent.
    let bare = row.layout.is_some_and(|layout| layout.appearance & 3 == 2);
    (u32::from(multiline) * exact_scene::flag::FIELDMULTILINE)
        | (u32::from(bare) * exact_scene::flag::FIELDBARE)
}

/// The rows a navigation entry is read from: each node with a back action, and each node
/// with a navigation key below one, with its key and outlet, by node and by key. A visit's
/// entry names the first such node in preorder whose key is the visit's, and its outlet.
#[derive(Clone, Default)]
pub(crate) struct Keyed {
    pub backs: alloc::collections::BTreeSet<u32>,
    pub nodes: alloc::collections::BTreeMap<u32, (u64, u32)>,
    pub by_key: alloc::collections::BTreeMap<u64, alloc::collections::BTreeSet<u32>>,
}

impl Keyed {
    /// Whether the node is held as keyed below an outlet or as having a back action.
    pub fn holds(&self, node: u32) -> bool {
        self.nodes.contains_key(&node) || self.backs.contains(&node)
    }
    pub(crate) fn walked_with_key(&mut self, host: &HostRow, key: Option<u64>) {
        if host
            .row
            .properties
            .string(StringProperty::NavigationBack)
            .is_some()
        {
            self.backs.insert(host.node);
        }
        if let (Some(key), Some(outlet)) = (key, host.outlet) {
            self.put(host.node, Some((key, outlet)));
        }
    }
    /// Make `node` a keyed node below an outlet, or no longer one.
    pub fn put(&mut self, node: u32, keyed: Option<(u64, u32)>) {
        if let Some((key, _)) = self.nodes.remove(&node) {
            let set = self
                .by_key
                .get_mut(&key)
                .expect("a keyed node is listed by key");
            set.remove(&node);
            if set.is_empty() {
                self.by_key.remove(&key);
            }
        }
        if let Some((key, outlet)) = keyed {
            self.nodes.insert(node, (key, outlet));
            self.by_key.entry(key).or_default().insert(node);
        }
    }
}

/// Whether a row carries `navigationSplit="placeholder"` (`LLP 1212.003` D1).
pub(crate) fn is_split_placeholder(row: &exact_core::scene_delta::TextNode) -> bool {
    let id = exact_core_plan::vocab::PropId::NavigationSplit as u16;
    row.properties.carried().is_some_and(|s| {
        matches!(s.get(id), Some(exact_core::scene_delta::columns::Value::Str(t)) if *t == "placeholder")
    })
}

/// Whether a row carries a navigation key, a back action, or a split placeholder.
pub(crate) fn navigates(row: &exact_core::scene_delta::TextNode) -> bool {
    row.properties
        .string(StringProperty::NavigationKey)
        .is_some()
        || row
            .properties
            .string(StringProperty::NavigationBack)
            .is_some()
        || is_split_placeholder(row)
}

/// A scene's node items and side rows, and the bytes they hold: what comparing or copying
/// it visits. Development builds read it for the table-work counters.
#[cfg(debug_assertions)]
pub(crate) fn extent(t: &Tables) -> (u64, u64) {
    struct Rows<'a>(&'a exact_scene::Sides, u64, u64);
    impl exact_scene::Visit for Rows<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            for (_, text) in R::of(self.0).values() {
                self.1 += 1;
                self.2 += (core::mem::size_of::<(u64, R, String)>() + text.len()) as u64;
            }
        }
    }
    let mut rows = Rows(&t.sides, 0, 0);
    exact_scene::each_side(&mut rows);
    let items = t.items.len() as u64;
    let children: usize = t.items.iter().map(|i| i.children.len()).sum();
    let bytes = items * core::mem::size_of::<Item>() as u64 + 4 * children as u64;
    (items + rows.1, bytes + rows.2)
}

#[cfg(not(debug_assertions))]
pub(crate) fn extent(_: &Tables) -> (u64, u64) {
    (0, 0)
}

pub(crate) fn fault(e: exact_core::CoreFault) -> String {
    format!("published scene: {e:?}")
}

/// The side tables in the order every revision builder visits them.
struct Order(Vec<u32>);
impl exact_scene::Visit for Order {
    fn side<R: exact_scene::Side>(&mut self) {
        self.0.push(R::TABLE as u32);
    }
}

pub(super) fn sort_removals(removals: &mut [exact_scene::Removal]) {
    let mut order = Order(Vec::new());
    exact_scene::each_side(&mut order);
    let rank = |table: u32| order.0.iter().position(|&t| t == table);
    removals.sort_by_key(|r| (rank(r.table), r.key));
}

impl<const SELECT: u32> Sites<SELECT> {
    pub(crate) fn check_stacking_updates(
        &self,
        core: &exact_core_plan::paint::Reader<'_>,
        numbers: Option<&NodeNumbers>,
        last: &Projection,
        updates: &[TextNode],
    ) -> Option<Vec<(SlotId, crate::stacking::Inputs)>> {
        #[cfg(test)]
        if self.copy_stacking {
            drop(last.stacking_inputs.as_deref().cloned());
        }
        let inputs = (const { SELECT & exact_core_plan::PAINT_ORDER != 0 } && self.stacking)
            .then_some(last.stacking_inputs.as_deref())
            .flatten();
        let Some(inputs) = inputs else {
            return Some(Vec::new());
        };
        let reader = core.reader();
        let mut changed = Vec::new();
        for row in updates {
            let Some(held) = inputs.get(&row.id) else {
                continue;
            };
            let (kind, site) = self.site(core, row.id)?;
            let next = Self::stacking_inputs(core, row, kind, site);
            if next == *held {
                continue;
            }
            let numbers = numbers.filter(|_| next.own_eq(*held))?;
            for &child in &last.tables.items[last.rows.index(row.id)?].children {
                let id = numbers.id(child)?;
                let (_, s) = self.site(core, id)?;
                if crate::stacking::Inputs::child_reads_item(core, &reader.get(id)?, s) {
                    return None;
                }
            }
            changed.push((row.id, next));
        }
        Some(changed)
    }
}

/// The rows the pending delta rebuilds, held beside the last projection until the revision
/// they make is published.
#[derive(Default)]
pub(crate) struct Staged {
    #[cfg(exact_native)]
    pub(super) dialog_updates: Vec<(u32, crate::native::DialogEntry)>,
    pub(crate) stacking_updates: Vec<(SlotId, crate::stacking::Inputs)>,
    /// The records that changed, in preorder, with their children.
    pub items: Vec<(usize, Item)>,
    pub rows: exact_scene::Sides,
    pub removals: Vec<exact_scene::Removal>,
}

impl Staged {
    /// Seed: leave out the last changed side row, from the revision and the projection.
    #[cfg(test)]
    pub(crate) fn drop_last_row(&mut self) {
        struct Last<'a>(&'a mut exact_scene::Sides, bool);
        impl exact_scene::Visit for Last<'_> {
            fn side<R: exact_scene::Side>(&mut self) {
                if !self.1 {
                    self.1 = R::of_mut(self.0).pop_last().is_some();
                }
            }
        }
        exact_scene::each_side(&mut Last(&mut self.rows, false));
    }

    /// Install only the changed records, upserts, and removals into `last`.
    pub(crate) fn install(
        self,
        last: &mut Projection,
        rows: exact_scene::Sides,
        removals: &[exact_scene::Removal],
    ) {
        #[cfg(exact_native)]
        for (node, entry) in self.dialog_updates {
            last.dialogs.apply(node, entry);
        }
        for (at, item) in self.items {
            last.tables.items[at].node = item.node;
        }
        for r in removals {
            crate::carried::remove_table_key(&mut last.tables.sides, r.table, r.key);
        }
        crate::carried::merge_sides(&mut last.tables.sides, rows);
    }
}
