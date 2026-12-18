#![cfg(target_os = "macos")]

//! End-to-end iOS compile, P9 symbol isolation, and iOS 26+ Simulator runtime verification for
//! `UIScrollView` scroll-edge effects (`ScrollEdgeHost.swift`, `Table::ScrollEdge`, `LLP 1172.002` E7).

use exact_apple_tool::admit::admit_ios_plan;
use exact_apple_tool::build::{self, Options, SCROLL_EDGE_HOOKS};
use exact_apple_tool::root;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun --sdk iphonesimulator --show-sdk-path");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn sim_target() -> String {
    let arch = std::env::consts::ARCH;
    let swift_arch = if arch == "aarch64" { "arm64" } else { "x86_64" };
    format!("{swift_arch}-apple-ios18.0-simulator")
}

fn compile_contract(name: &str, source: &str) -> exact_apple_tool::Result<()> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let app_dir = tmp.path().join(name);
    fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
    let contract_path = app_dir.join("app.contract");
    fs::write(&contract_path, source).map_err(|e| e.to_string())?;
    let plan = contract::compile_path(&contract_path).map_err(|e| format!("{e:?}"))?;
    admit_ios_plan(&plan, &app_dir, false).map_err(|r| format!("{r:?}"))?;
    build::compile_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        name,
        &contract_path,
    )
}

#[test]
fn ios_scroll_edge_effect_admits_and_compiles() {
    compile_contract(
        "scroll-edge-full",
        r#"style Soft
  -exact-scroll-edge-effect="soft"
style Hard
  -exact-scroll-edge-effect="hard"

component App
  state hard = false
  state eff = "automatic"
  action toggle
    let next = !hard
    hard = next
    eff = next ? "none" : "automatic"
  view
    column
      scroll flex=1 -exact-scroll-edge-effect=(hard ? "hard" : "soft")
        text "Ternary"
      scroll flex=1 class=(hard ? Hard : Soft)
        text "Classed"
      scroll flex=1 -exact-scroll-edge-effect-style="top hard, bottom soft" -exact-scroll-edge-effect-hidden=(hard ? "top" : "end")
        text "Edges"
      scroll flex=1 -exact-scroll-edge-effect=eff
        text "Open"
      button press=toggle
        text "Toggle"
"#,
    )
    .expect("scroll-edge iOS app must admit and compile cleanly");
}

#[test]
fn ios_plain_scroll_compiles_without_scroll_edge_host() {
    for (name, source) in [
        (
            "plain-scroll-no-edge",
            r#"component App
  view
    scroll height=200
      text "Plain scroll"
"#,
        ),
        (
            "auto-scroll-no-edge",
            r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="automatic"
      text "Automatic scroll"
"#,
        ),
    ] {
        let plan = contract::compile(source).expect("compile plain scroll");
        assert!(
            !exact_core_link::plan_uses_scroll_edge(&plan),
            "{name} must not opt into ScrollEdgeHost"
        );
        compile_contract(name, source)
            .expect("plain/automatic scroll iOS app must admit and compile cleanly");
    }
}

const STUB_C: &str = r#"
#include "Session.h"
#include "Clock.h"
#include <stdlib.h>
#include <string.h>

#define MAX_NODES 64
#define MAX_REMOVALS 16

typedef struct {
    int present;
    ExactSceneNode node;
    int64_t parent;
    uint32_t children[8];
    size_t children_count;
    uint32_t role;
    int has_scroll_edge;
    ExactSceneScrollEdge scroll_edge;
} FakeNode;

typedef struct {
    ExactSceneHeader header;
    FakeNode nodes[MAX_NODES];
    uint32_t order[MAX_NODES];
    size_t order_count;
    uint32_t children_arena[MAX_NODES];
    size_t children_arena_count;
    ExactSceneNode touched_nodes[MAX_NODES];
    size_t touched_count;
    ExactSceneScrollEdge touched_edges[MAX_NODES];
    size_t touched_edges_count;
    ExactSceneRemoval removals[MAX_REMOVALS];
    size_t removals_count;
    uint32_t table_scroll_edge;
    uint32_t array_node;
    uint32_t array_children;
    uint32_t array_removal;
    uint32_t array_scroll_edge;
    int pending_revision;
} FakeScene;

static FakeScene g_scene;

void test_scene_configure(
    uint32_t table_scroll_edge,
    uint32_t array_node,
    uint32_t array_children,
    uint32_t array_removal,
    uint32_t array_scroll_edge
) {
    memset(&g_scene, 0, sizeof(g_scene));
    g_scene.header.session = 1;
    g_scene.header.revision = 0;
    g_scene.header.whole = 1;
    g_scene.header.roots = 1;
    g_scene.table_scroll_edge = table_scroll_edge;
    g_scene.array_node = array_node;
    g_scene.array_children = array_children;
    g_scene.array_removal = array_removal;
    g_scene.array_scroll_edge = array_scroll_edge;
    for (int i = 0; i < MAX_NODES; ++i) {
        g_scene.nodes[i].parent = -1;
    }
}

