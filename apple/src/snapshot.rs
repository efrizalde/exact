//! Opaque ownership and calls to the scene's consumer; no host reimplements its rules.
use super::*;
#[cfg(exact_core_no_std)]
use alloc::collections::BTreeSet;
use core::cell::{Cell, UnsafeCell};
use exact_scene::{Authored, Entry, Font, Node, Role, Side, Snapshot, Table, Text};
#[cfg(not(exact_core_no_std))]
use std::collections::BTreeSet;
#[derive(Default)]
pub struct Held {
    pub(crate) scene: Snapshot,
    grid: exact_scene::PixelGrid,
    roots: Vec<u32>,
    order: UnsafeCell<Vec<u32>>,
    order_ready: Cell<bool>,
    all: UnsafeCell<Vec<u32>>,
    all_ready: Cell<bool>,
    modal_nodes: BTreeSet<u32>,
    entries: Vec<Entry>,
    name: String,
    error: String,
}
#[repr(C)]
pub struct ExactPixelRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// # Safety
/// The consumer is live and exclusive, and just accepted this revision. The
/// input contains len nodes, count is writable, and the output is borrowed
/// until the next grid update or release of the consumer.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_grid_update(
    raw: *mut c_void,
    revision: *const c_void,
    scale: f64,
    dirty: *const u32,
    len: usize,
    count: *mut usize,
) -> *const u32 {
    let h = &mut *raw.cast::<Held>();
    let r = &*revision.cast::<Revision>();
    let ids = if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(dirty, len)
    };
    let removed = r
        .removals
        .iter()
        .filter(|row| row.table == Table::Node as u32)
        .map(|row| row.key as u32);
    let updated = h
        .grid
        .update(&h.scene, r.header.whole != 0, scale, ids, removed);
    *count = updated.len();
    updated.as_ptr()
}

/// # Safety
/// The consumer is live. A negative parent denotes the display origin.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_pixel_rect(
    raw: *const c_void,
    parent: i64,
    r: ExactPixelRect,
) -> ExactPixelRect {
    let grid = &(*raw.cast::<Held>()).grid;
    let [x, y, width, height] =
        grid.frame(u32::try_from(parent).ok(), [r.x, r.y, r.width, r.height]);
    ExactPixelRect {
        x,
        y,
        width,
        height,
    }
}

impl Held {
    fn update_modals(&mut self, r: &Revision) {
        if r.header.whole != 0 {
            self.modal_nodes.clear();
        }
        for row in Authored::rows(r) {
            if row.role == Role::Alertdialog as u32 {
                self.modal_nodes.insert(row.node);
            } else {
                self.modal_nodes.remove(&row.node);
            }
        }
        if !self.modal_nodes.is_empty() {
            for rem in &r.removals {
                if rem.table == Table::Node as u32 || rem.table == Table::Authored as u32 {
                    self.modal_nodes.remove(&(rem.key as u32));
                }
            }
        }
    }
    fn ensure_order(&self) -> &[u32] {
        // Safety: Held is single-threaded and only mutated through exclusive FFI calls.
        let order = unsafe { &mut *self.order.get() };
        if !self.order_ready.get() {
            *order = self.scene.reading_order();
            self.order_ready.set(true);
        }
        order
    }
    fn ensure_all(&self) -> &[u32] {
        let all = unsafe { &mut *self.all.get() };
        if !self.all_ready.get() {
            all.clear();
            let mut stack = self.roots.clone();
            stack.reverse();
            while let Some(id) = stack.pop() {
                all.push(id);
                if let Some(item) = self.scene.item(id) {
                    stack.extend(item.children.iter().rev());
                }
            }
            self.all_ready.set(true);
        }
        all
    }
}
/// # Safety
/// Release the returned consumer once.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_create() -> *mut c_void {
    Box::into_raw(Box::<Held>::default()).cast()
}

