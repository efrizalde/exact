//! A cells list supplies the padding its row's author left unsaid. Compile that
//! decision against the host's metric column once for each row declaration.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{RegionLinks, StyleColumn};
use alloc::collections::BTreeMap;
use core::any::Any;
use exact_core::keyed::tree::Node;
use exact_core::scene_delta::Field;
use exact_core::style_ir::{StyleOperand, StylePropId as P, StyleRule, StyleValue};
use exact_core_eval::Trap;

pub(crate) fn pads_rows(p: &Plan, parent: NodesId) -> bool {
    bindings(p, parent).any(|b| {
        option(&b, PropId::ListRows) && crate::literal_value(p, &b) == Some(Value::Bool(true))
    })
}

fn defaults(
    p: &Plan,
    id: NodesId,
    host: &crate::Links,
    parent: Option<NodesId>,
) -> Vec<(P, Value)> {
    let n = p.node(id);
    let Some(parent) = parent.filter(|&id| p.node(id).node_type == NodeType::List as u8) else {
        return Vec::new();
    };
    let written = |style| {
        bindings(p, id).any(|b| b.written && b.kind == BindingKind::Style && b.id == style as u16)
    };
    let mut out = Vec::new();
    if enabled(p, parent) && fallback_eager(p, parent, host) && !written(StyleId::FlexShrink) {
        out.push((P::SHRINK, Value::Number(0.0)));
    }
    let column = host.style_column.unwrap_or(StyleColumn::Web);
    if column == StyleColumn::Terminal
        || !pads_rows(p, parent)
        || n.node_type == NodeType::TextInput as u8
        || n.node_type == NodeType::Control as u8 && !crate::sites::button(p, &n)
    {
        return out;
    }
    let Some(inset) = crate::vocab::list_row_inset(column) else {
        return out;
    };
    let padding = Value::Number(f64::from(inset));
    for (style, prop, v) in [
        (StyleId::PaddingLeft, P::PAD_LEFT, padding.clone()),
        (StyleId::PaddingRight, P::PAD_RIGHT, padding),
        (StyleId::BoxSizing, P::BOX_SIZING, Value::str("border-box")),
    ] {
        if !written(style) {
            out.push((prop, v));
        }
    }
    out
}

pub(crate) fn rules(p: &Plan, id: NodesId, host: &crate::Links, out: &mut Vec<StyleRule>) {
    for (property, value) in defaults(p, id, host, p.layout_parent(&p.node(id))) {
        let v = match value {
            Value::Number(n) if property == P::SHRINK => StyleValue::Factor((n as f32).to_bits()),
            Value::Number(n) => StyleValue::Length((n * 64.) as i32),
            _ => StyleValue::Keyword(1),
        };
        out.push(StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: out.len() as u32,
            property,
            operand: StyleOperand::Implied(v),
        });
    }
}
type Program = Box<dyn Any>;
struct Cells {
    program: Program,
    links: RegionLinks,
    fields: BTreeMap<u32, Vec<(P, Value)>>,
}
impl Cells {
    fn get(program: &dyn Any) -> Result<&Self, Trap> {
        program.downcast_ref().ok_or(Trap::Malformed { pc: 0 })
    }
    fn apply(&self, nodes: &mut [Node<Value>]) {
        for node in nodes {
            if let Some(fields) = self.fields.get(&node.declaration) {
                node.fields.extend(
                    fields
                        .iter()
                        .map(|(prop, v)| (Field::Style(*prop, false), Some(v.clone()))),
                );
            }
            self.apply(&mut node.children);
        }
    }
}

pub(crate) fn authored(program: &dyn Any) -> &dyn Any {
    program
        .downcast_ref::<Cells>()
        .map_or(program, |cells| cells.program.as_ref())
}

/// A region's original entries continue to render the authored bindings. Only
/// a region with a cell row links this final application of its implied fields.
pub(crate) fn select(
    p: &Plan,
    host: &crate::Links,
    mut links: RegionLinks,
    program: Program,
) -> (RegionLinks, Program) {
    let parent = p.layout_parents();
    let fields = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm.is_some())
        .filter_map(|(i, node)| {
            let values = defaults(p, NodesId(i as u32), host, parent(&node));
            (!values.is_empty()).then_some((i as u32, values))
        })
        .collect::<BTreeMap<_, _>>();
    if fields.is_empty() {
        return (links, program);
    }
    let cells = Box::new(Cells {
        program,
        links,
        fields,
    });
    links.render = |erased, p, scope, previous, writes, hook| {
        let cells = Cells::get(erased)?;
        let (mut nodes, live) =
            (cells.links.render)(&*cells.program, p, scope, previous, writes, hook)?;
        cells.apply(&mut nodes);
        Ok((nodes, live))
    };
    if let Some(k) = links.kept.as_mut() {
        k.rows = |erased| {
            let c = Cells::get(erased).ok()?;
            (c.links.kept?.rows)(&*c.program)
        };
        k.occurrences = |erased, p, region, scope, kept| {
            let c = Cells::get(erased)?;
            (c.links.kept.expect("keyed cell").occurrences)(&*c.program, p, region, scope, kept)
        };
        k.occurrence = |erased,
                        p,
                        region,
                        path,
                        context,
                        scope,
                        previous,
                        writes,
                        live,
                        keyed,
                        index,
                        hook| {
            let c = Cells::get(erased)?;
            let mut row = (c.links.kept.expect("keyed cell").occurrence)(
                &*c.program,
                p,
                region,
                path,
                context,
                scope,
                previous,
                writes,
                live,
                keyed,
                index,
                hook,
            )?;
            c.apply(&mut row.nodes);
            Ok(row)
        };
    }
    (links, cells)
}
