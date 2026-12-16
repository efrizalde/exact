//! Shared `ReorderDrop` validation and dispatch in `CoreEngine` (`LLP 1215.004` D3, P13).

use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::scene_delta::{columns::Value as ColValue, ReaderProjection, StringProperty};
use exact_core_plan::vocab::{NodeType, PropId};
use exact_plan::Value;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    #[cfg(exact_native)]
    pub(super) fn dispatch_native_reorder_drop(
        &mut self,
        target: exact_scene::Target,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some(p) = exact_scene::parse_reorder_drop_payload(value) else {
            return Verdict::AppRefused;
        };
        if self
            .displayed(target, |scene, t| {
                t.revision != 0
                    && t.revision <= scene.header.revision
                    && scene.item(t.node).is_some_and(|i| {
                        i.node.generation == t.generation
                            && i.node.flags & exact_scene::flag::DISABLED == 0
                    })
                    && !scene.inert(t.node)
            })
            .is_none()
        {
            return Verdict::Dropped;
        }
        let Some((target_id, item_val, before_val, record_val)) =
            self.prepare_drop(target.node, target.generation, p)
        else {
            return Verdict::Dropped;
        };
        let session = self.session.as_mut().expect("mounted session");
        let sample = {
            #[cfg(not(exact_core_no_std))]
            let cached = self.timing.arm.turn_sample;
            #[cfg(exact_core_no_std)]
            let cached = None;
            cached.or_else(|| self.timing.clock.as_mut().map(|clock| clock()))
        };
        let changed = match session
            .dispatch_reorder_drop(target_id, item_val, before_val, record_val, sample)
        {
            Ok(changed) => changed,
            Err(error) => {
                self.log.refused.push((
                    self.log.forgotten + self.log.turns.len() as u64,
                    refusal::Reason::Action(ActionRefusal::new(
                        session.handler(target_id, exact_plan::EventKind::Reorderdrop),
                        error,
                        false,
                    )),
                ));
                return Verdict::CommitRefused;
            }
        };
        let mut did_route_change = false;
        for slot in changed {
            writes.push(journal::write(
                &self.plan,
                slot,
                session.slot(slot).unwrap(),
            ));
            if Some(slot) == self.plan.router {
                routing::reproject::<DATA, ROUTES, SELECT>(
                    &self.plan,
                    session,
                    self.window.split_geometry(),
                    &mut self.url,
                    &mut self.view.entries,
                    &self.view.covered,
                );
                self.view.status.changed(true);
                did_route_change = true;
            }
        }
        let (did_reset, opened_windows) =
            Self::collect_window_commit(session, self.window.webpage_origin.as_deref());
        self.view.status.changed(false);
        self.apply_window_commit(did_route_change, did_reset, opened_windows);
        Verdict::Accepted
    }

    pub(super) fn prepare_drop(
        &mut self,
        node: u32,
        generation: u32,
        p: exact_scene::ReorderDropPayload,
    ) -> Option<(exact_core::SlotId, Value, Value, Value)> {
        let session = self.session.as_ref()?;
        let target_id = session.shown_target(&self.view.numbers, node, generation)?;
        session.handler(target_id, exact_plan::EventKind::Reorderdrop)?;
        let reader = session.reader();
        if !slot_live(&reader, target_id) {
            return None;
        }
        let target_row = reader.get(target_id)?;
        if !self
            .view
            .sites
            .site(session.core(), target_id)
            .is_some_and(|(_, site)| site.node_type == NodeType::List as u8)
        {
            return None;
        }
        let target_authored_id = target_row
            .properties
            .owned(StringProperty::Id)
            .ok()
            .flatten()
            .unwrap_or_default();
        if target_authored_id != p.to_list_id {
            return None;
        }
        let target_group = carried_str(&target_row.properties, PropId::ReorderGroup);

        let source_id = if p.from_list_id == p.to_list_id {
            target_id
        } else {
            let group = target_group.as_deref().filter(|g| !g.is_empty())?;
            self.find_unique_group_list(session, &reader, group, &p.from_list_id)?
        };

        let item_ident = format!("s:{}", p.item_key);
        let before_ident = p.before_key.as_deref().map(|b| format!("s:{b}"));

        // The full index retains the source even after it scrolls out of view.
        let current_next = session.list_reorder_next_key(source_id, &item_ident)?;
        if let Some(ref b_ident) = before_ident {
            if !session.list_reorder_has_key(target_id, b_ident) {
                return None;
            }
        }
        if source_id == target_id {
            if current_next == before_ident {
                return None;
            }
        } else if session.list_reorder_has_key(target_id, &item_ident) {
            return None;
        }

        // Record PendingDrop anchor exclusion before running the action.
        let session = self.session.as_mut().expect("mounted session");
        session.list_remember_reorder_drop(target_id, item_ident.clone(), before_ident);
        if source_id != target_id {
            session.list_remember_reorder_drop(source_id, item_ident, None);
        }

        let item_val = Value::str(&p.item_key);
        let before_val = p
            .before_key
            .as_deref()
            .map_or(Value::NONE, |b| Value::some(Value::str(b)));
        let record_val =
            Value::record(vec![Value::str(&p.from_list_id), Value::str(&p.to_list_id)]);
        Some((target_id, item_val, before_val, record_val))
    }

    fn find_unique_group_list(
        &self,
        session: &exact_core_plan::Session<DATA, SELECT>,
        reader: &ReaderProjection,
        group: &str,
        list_id: &str,
    ) -> Option<exact_core::SlotId> {
        let mut found = None;
        let mut count = 0usize;
        for i in 0..reader.len() {
            let Some(row) = reader.node_at(i) else {
                continue;
            };
            let slot = row.id;
            if self
                .view
                .sites
                .site(session.core(), slot)
                .is_some_and(|(_, site)| site.node_type == NodeType::List as u8)
            {
                let authored = row
                    .properties
                    .owned(StringProperty::Id)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                if authored == list_id
                    && carried_str(&row.properties, PropId::ReorderGroup).as_deref() == Some(group)
                    && slot_live(reader, slot)
                {
                    found = Some(slot);
                    count += 1;
                }
            }
        }
        (count == 1).then_some(found?)
    }
}