/// Link-time invariant paired with `uikit_presentation`: exported only when
/// this archive admits `Kind::Canvas`, so linking `SceneCanvas` or `WorldView`
/// against a non-canvas Rust archive fails at link time instead of refusing
/// `Canvas` on the first frame.
#[cfg(any(exact_apple_canvas, exact_apple_world))]
#[no_mangle]
pub extern "C" fn exact_snapshot_admits_canvas() -> bool {
    true
}
/// # Safety
/// Consumer and revision are live and exclusive for this call. Refusal changes nothing.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_apply(raw: *mut c_void, revision: *const c_void) -> bool {
    let h = &mut *raw.cast::<Held>();
    let r = &*revision.cast::<Revision>();
    if let Err(e) = uikit_presentation(r) {
        h.error = e;
        return false;
    }
    match h.scene.apply(r) {
        Ok(()) => {
            h.roots.clear();
            h.roots
                .extend_from_slice(&r.children[..r.header.roots as usize]);
            h.order_ready.set(false);
            h.all_ready.set(false);
            h.update_modals(r);
            h.entries = h.scene.entries().iter().map(|(e, _)| *e).collect();
            true
        }
        Err(e) => {
            h.error = format!("{e}; request a whole snapshot with Engine::refuse");
            false
        }
    }
}
/// # Safety
/// Consumer is live. The header is borrowed until its next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_header(raw: *const c_void) -> *const Header {
    &(*raw.cast::<Held>()).scene.header
}
/// # Safety
/// Consumer is live. Null means absent. The record is borrowed until next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_node(raw: *const c_void, node: u32) -> *const Node {
    (*raw.cast::<Held>())
        .scene
        .item(node)
        .map_or(ptr::null(), |i| &i.node)
}
/// # Safety
/// Consumer is live. -1 means no parent, outside every u32 node id.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_parent(raw: *const c_void, node: u32) -> i64 {
    let parent = (*raw.cast::<Held>()).scene.parent(node);
    parent.map_or(-1, i64::from)
}
/// # Safety
/// Consumer is live. The font row is borrowed until next apply; null means platform body.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_font(raw: *const c_void, node: u32) -> *const Font {
    (*raw.cast::<Held>())
        .scene
        .row::<Font>(node)
        .map_or(ptr::null(), |(r, _)| r)
}
/// # Safety
/// Consumer and len are live; bytes are borrowed until next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_text(
    raw: *const c_void,
    node: u32,
    len: *mut usize,
) -> *const u8 {
    let text = (*raw.cast::<Held>())
        .scene
        .row::<Text>(node)
        .map_or("", |(_, s)| s.as_str());
    *len = text.len();
    text.as_ptr()
}
/// # Safety
/// Consumer is exclusive and len is writable; bytes are borrowed until next name/apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_name(
    raw: *mut c_void,
    node: u32,
    len: *mut usize,
) -> *const u8 {
    let h = &mut *raw.cast::<Held>();
    h.name = h.scene.name(node).unwrap_or_default();
    *len = h.name.len();
    h.name.as_ptr()
}
/// # Safety
/// Consumer is live. Returns the generated role discriminant.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_role(raw: *const c_void, node: u32) -> u32 {
    (*raw.cast::<Held>()).scene.role(node).unwrap_or(Role::None) as u32
}
/// # Safety
/// Consumer is live.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_inert(raw: *const c_void, node: u32) -> bool {
    (*raw.cast::<Held>()).scene.inert(node)
}

