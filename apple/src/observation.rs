//! Read-only scene observations for the development comparison, independent of any mount.
use super::*;
use exact_scene::{Host, Role};
use serde_json::{json, Value};

/// # Safety
/// Consumer and offsets are readable; output is writable for capacity. Returns the required byte count.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_observe(
    raw: *const c_void,
    bytes: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let held = &*raw.cast::<snapshot::Held>();
    let offsets: Value =
        serde_json::from_slice(slice::from_raw_parts(bytes, len)).expect("fixture offsets");
    let scene = &held.scene;
    let offset = |id: u32| {
        let v = &offsets[id.to_string()];
        (
            v[0].as_f64().unwrap_or(0.) as f32,
            v[1].as_f64().unwrap_or(0.) as f32,
        )
    };
    let tables = scene.tables();
    let nodes:Vec<_>=tables.items.iter().map(|i| {
        let id=i.node.node;
        json!({"node":id,"record":i.node,"parent":scene.parent(id),"text":scene.row::<exact_scene::Text>(id).map_or("",|(_,s)|s.as_str()),"name":scene.name(id),"role":scene.role(id),"tier":scene.tier(id,Host::Uikit),"inert":scene.inert(id),"frame":scene.window_frame(id)})
    }).collect();
    let mut points = vec![];
    for i in &tables.items {
        let (mut x, mut y, w, h) = scene.window_frame(i.node.node).unwrap();
        let mut at = scene.parent(i.node.node);
        while let Some(id) = at {
            if scene.item(id).unwrap().node.flags & exact_scene::flag::SCROLLS != 0 {
                let (sx, sy) = offset(id);
                x -= sx;
                y -= sy;
            }
            at = scene.parent(id);
        }
        let xs = [x - 0.25, x + 0.25, x + w / 2., x + w - 0.25, x + w + 0.25];
        let ys = [y - 0.25, y + 0.25, y + h / 2., y + h - 0.25, y + h + 0.25];
        for px in xs {
            for py in ys {
                points.push(json!([px, py, scene.hit(px, py, &offset)]));
            }
        }
        if let Some((r, _)) = scene.row::<exact_scene::ClipRect>(i.node.node) {
            for px in [
                x + r.x - 0.25,
                x + r.x + 0.25,
                x + r.x + r.width - 0.25,
                x + r.x + r.width + 0.25,
            ] {
                for py in [
                    y + r.y - 0.25,
                    y + r.y + 0.25,
                    y + r.y + r.height - 0.25,
                    y + r.y + r.height + 0.25,
                ] {
                    points.push(json!([px, py, scene.hit(px, py, &offset)]));
                }
            }
        }
    }
    let ax: Vec<_> = scene
        .reading_order()
        .into_iter()
        .filter(|&id| match scene.role(id) {
            None | Some(Role::None) => false,
            Some(Role::Text | Role::Heading) => {
                !std::iter::successors(scene.parent(id), |&p| scene.parent(p))
                    .any(|p| scene.role(p) == Some(Role::Button))
            }
            _ => true,
        })
        .map(|id| json!({"node":id,"label":scene.name(id)}))
        .collect();
    let output=json!({"header":scene.header,"nodes":nodes,"accessibility":ax,"points":points,"sides":tables.sides}).to_string();
    if output.len() <= capacity {
        ptr::copy_nonoverlapping(output.as_ptr(), out, output.len());
    }
    output.len()
}