void test_scene_set_node(
    uint32_t id, uint32_t gen, uint32_t kind, uint32_t flags,
    float x, float y, float w, float h, int64_t parent, uint32_t role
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

void test_scene_remove_node(uint32_t id) {
    if (id >= MAX_NODES) return;
    g_scene.nodes[id].present = 0;
    g_scene.nodes[id].has_scroll_edge = 0;
}

void test_scene_set_scroll_edge(uint32_t id, uint32_t effect) {
    if (id >= MAX_NODES) return;
    g_scene.nodes[id].has_scroll_edge = 1;
    g_scene.nodes[id].scroll_edge = (ExactSceneScrollEdge){.node=id, .effect=effect};
}

void test_scene_edges(uint32_t id, uint32_t soft, uint32_t hard, uint32_t hidden) {
    test_scene_set_scroll_edge(id, 0);
    g_scene.nodes[id].scroll_edge.soft = soft;
    g_scene.nodes[id].scroll_edge.hard = hard;
    g_scene.nodes[id].scroll_edge.hidden = hidden;
}

void test_scene_clear_scroll_edge(uint32_t id) {
    if (id >= MAX_NODES) return;
    g_scene.nodes[id].has_scroll_edge = 0;
}

void test_scene_commit_revision(
    uint64_t revision,
    uint32_t whole,
    const uint32_t *touched_nodes,
    size_t touched_nodes_count,
    const uint32_t *touched_edges,
    size_t touched_edges_count,
    const uint32_t *removal_tables,
    const uint64_t *removal_keys,
    size_t removals_count
) {
    g_scene.header.base = g_scene.header.revision;
    g_scene.header.revision = revision;
    g_scene.header.whole = whole;
    g_scene.header.roots = 1;
    g_scene.children_arena_count = 0;
    g_scene.children_arena[g_scene.children_arena_count++] = 1;
    g_scene.touched_count = 0;
    for (size_t i = 0; i < touched_nodes_count && i < MAX_NODES; ++i) {
        uint32_t id = touched_nodes[i];
        if (id < MAX_NODES && g_scene.nodes[id].present) {
            ExactSceneNode copy = g_scene.nodes[id].node;
            copy.children_offset = (uint32_t)g_scene.children_arena_count;
            copy.children_count = (uint32_t)g_scene.nodes[id].children_count;
            for (size_t c = 0; c < g_scene.nodes[id].children_count && g_scene.children_arena_count < MAX_NODES; ++c) {
                g_scene.children_arena[g_scene.children_arena_count++] = g_scene.nodes[id].children[c];
            }
            g_scene.touched_nodes[g_scene.touched_count++] = copy;
        }
    }
    g_scene.touched_edges_count = 0;
    for (size_t i = 0; i < touched_edges_count && i < MAX_NODES; ++i) {
        uint32_t id = touched_edges[i];
        if (id < MAX_NODES && g_scene.nodes[id].has_scroll_edge) {
            g_scene.touched_edges[g_scene.touched_edges_count++] = g_scene.nodes[id].scroll_edge;
        }
    }
    g_scene.removals_count = 0;
    for (size_t i = 0; i < removals_count && i < MAX_REMOVALS; ++i) {
        ExactSceneRemoval rem;
        rem.key = removal_keys[i];
        rem.table = removal_tables[i];
        g_scene.removals[g_scene.removals_count++] = rem;
    }
    g_scene.pending_revision = 1;
}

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
    if (array == g_scene.array_node) {
        *count = g_scene.touched_count;
        return g_scene.touched_nodes;
    }
    if (array == g_scene.array_children) {
        *count = g_scene.children_arena_count;
        return g_scene.children_arena;
    }
    if (array == g_scene.array_removal) {
        *count = g_scene.removals_count;
        return g_scene.removals;
    }
    if (array == g_scene.array_scroll_edge) {
        *count = g_scene.touched_edges_count;
        return g_scene.touched_edges;
    }
    *count = 0;
    return NULL;
}
void exact_revision_release(void *r) { (void)r; }
bool exact_session_press(void *s, const ExactSceneTarget *t) { (void)s; (void)t; return true; }
bool exact_session_text(void *s, const ExactSceneTarget *t, const uint8_t *b, size_t n) { (void)s; (void)t; (void)b; (void)n; return true; }
bool exact_session_back(void *s) { (void)s; return true; }
bool exact_session_dismiss_modal(void *s, uint64_t o, uint32_t m) { (void)s; (void)o; (void)m; return true; }
bool exact_session_run(void *s) { (void)s; return true; }
bool exact_session_acknowledge(void *s, const ExactSceneAcknowledgement *ack) { (void)s; (void)ack; return true; }
bool exact_session_refuse(void *s, const ExactSceneAcknowledgement *ack) { (void)s; (void)ack; return true; }
void exact_session_keep_turns(void *s) { (void)s; }
bool exact_session_scrolled(void *s, uint64_t id, uint32_t g, const ExactSceneTarget *t, double o, double maximum, bool completed) { (void)s; (void)id; (void)g; (void)t; (void)o; (void)maximum; (void)completed; return true; }
bool exact_session_scroll_quiet(void *s, uint32_t n, double *o, double *v) { (void)s; (void)n; (void)o; (void)v; return false; }
void exact_session_scroll_interactive(void *s, bool a) { (void)s; (void)a; }
void exact_session_take_renewed(void *s, void *ctx, void (*cb)(void *, uint32_t)) { (void)s; (void)ctx; (void)cb; }
bool exact_session_live_clock(void *s, ExactNow n) { (void)s; (void)n; return true; }
bool exact_session_deadline(void *s, double a, double *b, double *c) { (void)s; (void)a; (void)b; (void)c; return false; }
bool exact_session_wake(void *s, double a) { (void)s; (void)a; return true; }
double exact_clock_now(void) { return 0.0; }

