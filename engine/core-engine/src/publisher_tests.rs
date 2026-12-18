use super::*;
use exact_scene::Acknowledgement;

#[test]
fn a_parent_change_resends_the_unchanged_child_in_preorder() {
    let root = item(1, 1, &[2, 3]);
    let child = item(4, 1, &[]);
    let old = Tables {
        roots: vec![1],
        items: vec![
            root.clone(),
            item(2, 1, &[]),
            item(3, 1, &[4]),
            child.clone(),
        ],
        ..Tables::default()
    };
    let new = Tables {
        roots: vec![1],
        items: vec![root, item(2, 1, &[4]), child, item(3, 1, &[])],
        ..Tables::default()
    };
    let change = compare(&old, &new);
    assert_eq!(change.items, new.items[1..].iter().collect::<Vec<_>>());
    assert!(change.removals.is_empty());
}

fn item(node: u32, generation: u32, children: &[u32]) -> Item {
    let node = Node::new(node, generation, 0, 0, 0., 0., 10., 10.);
    Item {
        node,
        children: children.to_vec(),
    }
}
fn entry(visit: u64) -> (u64, (Entry, String)) {
    (
        visit,
        (Entry::new(visit, 0, 0, 0, 0, 1, 0, 0), format!("/{visit}")),
    )
}
struct Host(Publisher);
impl Host {
    /// A whole revision of a root, one child and one entry, acknowledged.
    fn new() -> Self {
        let mut p = Publisher::new(1, 1).unwrap().fold_behind();
        let mut sides = Sides::default();
        sides.entries.extend([entry(7)]);
        let tables = Tables {
            roots: vec![1],
            items: vec![item(1, 1, &[2]), item(2, 1, &[])],
            sides,
        };
        p.make(None, &tables).unwrap().expect("a whole revision");
        let mut host = Host(p);
        host.acknowledge();
        host
    }
    fn acknowledge(&mut self) {
        let ack = Acknowledgement::new(1, self.0.revision, 1);
        self.0.acknowledge(&ack).unwrap();
    }
    /// One acknowledged delta of these records, entries and removals.
    fn delta(&mut self, items: &[Item], entries: &[u64], gone: &[(u64, Table)]) {
        let mut rows = Sides::default();
        rows.entries.extend(entries.iter().map(|&v| entry(v)));
        if items.is_empty() && entries.is_empty() && gone.is_empty() {
            // A side row no shown part carries: the revision is nothing to acceptance.
            rows.labels.insert(2, (Default::default(), "a name".into()));
        }
        let change = Change {
            items: items.iter().collect(),
            rows,
            removals: gone
                .iter()
                .map(|&(k, t)| Removal::new(k, t as u32))
                .collect(),
        };
        self.0.change(&[1], change).unwrap().expect("a revision");
        self.acknowledge();
    }
    /// The nodes and entries the shown snapshot holds, read once.
    fn shown(&self) -> (Vec<(u32, u32)>, Vec<u64>) {
        let s = self.0.snapshot();
        let tables = s.tables();
        let nodes = tables
            .items
            .iter()
            .map(|i| (i.node.node, i.node.generation));
        (
            nodes.collect(),
            s.entries().iter().map(|(e, _)| e.visit).collect(),
        )
    }
}
const NODE: Table = Table::Node;

/// Deltas folded into one change leave the shown snapshot as they leave it applied one
/// by one, which a development build asserts at each read: a node and an entry made
/// and removed again are not named, a node updated and then removed is removed, and a
/// node replaced at another generation and then updated replaces the one held.
#[test]
fn deltas_behind_fold_into_the_change_they_make() {
    let mut host = Host::new();
    // A press, its reply and Back: the detail made, nothing shown, the detail removed.
    host.delta(&[item(1, 1, &[2, 3]), item(3, 1, &[])], &[8], &[]);
    host.delta(&[], &[], &[]);
    host.delta(
        &[item(1, 1, &[2])],
        &[],
        &[(3 | 1 << 32, NODE), (8, Table::Entry)],
    );
    assert_eq!(host.shown(), (vec![(1, 1), (2, 1)], vec![7]));
    // An update, then the removal of the node updated.
    host.delta(&[item(2, 1, &[])], &[], &[]);
    host.delta(&[item(1, 1, &[])], &[], &[(2 | 1 << 32, NODE)]);
    assert_eq!(host.shown(), (vec![(1, 1)], vec![7]));
    // A node made, replaced at another generation, then updated; an entry replaced.
    host.delta(&[item(1, 1, &[4]), item(4, 1, &[])], &[], &[]);
    assert_eq!(host.shown().0, vec![(1, 1), (4, 1)]);
    host.delta(
        &[item(4, 2, &[])],
        &[9],
        &[(4 | 1 << 32, NODE), (7, Table::Entry)],
    );
    host.delta(&[item(4, 2, &[])], &[], &[]);
    assert_eq!(host.shown(), (vec![(1, 1), (4, 2)], vec![9]));
}

/// Seed: a folded change that leaves out the removal of the node it replaces at another
/// generation is refused by the snapshot.
#[test]
#[should_panic(expected = "a published revision applies to the shown snapshot")]
fn a_fold_that_forgets_a_replaced_generation_is_refused() {
    let mut host = Host::new();
    host.0.shown.borrow_mut().1.forgets = true;
    host.delta(&[item(2, 2, &[])], &[], &[(2 | 1 << 32, NODE)]);
    host.delta(&[item(2, 2, &[])], &[], &[]);
    host.shown();
}
