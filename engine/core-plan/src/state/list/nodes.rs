use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::PropId;
use exact_core::layout_seam::LayoutKind;
use exact_core::style_ir::StylePropId as P;

pub(super) fn fields(list: &List, child: Child) -> Vec<(Field, Option<Value>)> {
    let style = |p, v| (Field::Style(p, true), Some(v));
    let column = |id: PropId, v| {
        (
            Field::Column(id as u16, crate::carried_kind(id as u16).unwrap()),
            Some(v),
        )
    };
    let width = style(P::WIDTH, Value::str("100%"));
    let shrink = style(P::SHRINK, Value::Number(0.));
    match child {
        Child::Space(_, height) => vec![
            width,
            shrink,
            style(P::HEIGHT, Value::Number(height)),
            column(PropId::AccessibilityElementsHidden, Value::Bool(true)),
        ],
        Child::Row(i) => vec![
            width,
            shrink,
            style(P::DISPLAY, Value::str("flex")),
            style(P::FLEX_DIRECTION, Value::str("column")),
            style(P::MIN_WIDTH, Value::Number(0.)),
            style(P::BOX_SIZING, Value::str("border-box")),
            column(PropId::ListItemKey, Value::str(&list.row(i).identity)),
            column(PropId::AccessibilityPosInSet, Value::Number((i + 1) as f64)),
            column(
                PropId::AccessibilitySetSize,
                Value::Number(list.len() as f64),
            ),
            (Field::Role, Some(Value::str("listitem"))),
        ],
    }
}

pub(super) fn view(list: &List, child: Child, children: Vec<Node<Value>>) -> Node<Value> {
    Node {
        row: exact_core_regions::Row {
            key: list.key(child),
            text: None,
            test_id: None,
        },
        declaration: crate::lists::VIEW,
        kind: LayoutKind::Container,
        fields: fields(list, child),
        children,
    }
}

#[test]
fn wrapper_fields_fill_one_buffer() {
    let p = contract::compile(r#"component App:
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="list":
      for i in [1, 2] key=i:
        view height=24
"#).unwrap();
    let session = crate::boot(&p, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let list = session.list(session.target("list").unwrap()).unwrap();
    for (child, len) in [(Child::Row(1), 10), (Child::Space(1, 12.), 4)] {
        let mut values = Vec::new();
        let calls = crate::state::work_tests::allocations(|| values = fields(list, child));
        assert_eq!(calls, 1);
        assert_eq!(values.len(), len);
        assert_eq!(values.capacity(), len);
    }
}