void *exact_snapshot_create(void) { return &g_scene; }
bool exact_snapshot_admits_canvas(void) { return false; }
bool exact_snapshot_apply(void *s, const void *r) { (void)s; (void)r; return true; }
const uint32_t *exact_snapshot_grid_update(
    void *s, const void *revision, double scale, const uint32_t *dirty, size_t len, size_t *count
) {
    (void)s; (void)revision; (void)scale; (void)dirty; (void)len;
    *count = 0;
    return NULL;
}
ExactPixelRect exact_snapshot_pixel_rect(const void *s, int64_t parent, ExactPixelRect rect) {
    (void)s; (void)parent;
    return rect;
}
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
const uint8_t *exact_snapshot_text(const void *s, uint32_t id, size_t *n) { (void)s; (void)id; *n = 0; return (const uint8_t *)""; }
const uint8_t *exact_snapshot_name(void *s, uint32_t id, size_t *n) { (void)s; (void)id; *n = 0; return (const uint8_t *)""; }
uint32_t exact_snapshot_role(const void *s, uint32_t id) {
    (void)s;
    if (id >= MAX_NODES || !g_scene.nodes[id].present) return 0;
    return g_scene.nodes[id].role;
}
bool exact_snapshot_inert(const void *s, uint32_t id) { (void)s; (void)id; return false; }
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
    if (table == g_scene.table_scroll_edge && g_scene.nodes[key].has_scroll_edge) {
        return &g_scene.nodes[key].scroll_edge;
    }
    return NULL;
}
uint64_t exact_snapshot_node_table_mask(const void *s, uint32_t node) {
    (void)s;
    if (node >= MAX_NODES || !g_scene.nodes[node].present) return 0;
    if (g_scene.nodes[node].has_scroll_edge) {
        return 1ULL << g_scene.table_scroll_edge;
    }
    return 0;
}
bool exact_snapshot_accepts_target(const void *s, uint32_t node, uint32_t generation) {
    (void)s; (void)node; (void)generation;
    return true;
}
"#;

const PROBE_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

@_silgen_name("test_scene_configure")
func test_scene_configure(
  _ tableScrollEdge: UInt32,
  _ arrayNode: UInt32,
  _ arrayChildren: UInt32,
  _ arrayRemoval: UInt32,
  _ arrayScrollEdge: UInt32
)
@_silgen_name("test_scene_set_node")
func test_scene_set_node(
  _ id: UInt32, _ gen: UInt32, _ kind: UInt32, _ flags: UInt32,
  _ x: Float, _ y: Float, _ w: Float, _ h: Float,
  _ parent: Int64, _ role: UInt32
)
@_silgen_name("test_scene_remove_node")
func test_scene_remove_node(_ id: UInt32)
@_silgen_name("test_scene_set_scroll_edge")
func test_scene_set_scroll_edge(_ id: UInt32, _ effect: UInt32)
@_silgen_name("test_scene_edges")
func test_scene_edges(_ id: UInt32, _ soft: UInt32, _ hard: UInt32, _ hidden: UInt32)
@_silgen_name("test_scene_clear_scroll_edge")
func test_scene_clear_scroll_edge(_ id: UInt32)
@_silgen_name("test_scene_commit_revision")
func test_scene_commit_revision(
  _ revision: UInt64,
  _ whole: UInt32,
  _ touchedNodes: UnsafePointer<UInt32>?, _ touchedNodesCount: Int,
  _ touchedEdges: UnsafePointer<UInt32>?, _ touchedEdgesCount: Int,
  _ removalTables: UnsafePointer<UInt32>?, _ removalKeys: UnsafePointer<UInt64>?, _ removalsCount: Int
)

func require(_ cond: @autoclosure () -> Bool, _ message: String) {
  if !cond() {
    fputs("FAIL: \(message)\n", stderr)
    exit(1)
  }
}

func commit(
  revision: UInt64,
  whole: Bool,
  nodes: [UInt32] = [],
  edges: [UInt32] = [],
  removals: [(SceneTable, UInt64)] = []
) {
  let tables = removals.map { $0.0.rawValue }
  let keys = removals.map { $0.1 }
  nodes.withUnsafeBufferPointer { np in
    edges.withUnsafeBufferPointer { ep in
      tables.withUnsafeBufferPointer { tp in
        keys.withUnsafeBufferPointer { kp in
          test_scene_commit_revision(
            revision,
            whole ? 1 : 0,
            np.baseAddress, np.count,
            ep.baseAddress, ep.count,
            tp.baseAddress, kp.baseAddress, removals.count
          )
        }
      }
    }
  }
}

