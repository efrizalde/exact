//! A reader of the hybrid delta wire that keeps the node table `Scene.kt` keeps, so a hostless
//! test reads what the Android view receives rather than the session's own snapshot.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};

const MASK_GEOM: u8 = 1 << 0;
const MASK_PAINT: u8 = 1 << 1;
const MASK_TEXT_STYLE: u8 = 1 << 2;
const MASK_CLIP: u8 = 1 << 3;
const MASK_SCROLL: u8 = 1 << 4;
const MASK_CHILDREN: u8 = 1 << 5;
const MASK_TEXT_STR: u8 = 1 << 6;
const MASK_META_STR: u8 = 1 << 7;
const ENTRIES_MAGIC: u32 = 0x454E_5452;
const AX_VALUE_TAIL_MAGIC: u32 = exact_android::AX_VALUE_TAIL_MAGIC;
const GLYPH_TAIL_MAGIC: u32 = 0x4C47_5845;
const VIDEO_TAIL_MAGIC: u32 = 0x4558_5644;
const VECTOR_TAIL_MAGIC: u32 = 0x4558_5643;
const TRANSFORM_TAIL_MAGIC: u32 = 0x4558_5446;
#[cfg(all(exact_native, exact_gradients))]
pub mod gradients;
const DIALOG_TAIL_MAGIC: u32 = 0x4558_4447;
const NATIVE_VIEW_TAIL_MAGIC: u32 = 0x4558_4E56;

pub const PRESSABLE: u32 = 1 << 0;
pub const EDITABLE: u32 = 1 << 1;
pub const SCROLLS: u32 = 1 << 3;
pub const DISABLED: u32 = 1 << 4;
pub const COVERED: u32 = exact_android::FLAG_COVERED;
pub const DIALOG_ROOT: u32 = exact_android::FLAG_DIALOG_ROOT;

/// One node as the Android view holds it.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub generation: u32,
    pub kind: u8,
    pub role: u8,
    pub flags: u32,
    pub parent: u32,
    pub frame: [f32; 4],
    pub inert: bool,
    pub autofocus: bool,
    pub reports_scroll_x: bool,
    pub requested_scroll: [Option<f32>; 2],
    pub snap_port: Option<(u8, u8, [f32; 4])>,
    pub snap_area: Option<(u32, u8, u8, [f32; 4])>,
    pub ax_value: u32,
    pub clip: Option<[f32; 4]>,
    pub content_width: f32,
    pub content_height: f32,
    pub background: u32,
    pub border_colors: [u32; 4],
    pub text_color: u32,
    pub has_text_color: bool,
    pub text_flags: u8,
    pub max_lines: u32,
    pub pointer_none: bool,
    pub opacity: Option<f32>,
    pub children: Vec<u32>,
    pub text: String,
    pub label: String,
    pub test_id: String,
    pub image_url: String,
    pub placeholder: String,
    pub picker: Option<(u8, i32, i32)>,
    pub field_insets: [f32; 4],
    pub field_hints: Option<exact_android::fields::DecodedFieldHints>,
}

/// One navigation entry row of the optional tail.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub node: u32,
    pub modal_group: u32,
    pub presentation: u8,
    pub selected: bool,
}

/// What one delta carried, beside its effect on the table.
#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub revision: u64,
    pub whole: bool,
    pub encoded: usize,
    pub removed: usize,
    pub masks: HashMap<u32, u8>,
    #[cfg(all(exact_native, exact_video))]
    pub video: Option<exact_android::video::VideoTail>,
}

