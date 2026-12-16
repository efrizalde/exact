//! Compile a bundled image with the same geometry and paint rules as an inline SVG.
use exact_kernel_style::{PropValue, StyleValue};
use exact_plan::{asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow};
use exact_svg_file::SvgOp;
use exact_vector::record::{self, Record};
use std::collections::BTreeMap;

pub(super) fn glyph(name: &str) -> Result<Vec<u8>, String> {
    let art = exact_schema::symbol_path(name).ok_or("missing portable symbol path")?;
    let mut glyph = exact_vector::lower::template(art.view_box, art.d, art.even_odd)?;
    if !art.filled {
        use record::{Cap, Join, Paint};
        for shape in glyph
            .nodes
            .iter_mut()
            .filter_map(|node| node.shape.as_mut())
        {
            shape.fill = Paint::None;
            shape.stroke = Paint::Current;
            shape.width = 2.;
            shape.cap = Cap::Round;
            shape.join = Join::Round;
        }
    }
    record::try_encode(&glyph)
}

pub(super) fn compile(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut plan = PlanBuilder::new(0, 0);
    let mut bindings = BTreeMap::<u32, Vec<BindingsRow>>::new();
    let mut bind = |node, kind, id, value| {
        let mut code = Asm::new();
        match value {
            PropValue::Bool(b) => code.bool(b),
            PropValue::Str(s) => code.str(plan.str(&s)),
            PropValue::Int(i) => code.number(i as f64),
            PropValue::Float(n) => code.number(n),
        };
        bindings.entry(node).or_default().push(BindingsRow {
            kind,
            id,
            expr: plan.code(code),
            written: true,
        });
    };
    let mut unsupported = None;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let doc = exact_svg_file::parse_with_styles(text, |node, key, value| {
        let literal = match value {
            StyleValue::Text(s) => PropValue::Str(s.as_ref().into()),
            StyleValue::Number(n) => PropValue::Float(*n),
            _ => {
                unsupported = Some(key);
                return;
            }
        };
        bind(node, BindingKind::Style, key as u16, literal);
    })
    .map_err(|e| e.to_string())?;
    if let Some(key) = unsupported {
        return Err(format!("unsupported SVG length for {key:?}"));
    }
    if let Some(warning) = doc.warnings.first() {
        return Err(warning.clone());
    }
    let mut nodes = BTreeMap::new();
    let mut parents = BTreeMap::new();
    for op in doc.ops {
        match op {
            SvgOp::SetProp { id, prop, value } => bind(id, BindingKind::Prop, prop as u16, value),
            SvgOp::CreateView { id, node_type } if id != doc.root => {
                nodes.insert(id, node_type);
            }
            SvgOp::SetChildren { id, children } if id != doc.root => {
                for (order, child) in children.into_iter().enumerate() {
                    parents.insert(child, (id, order as u32));
                }
            }
            _ => {}
        }
    }
    // The file reader assigns preorder ids, including to children without paint.
    let mut sites = BTreeMap::new();
    for (id, ty) in nodes {
        let (parent, order) = if id == doc.svg {
            (None, 0)
        } else {
            let (parent, order) = parents.get(&id).ok_or("orphan SVG node")?;
            (
                Some(*sites.get(parent).ok_or("unknown SVG parent")?),
                *order,
            )
        };
        let rows = bindings.remove(&id).unwrap_or_default();
        let site = plan.node(ty as u8, parent, None, order, &rows, &[], None);
        sites.insert(id, site);
    }
    let plan = plan.finish().map_err(|e| format!("{e:?}"))?;
    let (mut pictures, errors) = exact_vector::lower::lower_plan(&plan, None);
    if let Some(err) = errors.first() {
        return Err(err.what.clone());
    }
    if pictures.len() != 1 {
        return Err("expected one SVG root".into());
    }
    let mut picture = pictures.remove(0).record;
    let (w, h) = doc.natural.size();
    picture.view_box.get_or_insert([0., 0., w, h]);
    let mut bytes = w.to_le_bytes().to_vec();
    bytes.extend(h.to_le_bytes());
    bytes.extend(record::try_encode(&picture)?);
    Ok(bytes)
}

pub fn illustration(bytes: &[u8]) -> Result<((f32, f32), Record), String> {
    let (size, record) = bytes.split_at_checked(8).ok_or("truncated SVG size")?;
    let w = f32::from_le_bytes(size[..4].try_into().unwrap());
    let h = f32::from_le_bytes(size[4..].try_into().unwrap());
    let record = record::decode_runtime(record)?;
    if ![w, h].iter().all(|n| *n > 0. && *n <= 8192.) || !record.rows.is_empty() {
        return Err("expected a static SVG up to 8192 pixels per side".into());
    }
    Ok(((w, h), record))
}