@MainActor func bindLinkMenu(_: SessionView, _: UIView, _: ExactSceneNode?) {}

@MainActor func reorderCredit(_ view: SessionView, _ id: UInt32) -> UIEdgeInsets {
  UIEdgeInsets(top: 6, left: 0, bottom: 0, right: 0)
}

// A scroll-only plan links the command drain without fields or KeyboardHost.
typealias ReceiveCommand = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void
@MainActor var pendingScroll: [(UInt32, UInt32)] = []
@MainActor func takeFieldCommands(
  _: UnsafeMutableRawPointer, _ buffer: UnsafeMutableRawPointer, _ receive: ReceiveCommand
) -> UInt32 {
  defer { pendingScroll.removeAll() }
  for (kind, bits) in pendingScroll { receive(buffer, kind, bits) }
  return UInt32(pendingScroll.count)
}
@MainActor func acknowledgeFieldCommands(
  _ session: UnsafeMutableRawPointer, _: inout ExactSceneAcknowledgement, _ buffer: UnsafeMutableRawPointer,
  _ receive: ReceiveCommand
) -> UInt32 { takeFieldCommands(session, buffer, receive) }

@main
struct ScrollEdgeProbe {
  @MainActor
  static func main() {
    guard #available(iOS 26.0, *) else {
      fputs("FAIL: expected iOS 26+ simulator runtime\n", stderr)
      exit(1)
    }

    func checkUniform(
      _ s: UIScrollView,
      style expectedStyle: UIScrollEdgeEffect.Style,
      hidden expectedHidden: Bool,
      label: String
    ) {
      let edges: [(String, UIScrollEdgeEffect)] = [
        ("top", s.topEdgeEffect),
        ("right", s.rightEdgeEffect),
        ("bottom", s.bottomEdgeEffect),
        ("left", s.leftEdgeEffect),
      ]
      for (name, edge) in edges {
        require(
          edge.style == expectedStyle && edge.isHidden == expectedHidden,
          "\(label): \(name) expected style=\(expectedStyle) hidden=\(expectedHidden), got style=\(edge.style) hidden=\(edge.isHidden)"
        )
      }
    }

    // Bind real generated SceneTable/SceneArray discriminants into C fixture.
    test_scene_configure(
      SceneTable.scrolledge.rawValue,
      SceneArray.nodes.rawValue,
      SceneArray.children.rawValue,
      SceneArray.removals.rawValue,
      SceneArray.scrolledges.rawValue
    )

    // Root box (1) + scrollA (10, soft) + scrollB (11, hard) + plain box (12, UITextView probe).
    test_scene_set_node(1, 1, SceneKind.box.rawValue, 0, 0, 0, 390, 844, -1, SceneRole.none.rawValue)
    test_scene_set_node(10, 1, SceneKind.scroll.rawValue, SceneFlag.scrolls, 0, 0, 390, 300, 1, SceneRole.none.rawValue)
    test_scene_set_node(11, 1, SceneKind.scroll.rawValue, SceneFlag.scrolls, 0, 300, 390, 300, 1, SceneRole.none.rawValue)
    test_scene_set_node(12, 1, SceneKind.box.rawValue, 0, 0, 600, 390, 120, 1, SceneRole.none.rawValue)
    test_scene_set_scroll_edge(10, 1) // soft
    test_scene_set_scroll_edge(11, 2) // hard
    commit(revision: 1, whole: true, nodes: [1, 10, 11, 12], edges: [10, 11])

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let session = SessionView(frame: window.bounds, identity: 1, openAtCreation: false)
    session.session = exact_session_create(nil, 0, 1, 390, 844, 17, measureText, nil)
    window.addSubview(session)
    func takeAndAck() {
      session.take()
      RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    }
    takeAndAck()

    guard let scrollA = session.views[10] as? UIScrollView,
      let scrollB = session.views[11] as? UIScrollView
    else {
      fputs("FAIL: SessionView did not mount UIScrollView for scroll nodes 10 and 11\n", stderr)
      exit(1)
    }

    // 1. Initial apply via real ApplierApply -> scrollEdgeFaceHook -> ScrollEdgeHost
    checkUniform(scrollA, style: .soft, hidden: false, label: "initial-soft")
    checkUniform(scrollB, style: .hard, hidden: false, label: "initial-hard")
    require(ScrollEdgeHost.attached(to: session)?.isTracking(10) == true, "node 10 must be tracked")
    require(ScrollEdgeHost.attached(to: session)?.isTracking(11) == true, "node 11 must be tracked")

