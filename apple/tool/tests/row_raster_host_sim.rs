#![cfg(target_os = "macos")]

//! Automated end-to-end iOS Simulator test for `LLP 1238.000` (`RowRasterHost.swift`,
//! `RowRasterShelf.swift`, `RowRasterPainter.swift`, `SessionView`, and `Accessibility.swift`):
//! compiles the real Apple Swift session + row-raster sources against an in-memory `Session.h`
//! C fixture and verifies on iOS Simulator:
//! 1. Fail-closed eligibility (`1238.000/fail-closed-eligibility`): static `.box`+`.text` and
//!    pressable-card rows admit; `editable`, `href` side-table, and `gesture` side-table rows
//!    stay on native `RowRecycle` views.
//! 2. Atomic off-main swap + non-interactive static `RasterRowHostView` + per-descendant
//!    `Accessibility.swift` projection & object identity (`1238.000/atomic-handoff-and-a11y`).
//! 3. Synchronous stale-tile native restore before revision acknowledgement when a tiled row
//!    mutates (`1238.000/presentation-epoch-and-stale-restore`).
//! 4. Clean teardown via `SessionView.dispose()`.

use exact_apple_tool::{build::emit_row_raster_list_links, root, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const STUB_C: &str = r#"
#include "Session.h"
#include "Clock.h"
#include <stdlib.h>
#include <string.h>

#define MAX_NODES 64

typedef struct {
    int present;
    ExactSceneNode node;
    int64_t parent;
    uint32_t children[8];
    size_t children_count;
    char text[128];
    uint32_t role;
    bool inert;
    bool has_href;
    bool has_gesture;
    uint32_t paint_table;
    ExactScenePaint paint;
} FakeNode;

typedef struct {
    ExactSceneHeader header;
    FakeNode nodes[MAX_NODES];
    uint32_t order[MAX_NODES];
    size_t order_count;
    ExactSceneNode touched_nodes[MAX_NODES];
    size_t touched_count;
    uint32_t press_calls;
    uint32_t last_pressed_node;
    uint64_t change_revision;
    uint32_t changes;
    double latest;
    uint32_t scroll_ends;
    uint32_t renewed;
    double scroll_offset;
    double resting_offset;
    uint32_t ack_calls;
    uint64_t last_ack_revision;
    uint32_t dummy_side_row;
    int pending_revision;
} FakeScene;

static FakeScene g_scene;

void test_scene_reset(void) {
    memset(&g_scene, 0, sizeof(g_scene));
    g_scene.header.session = 1;
    g_scene.header.revision = 0;
    g_scene.header.whole = 1;
    g_scene.header.roots = 1;
    g_scene.dummy_side_row = 1;
    for (int i = 0; i < MAX_NODES; ++i) {
        g_scene.nodes[i].parent = -1;
    }
}

void test_scene_set_node(
    uint32_t id, uint32_t gen, uint32_t kind, uint32_t flags,
    float x, float y, float w, float h,
    int64_t parent, uint32_t role, const char *text
) {
    if (id >= MAX_NODES) return;
    FakeNode *fn = &g_scene.nodes[id];
    int was_present = fn->present;
    fn->present = 1;
    fn->node.node = id;
    fn->node.generation = gen;
    fn->node.kind = kind;
    fn->node.flags = flags;
    fn->node.x = x;
    fn->node.y = y;
    fn->node.width = w;
    fn->node.height = h;
    fn->parent = parent;
    fn->role = role;
    fn->inert = false;
    if (text) {
        strncpy(fn->text, text, sizeof(fn->text) - 1);
        fn->text[sizeof(fn->text) - 1] = '\0';
    } else {
        fn->text[0] = '\0';
    }
    if (!was_present) {
        g_scene.order[g_scene.order_count++] = id;
        if (parent >= 0 && parent < MAX_NODES) {
            FakeNode *p = &g_scene.nodes[parent];
            if (p->children_count < 8) {
                p->children[p->children_count++] = id;
            }
        }
    }
}

void test_scene_set_side_flags(uint32_t id, bool has_href, bool has_gesture) {
    if (id >= MAX_NODES) return;
    g_scene.nodes[id].has_href = has_href;
    g_scene.nodes[id].has_gesture = has_gesture;
}

// `table` is SceneTable.paint, which is nonzero.
void test_scene_set_paint(uint32_t id, uint32_t table, uint32_t background, uint32_t accent) {
    if (id >= MAX_NODES) return;
    FakeNode *fn = &g_scene.nodes[id];
    fn->paint_table = table;
    fn->paint.node = id;
    fn->paint.background_light = background;
    fn->paint.background_dark = background;
    fn->paint.accent = accent;
}

void test_scene_commit_revision(uint64_t revision, uint32_t whole, const uint32_t *touched, size_t touched_count) {
    g_scene.header.base = g_scene.header.revision;
    g_scene.header.revision = revision;
    g_scene.header.whole = whole;
    g_scene.touched_count = 0;
    for (size_t i = 0; i < touched_count && i < MAX_NODES; ++i) {
        uint32_t id = touched[i];
        if (id < MAX_NODES && g_scene.nodes[id].present) {
            g_scene.touched_nodes[g_scene.touched_count++] = g_scene.nodes[id].node;
        }
    }
    g_scene.pending_revision = 1;
}

uint32_t test_scene_ack_calls(void) { return g_scene.ack_calls; }
uint64_t test_scene_last_ack_revision(void) { return g_scene.last_ack_revision; }
uint32_t test_scene_press_calls(void) { return g_scene.press_calls; }
uint32_t test_scene_last_pressed_node(void) { return g_scene.last_pressed_node; }

void *exact_session_create(const uint8_t *p, size_t n, uint64_t id, float w, float h, float f, ExactMeasure m, void *c) {
    (void)p; (void)n; (void)id; (void)w; (void)h; (void)f; (void)m; (void)c;
    return &g_scene;
}
bool exact_session_open(void *s, const uint8_t *u, size_t n) { (void)s; (void)u; (void)n; return true; }
bool exact_session_resize(void *s, float w, float h, float f) { (void)s; (void)w; (void)h; (void)f; return true; }
const uint8_t *exact_session_error(void *s, size_t *n) { (void)s; *n = 0; return (const uint8_t *)""; }
void *exact_session_take(void *s) {
    (void)s;
    if (!g_scene.pending_revision) return NULL;
    g_scene.pending_revision = 0;
    return &g_scene;
}
void exact_session_free(void *s) { (void)s; }
const ExactSceneHeader *exact_revision_header(const void *r) { (void)r; return &g_scene.header; }
const void *exact_revision_rows(const void *r, uint32_t array, size_t *count) {
    (void)r;
    // SceneArray.node == 0
    if (array == 0) {
        *count = g_scene.touched_count;
        return g_scene.touched_nodes;
    }
    *count = 0;
    return NULL;
}
void exact_revision_release(void *r) { (void)r; }
bool exact_session_press(void *s, const ExactSceneTarget *t) {
    (void)s;
    g_scene.press_calls += 1;
    if (t) g_scene.last_pressed_node = t->node;
    return true;
}
bool exact_session_text(void *s, const ExactSceneTarget *t, const uint8_t *b, size_t n) { (void)s; (void)t; (void)b; (void)n; return true; }
bool exact_session_back(void *s) { (void)s; return true; }
bool exact_session_dismiss_modal(void *s, uint64_t o, uint32_t m) { (void)s; (void)o; (void)m; return true; }
bool exact_session_run(void *s) { (void)s; return true; }
bool exact_session_acknowledge(void *s, const ExactSceneAcknowledgement *ack) {
    (void)s;
    g_scene.ack_calls += 1;
    if (ack) g_scene.last_ack_revision = ack->revision;
    return true;
}
bool exact_session_refuse(void *s, const ExactSceneAcknowledgement *ack) { (void)s; (void)ack; return true; }
void exact_session_keep_turns(void *s) { (void)s; }
uint64_t test_change_revision(void) { return g_scene.change_revision; }
uint32_t test_changes(void) { return g_scene.changes; }
double test_latest(void) { return g_scene.latest; }
uint32_t test_scroll_ends(void) { return g_scene.scroll_ends; }
double test_scroll_offset(void) { return g_scene.scroll_offset; }
double test_resting_offset(void) { return g_scene.resting_offset; }
bool exact_session_scrolled(void *s, uint64_t id, uint32_t g, const ExactSceneTarget *t, double o, double maximum, bool completed) {
    (void)s; (void)id; (void)g;
    if (t->node == 3) {
        g_scene.change_revision = t->revision;
        g_scene.changes++;
        g_scene.latest = o;
    }
    if (t->node == 2) {
        g_scene.scroll_offset = o;
        if (completed) {
            g_scene.resting_offset = o;
            g_scene.scroll_ends++;
        }
    }
    return true;
}
bool exact_session_scroll_quiet(void *s, uint32_t n, double *o, double *v) { (void)s; (void)n; (void)o; (void)v; return false; }
void exact_session_scroll_interactive(void *s, bool a) { (void)s; (void)a; }
void test_renew_scroll(void) { g_scene.renewed = 2; }
void exact_session_take_renewed(void *s, void *ctx, void (*cb)(void *, uint32_t)) {
    (void)s;
    if (g_scene.renewed) cb(ctx, g_scene.renewed);
    g_scene.renewed = 0;
}
bool exact_session_live_clock(void *s, ExactNow n) { (void)s; (void)n; return true; }
bool exact_session_deadline(void *s, double a, double *b, double *c) { (void)s; (void)a; (void)b; (void)c; return false; }
bool exact_session_wake(void *s, double a) { (void)s; (void)a; return true; }
double exact_clock_now(void) { return 0.0; }

void *exact_snapshot_create(void) { return &g_scene; }
bool exact_snapshot_admits_canvas(void) { return false; }
bool exact_snapshot_apply(void *s, const void *r) { (void)s; (void)r; return true; }
const ExactSceneHeader *exact_snapshot_header(const void *s) { (void)s; return &g_scene.header; }
const ExactSceneNode *exact_snapshot_node(const void *s, uint32_t id) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) return NULL;
    return &g_scene.nodes[id].node;
}
int64_t exact_snapshot_parent(const void *s, uint32_t id) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) return -1;
    return g_scene.nodes[id].parent;
}
const ExactSceneFont *exact_snapshot_font(const void *s, uint32_t id) { (void)s; (void)id; return NULL; }
const uint8_t *exact_snapshot_text(const void *s, uint32_t id, size_t *n) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) { *n = 0; return (const uint8_t *)""; }
    *n = strlen(g_scene.nodes[id].text);
    return (const uint8_t *)g_scene.nodes[id].text;
}
const uint8_t *exact_snapshot_name(void *s, uint32_t id, size_t *n) {
    return exact_snapshot_text(s, id, n);
}
uint32_t exact_snapshot_role(const void *s, uint32_t id) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) return 0;
    return g_scene.nodes[id].role;
}
bool exact_snapshot_inert(const void *s, uint32_t id) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) return false;
    return g_scene.nodes[id].inert;
}
const uint32_t *exact_snapshot_order(const void *s, size_t *n) {
    (void)s;
    *n = g_scene.order_count;
    return g_scene.order;
}
bool exact_snapshot_has_modal(const void *s) { (void)s; return false; }
void exact_snapshot_scroll_extent(const void *s, uint32_t id, float *w, float *h) {
    (void)s; (void)id;
    *w = 390.0f;
    *h = 1200.0f;
}
const ExactSceneEntry *exact_snapshot_entries(const void *s, size_t *n) { (void)s; *n = 0; return NULL; }
const uint8_t *exact_snapshot_error(const void *s, size_t *n) { (void)s; *n = 0; return (const uint8_t *)""; }
void exact_snapshot_free(void *s) { (void)s; }
const uint32_t *exact_snapshot_all(const void *s, size_t *n) {
    (void)s;
    *n = g_scene.order_count;
    return g_scene.order;
}
int64_t exact_snapshot_place(const void *s, uint32_t id) {
    (void)s;
    for (size_t i = 0; i < g_scene.order_count; ++i) {
        if (g_scene.order[i] == id) return (int64_t)i;
    }
    return -1;
}
const uint32_t *exact_snapshot_children(const void *s, uint32_t id, size_t *n) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) { *n = 0; return NULL; }
    *n = g_scene.nodes[id].children_count;
    return g_scene.nodes[id].children;
}
const void *exact_snapshot_row(const void *s, uint32_t table, uint64_t key) {
    (void)s;
    if (key >= MAX_NODES || !g_scene.nodes[key].present) return NULL;
    // SceneTable.href == 23, SceneTable.gesture == 24 in scene/tables/scene.json.
    if (g_scene.nodes[key].has_href && (table == 17 || table == 23)) return &g_scene.dummy_side_row;
    if (g_scene.nodes[key].has_gesture && (table == 24 || table == 33)) return &g_scene.dummy_side_row;
    if (table != 0 && table == g_scene.nodes[key].paint_table) return &g_scene.nodes[key].paint;
    return NULL;
}
// The fake scene places every node on whole points.
const uint32_t *exact_snapshot_grid_update(
    void *s, const void *r, double scale, const uint32_t *ids, size_t n, size_t *count
) {
    (void)s; (void)r; (void)scale; (void)ids; (void)n;
    *count = 0;
    return NULL;
}
ExactPixelRect exact_snapshot_pixel_rect(const void *s, int64_t parent, ExactPixelRect box) {
    (void)s; (void)parent;
    return box;
}
uint64_t exact_snapshot_node_table_mask(const void *s, uint32_t node) {
    (void)s;
    if (node >= MAX_NODES || !g_scene.nodes[node].present) return 0;
    uint64_t mask = 0;
    if (g_scene.nodes[node].has_href) mask |= (1ULL << 23);
    if (g_scene.nodes[node].has_gesture) mask |= (1ULL << 24);
    if (g_scene.nodes[node].paint_table) mask |= (1ULL << g_scene.nodes[node].paint_table);
    return mask;
}
bool exact_snapshot_accepts_target(const void *s, uint32_t node, uint32_t generation) {
    (void)s; (void)node; (void)generation;
    return true;
}
"#;

const HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

@_silgen_name("test_change_revision")
func test_change_revision() -> UInt64
@_silgen_name("test_changes")
func test_changes() -> UInt32
@_silgen_name("test_latest")
func test_latest() -> Double
@_silgen_name("test_renew_scroll")
func test_renew_scroll()
@_silgen_name("test_scroll_ends")
func test_scroll_ends() -> UInt32
@_silgen_name("test_scroll_offset")
func test_scroll_offset() -> Double
@_silgen_name("test_resting_offset")
func test_resting_offset() -> Double

final class TestScroll: CompletionScroll {
  override var animatingOffset: Bool { requestedAnimation }
  var simulatedTrack = false
  override var isTracking: Bool { simulatedTrack }
  var simulatedDrag = false
  override var isDragging: Bool { simulatedDrag }
}

@_silgen_name("test_scene_reset")
func test_scene_reset()
@_silgen_name("test_scene_set_node")
func test_scene_set_node(
  _ id: UInt32, _ gen: UInt32, _ kind: UInt32, _ flags: UInt32,
  _ x: Float, _ y: Float, _ w: Float, _ h: Float,
  _ parent: Int64, _ role: UInt32, _ text: UnsafePointer<CChar>?
)
@_silgen_name("test_scene_set_side_flags")
func test_scene_set_side_flags(_ id: UInt32, _ hasHref: Bool, _ hasGesture: Bool)
@_silgen_name("test_scene_set_paint")
func test_scene_set_paint(_ id: UInt32, _ table: UInt32, _ background: UInt32, _ accent: UInt32)
@_silgen_name("test_scene_commit_revision")
func test_scene_commit_revision(
  _ revision: UInt64, _ whole: UInt32, _ touched: UnsafePointer<UInt32>?, _ count: Int
)
@_silgen_name("test_scene_ack_calls")
func test_scene_ack_calls() -> UInt32
@_silgen_name("test_scene_last_ack_revision")
func test_scene_last_ack_revision() -> UInt64