/// # Safety
/// Consumer is live. Whether `node` at `generation` is currently an eligible interactive
/// target under `Snapshot::accepts_target` (skipping a projected native bar's own cover while
/// enforcing authored `inert`, open modals, disabled flags, and other covers).
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_accepts_target(
    raw: *const c_void,
    node: u32,
    generation: u32,
) -> bool {
    let scene = &(*raw.cast::<Held>()).scene;
    scene.accepts_target(&exact_scene::Target::new(
        scene.header.revision,
        node,
        generation,
    ))
}
/// # Safety
/// Consumer and count are live; elements are borrowed until next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_order(raw: *const c_void, count: *mut usize) -> *const u32 {
    let order = (*raw.cast::<Held>()).ensure_order();
    *count = order.len();
    order.as_ptr()
}
/// # Safety
/// Consumer is live. Whether any node carries a modal role.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_has_modal(raw: *const c_void) -> bool {
    !(*raw.cast::<Held>()).modal_nodes.is_empty()
}
/// # Safety
/// Consumer, width, and height are live. Computes the scroll container's content extent.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_scroll_extent(
    raw: *const c_void,
    scroll: u32,
    width: *mut f32,
    height: *mut f32,
) {
    fn walk(scene: &Snapshot, ids: &[u32], ox: f32, oy: f32) -> (f32, f32, f32, f32) {
        let mut min_x = 0.0f32;
        let mut min_y = 0.0f32;
        let mut max_x = 0.0f32;
        let mut max_y = 0.0f32;
        for &id in ids {
            let Some(item) = scene.item(id) else { continue };
            // UIKit mounts a commanded dialog in its own controller or storage, outside this scroll view.
            #[cfg(exact_native)]
            if scene
                .row::<exact_scene::Dialog>(id)
                .is_some_and(|(dialog, _)| dialog.commanded != 0)
            {
                continue;
            }
            let x = ox + item.node.x;
            let y = oy + item.node.y;
            let w = item.node.width;
            let h = item.node.height;
            if x.is_finite() && w.is_finite() {
                min_x = min_x.min(x);
                max_x = max_x.max(x + w);
            }
            if y.is_finite() && h.is_finite() {
                min_y = min_y.min(y);
                max_y = max_y.max(y + h);
            }
            if !item.children.is_empty()
                && item.node.flags & exact_scene::flag::SCROLLS == 0
                && scene.row::<exact_scene::ClipRect>(id).is_none()
            {
                let (ix0, iy0, ix1, iy1) = walk(scene, &item.children, x, y);
                min_x = min_x.min(ix0);
                min_y = min_y.min(iy0);
                max_x = max_x.max(ix1);
                max_y = max_y.max(iy1);
            }
        }
        (min_x, min_y, max_x, max_y)
    }
    let scene = &(*raw.cast::<Held>()).scene;
    let (w, h) = scene.item(scroll).map_or((0.0, 0.0), |item| {
        let (w, h) = scene
            .row::<exact_scene::ScrollExtent>(scroll)
            .map_or((0., 0.), |(e, _)| (e.width, e.height));
        if w > 0. && h > 0. {
            return (w, h);
        }
        // The solver unions overflow with the port. A nonoverflowing
        // axis still needs its actual span under adjusted insets.
        let (x0, y0, x1, y1) = walk(scene, &item.children, 0.0, 0.0);
        (
            if w > 0. { w } else { x1 - x0 },
            if h > 0. { h } else { y1 - y0 },
        )
    });
    *width = w;
    *height = h;
}
/// # Safety
/// Consumer and count are live; elements are borrowed until next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_entries(
    raw: *const c_void,
    count: *mut usize,
) -> *const Entry {
    let h = &*raw.cast::<Held>();
    *count = h.entries.len();
    h.entries.as_ptr()
}
/// # Safety
/// Consumer and len are live; bytes are borrowed until next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_error(raw: *const c_void, len: *mut usize) -> *const u8 {
    let h = &*raw.cast::<Held>();
    *len = h.error.len();
    h.error.as_ptr()
}
/// # Safety
/// Consumer is null or unfreed from create.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<Held>()));
    }
}
/// # Safety
/// Consumer and revision are live. Development mutation: accept a mismatched base.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_seed_base(
    raw: *mut c_void,
    revision: *const c_void,
) -> bool {
    let mut r = (*revision.cast::<Revision>()).clone();
    r.header.base = (*raw.cast::<Held>()).scene.header.revision;
    exact_snapshot_apply(raw, (&r as *const Revision).cast())
}
/// # Safety
/// Revision is live; release the returned independent revision once.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_wrong_base(raw: *const c_void) -> *mut c_void {
    let mut r = (*raw.cast::<Revision>()).clone();
    r.header.base += 1;
    Box::into_raw(Box::new(r)).cast()
}