    // 2. UITextView exclusion + active-set hygiene (UITextView subclasses UIScrollView)
    let textView = UITextView(frame: CGRect(x: 0, y: 600, width: 390, height: 120))
    session.views[12] = textView
    test_scene_set_scroll_edge(12, 2)
    commit(revision: 2, whole: false, edges: [12])
    takeAndAck()
    checkUniform(textView, style: .automatic, hidden: false, label: "textview-untouched")
    require(
      ScrollEdgeHost.attached(to: session)?.isTracking(12) == false,
      "UITextView must never be inserted into ScrollEdgeHost.active"
    )

    // 3. Incremental update: scrollA soft (1) -> hard (2) -> none (3)
    test_scene_set_scroll_edge(10, 2)
    commit(revision: 3, whole: false, edges: [10])
    takeAndAck()
    checkUniform(scrollA, style: .hard, hidden: false, label: "update-hard")

    test_scene_set_scroll_edge(10, 3)
    commit(revision: 4, whole: false, edges: [10])
    takeAndAck()
    checkUniform(scrollA, style: .automatic, hidden: true, label: "update-none")

    // 4. Toggle back to automatic (Table::ScrollEdge removal via real ApplierApply)
    test_scene_clear_scroll_edge(10)
    commit(revision: 5, whole: false, removals: [(.scrolledge, 10)])
    takeAndAck()
    checkUniform(scrollA, style: .automatic, hidden: false, label: "row-removal-reset")
    require(
      ScrollEdgeHost.attached(to: session)?.isTracking(10) == false,
      "node 10 must be removed from active on automatic reset"
    )

    // 5. Departing navigation view: keepingDisplay: true removes from active without mutating effects
    test_scene_set_scroll_edge(10, 2)
    commit(revision: 6, whole: false, edges: [10])
    takeAndAck()
    checkUniform(scrollA, style: .hard, hidden: false, label: "before-departing-retire")
    retireScrollEdgeHook(session, 10, scrollA, true)
    require(
      ScrollEdgeHost.attached(to: session)?.isTracking(10) == false,
      "departing view must be removed from active"
    )
    checkUniform(scrollA, style: .hard, hidden: false, label: "departing-keeps-effect")

    // 6. Row recycle restores defaults cleanly
    resetRecycledScrollEdge(session, 10, scrollA)
    checkUniform(scrollA, style: .automatic, hidden: false, label: "after-recycle")

    // 7. Non-departing node removal via real ApplierApply -> retireScrollEdgeHook(..., false)
    test_scene_remove_node(11)
    commit(revision: 7, whole: false, removals: [(.node, 11)])
    takeAndAck()
    checkUniform(scrollB, style: .automatic, hidden: false, label: "after-node-removal")
    require(
      ScrollEdgeHost.attached(to: session)?.isTracking(11) == false,
      "removed node 11 must leave active set"
    )

    // The logical soft side beats physical hard on the left only in LTR.
    scrollA.semanticContentAttribute = .forceLeftToRight
    test_scene_edges(10, 20, 9, 33)
    commit(revision: 8, whole: false, edges: [10])
    takeAndAck()
    require(scrollA.topEdgeEffect.style == .hard && scrollA.topEdgeEffect.isHidden, "hidden hard top")
    require(scrollA.leftEdgeEffect.style == .soft && !scrollA.leftEdgeEffect.isHidden, "logical start")
    require(scrollA.rightEdgeEffect.style == .automatic && scrollA.rightEdgeEffect.isHidden, "logical end")
    require(scrollA.bottomEdgeEffect.style == .soft && !scrollA.bottomEdgeEffect.isHidden, "soft bottom")
    scrollA.semanticContentAttribute = .forceRightToLeft
    test_scene_edges(10, 20, 9, 32)
    commit(revision: 9, whole: false, edges: [10])
    takeAndAck()
    require(scrollA.topEdgeEffect.style == .hard && !scrollA.topEdgeEffect.isHidden, "show without restyling")
    require(scrollA.leftEdgeEffect.style == .hard && scrollA.leftEdgeEffect.isHidden, "RTL end")
    require(scrollA.rightEdgeEffect.style == .soft && !scrollA.rightEdgeEffect.isHidden, "RTL start")
    test_scene_edges(10, 0, 0, 4)
    commit(revision: 10, whole: false, edges: [10])
    takeAndAck()
    require(scrollA.bottomEdgeEffect.style == .automatic && scrollA.bottomEdgeEffect.isHidden, "hidden only")
    require(scrollA.leftEdgeEffect.style == .automatic && !scrollA.leftEdgeEffect.isHidden, "clear previous sides")