// The list links of this harness select no menus.
func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}

func check(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(2)
  }
}

func setNode(
  _ id: UInt32, gen: UInt32 = 1, kind: SceneKind, flags: UInt32 = 0,
  frame: CGRect, parent: Int64, role: SceneRole = .none, text: String? = nil
) {
  if let text {
    text.withCString { cstr in
      test_scene_set_node(
        id, gen, kind.rawValue, flags,
        Float(frame.minX), Float(frame.minY), Float(frame.width), Float(frame.height),
        parent, role.rawValue, cstr
      )
    }
  } else {
    test_scene_set_node(
      id, gen, kind.rawValue, flags,
      Float(frame.minX), Float(frame.minY), Float(frame.width), Float(frame.height),
      parent, role.rawValue, nil
    )
  }
}

func collectRasterHostViews(in root: UIView) -> [RasterRowHostView] {
  var result: [RasterRowHostView] = []
  func walk(_ v: UIView) {
    if let r = v as? RasterRowHostView, !r.isHidden { result.append(r) }
    for child in v.subviews { walk(child) }
  }
  walk(root)
  return result
}

func flattenAccessibilityLabels(_ elements: [Any]) -> [(label: String, obj: AnyObject)] {
  var out: [(String, AnyObject)] = []
  func walk(_ items: [Any]) {
    for item in items {
      let obj = item as AnyObject
      if let label = (item as? NSObject)?.accessibilityLabel, !label.isEmpty {
        out.append((label, obj))
      }
      if let children = (item as? NSObject)?.accessibilityElements {
        walk(children)
      }
    }
  }
  walk(elements)
  return out
}