/// # Safety
/// The held consumer is live. Release the returned whole revision once.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_whole(raw: *const c_void) -> *mut c_void {
    let h = &*raw.cast::<Held>();
    let mut p = exact_scene::Producer::new(h.scene.header.session, h.scene.header.generation)
        .expect("held identity");
    let mut whole = p
        .next(h.scene.tables())
        .expect("held tables")
        .expect("whole");
    whole.header.revision = h.scene.header.revision;
    Box::into_raw(Box::new(whole)).cast()
}
/// # Safety
/// Development fixture bytes are readable for len. Null means invalid fixture JSON.
#[cfg(not(exact_core_no_std))]
#[no_mangle]
pub unsafe extern "C" fn exact_revision_fixture(bytes: *const u8, len: usize) -> *mut c_void {
    serde_json::from_slice::<Revision>(slice::from_raw_parts(bytes, len))
        .map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
}

/// # Safety
/// Consumer and count are live; preorder is borrowed until the next apply, including covered nodes.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_all(raw: *const c_void, count: *mut usize) -> *const u32 {
    let all = (*raw.cast::<Held>()).ensure_all();
    *count = all.len();
    all.as_ptr()
}

/// # Safety
/// Consumer is live. A node's place in the applied scene's preorder, read where it is
/// held; -1 for a node the scene does not show.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_place(raw: *const c_void, node: u32) -> i64 {
    let all = (*raw.cast::<Held>()).ensure_all();
    let place = all.iter().position(|id| *id == node);
    place.map_or(-1, |at| at as i64)
}

/// # Safety
/// Consumer and count are live; child ids are borrowed until the next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_children(
    raw: *const c_void,
    node: u32,
    count: *mut usize,
) -> *const u32 {
    let children = (*raw.cast::<Held>())
        .scene
        .item(node)
        .map_or(&[][..], |i| i.children.as_slice());
    *count = children.len();
    children.as_ptr()
}

/// # Safety
/// Consumer is live; the generated side record is borrowed until apply. Null means absent.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_row(
    raw: *const c_void,
    table: u32,
    key: u64,
) -> *const c_void {
    struct Row<'a> {
        scene: &'a Snapshot,
        table: u32,
        node: u32,
        found: *const c_void,
    }
    impl exact_scene::Visit for Row<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            if R::BY_NODE && R::TABLE as u32 == self.table {
                self.found = self
                    .scene
                    .row::<R>(self.node)
                    .map_or(ptr::null(), |(r, _)| (r as *const R).cast());
            }
        }
    }
    let mut row = Row {
        scene: &(*raw.cast::<Held>()).scene,
        table,
        node: key as u32,
        found: ptr::null(),
    };
    exact_scene::each_side(&mut row);
    row.found
}

/// # Safety
/// Consumer is live. Summarizes node rows using the scene header’s table bits (LLP 1250.002 D3).
/// A consumer limited to low-numbered tables refuses a node carrying an extended table.
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_node_table_mask(raw: *const c_void, node: u32) -> u64 {
    struct Mask<'a> {
        scene: &'a Snapshot,
        node: u32,
        row_template: Option<exact_scene::Table>,
        mask: u64,
    }
    impl exact_scene::Visit for Mask<'_> {
        fn side<R: exact_scene::Side>(&mut self) {
            let bit = R::TABLE as u32;
            // `RowTemplate` is an SDUI/catalogue metadata row with no visual effect on rasterization.
            if self.row_template == Some(R::TABLE) {
                return;
            }
            if R::BY_NODE && self.scene.row::<R>(self.node).is_some() {
                self.mask |= exact_scene::Header::table_bit(bit);
            }
        }
    }
    let mut m = Mask {
        scene: &(*raw.cast::<Held>()).scene,
        node,
        row_template: exact_scene::Table::named("RowTemplate"),
        mask: 0,
    };
    exact_scene::each_side(&mut m);
    m.mask
}