    // An element's frame can be relative to a layout-only box. The native
    // content inset and the safe edge already paid by padding each count once.
    test_scene_set_node(13, 1, SceneKind.box.rawValue, 0, 0, 430, 390, 200, 10, SceneRole.none.rawValue)
    test_scene_set_node(14, 1, SceneKind.box.rawValue, 0, 0, 70, 100, 40, 13, SceneRole.none.rawValue)
    scrollA.contentInsetAdjustmentBehavior = .never
    pendingScroll = [(30, 14)]
    commit(revision: 11, whole: false, nodes: [13, 14])
    takeAndAck()
    require(scrollA.contentOffset.y == 240, "acknowledged reveal sees the newly mounted target")
    scrollA.contentInset = UIEdgeInsets(top: 14, left: 0, bottom: 10, right: 0)
    scrollA.contentSize = CGSize(width: 390, height: 1200)
    session.revealElement([
      (48, 14), (49, 4 * 64), (50, 0), (51, 0), (52, 0),
      (48, 10), (49, 16 * 64), (50, 0), (51, 0), (52, 0), (28, 14),
    ])
    require(scrollA.contentOffset.y == 460, "reveal start pays target margin and scroll padding")
    session.revealElement([(31, 14)])
    require(scrollA.contentOffset.y == 460, "nearest keeps a visible row still")
    session.revealElement([(29, 14)])
    require(scrollA.contentOffset.y == 365, "center in the unobscured port with fresh insets")
    session.revealElement([(30, 14)])
    require(scrollA.contentOffset.y == 250, "end at the trailing content inset")
    session.revealElement([(28, 999)])
    require(scrollA.contentOffset.y == 250, "a missing target leaves the scroll position alone")
    func move(_ id: UInt32, _ dx: Float, _ dy: Float) {
      session.revealElement([(54, id), (55, dx.bitPattern), (56, dy.bitPattern)])
    }
    scrollA.contentSize.width = 800
    pendingScroll = [
      (54, 10), (55, Float(12).bitPattern), (56, Float(-40).bitPattern),
      (54, 10), (55, Float(18).bitPattern), (56, Float(16).bitPattern),
    ]
    require(!session.applyFieldCommands(session.session!, nil), "scroll commands stole focus")
    require(scrollA.contentOffset == CGPoint(x: 30, y: 226), "relative movements accumulate in order")
    move(14, 10, 10)
    move(999, 10, 10)
    move(10, 20, .nan)
    session.revealElement([(54, 10), (56, Float(5).bitPattern)])
    require(scrollA.contentOffset == CGPoint(x: 30, y: 226), "invalid movement changed the scroll view")
    move(10, 9999, 9999)
    require(scrollA.contentOffset.x == 800 - scrollA.bounds.width
      && scrollA.contentOffset.y == 1210 - scrollA.bounds.height, "trailing clamping")
    move(10, -9999, -9999)
    require(scrollA.contentOffset == CGPoint(x: 0, y: -14), "leading clamping")

    for offset: Float in [-7, 0, 9] {
      pendingScroll = [(offset.bitPattern ^ Float.infinity.bitPattern, 14)]
      session.applyFieldCommands(session.session!, nil)
      require(scrollA.contentOffset.y == 500 + CGFloat(offset) - 14, "signed offset in the row")
    }

    // 8. SessionView.dispose() -> closeScrollEdgeHost resets active views and detaches host (P12)
    test_scene_set_scroll_edge(10, 1)
    commit(revision: 12, whole: false, edges: [10])
    takeAndAck()
    checkUniform(scrollA, style: .soft, hidden: false, label: "before-dispose")
    require(ScrollEdgeHost.attached(to: session) != nil, "host must be attached before dispose")
    session.dispose()
    require(ScrollEdgeHost.attached(to: session) == nil, "SessionView.dispose must detach ScrollEdgeHost")
    checkUniform(scrollA, style: .automatic, hidden: false, label: "after-dispose-reset")

    print("IOS_SCROLL_EDGE_PASSED")
  }
}
"#;

struct EphemeralSimulator {
    udid: String,
}

impl EphemeralSimulator {
    fn boot_ios26_plus() -> Self {
        let out = Command::new("xcrun")
            .args(["simctl", "list", "runtimes", "available", "-j"])
            .output()
            .expect("xcrun simctl list runtimes available -j");
        assert!(
            out.status.success(),
            "simctl list runtimes failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("runtimes json");
        let runtimes = json["runtimes"].as_array().expect("runtimes array");
        let mut candidates: Vec<(u32, bool, String, String)> = Vec::new();
        for rt in runtimes {
            if rt["isAvailable"].as_bool() != Some(true) {
                continue;
            }
            let Some(id) = rt["identifier"].as_str() else {
                continue;
            };
            let Some(rest) = id.strip_prefix("com.apple.CoreSimulator.SimRuntime.iOS-") else {
                continue;
            };
            let Some(major) = rest.split('-').next().and_then(|m| m.parse::<u32>().ok()) else {
                continue;
            };
            if major < 26 {
                continue;
            }
            let device_type = rt["supportedDeviceTypes"].as_array().and_then(|arr| {
                arr.iter().find_map(|d| {
                    let did = d["identifier"].as_str()?;
                    did.contains("iPhone").then(|| did.to_owned())
                })
            });
            if let Some(dtype) = device_type {
                // Prefer generic iOS runtime (e.g. iOS-27-2) over device-specific variant.
                let is_generic = rest.split('-').count() == 2;
                candidates.push((major, is_generic, id.to_owned(), dtype));
            }
        }
        candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        let (_, _, runtime_id, device_type) = candidates
            .into_iter()
            .next()
            .expect("requires an available iOS 26+ Simulator runtime");

        let name = format!("exact3-scroll-edge-probe-{}", std::process::id());
        let create = Command::new("xcrun")
            .args(["simctl", "create", &name, &device_type, &runtime_id])
            .output()
            .expect("xcrun simctl create");
        assert!(
            create.status.success(),
            "simctl create failed: {}",
            String::from_utf8_lossy(&create.stderr)
        );
        let udid = String::from_utf8(create.stdout).unwrap().trim().to_owned();
        let sim = Self { udid };
        let boot = Command::new("xcrun")
            .args(["simctl", "boot", &sim.udid])
            .output()
            .expect("xcrun simctl boot");
        assert!(
            boot.status.success(),
            "simctl boot failed: {}",
            String::from_utf8_lossy(&boot.stderr)
        );
        let ready = Command::new("xcrun")
            .args(["simctl", "bootstatus", &sim.udid, "-b"])
            .output()
            .expect("xcrun simctl bootstatus");
        assert!(
            ready.status.success(),
            "simctl bootstatus failed: {}",
            String::from_utf8_lossy(&ready.stderr)
        );
        sim
    }

    fn delete(mut self) {
        self.cleanup();
    }

    fn cleanup(&mut self) {
        if self.udid.is_empty() {
            return;
        }
        let udid = std::mem::take(&mut self.udid);
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &udid])
            .output();
        let _ = Command::new("xcrun")
            .args(["simctl", "delete", &udid])
            .output();
    }
}