@main
struct RowRasterHostSimTests {
  @MainActor
  static func main() {
    test_scene_reset()

    // Root (1) -> Scrolling List (2, flags = SceneFlag.scrolls) -> 5 rows:
    //   Row 10: eligible static box + text (11)
    //   Row 20: eligible pressable card box + text (21)
    //   Row 30: disqualified editable text (31, SceneFlag.editable)
    //   Row 40: disqualified by SceneTable.href on child (41)
    //   Row 50: disqualified by SceneTable.gesture on child (51)
    //   Row 60: eligible box painted in a literal pair + text (61)
    //   Row 62: disqualified by the same pair marked as the accent + text (63)
    setNode(1, kind: .box, frame: CGRect(x: 0, y: 0, width: 390, height: 844), parent: -1)
    setNode(
      2, kind: .box, flags: SceneFlag.scrolls | SceneFlag.scrollChanges | SceneFlag.scrollCompletion,
      frame: CGRect(x: 0, y: 0, width: 390, height: 844), parent: 1
    )

    setNode(10, kind: .box, frame: CGRect(x: 0, y: 0, width: 390, height: 72), parent: 2)
    setNode(
      11, kind: .text, frame: CGRect(x: 16, y: 20, width: 358, height: 24),
      parent: 10, role: .text, text: "Static Row Title"
    )

    setNode(
      20, kind: .pressable, flags: SceneFlag.pressable | SceneFlag.focusable,
      frame: CGRect(x: 0, y: 72, width: 390, height: 72), parent: 2
    )
    setNode(
      21, kind: .text, frame: CGRect(x: 16, y: 92, width: 358, height: 24),
      parent: 20, role: .text, text: "Pressable Card"
    )

    setNode(30, kind: .box, frame: CGRect(x: 0, y: 144, width: 390, height: 72), parent: 2)
    setNode(
      31, kind: .text, flags: SceneFlag.editable,
      frame: CGRect(x: 16, y: 164, width: 358, height: 24),
      parent: 30, role: .text, text: "Editable Field"
    )

    setNode(40, kind: .box, frame: CGRect(x: 0, y: 216, width: 390, height: 72), parent: 2)
    setNode(
      41, kind: .text, frame: CGRect(x: 16, y: 236, width: 358, height: 24),
      parent: 40, role: .text, text: "Link Row"
    )
    // Verify raw table IDs match our C stub constants (17 = href, 33 = gesture? check via fallback).
    test_scene_set_side_flags(41, true, false)

    setNode(50, kind: .box, frame: CGRect(x: 0, y: 288, width: 390, height: 72), parent: 2)
    setNode(
      51, kind: .text, frame: CGRect(x: 16, y: 308, width: 358, height: 24),
      parent: 50, role: .text, text: "Swipe Row"
    )
    test_scene_set_side_flags(51, false, true)

    setNode(60, kind: .box, frame: CGRect(x: 0, y: 360, width: 390, height: 72), parent: 2)
    setNode(
      61, kind: .text, frame: CGRect(x: 16, y: 380, width: 358, height: 24),
      parent: 60, role: .text, text: "Literal Fill"
    )
    test_scene_set_paint(60, SceneTable.paint.rawValue, 0x0088ffff, 0)

    setNode(62, kind: .box, frame: CGRect(x: 0, y: 432, width: 390, height: 72), parent: 2)
    setNode(
      63, kind: .text, frame: CGRect(x: 16, y: 452, width: 358, height: 24),
      parent: 62, role: .text, text: "Accent Fill"
    )
    test_scene_set_paint(62, SceneTable.paint.rawValue, 0x0088ffff, 1)

    setNode(3, kind: .box, flags: SceneFlag.scrolls | SceneFlag.scrollChanges, frame: .zero, parent: 1)
    setNode(4, kind: .box, flags: SceneFlag.scrolls, frame: .zero, parent: 1)
    let allNodes: [UInt32] = [1, 2, 10, 11, 20, 21, 30, 31, 40, 41, 50, 51, 60, 61, 62, 63, 3, 4]
    allNodes.withUnsafeBufferPointer { ptr in
      test_scene_commit_revision(1, 1, ptr.baseAddress, ptr.count)
    }

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let view = SessionView(frame: window.bounds, identity: 1, openAtCreation: false)
    view.session = exact_session_create(nil, 0, 1, 390, 844, 17, measureText, nil)
    window.addSubview(view)
    view.take()

    // Immediately after Revision 1 apply (before frame-commit acknowledgement & before async raster):
    // all rows have complete native projections!
    check(view.views[11] is UILabel, "row 10 text must be native before async raster finishes")
    check(view.views[21] is UILabel, "row 20 text must be native before async raster finishes")
    check(view.views[31] is UILabel, "row 30 editable text must be native")

    // Drain frame-commit acknowledgement + off-main worker queue + main swap callbacks.
    RunLoop.main.run(until: Date().addingTimeInterval(0.3))
    check(test_scene_ack_calls() == 1 && test_scene_last_ack_revision() == 1, "revision 1 must ack, got calls=\(test_scene_ack_calls()) rev=\(test_scene_last_ack_revision())")

    // 1. Fail-closed eligibility: rows 10, 20 & 60 rasterized; rows 30, 40, 50, 62 stayed native!
    let tiles = collectRasterHostViews(in: view)
    check(tiles.count == 3, "expected exactly 3 rasterized rows (10, 20 & 60), got \(tiles.count)")
    check(view.views[60] == nil && view.views[61] == nil, "literal painted row 60 must rasterize")
    check(view.views[63] is UILabel, "accent painted row 62 MUST stay native to follow UIKit's tint")
    check(view.views[10] == nil && view.views[11] == nil, "row 10 native views must be removed after tile install")
    check(view.views[20] == nil && view.views[21] == nil, "row 20 native views must be removed after tile install")
    check(view.views[31] is UILabel, "disqualified editable row 30 MUST stay native")
    check(view.views[41] is UILabel, "disqualified side-table row 40 MUST stay native")
    check(view.views[51] is UILabel, "disqualified side-table row 50 MUST stay native")

    // 2. Non-interactive static tile vs interactive pressable card tile.
    let staticTile = tiles.first { abs($0.frame.minY - 0) < 1 }
    let pressableTile = tiles.first { abs($0.frame.minY - 72) < 1 }
    check(staticTile != nil && pressableTile != nil, "expected tiles at y=0 and y=72")
    check(staticTile!.layer.contents != nil, "static tile must have CGImage contents")
    check(!staticTile!.isUserInteractionEnabled, "static tile MUST be non-interactive (touches pass to UIScrollView)")
    check(!staticTile!.point(inside: CGPoint(x: 20, y: 20), with: nil), "static tile point(inside:) must return false")
    check(pressableTile!.layer.contents != nil, "pressable tile must have CGImage contents")
    check(pressableTile!.isUserInteractionEnabled, "pressable card tile must accept taps on committed hit rects")
    check(pressableTile!.point(inside: CGPoint(x: 20, y: 20), with: nil), "pressable tile must hit inside card bounds")

    // 3. Per-descendant Accessibility projection while rasterized!
    let a11y = flattenAccessibilityLabels(view.accessibilityElements ?? [])
    let staticElem = a11y.first { $0.label == "Static Row Title" }
    let cardElem = a11y.first { $0.label == "Pressable Card" }
    check(staticElem != nil, "rasterized static row text MUST remain accessible")
    check(cardElem != nil, "rasterized pressable card text MUST remain accessible")
    check((staticElem!.obj as? UIAccessibilityIdentification)?.accessibilityIdentifier == "11", "static row text element must preserve node id 11")
    check((cardElem!.obj as? UIAccessibilityIdentification)?.accessibilityIdentifier == "21", "pressable card text element must preserve node id 21")

    // 4. Synchronous stale-tile native restore BEFORE revision acknowledgement when Row 10 mutates!
    setNode(
      11, gen: 1, kind: .text, frame: CGRect(x: 16, y: 20, width: 358, height: 24),
      parent: 10, role: .text, text: "Updated Row Title"
    )
    let touchedRev2: [UInt32] = [11]
    touchedRev2.withUnsafeBufferPointer { ptr in
      test_scene_commit_revision(2, 0, ptr.baseAddress, ptr.count)
    }
    view.take()

    // IMMEDIATELY upon view.take() returning — BEFORE frame-commit acknowledgement (ack_calls still 1)!
    // Row 10 MUST be restored natively with zero blank frame!
    check(test_scene_ack_calls() == 1, "stale native restore must happen strictly BEFORE revision 2 acknowledgement")
    let restoredLabel = view.views[11] as? UILabel
    check(restoredLabel != nil, "mutated tiled row MUST synchronously restore native UILabel before acknowledgement")
    check(restoredLabel?.text == "Updated Row Title", "restored UILabel must show updated text, got \(String(describing: restoredLabel?.text))")
    let tilesImmediate = collectRasterHostViews(in: view)
    check(tilesImmediate.count == 2, "stale row 10 tile must be retired synchronously while untouched rows 20 & 60 stay tiled; got \(tilesImmediate.count)")

    // Drain frame-commit ack + off-main queue again -> rev 2 acks & row 10 re-rasterizes with updated text!
    RunLoop.main.run(until: Date().addingTimeInterval(0.3))
    check(test_scene_ack_calls() == 2 && test_scene_last_ack_revision() == 2, "revision 2 must ack")
    let tilesAfterReRaster = collectRasterHostViews(in: view)
    check(tilesAfterReRaster.count == 3, "updated row 10 must re-rasterize off-main")
    let a11yUpdated = flattenAccessibilityLabels(view.accessibilityElements ?? [])
    check(a11yUpdated.contains { $0.label == "Updated Row Title" }, "re-rasterized row 10 must project updated accessibility label")

    let saved = view.views[2]
    let scroll = TestScroll(frame: window.bounds)
    scroll.contentSize = CGSize(width: 390, height: 3000)
    scroll.tag = 2
    view.views[2] = scroll
    let before = test_scroll_ends()
    func move(_ y: CGFloat) {
      scroll.contentOffset.y = y
      view.scrollViewDidScroll(scroll)
      view.flushReports()
    }
    view.reports.retire(2)
    scroll.contentInset.top = 40
    move(0)
    check(test_scroll_ends() == before && test_scroll_offset() == 40,
      "raw zero lies 40 points from the adjusted start without completing a jump")
    view.reports.applying = true
    move(-40)
    view.reports.applying = false
    let topEnds = test_scroll_ends()
    scroll.contentInset.top = 65
    move(-65)
    check(test_scroll_offset() == 0 && test_scroll_ends() == topEnds,
      "preserving the adjusted origin must leave scrollTop at zero")
    view.reports.retire(2)
    scroll.contentInset.top = 0
    view.reports.applying = true
    move(30)
    view.reports.applying = false
    view.scrollViewWillBeginDragging(scroll)
    scroll.simulatedDrag = true
    move(220)
    check(test_scroll_offset() == 220, "scroll must not expose a projected offset")
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: true)
    view.flushReports()
    check(test_scroll_ends() == before, "layout and liftoff before deceleration cannot settle")
    view.scrollViewDidEndDecelerating(scroll)
    view.flushReports()
    view.scrollViewDidEndDecelerating(scroll)
    view.flushReports()
    check(test_scroll_ends() == before + 1, "one completion after momentum")
    view.scrollViewWillBeginDragging(scroll)
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    view.flushReports()
    check(test_scroll_ends() == before + 1, "no movement cannot settle")
    scroll.simulatedDrag = true
    move(310)
    view.scrollViewDidEndDecelerating(scroll)
    view.flushReports()
    check(test_scroll_ends() == before + 1, "a new drag interrupted deceleration")
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    view.flushReports()
    check(test_scroll_ends() == before + 2, "the new drag ended without momentum")
    move(400)
    check(test_scroll_ends() == before + 3, "one completion for a direct jump")
    scroll.requestedAnimation = true
    move(420)
    scroll.scrollRectToVisible(CGRect(x: 4, y: 430, width: 10, height: 20), animated: true)
    move(430)
    check(test_scroll_ends() == before + 3, "a visible reveal must not interrupt an animation")
    view.scrollViewDidEndScrollingAnimation(scroll)
    view.flushReports()
    check(test_scroll_ends() == before + 4, "an animation ends on the delegate callback")
    scroll.simulatedDrag = true
    move(500)
    view.resetRecycledScroll(2, scroll)
    scroll.simulatedDrag = false
    view.scrollViewDidEndDecelerating(scroll)
    view.flushReports()
    check(test_scroll_ends() == before + 4, "the replacement cannot inherit a completion")
    move(scroll.contentSize.height - scroll.bounds.height)
    let landed = test_scroll_ends()
    scroll.bounds.size.height += 100
    move(scroll.contentSize.height - scroll.bounds.height)
    check(test_scroll_ends() == landed, "clamping to a shorter range outside apply is not a jump")
    scroll.contentInset.top = 40
    view.scrollViewDidScroll(scroll)
    view.flushReports()
    check(test_scroll_ends() == landed, "inset adjustments outside apply cannot settle")
    scroll.contentSize.height += 500
    move(425)
    check(test_scroll_ends() == landed + 1, "a distinct jump after growth must finish")
    move(scroll.contentSize.height - scroll.bounds.height)
    view.scrollViewWillBeginDragging(scroll)
    scroll.simulatedDrag = true
    let held = test_scroll_ends()
    scroll.bounds.size.height += 80
    move(scroll.contentSize.height - scroll.bounds.height)
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    view.flushReports()
    let stationary = test_scroll_ends() == held