/// # Safety
/// Consumer and count are live. The string is borrowed until the next apply.
#[cfg(any(exact_native, exact_canvas_images, exact_tier2_text, exact_vectors))]
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_side_text(
    raw: *const c_void,
    table: u32,
    node: u64,
    count: *mut usize,
) -> *const u8 {
    let text = match exact_scene::Table::of(table) {
        #[cfg(exact_vectors)]
        Some(exact_scene::Table::VectorPaint) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::VectorPaint>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::DragOffer) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::DragOffer>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::DropTarget) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::DropTarget>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Entry) => (*raw.cast::<Held>())
            .scene
            .rows::<exact_scene::Entry>()
            .get(&node)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Href) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Href>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Gesture) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Gesture>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Reorder) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Reorder>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Chrome) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Chrome>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::ChromeItem) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::ChromeItem>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::PointerTarget) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::PointerTarget>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::AdvisoryTitle) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::AdvisoryTitle>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::MenuCommand) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::MenuCommand>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Dialog) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Dialog>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::FieldHints) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::FieldHints>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::WebViewSource) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::WebViewSource>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::VideoMedia) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::VideoMedia>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::NativeViewData) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::NativeViewData>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::TabBarItem) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::TabBarItem>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::BoxShadow) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::BoxShadow>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::KeyframeAnim) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::KeyframeAnim>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_native)]
        Some(exact_scene::Table::Shortcut) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::Shortcut>(node as u32)
            .map(|(_, s)| s.as_str()),
        #[cfg(exact_canvas_images)]
        Some(exact_scene::Table::ImageSource) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::ImageSource>(node as u32)
            .map(|(_, source)| source.as_str()),
        #[cfg(exact_tier2_text)]
        Some(exact_scene::Table::GlyphLines) => (*raw.cast::<Held>())
            .scene
            .row::<exact_scene::GlyphLines>(node as u32)
            .map(|(_, wire)| wire.as_str()),
        _ => None,
    }
    .unwrap_or("");
    *count = text.len();
    text.as_ptr()
}

/// Visits every `Table::Reorder` row in the held snapshot, supplying mounted row geometry
/// for slots. On an empty list, `row_y` is the published first insertion position.
///
/// # Safety
/// Consumer is live; `ctx` is passed through untouched to `emit`.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_visit_reorders(
    raw: *const c_void,
    ctx: *mut c_void,
    emit: Option<ExactReorderRowEmit>,
) {
    if raw.is_null() {
        return;
    }
    let Some(emit) = emit else {
        return;
    };
    let scene = &(*raw.cast::<Held>()).scene;
    for (row, text) in scene.rows::<exact_scene::Reorder>().values() {
        let (row_y, row_height) = if row.role == 1 {
            scene
                .item(row.row_node)
                .map_or((0.0, 0.0), |item| (item.node.y, item.node.height))
        } else {
            (row.first_y, 0.0)
        };
        let out = ExactReorderRow {
            node: row.node,
            role: row.role,
            parent_list: row.parent_list,
            row_node: row.row_node,
            flags: row.flags,
            index: row.index,
            id_len: row.id_len,
            row_y,
            row_height,
        };
        emit(ctx, &out, text.as_ptr(), text.len());
    }
}

/// # Safety
/// The consumer and context stay live throughout delivery. The callback borrows
/// each title for the call. A null pointer clears the visit's previous title.
#[cfg(exact_scene_admission)]
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_visit_titles(
    raw: *const c_void,
    ctx: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, u64, *const u8, usize),
) {
    let held = &*raw.cast::<Held>();
    held.scene.visit_titles(
        || held.ensure_all(),
        |visit, title| {
            emit(
                ctx,
                visit,
                title.map_or(ptr::null(), str::as_ptr),
                title.map_or(0, str::len),
            )
        },
    );
}

/// # Safety
/// Consumer and count are live. The title is borrowed until apply. Null means absent.
#[cfg(exact_scene_admission)]
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_title(raw: *const c_void, count: *mut usize) -> *const u8 {
    let h = &*raw.cast::<Held>();
    let title = h.scene.document_title(|| h.ensure_all());
    *count = title.map_or(0, str::len);
    title.map_or(ptr::null(), str::as_ptr)
}

