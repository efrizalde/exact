/// A side table's rows by key, each with its string (the record's string range is empty).
#[cfg(not(any(test, exact_chunked_rows)))]
pub type Rows<R> = alloc::collections::BTreeMap<u64, (R, String)>;
#[cfg(any(test, exact_chunked_rows))]
pub use crate::rows::Rows;
/// A value, or a refusal that names its fix.
pub(crate) type Refused<T> = Result<T, String>;
/// Done, or a refusal that names its fix.
pub(crate) type Refusal = Refused<()>;
/// The `index`th of the space-separated spellings `all`, or empty.
#[inline(never)]
pub(crate) fn spelling(all: &'static str, index: u32) -> &'static str {
    let mut words = all.split(' ');
    words.nth(index as usize).unwrap_or_default()
}

/// The position of `name` among the space-separated spellings `all`, ASCII case-insensitively.
#[inline(never)]
pub(crate) fn spelled(all: &str, name: &str) -> Option<u32> {
    let position = all.split(' ').position(|s| s.eq_ignore_ascii_case(name))?;
    u32::try_from(position).ok()
}

/// A set of node ids.
type Ids = alloc::collections::BTreeSet<u32>;

/// A table keyed by node or visit, beside the node table. Generated for each from the table.
pub trait Side: Copy + PartialEq + core::fmt::Debug + Default {
    const TABLE: Table;
    /// Keyed by node: removing the node removes its row.
    const BY_NODE: bool;
    const HAS_TEXT: bool;
    fn key(&self) -> u64;
    /// Validate the constraints declared on this record.
    fn validate(&self) -> Refusal;
    /// Validate the UTF-8 string payload carried by this record, if any.
    fn validate_text(&self, text: &str) -> Refusal;
    /// The record's string as an offset and count in the UTF-8 arena; `(0, 0)` for none.
    fn text(&self) -> (u32, u32);
    fn set_text(&mut self, at: (u32, u32));
    fn rows(r: &Revision) -> &Vec<Self>;
    fn rows_mut(r: &mut Revision) -> &mut Vec<Self>;
    fn of(s: &Sides) -> &Rows<Self>;
    fn of_mut(s: &mut Sides) -> &mut Rows<Self>;
}

/// An operation over every side table ([`each_side`]).
pub trait Visit {
    fn side<R: Side>(&mut self);
}

impl Header {
    /// A quick test for changed tables. Bit 63 covers every table numbered 63 or
    /// higher. The typed row arrays and removal records retain the exact identity.
    pub const fn table_bit(table: u32) -> u64 {
        1u64 << if table < 63 { table } else { 63 }
    }
}

impl Node {
    /// A node's key: its id and its id's generation.
    pub fn key(&self) -> u64 {
        u64::from(self.node) | u64::from(self.generation) << 32
    }
}

/// A node as the producer and a consumer hold it: its record, with its child list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub node: Node,
    pub children: Vec<u32>,
}

/// The content of a whole snapshot: the nodes in preorder and every side table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    pub roots: Vec<u32>,
    pub items: Vec<Item>,
    pub sides: Sides,
}

impl Tables {
    /// The tables a whole snapshot carries.
    pub fn of(whole: &Revision) -> Refused<Self> {
        if whole.header.whole == 0 {
            return Err("a change carries part of the tables; read a whole snapshot".into());
        }
        let (roots, items, sides) = sides::decode(whole)?;
        Ok(Self { roots, items, sides })
    }
}

fn len32(n: usize) -> Refused<u32> {
    u32::try_from(n).map_err(|_| "a revision table exceeds u32; split the screen".into())
}

#[cfg(test)]
fn entry_order(n: usize) -> Refused<u32> {
    let order = len32(n)?;
    if order >= Entry::BACK_GUARDED {
        return Err("a navigation stack order exceeds 31 bits; split the stack".into());
    }
    Ok(order)
}

#[cfg(test)]
#[test]
fn dimensions_entry_order_leaves_room_for_the_back_guard() {
    assert_eq!(entry_order((1 << 31) - 1), Ok((1 << 31) - 1));
    assert!(entry_order(1 << 31).is_err(), "the order consumes the guard bit");
}

/// Pack header, roots, nodes, and initial removals without side tables.
fn encode_nodes_only<'a>(
    header: Header,
    roots: &[u32],
    items: impl ExactSizeIterator<Item = &'a Item> + Clone,
    removals: Vec<Removal>,
) -> Refused<Revision> {
    let mut r = Revision { header, ..Revision::default() };
    r.header.roots = len32(roots.len())?;
    let children_len = roots.len() + items.clone().map(|item| item.children.len()).sum::<usize>();
    if children_len > 0 {
        r.children.reserve_exact(children_len);
        r.children.extend_from_slice(roots);
    }
    if items.len() > 0 {
        r.header.tables |= Header::table_bit(Table::Node as u32);
        r.nodes.reserve_exact(items.len());
        for item in items {
            let mut node = item.node;
            node.children_offset = len32(r.children.len())?;
            node.children_count = len32(item.children.len())?;
            r.children.extend_from_slice(&item.children);
            r.nodes.push(node);
        }
    }
    r.header.tables |= removals.iter().fold(0u64, |m, rem| m | Header::table_bit(rem.table));
    r.removals = removals;
    Ok(r)
}

/// Pack records and arenas from an item iterator.
fn encode_iter<'a>(
    header: Header,
    roots: &[u32],
    items: impl ExactSizeIterator<Item = &'a Item> + Clone,
    sides: &Sides,
    removals: Vec<Removal>,
) -> Refused<Revision> {
    let mut r = encode_nodes_only(header, roots, items, removals)?;
    let mut feed = sides::Feed(&mut r, sides, Ok(()));
    each_side(&mut feed);
    feed.2?;
    Ok(r)
}

/// Pack records and arenas: `items` and `sides` are the rows carried, `removals` the keys.
fn encode(
    header: Header,
    roots: &[u32],
    items: &[&Item],
    sides: &Sides,
    removals: Vec<Removal>,
) -> Refused<Revision> {
    encode_iter(header, roots, items.iter().copied(), sides, removals)
}

impl Entry {
    /// Nonzero modal presentation group id for a modal root and its pushed descendants;
    /// `None` for non-modal entries. Distinct from `presented_stack`, which owns tab-stack selection.
    pub fn modal_group_id(&self) -> Option<u32> {
        (self.modal_group != 0).then_some(self.modal_group)
    }
}

impl Revision {
    /// Refuse, by name, the first kind or authored role in this revision that `host` does not
    /// present, so that a host never shows a node it would draw or expose wrongly.
    pub fn presentable(&self, host: Host) -> Refusal {
        self.check_presentation(host, |_| false)
    }

    fn check_presentation(&self, host: Host, drawn: impl Fn(Kind) -> bool) -> Refusal {
        for n in &self.nodes {
            let kind = Kind::of(n.kind);
            if !kind.is_some_and(|k| k.presented(host) || drawn(k)) {
                return Err(unpresented(host, n.node, kind.map(Kind::name)));
            }
        }
        for r in &self.roles {
            let role = Role::of(r.role);
            if !role.is_some_and(|v| v.presented(host)) {
                return Err(unpresented(host, r.node, role.map(Role::name)));
            }
        }
        Ok(())
    }
}

#[cold]
fn unpresented(host: Host, node: u32, name: Option<&str>) -> String {
    format!(
        "{} does not present {} (node {node}); see scene/tables/scene.json",
        host.name(),
        name.unwrap_or("a value outside the scene's table")
    )
}