    let jumps = test_scroll_ends()
    scroll.contentOffset.y = 210
    view.scrollViewDidScroll(scroll)
    scroll.requestedAnimation = true
    move(250)
    let firstJump = test_scroll_ends() == jumps + 1 && test_resting_offset() == 250
    move(290)
    view.scrollViewDidEndScrollingAnimation(scroll)
    view.flushReports()
    let lastJump = test_scroll_ends() == jumps + 2 && test_resting_offset() == 330
    check(stationary && firstJump && lastJump,
      "resize while tracking: \(stationary), jump before animation: \(firstJump), animation end: \(lastJump)")
    let changes = TestScroll(frame: window.bounds)
    let prefetch = TestScroll(frame: window.bounds)
    let originals = (view.views[3], view.views[4])
    for (id, scroller) in [(3, changes), (4, prefetch)] {
      scroller.tag = id
      scroller.contentSize = scroll.contentSize
      view.views[UInt32(id)] = scroller
      view.scrollViewWillBeginDragging(scroller)
    }
    for initial in [UIScrollView(frame: window.bounds), TestScroll(frame: window.bounds)] {
      initial.tag = 4
      initial.contentSize = scroll.contentSize
      view.reports.retire(4)
      view.views[4] = initial
      view.recordMountedScrollOrigins([4])
      initial.contentOffset.y = CGFloat(mainAxis(initial).maximum)
      view.scrollViewDidScroll(initial)
      check(view.reports.pending[4]?.view === initial,
        "the first reach-only jump must stay pending until the scene can retire it")
    }
    view.reports.retire(4)
    view.views[4] = prefetch
    view.scrollViewWillBeginDragging(prefetch)
    changes.simulatedDrag = true
    let start = test_changes()
    changes.contentOffset.y = 100
    view.scrollViewDidScroll(changes)
    let firstPending = test_changes() == start
    prefetch.contentOffset.y = 180
    view.scrollViewDidScroll(prefetch)
    let stillPending = test_changes() == start
    scroll.contentOffset.y = 340
    view.scrollViewDidScroll(scroll)
    view.scrollViewWillBeginDragging(scroll)
    let separateJump = test_changes() == start && test_scroll_ends() == jumps + 3
    changes.contentOffset.y = 200
    view.scrollViewDidScroll(changes)
    view.flushReports()
    check(firstPending && stillPending && separateJump && test_changes() == start + 1 && test_latest() == 200,
      "expected one authored offset at 200 despite prefetch, got \(test_changes() - start)")
    scroll.contentInset.top = 100
    move(64.0 / 3)
    let fractional = test_scroll_ends()
    scroll.contentInset.top = 0
    move(64.0 / 3)
    check(test_scroll_ends() == fractional, "removing an inset at a fractional origin cannot finish a scroll")
    move(64.0 / 3 + 0.25)
    check(test_scroll_ends() == fractional + 1, "a fractional jump must still finish")
    scroll.simulatedTrack = true
    move(130)
    scroll.simulatedTrack = false
    let trackedJump = test_scroll_ends() == fractional + 2
    view.scrollViewWillBeginDragging(scroll)
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    view.flushReports()
    check(trackedJump && test_scroll_ends() == fractional + 2,
      "a jump under a resting touch must finish before another gesture")
    let prior = test_scroll_ends()
    view.scrollViewWillBeginDragging(scroll)
    scroll.simulatedDrag = true
    scroll.contentOffset.y = 120
    view.scrollViewDidScroll(scroll)
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    let lifted = test_scroll_ends() == prior + 1 && test_resting_offset() == 120
    move(200)
    check(lifted && test_scroll_ends() == prior + 2 && test_resting_offset() == 200,
      "a direct jump before the run-loop wait cannot replace the lift position")
    scroll.contentOffset.y = 245
    view.scrollViewDidScroll(scroll)
    move(265)
    check(test_scroll_ends() == prior + 3 && test_resting_offset() == 265,
      "consecutive direct jumps without an end callback coalesce to the last offset")
    changes.simulatedDrag = false
    view.scrollViewDidEndDragging(changes, willDecelerate: false)
    view.flushReports()
    let firstChange = test_changes()
    changes.contentOffset.y = 245
    view.scrollViewDidScroll(changes)
    view.scrollViewWillBeginDragging(scroll)
    scroll.simulatedDrag = true
    scroll.contentOffset.y = 365
    view.scrollViewDidScroll(scroll)
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    check(test_changes() == firstChange + 1 && test_latest() == 245,
      "a change-only jump cannot wait behind another scroller's take")
    move(0)
    let atTop = test_scroll_ends()
    scroll.scrollRectToVisible(CGRect(x: 0, y: -120, width: 10, height: 20), animated: true)
    move(90)
    check(test_scroll_ends() == atTop + 1 && test_resting_offset() == 90,
      "an unreachable reveal must not strand the next jump")
    let beforeTop = test_scroll_ends()
    check(view.scrollViewShouldScrollToTop(scroll), "allow the status bar gesture")
    move(310)
    view.scrollViewWillBeginDragging(scroll)
    scroll.simulatedDrag = true
    move(295)
    scroll.simulatedDrag = false
    view.scrollViewDidEndDragging(scroll, willDecelerate: false)
    move(320)
    check(test_scroll_ends() == beforeTop + 2 && test_resting_offset() == 320,
      "an interrupted scroll to top cannot keep later jumps active")
    view.reports.retire(2)
    scroll.bounds.size = CGSize(width: 320, height: 600)
    scroll.contentSize = CGSize(width: 500, height: 450)
    scroll.contentOffset = CGPoint(x: 100, y: 0)
    view.scrollViewDidScroll(scroll)
    view.flushReports()
    let horizontal = test_scroll_ends()
    scroll.bounds.size = CGSize(width: 600, height: 320)
    scroll.contentOffset = .zero
    view.scrollViewDidScroll(scroll)
    view.flushReports()
    check(test_scroll_ends() == horizontal, "axis change settled a stationary view")
    move(80)
    check(test_scroll_ends() == horizontal + 1 && test_resting_offset() == 80,
      "a jump on the new axis must complete")
    scroll.contentSize.height = 2000
    view.reports.retire(2)
    scroll.bounds.size = CGSize(width: 320, height: 400)
    scroll.contentSize = CGSize(width: 320, height: 200)
    scroll.contentInset.top = 40
    move(0)
    let short = test_scroll_ends()
    scroll.contentSize.height = 800
    move(0)
    check(test_scroll_ends() == short && test_scroll_offset() == 40,
      "range expansion at raw zero cannot finish a scroll")
    move(15)
    check(test_scroll_ends() == short + 1 && test_resting_offset() == 55,
      "a real jump after range expansion must finish")
    func jumpToInsetStart() -> Bool {
      let count = test_scroll_ends()
      move(-40)
      move(-40)
      return test_scroll_ends() == count + 1 && test_resting_offset() == 0
    }
    view.reports.retire(2)
    view.resetRecycledScroll(8, scroll)
    view.adoptRecycledViews([(2, scroll, nil)])
    let recycledJump = jumpToInsetStart()
    test_renew_scroll()
    view.resetRenewedViews([2])
    let renewedJump = jumpToInsetStart()
    check(recycledJump && renewedJump,
      "first jump to inset start after adoption \(recycledJump) and renewal \(renewedJump)")
    for start: CGFloat in [0, -40] {
      view.reports.retire(2)
      let fresh = TestScroll(frame: window.bounds)
      fresh.contentSize = CGSize(width: 390, height: 3000)
      fresh.contentInset.top = 40
      fresh.contentOffset.y = start
      fresh.tag = 2
      view.views[2] = fresh
      view.recordMountedScrollOrigins([2])
      let first = test_scroll_ends()
      fresh.contentOffset.y = -40 - start
      view.scrollViewDidScroll(fresh)
      view.flushReports()
      view.scrollViewDidScroll(fresh)
      view.flushReports()
      check(test_scroll_ends() == first + 1 && test_resting_offset() == Double(-start),
        "a first jump from raw \(start) must finish once")
    }
    view.reports.retire(2)
    view.views[2] = scroll
    view.recordMountedScrollOrigins([2])
    let lastFrame = test_scroll_ends()
    scroll.requestedAnimation = true
    move(100)
    scroll.requestedAnimation = false
    scroll.contentOffset.y = 120
    view.scrollViewDidScroll(scroll)
    view.scrollViewDidEndScrollingAnimation(scroll)
    let atRest = test_scroll_ends() == lastFrame + 1 && test_resting_offset() == 160
    move(180)
    check(atRest && test_scroll_ends() == lastFrame + 2 && test_resting_offset() == 220,
      "an inactive final frame must settle before a jump in the same turn")
    let retiredEnds = test_scroll_ends()
    scroll.contentOffset.y = 390
    view.scrollViewDidScroll(scroll)
    check(view.reports.pending[2]?.completed == true, "missing jump before replacement")
    test_scene_commit_revision(3, 0, nil, 0)
    view.reports.applying = true
    view.scrollViewDidScroll(scroll)
    view.reports.applying = false
    view.flushReports()
    check(test_scroll_ends() == retiredEnds, "layout cannot inherit a jump after revision change")
    changes.simulatedDrag = true
    changes.contentOffset.y = 280
    view.scrollViewDidScroll(changes)
    test_scene_commit_revision(4, 0, nil, 0)
    changes.contentOffset.y = 290
    view.flushReports()
    check(test_change_revision() == 4 && test_latest() == 290,
      "read the held view again after a new scene replaces the measured one")
    let delivered = test_changes()
    changes.contentOffset.y = 320
    view.scrollViewDidScroll(changes)
    setNode(3, gen: 2, kind: .box, flags: SceneFlag.scrolls | SceneFlag.scrollChanges, frame: .zero, parent: 1)
    test_scene_commit_revision(5, 0, nil, 0)
    view.flushReports()
    check(test_changes() == delivered, "a recycled view cannot inherit an active offset")
    (view.views[3], view.views[4]) = originals
    view.views[2] = saved