#[cfg(all(test, exact_scene_admission))]
#[test]
fn only_tied_active_titles_need_reading_order() {
    use exact_scene::{Acknowledgement, DocumentTitle, Item, Producer, Tables};

    let mut producer = Producer::new(1, 1).unwrap();
    let mut held = Held::default();
    let mut check = |children: [u32; 2], titles: &[u32], inert: u32, expected: &str, tie: bool| {
        let mut tables = Tables {
            roots: vec![1],
            ..Tables::default()
        };
        for node in [1, children[0], children[1]] {
            let flags = if node == inert {
                exact_scene::flag::AUTHOREDINERT
            } else {
                0
            };
            tables.items.push(Item {
                node: Node {
                    node,
                    generation: 1,
                    flags,
                    ..Node::default()
                },
                children: if node == 1 { children.to_vec() } else { vec![] },
            });
        }
        for &id in titles {
            tables
                .sides
                .titles
                .insert(u64::from(id), (DocumentTitle::new(id), id.to_string()));
        }
        let revision = producer.next(tables).unwrap().unwrap();
        let mut count = 0;
        unsafe {
            let raw = ptr::from_mut(&mut held).cast();
            assert!(exact_snapshot_apply(raw, ptr::from_ref(&revision).cast()));
            let title = exact_snapshot_title(raw, &mut count);
            if expected.is_empty() {
                assert!(title.is_null());
                assert_eq!(count, 0);
            } else {
                assert!(!title.is_null());
                assert_eq!(
                    core::slice::from_raw_parts(title, count),
                    expected.as_bytes()
                );
            }
        }
        assert_eq!(held.all_ready.get(), tie, "titles {titles:?}");
        assert!(!held.order_ready.get());
        producer
            .acknowledge(&Acknowledgement::new(1, revision.header.revision, 1))
            .unwrap();
    };
    check([3, 2], &[], 0, "", false);
    check([3, 2], &[1], 0, "1", false);
    check([3, 2], &[1, 3], 0, "3", false);
    check([3, 2], &[1, 2, 3], 0, "2", true);
    check([2, 3], &[1, 2, 3], 0, "3", true);
    check([2, 3], &[1, 2, 3], 3, "2", false);
}

/// # Safety
/// Consumer and revision are live and exclusive. Work points to two zeroed counters.
#[cfg(exact_scene_admission)]
#[no_mangle]
pub unsafe extern "C" fn exact_snapshot_apply_measured(
    raw: *mut c_void,
    revision: *const c_void,
    work: *mut usize,
) -> bool {
    let h = &mut *raw.cast::<Held>();
    let r = &*revision.cast::<Revision>();
    if let Err(error) = uikit_presentation(r) {
        h.error = error;
        return false;
    }
    if let Err(error) = h.scene.apply(r) {
        h.error = format!("{error}; request a whole snapshot with Engine::refuse");
        return false;
    }
    h.roots.clear();
    h.roots
        .extend_from_slice(&r.children[..r.header.roots as usize]);
    *h.order.get_mut() = h.scene.reading_order_visiting(|| *work += 1);
    h.order_ready.set(true);
    let all = h.all.get_mut();
    all.clear();
    let mut stack = h.roots.clone();
    stack.reverse();
    while let Some(id) = stack.pop() {
        *work.add(1) += 1;
        all.push(id);
        stack.extend(h.scene.item(id).unwrap().children.iter().rev());
    }
    h.all_ready.set(true);
    h.update_modals(r);
    h.entries = h.scene.entries().iter().map(|(entry, _)| *entry).collect();
    true
}

fn uikit_presentation(r: &Revision) -> Result<(), String> {
    #[cfg(exact_host_appkit)]
    let host = exact_scene::Host::Appkit;
    #[cfg(not(exact_host_appkit))]
    let host = exact_scene::Host::Uikit;
    #[cfg(any(exact_apple_canvas, exact_apple_world))]
    return r.presentable_with_canvas(host);
    #[cfg(not(any(exact_apple_canvas, exact_apple_world)))]
    r.presentable(host)
}

#[cfg(exact_apple_canvas)]
impl Held {
    pub(crate) fn apply_drawing(&mut self, revision: &Revision) -> bool {
        match self.scene.advance_drawing(revision) {
            Ok(()) => true,
            Err(error) => {
                self.error = format!("{error}; request a whole snapshot with Engine::refuse");
                false
            }
        }
    }
}