fn slot_live(reader: &ReaderProjection, id: exact_core::SlotId) -> bool {
    reader.get(id).is_some()
        && reader
            .ancestor(id, |slot| {
                let Some(row) = reader.get(slot) else {
                    return true;
                };
                if row
                    .layout
                    .is_some_and(|l| l.display == exact_core::style_ir::Display::None)
                {
                    return true;
                }
                row.properties.carried().is_some_and(|set| {
                    matches!(set.get(PropId::Disabled as u16), Some(ColValue::Bool(true)))
                        || matches!(set.get(PropId::Inert as u16), Some(ColValue::Bool(true)))
                })
            })
            .is_none()
}

fn carried_str(props: &exact_core::scene_delta::Properties, prop: PropId) -> Option<String> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Str(s)) => s.try_string().ok(),
        _ => None,
    }
}

fn carried_num(props: &exact_core::scene_delta::Properties, prop: PropId) -> Option<f64> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Int(n)) => Some(*n as f64),
        Some(ColValue::Float(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}

fn carried_bool(props: &exact_core::scene_delta::Properties, prop: PropId) -> Option<bool> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Bool(b)) => Some(*b),
        _ => None,
    }
}

#[cfg(exact_native)]
pub(super) fn publish_reorder(
    core: &exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    numbers: &exact_core::scene_names::NodeNumbers,
    site_of: impl Fn(exact_core::SlotId) -> Option<(exact_scene::Kind, exact_core_plan::Site)>,
    sides: &mut exact_scene::Sides,
) {
    use exact_scene::Reorder;
    collect_reorder(
        core,
        reader,
        numbers,
        |id| site_of(id).is_some_and(|(_, s)| s.node_type == NodeType::List as u8),
        |part| {
            let (record, text) = match part {
                ReorderPart::List {
                    node,
                    count,
                    first_y,
                    mut id,
                    group,
                } => {
                    let len = u32::try_from(id.len()).unwrap_or(u32::MAX);
                    id.push_str(&group);
                    (Reorder::new(node, 0, 0, 0, 0, count, len, first_y), id)
                }
                ReorderPart::Row {
                    node,
                    list,
                    index,
                    key,
                } => (Reorder::new(node, 1, list, node, 0, index, 0, 0.), key),
                ReorderPart::Handle {
                    node,
                    list,
                    row,
                    disabled,
                    id,
                } => (
                    Reorder::new(node, 2, list, row, u32::from(disabled), 0, 0, 0.),
                    id,
                ),
            };
            crate::publication::insert(sides, record, text);
        },
    );
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReorderPart {
    List {
        node: u32,
        count: u32,
        first_y: f32,
        id: String,
        group: String,
    },
    Row {
        node: u32,
        list: u32,
        index: u32,
        key: String,
    },
    Handle {
        node: u32,
        list: u32,
        row: u32,
        disabled: bool,
        id: String,
    },
}

pub(super) fn collect_reorder(
    core: &exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    numbers: &exact_core::scene_names::NodeNumbers,
    is_list: impl Fn(exact_core::SlotId) -> bool,
    mut emit: impl FnMut(ReorderPart),
) {
    let mut lists_with_handles: alloc::collections::BTreeSet<exact_core::SlotId> =
        alloc::collections::BTreeSet::new();
    let mut handle_rows: Vec<(u32, u32, u32, bool, String)> = Vec::new();
    for i in 0..reader.len() {
        let Some(row) = reader.node_at(i) else {
            continue;
        };
        let Some(target_id) =
            carried_str(&row.properties, PropId::ReorderFor).filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(handle_node) = numbers.held(row.id) else {
            continue;
        };
        let mut cur = Some(row.id);
        let mut row_node = 0u32;
        let mut list_slot = None;
        let mut disabled = false;
        while let Some(slot) = cur {
            let Some(cur_row) = reader.get(slot) else {
                break;
            };
            if carried_bool(&cur_row.properties, PropId::Disabled) == Some(true)
                || carried_bool(&cur_row.properties, PropId::Inert) == Some(true)
            {
                disabled = true;
            }
            if row_node == 0
                && carried_str(&cur_row.properties, PropId::ListItemKey)
                    .is_some_and(|s| s.starts_with("s:"))
            {
                row_node = numbers.held(slot).unwrap_or(0);
            }
            if slot != row.id
                && is_list(slot)
                && cur_row
                    .properties
                    .owned(StringProperty::Id)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(target_id.as_str())
            {
                list_slot = Some(slot);
                break;
            }
            cur = cur_row.layout.and_then(|l| l.parent);
        }
        if let Some(list_slot) = list_slot {
            if let Some(list_node) = numbers.held(list_slot) {
                if row_node != 0 {
                    lists_with_handles.insert(list_slot);
                    handle_rows.push((handle_node, list_node, row_node, disabled, target_id));
                }
            }
        }
    }

    let mut active_lists: alloc::collections::BTreeMap<exact_core::SlotId, u32> =
        alloc::collections::BTreeMap::new();
    for i in 0..reader.len() {
        let Some(row) = reader.node_at(i) else {
            continue;
        };
        if !is_list(row.id) {
            continue;
        }
        let Ok(Some(id)) = row.properties.owned(StringProperty::Id) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let group = carried_str(&row.properties, PropId::ReorderGroup).unwrap_or_default();
        if group.is_empty() && !lists_with_handles.contains(&row.id) {
            continue;
        }
        let Some(list_node) = numbers.held(row.id) else {
            continue;
        };
        let total_count = core.list_total_count(row.id).unwrap_or(0);
        // An empty destination has no mounted wrapper to supply the release target.
        let first_y = if total_count == 0 {
            core.scroll_port(row.id)
                .map_or(0., |port| port.top + port.padding[0])
        } else {
            0.
        };
        emit(ReorderPart::List {
            node: list_node,
            count: total_count,
            first_y,
            id,
            group,
        });
        active_lists.insert(row.id, list_node);
    }

    for i in 0..reader.len() {
        let Some(row) = reader.node_at(i) else {
            continue;
        };
        let Some(raw_key) = carried_str(&row.properties, PropId::ListItemKey)
            .and_then(|s| s.strip_prefix("s:").map(ToOwned::to_owned))
        else {
            continue;
        };
        let Some(parent_slot) = row.layout.and_then(|l| l.parent) else {
            continue;
        };
        let Some(&list_node) = active_lists.get(&parent_slot) else {
            continue;
        };
        let Some(row_node) = numbers.held(row.id) else {
            continue;
        };
        let logical_index = carried_num(&row.properties, PropId::AccessibilityPosInSet)
            .map(|v| (v as i64).saturating_sub(1).max(0) as u32)
            .unwrap_or(0);
        emit(ReorderPart::Row {
            node: row_node,
            list: list_node,
            index: logical_index,
            key: raw_key,
        });
    }
    for (node, list, row, disabled, id) in handle_rows {
        emit(ReorderPart::Handle {
            node,
            list,
            row,
            disabled,
            id,
        });
    }
}

#[cfg(all(test, exact_native))]
mod tests {
    use super::*;
    use exact_engine_api::{Engine, Viewport};
    use exact_scene::NativeEvent;

    fn host() -> HostInputs {
        crate::failure_tests::test_host(Viewport {
            width: 390.0,
            height: 600.0,
            font: 16.0,
        })
    }

    #[test]
    fn reorder_drop_validates_payload_single_and_cross_list_in_core_engine() {
        let src = r#"component App
  state left = ["a", "b", "c"]
  state right = ["d"]
  state log = ""
  action onDrop(item: string, before: option<string>, ev: ReorderEvent)
    let b = match before { case some(v) => v, case none => "end" }
    log = `${item}->${b}:${ev.from}->${ev.to}`
  view
    column
      list id="left" testId="left" virtualized=true reorderGroup="board" reorderdrop=onDrop estimated-item-height=40 height=200
        for row in left key=row
          column height=40
            box reorderFor="left" width=24 height=24
            text row
      list id="right" testId="right" virtualized=true reorderGroup="board" reorderdrop=onDrop estimated-item-height=40 height=200
        for row in right key=row
          column height=40
            box reorderFor="right" width=24 height=24
            text row
      text log testId="log"
"#;
        let plan = alloc::rc::Rc::new(contract::compile(src).expect("compile"));
        let mut engine = CoreEngine::new(&plan, 1, host()).expect("core engine");
        assert!(engine.open("/").is_ok());
        let rev = engine
            .take_revision()
            .expect("take_revision")
            .expect("first rev");
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(
                1,
                rev.header.revision,
                rev.header.generation,
            )),
            Verdict::Accepted
        );
        // Verify Table::Reorder rows were projected for both lists, rows, and handles.
        assert!(rev.reorders.iter().any(|r| r.role == 0 && r.index == 3));
        assert!(rev.reorders.iter().any(|r| r.role == 0 && r.index == 1));
        assert!(rev.reorders.iter().any(|r| r.role == 1));
        assert!(rev.reorders.iter().any(|r| r.role == 2));

        let mut snap = exact_scene::Snapshot::default();
        snap.apply(&rev).unwrap();
        let find = |e: &CoreEngine, s: &exact_scene::Snapshot, tid: &str| {
            let mut found = None;
            e.test_identifiers(None, |_, id, name| {
                if name == tid {
                    found = Some(id);
                }
            });
            let id = found.expect(tid);
            Target::new(s.header.revision, id, s.item(id).unwrap().node.generation)
        };
        let post_drop = |e: &mut CoreEngine, target: Target, value: &str| {
            e.post(Event::Native {
                target,
                kind: NativeEvent::ReorderDrop,
                request: 0,
                value: value.into(),
            })
        };
        let left_target = find(&engine, &snap, "left");

        // Malformed payload -> AppRefused pre-queue.
        assert_eq!(
            post_drop(&mut engine, left_target, "{bad"),
            Verdict::AppRefused
        );
        // Self-before -> AppRefused pre-queue.
        assert_eq!(
            post_drop(&mut engine, left_target, r#"["a","a","left","left"]"#),
            Verdict::AppRefused
        );
        // No-op (a is already immediately before b) -> Dropped at commit.
        assert_eq!(
            post_drop(&mut engine, left_target, r#"["a","b","left","left"]"#),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Dropped);

        // Valid single-list reorder: move "c" before "a".
        assert_eq!(
            post_drop(&mut engine, left_target, r#"["c","a","left","left"]"#),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let rev2 = engine.take_revision().unwrap().unwrap();
        engine.acknowledge(Acknowledgement::new(
            1,
            rev2.header.revision,
            rev2.header.generation,
        ));
        snap.apply(&rev2).unwrap();
        let log_target = find(&engine, &snap, "log");
        assert_eq!(
            snap.tables()
                .sides
                .texts
                .get(&u64::from(log_target.node))
                .map(|(_, s)| s.as_str()),
            Some("c->a:left->left")
        );

        // Valid cross-list move: move "b" from "left" to end of "right".
        let right_target = find(&engine, &snap, "right");
        assert_eq!(
            post_drop(&mut engine, right_target, r#"["b",null,"left","right"]"#),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let rev3 = engine.take_revision().unwrap().unwrap();
        engine.acknowledge(Acknowledgement::new(
            1,
            rev3.header.revision,
            rev3.header.generation,
        ));
        snap.apply(&rev3).unwrap();
        assert_eq!(
            snap.tables()
                .sides
                .texts
                .get(&u64::from(log_target.node))
                .map(|(_, s)| s.as_str()),
            Some("b->end:left->right")
        );
    }
}