    // 5. Dispose tears down RowRasterHost cleanly.
    view.dispose()
    check(RowRasterHost.attached(to: view) == nil, "SessionView.dispose must detach RowRasterHost")
    check(collectRasterHostViews(in: view).isEmpty, "dispose must remove all RasterRowHostView subviews")

    print("ROW_RASTER_HOST_SIM_TESTS_PASSED")
  }
}
"#;

struct SimulatorLease {
    udid: String,
    booted_by_us: bool,
}

impl Drop for SimulatorLease {
    fn drop(&mut self) {
        if self.booted_by_us {
            let _ = Command::new("xcrun")
                .args(["simctl", "shutdown", &self.udid])
                .output();
        }
    }
}

fn acquire_simulator() -> Option<SimulatorLease> {
    let out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "-j"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let devices = json.get("devices")?.as_object()?;
    let mut fallback_iphone: Option<String> = None;
    for (runtime, list) in devices {
        if !runtime.contains("iOS") {
            continue;
        }
        let Some(arr) = list.as_array() else {
            continue;
        };
        for dev in arr {
            if !dev
                .get("isAvailable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            let Some(udid) = dev.get("udid").and_then(|v| v.as_str()) else {
                continue;
            };
            let state = dev.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let name = dev.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if state == "Booted" && name.contains("iPhone") {
                return Some(SimulatorLease {
                    udid: udid.to_owned(),
                    booted_by_us: false,
                });
            }
            if fallback_iphone.is_none() && name.contains("iPhone") {
                fallback_iphone = Some(udid.to_owned());
            }
        }
    }
    let udid = fallback_iphone?;
    let boot = Command::new("xcrun")
        .args(["simctl", "boot", &udid])
        .output()
        .ok()?;
    if !boot.status.success()
        && !String::from_utf8_lossy(&boot.stderr)
            .contains("Unable to boot device in current state: Booted")
    {
        return None;
    }
    let ready = Command::new("xcrun")
        .args(["simctl", "bootstatus", &udid, "-b"])
        .output()
        .ok()?;
    if !ready.status.success() {
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &udid])
            .output();
        return None;
    }
    Some(SimulatorLease {
        udid,
        booted_by_us: true,
    })
}