/// The node table built from every delta applied in order.
#[derive(Clone, Debug, Default)]
pub struct Mirror {
    pub revision: u64,
    pub roots: Vec<u32>,
    pub nodes: HashMap<u32, Node>,
    pub entries: Vec<Entry>,
    pub reveals: Vec<[u32; 6]>,
    pub glyph_lines: HashMap<u32, String>,
    #[cfg(all(exact_native, exact_gradients))]
    pub gradients: Option<gradients::GradientTail>,
    #[cfg(all(exact_native, exact_android_placement))]
    pub placements: HashMap<u32, [u32; 5]>,
    #[cfg(all(exact_native, exact_dialogs))]
    pub dialogs: Option<exact_android::dialogs::DialogTail>,
    #[cfg(all(exact_native, exact_native_views))]
    pub native_views: Option<exact_android::native_views::NativeViewTail>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let out = &self.bytes[self.at..self.at + n];
        self.at += n;
        out
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn ids(&mut self) -> Vec<u32> {
        let n = self.u32() as usize;
        (0..n).map(|_| self.u32()).collect()
    }
    fn string(&mut self) -> String {
        let n = self.u32() as usize;
        String::from_utf8(self.take(n).to_vec()).expect("utf-8 string on the wire")
    }
}

/// Decode a single Kotlin operation and return its ticket and activation.
#[cfg(all(exact_native, exact_local_calls))]
pub fn local_call(
    bytes: &[u8],
    package: &str,
    operation: &str,
    args: exact_plan::Value,
) -> (u64, u64) {
    let mut r = Reader { bytes, at: 0 };
    assert_eq!(r.u32() as usize + 4, bytes.len(), "one local call");
    let ticket = r.u64();
    let activation = r.u64();
    assert_eq!(r.string(), package);
    assert_eq!(r.string(), operation);
    assert_eq!(exact_plan::Value::from_bytes(&bytes[r.at..]).unwrap(), args);
    (ticket, activation)
}

