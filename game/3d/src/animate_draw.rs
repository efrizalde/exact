//! Frame writes and projection of the same last composed matrices.

use super::*;
#[cfg(not(exact_baked_shaders))]
use exact_game_core::data::Replaced;
use exact_game_core::math::Vec3;

#[cfg(not(exact_baked_shaders))]
pub(super) fn text(text: &mut String) {
    *text = text.replaced("@location(5) @interpolate(flat) over: u32,", "@location(5) @interpolate(flat) over: u32,\n@location(6) @interpolate(flat) animated_mirror: u32,");
    let start =
        exact_game_core::data::find(text, "@vertex\nfn model_vertex").expect("model vertex");
    let end = start + exact_game_core::data::find(&text[start..], "\n}").expect("vertex end") + 2;
    let vertex = text[start..end].replaced("model_vertex", "animated_vertex")
        .replaced("@builtin(instance_index)", "@builtin(vertex_index) vertex: u32, @builtin(instance_index)")
        .replaced("var out: LitOut;", "let deformation = animated_deform(record.payload, record.word0, vertex, at, normal);\nvar out: LitOut;")
        .replaced("exact_world(pose, at)", "exact_world(pose, deformation.position)")
        .replaced("normal * vec3f", "deformation.normal * vec3f")
        .replaced("out.world =", "out.animated_mirror = deformation.mirror;\nout.world =");
    text.push_str(&vertex);
    text.push_str(crate::text::shader!("animate.wgsl"));
    text.push_str("\n@fragment\nfn lit_depth(in: LitOut) {}\n");
    for entry in [
        "lit_opaque",
        "lit_cutout",
        "lit_blended",
        "lit_opaque_sun",
        "lit_cutout_sun",
        "lit_blended_sun",
        "lit_cutout_depth",
        "fx_opaque_depth",
        "fx_cutout_depth",
        "lit_depth",
    ] {
        let Some(start) = exact_game_core::data::find(text, &["fn ", entry, "("].concat()) else {
            continue;
        };
        let mut depth = 0;
        let mut end = start;
        for (i, ch) in text[start..].char_indices() {
            if ch == '{' {
                depth += 1;
            }
            if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    end = start + i + 1;
                    break;
                }
            }
        }
        let source = text[start..end].to_owned();
        for cull in [false, true] {
            let function = source
                .replacen(entry, &fragment(entry, cull), 1)
                .replaced(
                    "(in: LitOut)",
                    "(in: LitOut, @builtin(front_facing) facing: bool)",
                )
                .replaced(
                    "@builtin(front_facing) front: bool",
                    "@builtin(front_facing) facing: bool",
                );
            let guard = if cull { "if (!front) { discard; }" } else { "" };
            let prefix = [
                "{\nlet front = facing != (in.animated_mirror != 0u);\n",
                guard,
            ]
            .concat();
            text.push_str("\n@fragment\n");
            text.push_str(&function.replacen('{', &prefix, 1));
            text.push('\n');
        }
    }
}

pub(super) fn fragment(entry: &str, cull: bool) -> String {
    [
        if cull {
            "animated_front_"
        } else {
            "animated_both_"
        },
        entry,
    ]
    .concat()
}

pub(super) fn frame(p: &mut Palettes, at: &FrameAt, out: &mut FrameData<'_>) {
    upload::frame(p, at, out);
}

pub(super) fn report(
    p: &mut Palettes,
    handle: u64,
    part: usize,
    posed: &Posed<'_>,
    at: (Option<ViewId>, (Tick, f32)),
    view: &ViewMath,
) -> Option<Option<Placed>> {
    report_at(p, handle, part, posed, at, view, Matrix::of(posed.pose))
}

pub(super) fn report_at(
    p: &mut Palettes,
    handle: u64,
    part: usize,
    posed: &Posed<'_>,
    at: (Option<ViewId>, (Tick, f32)),
    view: &ViewMath,
    world: Matrix,
) -> Option<Option<Placed>> {
    let model_index = p.models.binary_search_by_key(&handle, |m| m.handle).ok()?;
    p.models[model_index].record.as_ref()?;
    let i = p.find(at.0, posed.owner);
    if let Some(i) = i {
        p.evaluate(i, at.1);
    }
    let rows = i
        .and_then(|i| p.instances[i].as_ref())
        .map_or(&p.models[model_index].rest, |s| &s.rows);
    let model = p.models[model_index].record.as_ref()?.view();
    let part_record = model.geometry.part(part as u32)?;
    let binding = model.binding(part as u32)?;
    let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut depth = 0.0f32;
    for v in 0..part_record.vertices[1] {
        let at = (part_record.vertices[0] + v) as usize * 36;
        let bytes = &model.geometry.vertices()[at..at + 12];
        let f = |at| f32::from_le_bytes(bytes[at..at + 4].try_into().expect("vertex coordinate"));
        let position = Vec3::new(f(0), f(4), f(8));
        let position = if binding.weights == u32::MAX {
            rows[binding.node as usize].point(position)
        } else {
            let weights = model.weights(binding.weights + v)?;
            (0..4).fold(Vec3::ZERO, |sum, n| {
                sum + rows[model.node_count() as usize + weights.joints[n] as usize].point(position)
                    * weights.weights[n]
            })
        };
        let Some([x, y, z]) = view.project(world.point(position)) else {
            return Some(None);
        };
        rect = [
            rect[0].min(x),
            rect[1].min(y),
            rect[2].max(x),
            rect[3].max(y),
        ];
        depth += z / part_record.vertices[1] as f32;
    }
    Some(Some(Placed::new(rect, depth)))
}