impl Drop for EphemeralSimulator {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn compile_real_session_probe(dir: &Path, name: &str, host_swift: &Path) -> PathBuf {
    let sdk = sim_sdk();
    let target = sim_target();
    let scene_swift = dir.join("Scene.swift");
    let scene_h = dir.join("Scene.h");
    let links_swift = dir.join("Links.swift");
    let bridge_h = dir.join("Bridge.h");
    let app_no_main = dir.join("AppNoMain.swift");
    let stub_c = dir.join("Stub.c");
    let stub_o = dir.join("Stub.o");
    let harness_swift = dir.join("ProbeHarness.swift");
    let cache_dir = dir.join("swift-cache");
    let bin = dir.join(name);

    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(&scene_swift, exact_scene::NATIVE_SWIFT).unwrap();
    fs::write(&scene_h, exact_scene::NATIVE_C_HEADER).unwrap();
    fs::write(
        &links_swift,
        format!(
            "{}{SCROLL_EDGE_HOOKS}",
            build::emit_row_raster_list_links(false)
        ),
    )
    .unwrap();
    fs::write(&bridge_h, "#include \"Session.h\"\n#include \"Clock.h\"\n").unwrap();
    let app_src = fs::read_to_string(root().join("apple/swift/App.swift")).unwrap();
    fs::write(&app_no_main, app_src.replacen("@main\n", "", 1)).unwrap();
    fs::write(&stub_c, STUB_C).unwrap();
    fs::write(&harness_swift, PROBE_HARNESS_SWIFT).unwrap();
    fs::write(dir.join("hello.plan"), b"stub").unwrap();