impl Mirror {
    /// Apply one delta as `Scene.applyDelta` does; panics on a malformed buffer.
    pub fn apply(&mut self, bytes: &[u8]) -> Applied {
        let mut r = Reader { bytes, at: 0 };
        let revision = r.u64();
        let _generation = r.u32();
        let whole = r.u8() != 0;
        if whole {
            self.nodes.clear();
            self.glyph_lines.clear();
            #[cfg(all(exact_native, exact_dialogs))]
            {
                self.dialogs = None;
            }
        }
        self.revision = revision;
        self.roots = r.ids();
        let removed = r.ids();
        for id in &removed {
            self.nodes.remove(id);
            self.glyph_lines.remove(id);
        }
        let _renewed = r.ids();
        let count = r.u32() as usize;
        let mut seen_nodes: HashSet<u32> = HashSet::with_capacity(count);
        let mut expected_valued: HashSet<u32> = HashSet::new();
        let mut masks = HashMap::with_capacity(count);
        for _ in 0..count {
            let id = r.u32();
            assert!(
                seen_nodes.insert(id),
                "duplicate node record {id} in wire delta"
            );
            let mask = r.u8();
            masks.insert(id, mask);
            if !self.nodes.contains_key(&id) {
                assert!(
                    mask & MASK_GEOM != 0,
                    "unknown partial node {id} arrived without MASK_GEOM (mask={mask:#x})"
                );
            }
            let node = self.nodes.entry(id).or_default();
            if mask & MASK_GEOM != 0 {
                node.generation = r.u32();
                node.kind = r.u8();
                node.role = r.u8();
                node.flags = r.u32();
                assert_ne!(
                    node.flags
                        & (exact_android::FLAG_AX_EXPANDED | exact_android::FLAG_AX_COLLAPSED),
                    exact_android::FLAG_AX_EXPANDED | exact_android::FLAG_AX_COLLAPSED,
                    "contradictory FLAG_AX_EXPANDED and FLAG_AX_COLLAPSED for node {id}"
                );
                node.parent = r.u32();
                node.frame = [r.f32(), r.f32(), r.f32(), r.f32()];
                let geometry = r.u8();
                node.inert = geometry & 1 != 0;
                node.autofocus = geometry & 16 != 0;
                node.reports_scroll_x = geometry & 2 != 0;
                node.requested_scroll = [4, 8].map(|bit| (geometry & bit != 0).then(|| r.f32()));
                node.snap_port = (geometry & 32 != 0)
                    .then(|| (r.u8(), r.u8(), std::array::from_fn(|_| r.f32())));
                node.snap_area = (geometry & 64 != 0)
                    .then(|| (r.u32(), r.u8(), r.u8(), std::array::from_fn(|_| r.f32())));
                if node.flags & exact_android::FLAG_AX_VALUED != 0 {
                    expected_valued.insert(id);
                } else {
                    expected_valued.remove(&id);
                    node.ax_value = 0;
                }
            }
            if mask & MASK_PAINT != 0 {
                node.background = r.u32();
                r.take(16);
                node.border_colors = [r.u32(), r.u32(), r.u32(), r.u32()];
                r.take(16);
            }
            if mask & MASK_TEXT_STYLE != 0 {
                // Colour, size, weight, line height, alignment, text flags, opacity, fit, font_family.
                node.text_color = r.u32();
                r.take(4 + 2 + 4 + 1);
                node.text_flags = r.u8();
                node.has_text_color = (node.text_flags & 16) != 0;
                node.pointer_none = (node.text_flags & 32) != 0;
                node.opacity = Some(r.f32());
                r.take(1 + 2);
                node.max_lines = if node.text_flags & 0xc0 == 0x80 {
                    r.u32()
                } else {
                    u32::from(node.text_flags & 0x40 != 0)
                };
            }
            if mask & MASK_CLIP != 0 {
                let on = r.u8() != 0;
                let rect = [r.f32(), r.f32(), r.f32(), r.f32()];
                node.clip = on.then_some(rect);
            }
            if mask & MASK_SCROLL != 0 {
                let (w, h, _lo, _hi) = (r.f32(), r.f32(), r.f32(), r.f32());
                node.content_width = w;
                node.content_height = h;
            }
            if mask & MASK_CHILDREN != 0 {
                node.children = r.ids();
            }
            if mask & MASK_TEXT_STR != 0 {
                node.text = r.string();
            }
            if mask & MASK_META_STR != 0 {
                node.label = r.string();
                node.test_id = r.string();
                node.image_url = r.string();
                node.placeholder = r.string();
                let has_hints = r.u8();
                node.picker = None;
                node.field_insets = [0.; 4];
                node.field_hints = match has_hints {
                    0 => None,
                    1 | 3 => {
                        let packed = r.u32();
                        let color = r.u32();
                        if has_hints == 3 {
                            node.field_insets = std::array::from_fn(|_| r.f32());
                        }
                        Some(exact_android::fields::unpack_traits(packed, color))
                    }
                    2 => {
                        node.picker = Some((has_hints, r.u32() as i32, r.u32() as i32));
                        None
                    }
                    other => panic!("unexpected field_hints tag {other}"),
                };
            }
        }
        if bytes[r.at..].starts_with(b"MOTN") {
            r.take(4);
            let count = r.u32() as usize;
            for _ in 0..count {
                r.take(28);
                let timing = r.u32();
                for _ in 0..(1 + (timing >> 1)) {
                    let curve = r.u32();
                    r.take(if curve == 6 { 24 } else { 20 });
                }
            }
        }
        let gestures = r.u32() as usize;
        for _ in 0..gestures {
            let _ = r.u32();
            let _ = r.string();
        }
        let _removed_gestures = r.ids();
        let styles = r.u32() as usize;
        for _ in 0..styles {
            r.take(4 + 1 + 24);
        }
        let reorders = r.u32() as usize;
        for _ in 0..reorders {
            r.take(4 + 1 + 1 + 4 * 4);
            let _ = r.string();
        }
        self.entries.clear();
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == ENTRIES_MAGIC
        {
            let _ = r.u32();
            let n = r.u32() as usize;
            for _ in 0..n {
                let _visit = r.u64();
                let node = r.u32();
                let _outlet = r.u32();
                let _col = (r.f32(), r.f32());
                let _order = r.u32();
                let modal_group = r.u32();
                let (_column, presentation, flags, _pad) = (r.u8(), r.u8(), r.u8(), r.u8());
                self.entries.push(Entry {
                    node,
                    modal_group,
                    presentation,
                    selected: flags & 1 != 0,
                });
            }
        }
        let mut seen_valued: HashSet<u32> = HashSet::new();
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == AX_VALUE_TAIL_MAGIC
        {
            let _ = r.u32();
            let n = r.u32() as usize;
            assert!(n > 0, "empty AXVL tail must not be emitted");
            assert_eq!(
                n,
                expected_valued.len(),
                "AXVL tail count {n} does not match valued nodes {}",
                expected_valued.len()
            );
            for _ in 0..n {
                let id = r.u32();
                let val = r.u32();
                assert!(
                    val <= exact_android::AX_VALUE_MAX,
                    "ax_value {val} exceeds AX_VALUE_MAX for node {id}"
                );
                assert!(
                    expected_valued.contains(&id) && seen_valued.insert(id),
                    "unexpected or duplicate AXVL entry for node {id}"
                );
                self.nodes.get_mut(&id).expect("AXVL node exists").ax_value = val;
            }
        }
        assert_eq!(
            seen_valued.len(),
            expected_valued.len(),
            "missing AXVL tail for valued nodes"
        );
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == GLYPH_TAIL_MAGIC
        {
            let _ = r.u32();
            let faces = r.u32() as usize;
            for _ in 0..faces {
                let _idx = r.u32();
                let _key = r.string();
            }
            let updates = r.u32() as usize;
            for _ in 0..updates {
                let id = r.u32();
                let wire = r.string();
                self.glyph_lines.insert(id, wire);
            }
            let removed_glyphs = r.u32() as usize;
            for _ in 0..removed_glyphs {
                let id = r.u32();
                self.glyph_lines.remove(&id);
            }
        }
        #[cfg(all(exact_native, exact_video))]
        let video_start = r.at;
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == VIDEO_TAIL_MAGIC
        {
            let _ = r.u32();
            let _whole_v = r.u8();
            let removed_videos = r.u32() as usize;
            for _ in 0..removed_videos {
                let _id = r.u32();
            }
            let upserts = r.u32() as usize;
            for _ in 0..upserts {
                let _id = r.u32();
                let _flags = r.u32();
                let _fit = r.u8();
                let _src = r.string();
            }
        }
        #[cfg(all(exact_native, exact_video))]
        let video = (r.at != video_start).then(|| {
            exact_android::video::decode_video_tail(&bytes[video_start..r.at])
                .expect("valid EXVD video tail")
        });
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == VECTOR_TAIL_MAGIC
        {
            let _ = r.u32();
            let _whole_vec = r.u8();
            let rems = r.u32() as usize;
            for _ in 0..rems {
                let _ = r.u32();
            }
            let upserts = r.u32() as usize;
            for _ in 0..upserts {
                let _id = r.u32();
                let _site = r.u32();
                let _flags = r.u8();
                let _cur = r.u32();
                let ovs = r.u32() as usize;
                for _ in 0..ovs {
                    let _rel = r.u32();
                    let _pflags = r.u8();
                    let _fill = r.u32();
                    let _stroke = r.u32();
                    let _pcur = r.u32();
                }
            }
        }
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == TRANSFORM_TAIL_MAGIC
        {
            let _ = r.u32();
            let angles = r.u8() & 2 != 0;
            let rems = r.u32() as usize;
            for _ in 0..rems {
                let _ = r.u32();
            }
            let upserts = r.u32() as usize;
            for _ in 0..upserts {
                let _id = r.u32();
                let _ = (r.f32(), r.f32(), r.f32(), r.f32(), r.f32());
                if angles {
                    r.f32();
                }
            }
        }
        #[cfg(all(exact_native, exact_gradients))]
        {
            self.gradients = None;
            if r.at + 4 <= bytes.len()
                && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap())
                    == gradients::GRADIENT_TAIL_MAGIC
            {
                let (tail, consumed) = gradients::decode_gradient_tail_prefix(&bytes[r.at..])
                    .expect("valid EXGR gradient tail");
                self.gradients = Some(tail);
                r.at += consumed;
            }
        }
        #[cfg(all(exact_native, exact_dialogs))]
        if r.at + 4 <= bytes.len()
            && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap()) == DIALOG_TAIL_MAGIC
        {
            let (tail, consumed) =
                exact_android::dialogs::decode_dialog_tail_prefix(&bytes[r.at..])
                    .expect("valid EXDG dialog tail");
            self.dialogs = Some(tail);
            r.at += consumed;
        }
        self.reveals.clear();
        if bytes[r.at..].starts_with(&0x4558_5256_u32.to_le_bytes()) {
            r.u32();
            let count = r.u32();
            assert!(count > 0);
            for _ in 0..count {
                self.reveals.push(std::array::from_fn(|_| r.u32()));
            }
        }
        #[cfg(all(exact_native, exact_android_placement))]
        {
            assert_eq!(r.take(4), b"EXLP");
            self.placements.clear();
            for _ in 0..r.u32() {
                let id = r.u32();
                assert_eq!(self.nodes[&id].generation, r.u32());
                let sequence = r.u32();
                if sequence != 0 {
                    let row = [sequence, r.u32(), r.u32(), r.u32(), r.u32()];
                    assert!(self.placements.insert(id, row).is_none());
                }
            }
        }
        #[cfg(all(exact_native, exact_native_views))]
        {
            self.native_views = None;
            if r.at + 4 <= bytes.len()
                && u32::from_le_bytes(bytes[r.at..r.at + 4].try_into().unwrap())
                    == NATIVE_VIEW_TAIL_MAGIC
            {
                let tail = exact_android::native_views::decode_native_views_tail(&bytes[r.at..])
                    .expect("valid EXNV native-view tail");
                self.native_views = Some(tail);
                r.at = bytes.len();
            }
        }
        assert_eq!(r.at, bytes.len(), "the delta is read to its end");
        Applied {
            revision,
            whole,
            encoded: count,
            removed: removed.len(),
            masks,
            #[cfg(all(exact_native, exact_video))]
            video,
        }
    }

    /// Whether the view, walking down from its roots as it draws, hit-tests and builds
    /// accessibility, never reaches `id`: it is behind an inert node or detached.
    pub fn occluded(&self, id: u32) -> bool {
        !self.reachable().contains(&id)
    }

    /// Every node the view paints from its roots without crossing a covered route entry.
    pub fn painted(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.flags & (COVERED | DIALOG_ROOT) != 0 {
                continue;
            }
            out.push(id);
            stack.extend(node.children.iter().rev().copied());
        }
        out
    }

    /// Every node the view reaches from its roots, descending through an authored-inert ancestor
    /// when an active modal entry escapes it while never exposing inert or dialog-root nodes.
    pub fn reachable(&self) -> Vec<u32> {
        let has_modal = self.entries.iter().any(|e| {
            e.modal_group != 0 || e.presentation == exact_scene::Presentation::Sheet as u8
        });
        let mut out = Vec::new();
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.flags & DIALOG_ROOT != 0 {
                continue;
            }
            if node.inert {
                if has_modal && node.flags & COVERED == 0 {
                    stack.extend(node.children.iter().rev().copied());
                }
                continue;
            }
            out.push(id);
            stack.extend(node.children.iter().rev().copied());
        }
        out
    }

    /// The reachable node carrying `test_id`.
    pub fn by_test_id(&self, test_id: &str) -> Option<u32> {
        self.reachable()
            .into_iter()
            .find(|id| self.nodes[id].test_id == test_id)
    }

    /// Any node carrying `test_id`, reachable or not.
    pub fn any_by_test_id(&self, test_id: &str) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.test_id == test_id)
            .map(|(&id, _)| id)
            .collect();
        out.sort_unstable();
        out
    }

    /// Text under `id`, in order, as the view's accessibility reads a pressable's label.
    pub fn texts_under(&self, id: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            let Some(node) = self.nodes.get(&at) else {
                continue;
            };
            if node.inert || node.flags & DIALOG_ROOT != 0 {
                continue;
            }
            if !node.text.is_empty() {
                out.push(node.text.clone());
            }
            stack.extend(node.children.iter().rev().copied());
        }
        out
    }

    /// Test ids the view reaches, sorted.
    pub fn reachable_test_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .reachable()
            .into_iter()
            .map(|id| self.nodes[&id].test_id.clone())
            .filter(|t| !t.is_empty())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// `id`'s frame in view coordinates (scroll offsets taken as zero).
    pub fn absolute(&self, id: u32) -> [f32; 4] {
        let mut frame = self.nodes[&id].frame;
        let mut at = self.nodes[&id].parent;
        while let Some(p) = self.nodes.get(&at) {
            frame[0] += p.frame[0];
            frame[1] += p.frame[1];
            at = p.parent;
        }
        frame
    }

    /// Whether a later opaque sibling of `id` or of one of its ancestors (or an opaque node
    /// within four levels of one) covers `id`'s frame: the rule `SceneState.coveredByLaterSibling`
    /// gives the view's accessibility tree and native fields, so a covered control is neither
    /// exposed nor pressed through accessibility though it is reachable.
    pub fn covered(&self, id: u32) -> bool {
        let [x, y, w, h] = self.absolute(id);
        let rect = [x, y, x + w, y + h];
        let mut chain = vec![id];
        while let Some(p) = self.nodes.get(chain.last().unwrap()).map(|n| n.parent) {
            if p == 0 || !self.nodes.contains_key(&p) {
                break;
            }
            chain.push(p);
        }
        let mut origin = (0.0, 0.0);
        for (i, &child) in chain.iter().enumerate().rev() {
            let siblings = match chain.get(i + 1) {
                Some(parent) => &self.nodes[parent].children,
                None => &self.roots,
            };
            let later = siblings.iter().skip_while(|&&s| s != child).skip(1);
            if later
                .into_iter()
                .any(|&s| self.subtree_covers(s, origin, rect, 0))
            {
                return true;
            }
            let f = self.nodes[&child].frame;
            origin = (origin.0 + f[0], origin.1 + f[1]);
        }
        false
    }

    fn subtree_covers(&self, id: u32, origin: (f32, f32), rect: [f32; 4], depth: u32) -> bool {
        let Some(n) = self.nodes.get(&id) else {
            return false;
        };
        let opacity = n.opacity.unwrap_or(1.0);
        let [x, y, w, h] = n.frame;
        if n.inert
            || n.flags & (COVERED | DIALOG_ROOT) != 0
            || opacity <= 0.0
            || w <= 0.0
            || h <= 0.0
        {
            return false;
        }
        let (l, t) = (origin.0 + x, origin.1 + y);
        let (r, b) = (l + w, t + h);
        if r <= rect[0] || b <= rect[1] || l >= rect[2] || t >= rect[3] {
            return false;
        }
        let opaque = (n.background >> 24) >= 0xF0 && opacity >= 0.99;
        if opaque
            && l <= rect[0] + 1.0
            && t <= rect[1] + 1.0
            && r >= rect[2] - 1.0
            && b >= rect[3] - 1.0
        {
            return true;
        }
        depth < 4
            && n.children
                .iter()
                .any(|&c| self.subtree_covers(c, (l, t), rect, depth + 1))
    }
}