fn build_simulator_binary(dir: &Path) -> Result<PathBuf> {
    let scene_swift = dir.join("Scene.swift");
    let links_swift = dir.join("Links.swift");
    let bridge_h = dir.join("Bridge.h");
    let app_swift_copy = dir.join("AppNoMain.swift");
    let stub_c = dir.join("Stub.c");
    let stub_o = dir.join("Stub.o");
    let harness_swift = dir.join("Harness.swift");
    let bin = dir.join("row_raster_host_sim");

    // The native catalogue carries the accent bits of a Paint row.
    fs::write(&scene_swift, exact_scene::NATIVE_SWIFT).map_err(|e| e.to_string())?;
    fs::write(dir.join("Scene.h"), exact_scene::NATIVE_C_HEADER).map_err(|e| e.to_string())?;
    fs::write(&links_swift, emit_row_raster_list_links(true)).map_err(|e| e.to_string())?;
    fs::write(&bridge_h, "#include \"Session.h\"\n#include \"Clock.h\"\n")
        .map_err(|e| e.to_string())?;
    let app_src =
        fs::read_to_string(root().join("apple/swift/App.swift")).map_err(|e| e.to_string())?;
    fs::write(&app_swift_copy, app_src.replacen("@main\n", "", 1)).map_err(|e| e.to_string())?;
    fs::write(&stub_c, STUB_C).map_err(|e| e.to_string())?;
    fs::write(&harness_swift, HARNESS_SWIFT).map_err(|e| e.to_string())?;
    fs::write(dir.join("hello.plan"), b"stub").map_err(|e| e.to_string())?;

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .map_err(|e| e.to_string())?;
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_owned();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64-apple-ios16.0-simulator"
    } else {
        "x86_64-apple-ios16.0-simulator"
    };

    let cc = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "clang",
            "-O2",
            "-isysroot",
            &sdk,
            "-target",
            arch,
            "-I",
        ])
        .arg(root().join("apple/include"))
        .arg("-I")
        .arg(dir)
        .args([
            "-c",
            stub_c.to_str().unwrap(),
            "-o",
            stub_o.to_str().unwrap(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !cc.status.success() {
        return Err(format!("clang failed:\n{}", String::from_utf8_lossy(&cc.stderr)).into());
    }

    let sources = [
        scene_swift,
        links_swift,
        app_swift_copy,
        root().join("apple/swift/Applier.swift"),
        root().join("apple/swift/ApplierTake.swift"),
        root().join("apple/swift/ApplierApply.swift"),
        root().join("apple/swift/Snapshot.swift"),
        root().join("apple/swift/Reports.swift"),
        root().join("apple/swift/RowRecycle.swift"),
        root().join("apple/row-raster/RowRasterShelf.swift"),
        root().join("apple/row-raster/RowRasterPainter.swift"),
        root().join("apple/row-raster/RasterRowHostView.swift"),
        root().join("apple/row-raster/RowRasterHost.swift"),
        root().join("apple/accent/AccentPaint.swift"),
        harness_swift,
    ];

    let swiftc = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-O",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-sdk",
            &sdk,
            "-target",
            arch,
            "-D",
            "REPORTS",
            "-D",
            "SCROLL",
            "-I",
        ])
        .arg(root().join("apple/include"))
        .arg("-I")
        .arg(dir)
        .arg("-import-objc-header")
        .arg(&bridge_h)
        .arg("-module-cache-path")
        .arg(root().join("target/swift-cache"))
        .args(&sources)
        .arg(&stub_o)
        .args(["-o", bin.to_str().unwrap()])
        .output()
        .map_err(|e| e.to_string())?;
    if !swiftc.status.success() {
        return Err(format!(
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&swiftc.stderr)
        )
        .into());
    }
    Ok(bin)
}

#[test]
fn row_raster_host_eligibility_swap_a11y_and_stale_restore_hold_on_simulator() -> Result<()> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let bin = build_simulator_binary(tmp.path())?;

    let Some(sim) = acquire_simulator() else {
        eprintln!(
            "no available iPhone Simulator runtime; verified iphonesimulator compilation only"
        );
        return Ok(());
    };
    let run = Command::new("xcrun")
        .args(["simctl", "spawn", &sim.udid, bin.to_str().unwrap()])
        .output()
        .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "row_raster_host_sim failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("ROW_RASTER_HOST_SIM_TESTS_PASSED"),
        "missing pass sentinel:\n{stdout}"
    );
    Ok(())
}