    if !stub_o.exists() {
        let cc = Command::new("xcrun")
            .args([
                "--sdk",
                "iphonesimulator",
                "clang",
                "-O2",
                "-isysroot",
                &sdk,
                "-target",
                &target,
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
            .expect("clang Stub.c");
        assert!(
            cc.status.success(),
            "clang Stub.c failed:\n{}",
            String::from_utf8_lossy(&cc.stderr)
        );
    }

    let sources = [
        scene_swift,
        links_swift,
        app_no_main,
        root().join("apple/swift/Applier.swift"),
        root().join("apple/swift/ApplierTake.swift"),
        root().join("apple/swift/ApplierApply.swift"),
        root().join("apple/swift/Snapshot.swift"),
        root().join("apple/swift/Reports.swift"),
        root().join("apple/swift/FieldCommands.swift"),
        root().join("apple/swift/Reveal.swift"),
        root().join("apple/swift/RowRecycle.swift"),
        host_swift.to_path_buf(),
        harness_swift,
    ];
    let out = Command::new("xcrun")
        .args([
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-parse-as-library",
            "-O",
            "-swift-version",
            "5",
            "-sdk",
            &sdk,
            "-target",
            &target,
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
        .arg(&cache_dir)
        .args(&sources)
        .arg(&stub_o)
        .args(["-framework", "UIKit", "-o", bin.to_str().unwrap()])
        .output()
        .expect("swiftc real session probe");
    assert!(
        out.status.success(),
        "swiftc {name} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    bin
}

#[test]
#[ignore = "requires macOS iOS Simulator runtime"]
fn ios_scroll_edge_host_runtime_probe_on_simulator() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prod_host = root().join("apple/scroll-edge/ScrollEdgeHost.swift");
    let host_src = fs::read_to_string(&prod_host).expect("read ScrollEdgeHost.swift");

    // Compile real SessionView + generated Scene.swift + ScrollEdgeHost.swift probe.
    let prod_bin = compile_real_session_probe(tmp.path(), "ios_scroll_edge_probe", &prod_host);

    // W1 negative control: dropping the row-removal reset MUST fail the simulator probe.
    let broken_src = host_src.replacen("      applyEffect(nil, to: scroll)", "", 1);
    assert_ne!(
        broken_src, host_src,
        "W1 anchor for row-removal reset must exist in ScrollEdgeHost.swift"
    );
    let broken_host = tmp.path().join("BrokenScrollEdgeHost.swift");
    fs::write(&broken_host, &broken_src).unwrap();
    let broken_bin =
        compile_real_session_probe(tmp.path(), "ios_scroll_edge_broken_probe", &broken_host);

    let sim = EphemeralSimulator::boot_ios26_plus();
    let run = |bin: &Path| {
        Command::new("xcrun")
            .args(["simctl", "spawn", &sim.udid, bin.to_str().unwrap()])
            .output()
            .expect("simctl spawn")
    };

    let prod_out = run(&prod_bin);
    let stdout = String::from_utf8_lossy(&prod_out.stdout);
    let stderr = String::from_utf8_lossy(&prod_out.stderr);
    let broken_out = run(&broken_bin);
    let broken_stderr = String::from_utf8_lossy(&broken_out.stderr);
    sim.delete();

    assert!(
        prod_out.status.success() && stdout.contains("IOS_SCROLL_EDGE_PASSED"),
        "iOS scroll-edge runtime probe failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        !broken_out.status.success(),
        "W1 negative control without row-removal reset MUST fail"
    );
    assert!(
        broken_stderr.contains("row-removal-reset"),
        "unexpected W1 stderr: {broken_stderr}"
    );
}

fn count_matching_lines(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

fn read_product_symbols(product: &build::Product) -> (String, String) {
    let symbols_txt = fs::read_to_string(product.bundle.parent().unwrap().join("symbols.txt"))
        .expect("read pre-strip nm symbols.txt emitted by swift_link");
    let nm_out = Command::new("xcrun")
        .args(["nm", product.executable.to_str().unwrap()])
        .output()
        .expect("xcrun nm");
    assert!(
        nm_out.status.success(),
        "nm failed on {}: {}",
        product.executable.display(),
        String::from_utf8_lossy(&nm_out.stderr)
    );
    (
        symbols_txt,
        String::from_utf8_lossy(&nm_out.stdout).into_owned(),
    )
}

#[test]
#[ignore = "requires macOS iOS Simulator runtime"]
fn ios_scroll_edge_p9_linked_binary_symbol_gate() {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };

    // P9 negative control: real compiled & linked `apps/hello` links 0 ScrollEdgeHost /
    // UIScrollEdgeEffect symbols (checked on both pre-strip symbols.txt and final Mach-O nm).
    let hello = build::build_core(options).expect("build linked apps/hello");
    let (hello_prestrip, hello_final) = read_product_symbols(&hello);
    let hello_host_syms = count_matching_lines(&hello_prestrip, "ScrollEdgeHost");
    let hello_uikit_syms = count_matching_lines(&hello_final, "UIScrollEdgeEffect");
    assert_eq!(
        hello_host_syms, 0,
        "P9: linked apps/hello must contain 0 ScrollEdgeHost symbols, found {hello_host_syms}"
    );
    assert_eq!(
        hello_uikit_syms, 0,
        "P9: linked apps/hello must reference 0 UIScrollEdgeEffect symbols, found {hello_uikit_syms}"
    );

    // P9 positive control: real compiled & linked scroll-edge app links >0 ScrollEdgeHost and
    // UIScrollEdgeEffect symbols.
    let tmp = tempfile::tempdir().expect("tempdir");
    let app_dir = tmp.path().join("scroll-edge-p9");
    fs::create_dir_all(&app_dir).unwrap();
    let contract_path = app_dir.join("app.contract");
    fs::write(
        &contract_path,
        r#"component App
  view
    scroll height=300 -exact-scroll-edge-effect="soft"
      text "Edge"
"#,
    )
    .unwrap();
    let app_name = format!("scroll-edge-p9-{}", std::process::id());
    let product = build::build_app_core_from(options, &app_name, &contract_path)
        .expect("build linked scroll-edge app");
    let (edge_prestrip, edge_final) = read_product_symbols(&product);
    let edge_host_syms = count_matching_lines(&edge_prestrip, "ScrollEdgeHost");
    let edge_uikit_syms = count_matching_lines(&edge_final, "UIScrollEdgeEffect");
    assert!(
        edge_host_syms > 0,
        "positive control: linked scroll-edge app must contain ScrollEdgeHost symbols"
    );
    assert!(
        edge_uikit_syms > 0,
        "positive control: linked scroll-edge app must reference UIScrollEdgeEffect symbols"
    );
    eprintln!(
        "P9 symbol gate passed: apps/hello=(ScrollEdgeHost:{hello_host_syms}, UIScrollEdgeEffect:{hello_uikit_syms}), scroll-edge=(ScrollEdgeHost:{edge_host_syms}, UIScrollEdgeEffect:{edge_uikit_syms})"
    );
}
