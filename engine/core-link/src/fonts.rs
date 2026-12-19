//! Build-time font-stack inspection and shared `font-stacks.json` serialization (`LLP 1019`, `P9`, `P11`).
use exact_plan::Plan;
use std::fmt::Write;

/// Whether `p` declares any custom font stack (`stacks.len() > 8`), declared font family
/// (`!families.is_empty()`), or bundled font face (`!faces.is_empty()`).
/// Generic-only `font-family` (`system-ui`, `ui-monospace`, `serif`, etc.) uses platform
/// generic font descriptors without linking bundled font discovery (`P9`, `LLP 1019`).
pub fn plan_uses_custom_fonts(p: &Plan) -> bool {
    !p.faces.is_empty() || !p.families.is_empty() || p.stacks.len() > 8
}

/// Whether `p` binds `font-family` (including built-in generic families like `monospace`/`serif`)
/// or `font-style` (`italic`), used by Apple builds to enable `exact_typography` projection.
pub fn plan_uses_font_typography(p: &Plan) -> bool {
    use exact_kernel_style::StyleId::{FontFamily, FontStyle};
    plan_uses_custom_fonts(p) || binds_style(p, &[FontFamily, FontStyle])
}

fn binds_style(p: &Plan, styles: &[exact_kernel_style::StyleId]) -> bool {
    p.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style && styles.iter().any(|&id| b.id == id as u16)
    })
}

/// The canvas needs the paragraph's line limit and white space even with the default font.
pub fn plan_uses_android_typography(p: &Plan) -> bool {
    use exact_kernel_style::StyleId::{FontVariantNumeric, LineClamp, LineHeight, WhiteSpace};
    plan_uses_font_typography(p)
        || crate::plan_uses_paragraphs(p)
        || binds_style(p, &[FontVariantNumeric, LineHeight, LineClamp, WhiteSpace])
}

/// Serialize custom font stacks (`index >= 8`) and declared family face records from `plan`
/// into a deterministic JSON document (`{"stacks":{...},"faces":{...}}`) for mobile runtime
/// resolution (`LLP 1019`, `P11`).
pub fn serialize_custom_font_stacks(plan: &Plan) -> Option<Vec<u8>> {
    use exact_plan::StackMemberKind as K;
    let mut stack_entries: Vec<(usize, Vec<String>)> = Vec::new();
    for (idx, stack) in plan.stacks.iter().enumerate().skip(8) {
        let mut members = Vec::with_capacity(stack.members.len as usize);
        for m_id in stack.members.iter() {
            let m = plan.stack_member(m_id);
            match m.kind {
                K::Family => {
                    if let Some(fid) = m.family {
                        let name = plan.str(plan.familie(fid).name);
                        if !name.is_empty() {
                            members.push(name.to_owned());
                        }
                    }
                }
                other => members.push(other.name().to_owned()),
            }
        }
        if !members.is_empty() {
            stack_entries.push((idx, members));
        }
    }
    let mut face_entries: Vec<(String, Vec<(&str, u16, u16, bool)>)> = Vec::new();
    for fam in &plan.families {
        if fam.faces.len == 0 {
            continue;
        }
        let name = plan.str(fam.name);
        if name.is_empty() {
            continue;
        }
        let mut faces = Vec::with_capacity(fam.faces.len as usize);
        for fid in fam.faces.iter() {
            let f = plan.face(fid);
            let src = plan.str(f.source);
            if !src.is_empty() {
                faces.push((src, f.weight, f.weight_max, f.italic));
            }
        }
        if !faces.is_empty() {
            face_entries.push((name.to_owned(), faces));
        }
    }
    if stack_entries.is_empty() && face_entries.is_empty() {
        return None;
    }
    let write_escaped = |out: &mut String, s: &str| {
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    };
    let mut out = String::from("{\"stacks\":{");
    for (pos, (idx, members)) in stack_entries.iter().enumerate() {
        if pos > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{idx}\":[");
        for (mi, m) in members.iter().enumerate() {
            if mi > 0 {
                out.push(',');
            }
            write_escaped(&mut out, m);
        }
        out.push(']');
    }
    out.push_str("},\"faces\":{");
    for (pos, (name, faces)) in face_entries.iter().enumerate() {
        if pos > 0 {
            out.push(',');
        }
        write_escaped(&mut out, name);
        out.push_str(":[");
        for (fi, (src, w, wmax, italic)) in faces.iter().enumerate() {
            if fi > 0 {
                out.push(',');
            }
            out.push_str("{\"source\":");
            write_escaped(&mut out, src);
            let _ = write!(
                out,
                ",\"weight\":{w},\"weightMax\":{wmax},\"italic\":{italic}}}"
            );
        }
        out.push(']');
    }
    out.push_str("}}");
    Some(out.into_bytes())
}

/// Whether `p` declares any `<select>` control (`NodeType::Control` with `PropId::Type == "select"`).
pub fn plan_uses_select(p: &exact_plan::Plan) -> bool {
    let control_type = exact_kernel_style::generated::NodeType::Control as u8;
    let type_prop = exact_kernel_style::generated::PropId::Type as u16;
    p.nodes.iter().any(|n| {
        n.node_type == control_type
            && n.bindings.iter().any(|id| {
                let b = p.binding(id);
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == type_prop
                    && exact_core_plan::direct(&p.code_at(b.expr), exact_plan::Opcode::Str)
                        .is_some_and(|s| p.str(exact_plan::StrId(s)) == "select")
            })
    })
}
