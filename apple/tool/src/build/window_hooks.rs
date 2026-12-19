//! Multi-window (`ExactApp` / `WindowHost`) and adaptive split (`SplitHost`) Swift hook
//! generation for `Links.swift` (`LLP 1212.003` D2, `P9`).
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// Extracts `(route_one_based, width, min_pane, max_pane)` entries for `Links.swift`.
pub(super) fn route_split_specs(plan: &exact_plan::Plan) -> Vec<(u32, u32, u32, u32)> {
    plan.route_splits
        .iter()
        .map(|s| (s.route.0 + 1, s.width, s.min_pane, s.max_pane))
        .collect()
}

/// Extracts `(route_one_based, detent_words)` entries for modal routes declaring `detents="..."`
/// (`LLP 1212` D3, P9/P18: build-generated per-route sheet detents table, zero bytes when unused).
pub(super) fn route_detent_specs(plan: &exact_plan::Plan) -> Vec<(u32, Vec<String>)> {
    plan.routes
        .iter()
        .enumerate()
        .filter_map(|(idx, route)| {
            let raw = plan.str(route.detents).trim();
            if raw.is_empty() {
                return None;
            }
            let words: Vec<String> = raw
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .filter(|w| !w.is_empty())
                .map(str::to_owned)
                .collect();
            (!words.is_empty()).then_some((idx as u32 + 1, words))
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DetentKind {
    FitContent,
    Points,
    Fraction,
    Large,
}

struct SwiftDetent {
    expr: String,
    identifier: String,
    kind: DetentKind,
    value: f64,
    declared: usize,
}

fn swift_detent_spec(word: &str, route: u32, idx: usize) -> Option<SwiftDetent> {
    if word == "medium" {
        return Some(SwiftDetent {
            expr: ".medium()".into(),
            identifier: ".medium".into(),
            kind: DetentKind::Fraction,
            value: 50.0,
            declared: idx,
        });
    }
    if word == "large" {
        return Some(SwiftDetent {
            expr: ".large()".into(),
            identifier: ".large".into(),
            kind: DetentKind::Large,
            value: 100.0,
            declared: idx,
        });
    }
    if word == "fit-content" {
        let id = format!("exact.route.{route}.fit.{idx}");
        return Some(SwiftDetent {
            expr: format!(
                ".custom(identifier: .init(\"{id}\")) {{ [weak self] ctx in let n = self?.snapshot?.entries.first(where: {{ $0.visit == visit }})?.node ?? 0; let h = n != 0 ? (self?.snapshot?.node(n)?.height ?? 0) : 0; return h > 0 ? min(max(1, CGFloat(h).rounded(.up)), ctx.maximumDetentValue) : ctx.maximumDetentValue }}"
            ),
            identifier: format!(".init(\"{id}\")"),
            kind: DetentKind::FitContent,
            value: 0.0,
            declared: idx,
        });
    }
    if let Some(pct) = word.strip_suffix('%') {
        if let Ok(v) = pct.parse::<f64>() {
            if v.is_finite() && v > 0.0 && v <= 100.0 {
                let id = format!("exact.route.{route}.pct.{idx}");
                let frac = v / 100.0;
                return Some(SwiftDetent {
                    expr: format!(
                        ".custom(identifier: .init(\"{id}\")) {{ ctx in max(1, ctx.maximumDetentValue * CGFloat({frac:e})) }}"
                    ),
                    identifier: format!(".init(\"{id}\")"),
                    kind: if v >= 100.0 {
                        DetentKind::Large
                    } else {
                        DetentKind::Fraction
                    },
                    value: v,
                    declared: idx,
                });
            }
        }
    }
    if let Ok(h) = word.parse::<f64>() {
        if h.is_finite() && h > 0.0 {
            let id = format!("exact.route.{route}.pt.{idx}");
            return Some(SwiftDetent {
                expr: format!(
                    ".custom(identifier: .init(\"{id}\")) {{ ctx in min(max(1, CGFloat({h:e})), ctx.maximumDetentValue) }}"
                ),
                identifier: format!(".init(\"{id}\")"),
                kind: DetentKind::Points,
                value: h,
                declared: idx,
            });
        }
    }
    None
}

/// Sort comparable detents into UIKit's ascending height order, giving `medium` a nominal 50%
/// sort key and always placing `large` (and `100%`) last without reordering cross-kind detents
/// across one another. Reports the first declared detent's identifier when sorting moves it out
/// of index 0 (`LLP 1212`, `P18`). Actual system detent heights and availability remain UIKit's.
fn ordered_route_detents(route: u32, words: &[String]) -> Option<(Vec<String>, Option<String>)> {
    let mut specs: Vec<SwiftDetent> = words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| swift_detent_spec(w, route, i))
        .collect();
    if specs.is_empty() {
        return None;
    }
    let first_declared = specs[0].declared;
    let first_id = specs[0].identifier.clone();
    let non_large_kind = specs
        .iter()
        .find(|s| s.kind != DetentKind::Large)
        .map(|s| s.kind);
    let comparable = non_large_kind.map_or(true, |kind| {
        specs
            .iter()
            .all(|s| s.kind == DetentKind::Large || s.kind == kind)
    });
    if comparable {
        specs.sort_by(|a, b| {
            (a.kind == DetentKind::Large)
                .cmp(&(b.kind == DetentKind::Large))
                .then_with(|| a.value.total_cmp(&b.value))
                .then_with(|| a.declared.cmp(&b.declared))
        });
    } else {
        specs.sort_by(|a, b| {
            (a.kind == DetentKind::Large)
                .cmp(&(b.kind == DetentKind::Large))
                .then_with(|| a.declared.cmp(&b.declared))
        });
    }
    let initial = (specs[0].declared != first_declared).then_some(first_id);
    let exprs = specs.into_iter().map(|s| s.expr).collect();
    Some((exprs, initial))
}

/// Emit module-scope `routeInitialDetent` hook when any route's first declared detent
/// is not its shortest ascending UIKit detent (`P9`: omitted when unused).
pub(super) fn emit_initial_detent_hook(
    out: &mut String,
    window_host: bool,
    route_detents: &[(u32, Vec<String>)],
) {
    if !window_host {
        return;
    }
    let cases: Vec<String> = route_detents
        .iter()
        .filter_map(|(route, words)| {
            let (_, Some(initial)) = ordered_route_detents(*route, words)? else {
                return None;
            };
            Some(format!("  case {route}: return {initial}"))
        })
        .collect();
    if cases.is_empty() {
        return;
    }
    out.push_str(
        "@MainActor func routeInitialDetent(_ view: SessionView, _ route: UInt32) -> UISheetPresentationController.Detent.Identifier? {\n  switch route {\n",
    );
    for line in cases {
        let _ = writeln!(out, "{line}");
    }
    out.push_str("  default: return nil\n  }\n}\n");
}

#[cfg(test)]
#[path = "window_hooks_tests.rs"]
mod tests;

/// Attaches `WindowHost.swift` (all routed apps), `SplitHost.swift` (split-route apps only, `P9`),
/// and `WindowSplitChecks.swift` in development builds.
pub(crate) fn attach_navigation_hosts(
    navigation: bool,
    route_split: bool,
    development: bool,
    root: &Path,
    sources: &mut Vec<PathBuf>,
) {
    if navigation {
        sources.push(root.join("apple/swift/Navigation.swift"));
        sources.push(root.join("apple/swift/ModalPresent.swift"));
        sources.push(root.join("apple/swift/WindowHost.swift"));
    }
    if navigation && route_split {
        sources.push(root.join("apple/swift/SplitHost.swift"));
        if development {
            sources.push(root.join("apple/tests/swift/WindowSplitChecks.swift"));
        }
    }
}

const BORDER_PATTERNS: &str = "apple/border/BorderPatterns.swift";

/// Attaches development and acceptance Swift sources (`Visibility`, `Input`, `Listener`, `Notes`).
pub(crate) fn attach_development_sources(
    resident: bool,
    navigation_acceptance: bool,
    development: bool,
    notes_checks: bool,
    app: &str,
    root: &Path,
    sources: &mut Vec<PathBuf>,
) {
    if resident || navigation_acceptance || development && matches!(app, "notes" | "apple-tabs") {
        sources.push(root.join("apple/development/Visibility.swift"));
    }
    if resident {
        sources.extend(
            ["Input", "Listener"].map(|name| root.join(format!("apple/development/{name}.swift"))),
        );
    }
    if development && app == "apple-tabs" {
        sources.push(root.join("apple/development/Input.swift"));
    }
    if notes_checks {
        let patterns = root.join(BORDER_PATTERNS);
        if !sources.contains(&patterns) {
            sources.push(patterns);
        }
        sources.push(root.join("apple/development/Input.swift"));
        sources.extend(
            [
                "Notes",
                "Comparison",
                "Fixtures",
                "Drawing",
                "SceneChecks",
                "Buttons",
                "Fields",
                "Timing",
                "Back",
                "WireNotes",
            ]
            .map(|name| root.join(format!("apple/tests/swift/{name}.swift"))),
        );
    }
}

/// Emit `SessionView` extension methods for `WindowHost`, `SplitHost`, and `ExactApp` session
/// creation (compiling to `@inline(__always)` zero-cost stubs when unselected, `P9`).
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_session_hooks(
    out: &mut String,
    window_host: bool,
    in_app_abi: bool,
    in_app_styled: bool,
    resident: bool,
    route_split: bool,
    route_splits: &[(u32, u32, u32, u32)],
    route_detents: &[(u32, Vec<String>)],
) {
    if window_host {
        let cases: Vec<String> = route_detents
            .iter()
            .filter_map(|(route, words)| {
                let (exprs, _) = ordered_route_detents(*route, words)?;
                Some(format!("    case {route}: return [{}]", exprs.join(", ")))
            })
            .collect();
        if cases.is_empty() {
            out.push_str("  @inline(__always) func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? { nil }\n");
        } else {
            out.push_str("  func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? {\n    switch route {\n");
            for line in cases {
                let _ = writeln!(out, "{line}");
            }
            out.push_str("    default: return nil\n    }\n  }\n");
        }
        out.push_str("  private func ensureWindowHost() -> WindowHost { if let h = windowHost as? WindowHost { return h }; let h = WindowHost(); windowHost = h; return h }\n");
        out.push_str(
            "  func publishWindowActivity() { ensureWindowHost().publishActivity(self) }\n",
        );
        out.push_str("  func drainWindowIntents() { ensureWindowHost().drainIntents(self) }\n");
        out.push_str("  func syncWindowAuthFence() { ensureWindowHost().syncAuthFence(self) }\n");
        out.push_str("  func exportWindowRestorationActivity() -> NSUserActivity? { ensureWindowHost().exportRestorationActivity(self) }\n");
        out.push_str("  func restoreWindowActivity(_ activity: NSUserActivity) -> Bool { ensureWindowHost().restoreActivity(self, activity) }\n");
        out.push_str("  func isWindowAtURL(_ url: String) -> Bool { ensureWindowHost().committedWebpageURL == url }\n");
    } else {
        out.push_str("  @inline(__always) func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? { nil }\n");
        out.push_str("  @inline(__always) func publishWindowActivity() {}\n");
        out.push_str("  @inline(__always) func drainWindowIntents() {}\n");
        out.push_str("  @inline(__always) func syncWindowAuthFence() {}\n");
        out.push_str("  @inline(__always) func exportWindowRestorationActivity() -> NSUserActivity? { nil }\n");
        out.push_str("  @inline(__always) func restoreWindowActivity(_ activity: NSUserActivity) -> Bool { false }\n");
        out.push_str("  @inline(__always) func isWindowAtURL(_ url: String) -> Bool { false }\n");
    }
    if window_host && route_split {
        let mut entries = String::new();
        for (route, w, min_p, max_p) in route_splits {
            if !entries.is_empty() {
                entries.push_str(", ");
            }
            let _ = write!(entries, "{route}: (width: {w}, min: {min_p}, max: {max_p})");
        }
        let table = if entries.is_empty() {
            "[:]".to_string()
        } else {
            format!("[{entries}]")
        };
        let _ = writeln!(
            out,
            "  func routeSplitWidths() -> [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)] {{ {table} }}"
        );
        out.push_str("  private func ensureSplitHost() -> SplitHost { if let h = splitHost as? SplitHost { return h }; let h = SplitHost(); splitHost = h; return h }\n");
        out.push_str("  func syncSplitColumns(_ outlet: UInt32, _ entries: [ExactSceneEntry], animatePush: Bool, _ build: (ExactSceneEntry) -> UIViewController, _ makeNav: (UInt32) -> UINavigationController) -> Bool { ensureSplitHost().syncColumns(self, outlet: outlet, entries: entries, animatePush: animatePush, buildController: build, makeNavController: makeNav) }\n");
        out.push_str("  func splitColumnCount(_ outlet: UInt32) -> Int { (splitHost as? SplitHost)?.columnCount(outlet: outlet) ?? 0 }\n");
        out.push_str("  func layoutSplitColumns(_ outlet: UInt32) { (splitHost as? SplitHost)?.layoutColumns(self, outlet: outlet) }\n");
        out.push_str("  func splitColumnNavs() -> [UINavigationController] { (splitHost as? SplitHost)?.allSecondaryNavs() ?? [] }\n");
        out.push_str("  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { (splitHost as? SplitHost)?.owner(of: nav) }\n");
        out.push_str("  func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { (splitHost as? SplitHost)?.nav(outlet: outlet, column: column) }\n");
        out.push_str("  func teardownSplitColumns(_ outlet: UInt32) { (splitHost as? SplitHost)?.teardownSecondaryColumns(outlet: outlet) }\n");
        out.push_str(
            "  func disposeSplitHost() { (splitHost as? SplitHost)?.dispose(); splitHost = nil }\n",
        );
    } else {
        out.push_str("  @inline(__always) func routeSplitWidths() -> [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)] { [:] }\n");
        out.push_str("  @inline(__always) func syncSplitColumns(_ outlet: UInt32, _ entries: [ExactSceneEntry], animatePush: Bool, _ build: (ExactSceneEntry) -> UIViewController, _ makeNav: (UInt32) -> UINavigationController) -> Bool { false }\n");
        out.push_str("  @inline(__always) func splitColumnCount(_ outlet: UInt32) -> Int { 0 }\n");
        out.push_str("  @inline(__always) func layoutSplitColumns(_ outlet: UInt32) {}\n");
        out.push_str(
            "  @inline(__always) func splitColumnNavs() -> [UINavigationController] { [] }\n",
        );
        out.push_str("  @inline(__always) func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }\n");
        out.push_str("  @inline(__always) func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { nil }\n");
        out.push_str("  @inline(__always) func teardownSplitColumns(_ outlet: UInt32) {}\n");
        out.push_str("  @inline(__always) func disposeSplitHost() {}\n");
    }
    if window_host && in_app_abi {
        let create_in_app = if in_app_styled {
            "exact_session_create_styled_in_app"
        } else {
            "exact_session_create_in_app"
        };
        let measure = if in_app_styled {
            "measureStyledText"
        } else {
            "measureText"
        };
        let links = if resident {
            "appLinks()"
        } else {
            "appLinks(openAtCreation)"
        };
        let keep = if resident {
            ""
        } else {
            "if let made { keepTurnRecords(made) }; "
        };
        let _ = writeln!(
            out,
            "  func createSessionInApp(_ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool) -> UnsafeMutableRawPointer? {{\n    let box = Unmanaged.passRetained(WeakSessionBox(self)).toOpaque()\n    let made = {create_in_app}(app, id, primary, rooted, w, h, font, {measure}, {links}, nil, 0, box, exactWakeSessionBox, exactDropSessionBox)\n    {keep}return made\n  }}"
        );
    } else {
        out.push_str("  @inline(__always) func createSessionInApp(_ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool) -> UnsafeMutableRawPointer? { nil }\n");
    }
}

/// Emit top-level `ExactApp` lifecycle and RAII `WeakSessionBox` callbacks when linked.
pub(super) fn emit_app_hooks(out: &mut String, delivery: bool, carrier: bool) {
    out.push_str(
        "final class WeakSessionBox {\n  weak var view: SessionView?\n  init(_ view: SessionView) { self.view = view }\n}\n",
    );
    out.push_str(
        "func exactWakeSessionBox(_ ctx: UnsafeMutableRawPointer?) {\n  guard let ctx else { return }\n  let box = Unmanaged<WeakSessionBox>.fromOpaque(ctx).takeUnretainedValue()\n  DispatchQueue.main.async { box.view?.syncWindowAuthFence() }\n}\n",
    );
    out.push_str(
        "func exactDropSessionBox(_ ctx: UnsafeMutableRawPointer?) {\n  guard let ctx else { return }\n  Unmanaged<WeakSessionBox>.fromOpaque(ctx).release()\n}\n",
    );
    let (selected, close) = if delivery {
        out.push_str(include_str!("../../../delivery/swift/WindowDelivery.swift"));
        out.push_str(if carrier {
            include_str!("../../../delivery/swift/WindowCarrierRelease.swift")
        } else {
            r#"
private struct WindowRelease {
  let plan: Data
  init?(_ delegate: AppDelegate) {
    guard let data = DeliveryHost.loadPlan(attachedTo: delegate) else { return nil }
    plan = data
  }
}
"#
        });
        (
            "WindowDelivery.selected(for: delegate).plan ?? ",
            "  DeliveryHost.detach(from: delegate)\n",
        )
    } else {
        ("", "")
    };
    let _ = writeln!(
        out,
        r#"@MainActor
func ensureSharedExactApp(_ delegate: AppDelegate, _ slot: inout UnsafeMutableRawPointer?) -> UnsafeMutableRawPointer? {{
  if let existing = slot {{ return existing }}
  guard let data = try? {selected}loadBundledPlan() else {{ return nil }}
  let created = data.withUnsafeBytes {{ exact_app_create($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }}
  slot = created
  return created
}}
func destroySharedExactApp(_ delegate: AppDelegate, _ slot: inout UnsafeMutableRawPointer?) {{
  if let existing = slot {{ exact_app_destroy(existing) }}
{close}  slot = nil
}}"#
    );
}

#[derive(Clone, Copy, Default)]
pub(crate) struct OwnerPolicy {
    pub arrangement: bool,
    pub enabled: bool,
    pub keep_height: bool,
    pub owner_keyboard: bool,
    pub keyboard_guide: bool,
    pub keyboard_tracking: bool,
    pub chain: bool,
    pub vertical_bar: bool,
    pub sidebar: bool,
    pub bar_width: bool,
    pub view_geometry: bool,
    pub regions: bool,
    pub inspector: bool,
    pub search_detail: bool,
    pub inset_padding: bool,
    pub dynamic_inset_padding: bool,
    pub scroll_credit: bool,
    pub reorder_credit: bool,
    pub element_scroll: bool,
    pub scroll_policy: bool,
    pub scroll_content_inset: bool,
    pub view_margins: bool,
    pub controller_margins: bool,
    pub scroll_geometry: bool,
    pub scroll_indicators: bool,
    pub scroll_drag_start: bool,
    pub scroll_changes: bool,
    pub scroll_completion: bool,
    pub routed: bool,
}

impl OwnerPolicy {
    pub(crate) fn samples_bands(self) -> bool {
        self.chain || self.bar_width || self.vertical_bar || self.sidebar || self.keyboard_guide
    }
}

fn fitted_routes(specs: &[(u32, Vec<String>)]) -> impl Iterator<Item = u32> + '_ {
    specs
        .iter()
        .filter(|(_, stops)| stops.iter().any(|stop| stop == "fit-content"))
        .map(|(route, _)| *route)
}

pub(crate) fn owner_policy(plan: &exact_plan::Plan) -> OwnerPolicy {
    let widget = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_schema::PropId::InteractiveWidget as u16
        })
        .and_then(|b| crate::selection::literal_string(plan, b.expr));
    use exact_schema::StyleId::{self, PaddingBottom, PaddingLeft, PaddingRight, PaddingTop};
    let region = exact_kernel_style::style::env::reads_local_region;
    let regions = crate::selection::geometry_observations(plan, true)
        || crate::selection::style_reads(plan, |_, _, s| region(s));
    let reads_local = |s: &str| {
        crate::selection::reads_local_safe_area(s)
            || s.contains("--exact-keyboard-inset-bottom")
            || region(s)
    };
    let reads_window = crate::selection::reads_window_safe_area;
    let local = crate::selection::style_reads(plan, |_, _, s| reads_local(s));
    let inset_padding = local || crate::selection::style_reads(plan, |_, _, s| reads_window(s));
    let reads_padding = |id: u16, s: &str| {
        matches!(
            StyleId::from_bit(id.into()),
            Some(PaddingTop | PaddingBottom | PaddingLeft | PaddingRight)
        ) && (reads_local(s) || reads_window(s))
    };
    let dynamic_inset_padding = inset_padding
        && crate::selection::style_reads(plan, |id, code, s| {
            reads_padding(id, s) && crate::selection::literal_string(plan, code).is_none()
        });
    let safe_padding = inset_padding
        && (dynamic_inset_padding
            || crate::selection::style_reads(plan, |id, _, s| reads_padding(id, s)));
    let routed = plan.router.is_some()
        && plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_schema::PropId::NavigationBack as u16
        });
    // A clear bar needs the controller's top edge even without a CSS inset read.
    let clear_scroll = routed
        && plan.nodes.iter().any(|node| {
            let mut clear = false;
            let mut scroll = false;
            for id in node.bindings.iter() {
                let b = plan.binding(id);
                if b.kind != exact_plan::BindingKind::Prop {
                    continue;
                }
                if b.id == exact_schema::PropId::NavigationBar as u16 {
                    clear = crate::selection::literal_string(plan, b.expr)
                        .is_none_or(|s| s == "transparent");
                }
                scroll |= b.id == exact_schema::PropId::NavigationScroll as u16;
            }
            clear && scroll
        });
    let scroll_content_inset =
        crate::selection::native_property(plan, &[exact_schema::PropId::ScrollContentInset]);
    let scroll_credit = clear_scroll || safe_padding || scroll_content_inset;
    let reorder_credit = scroll_credit
        && crate::selection::native_property(plan, &[exact_schema::PropId::ReorderFor]);
    let arrangement = routed
        && plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_schema::PropId::Hatch as u16
                && crate::selection::literal_string(plan, b.expr) == Some("arranged-panes")
        });
    let inspector = !plan.route_inspectors.is_empty();
    let keyboard_reader = exact_core_plan::geometry_keyboard(plan);
    let owner_keyboard = inspector
        || routed
            && (crate::selection::header_search(plan)
                || plan.bindings.iter().any(|b| {
                    b.kind == exact_plan::BindingKind::Style
                        && b.id == exact_schema::StyleId::SafeArea as u16
                }));
    let chain = crate::selection::native_chain(plan);
    let bar_width = exact_core_plan::geometry_bar(plan)
        || crate::selection::style_reads(plan, |_, _, s| {
            exact_kernel_style::style::env::reads_bar_inset(s)
        });
    let (vertical_bar, sidebar) = exact_core_plan::geometry_chrome(plan);
    let scroll_policy =
        crate::selection::native_property(plan, &exact_schema::safe_area::SCROLL_PROPERTIES);
    OwnerPolicy {
        chain,
        bar_width,
        vertical_bar,
        sidebar,
        view_geometry: exact_core_plan::geometry_view(plan)
            || crate::selection::view_region_styles(plan),
        arrangement,
        scroll_policy,
        scroll_content_inset,
        controller_margins: crate::selection::native_property(
            plan,
            &[exact_schema::PropId::RespectsSystemMinimumLayoutMargins],
        ),
        view_margins: crate::selection::native_property(
            plan,
            &exact_schema::safe_area::MARGIN_PROPERTIES,
        ),
        enabled: chain
            || bar_width
            || vertical_bar
            || sidebar
            || scroll_policy
            || arrangement
            || widget.is_some()
            || local
            || owner_keyboard
            || keyboard_reader
            || clear_scroll
            || crate::selection::geometry_observations(plan, false)
            // Fitted sheets need the controller's safe area before their content resizes.
            || fitted_routes(&route_detent_specs(plan)).next().is_some(),
        regions,
        routed,
        owner_keyboard: owner_keyboard || keyboard_reader,
        keyboard_guide: exact_core_plan::geometry_keyboard_guide(plan),
        keyboard_tracking: exact_core_plan::geometry_keyboard_tracking(plan),
        inspector,
        search_detail: owner_keyboard
            && plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_schema::PropId::SearchResultsPlacement as u16
            }),
        scroll_geometry: crate::selection::geometry_scroll(plan),
        scroll_indicators: crate::selection::scroll_indicators(plan),
        scroll_drag_start: crate::selection::scroll_drag_start(plan),
        scroll_changes: plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Scroll),
        scroll_completion: plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Scrollend),
        inset_padding,
        dynamic_inset_padding,
        scroll_credit,
        reorder_credit,
        element_scroll: exact_core_link::plan_uses_element_scroll(plan),
        keep_height: owner_keyboard
            || (routed && keyboard_reader)
            || matches!(widget, Some("overlays-content" | "resizes-visual")),
    }
}

pub(super) fn emit_owner_hooks(out: &mut String, hooks: &super::SwiftHooks) {
    // Only the native scene catalogue declares the margin tables these writers read.
    let reloaded_margins = hooks.native_hints && (hooks.resident || hooks.development);
    if hooks.window_host && (hooks.owner.controller_margins || reloaded_margins) {
        out.push_str(include_str!("../../../swift/ControllerMargins.swift"));
    }
    if hooks.owner.view_margins || reloaded_margins {
        out.push_str(include_str!("../../../swift/ViewMargins.swift"));
    }
    if hooks.owner.view_geometry && !hooks.canvas {
        out.push_str(include_str!("../../../swift/ViewGeometry.swift"));
    }
    if hooks.owner.keyboard_tracking {
        out.push_str(include_str!("../../../swift/KeyboardEdges.swift"));
    }
    if hooks.owner.keyboard_guide {
        out.push_str(
            r#"@MainActor func followsKeyboardGuide(_ screen: ScreenController) -> Bool { true }
@MainActor func readKeyboardGuide(_ view: UIView, _ band: inout ExactNativeBand) {
  guard let (kind, frame) = KeyboardHost.keyboardGuide(in: view) else { return }
  band.available = 1
  band.keyboard_kind = kind
  band.keyboard_frame = ExactSegmentRect(
    x: Float(frame.minX), y: Float(frame.minY),
    width: Float(frame.width), height: Float(frame.height))
"#,
        );
        if hooks.owner.keyboard_tracking {
            out.push_str("  KeyboardEdges.read(view, into: &band)\n");
        }
        out.push_str(
            r#"}
@MainActor func keyboardGuideMoved(_ screen: ScreenController) {
  for view in screen.sessions {
    view.scheduleViewportUpdate()
"#,
        );
        if hooks.window_host {
            out.push_str("    refreshMountedOwners(view)\n");
        }
        out.push_str("  }\n}\n");
    }
    if hooks.owner.samples_bands() {
        out.push_str(&format!(
            "let readsNativeHierarchy = {}\nlet readsVerticalBarEdge = {}\n",
            hooks.owner.chain,
            hooks.owner.vertical_bar || hooks.owner.bar_width
        ));
    }
    if !hooks.chrome_badges {
        no_chrome_badges(out);
    }
    if hooks.owner.scroll_indicators || hooks.resident || (hooks.development && hooks.scroll) {
        out.push_str(r#"@MainActor func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {
  guard node.flags & SceneFlag.scrolls != 0, let scroll = view as? UIScrollView else { return }
  let visible = node.flags & SceneFlag.scrollbarHidden == 0
  if scroll.showsVerticalScrollIndicator != visible { scroll.showsVerticalScrollIndicator = visible }
  if scroll.showsHorizontalScrollIndicator != visible { scroll.showsHorizontalScrollIndicator = visible }
}
"#);
    } else {
        out.push_str("@inline(__always) func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {}\n");
    }
    if hooks.hrefs && (hooks.drag_links || hooks.spring_links) {
        out.push_str(include_str!("../../../swift/LinkHit.swift"));
    }
    if hooks.hrefs && hooks.drag_links {
        out.push_str(include_str!("../../../swift/LinkOffer.swift"));
        out.push_str(include_str!("../../../swift/DragLinks.swift"));
    } else {
        out.push_str("@inline(__always) func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n");
    }
    if hooks.hrefs && hooks.local_drops {
        out.push_str(include_str!("../../../swift/LocalDrop.swift"));
        out.push_str(include_str!("../../../swift/DropLinks.swift"));
    } else {
        out.push_str(
            "@inline(__always) func bindLinkDestination(_ host: SessionView, _ view: UIView) {}\n",
        );
    }
    if hooks.hrefs && hooks.spring_links {
        out.push_str(include_str!("../../../swift/SpringLinks.swift"));
    } else {
        out.push_str("@inline(__always) func bindSpringLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n");
    }
    let arranged = hooks.owner.arrangement && hooks.window_host && hooks.scroll;
    if arranged {
        out.push_str(include_str!("../../../swift/ArrangementBar.swift"));
        out.push_str(include_str!("../../../swift/ArrangementHost.swift"));
    }
    let owner = hooks.owner.enabled;
    if !(hooks.header_search && hooks.owner.search_detail) {
        out.push_str(r#"@MainActor @inline(__always) func bindSearchPanes(_ host: SessionView, _ scene: Snapshot, _ geometry: inout [UInt32]) {}
@MainActor @inline(__always) func resultParent(_ host: SessionView, _ id: UInt32) -> UIView? { nil }
@MainActor @inline(__always) func replacedSearchRoot(_ host: SessionView, _ scene: Snapshot) -> Bool { false }
@MainActor @inline(__always) func layoutSearchPanes(_ host: SessionView) {}
@MainActor @inline(__always) func reportSearchOwners(_ host: SessionView) {}
@MainActor @inline(__always) func revealSearchResults(_ host: SessionView, _ bar: UISearchBar) {}
@MainActor @inline(__always) func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect { frame }
"#);
    }
    if owner && hooks.window_host && hooks.owner.routed {
        out.push_str("@MainActor func usesOwnerViewport(_ view: SessionView) -> Bool { true }\n");
    }
    if hooks.owner.regions && hooks.window_host {
        out.push_str("@MainActor func usesOwnerRegions(_ view: SessionView) -> Bool { true }\n");
    }
    if owner && hooks.window_host {
        out.push_str("@MainActor func refreshMountedOwners(_ view: SessionView) {\n");
        if arranged {
            out.push_str(
                r#"  if #available(iOS 27.1, *), let state = Arrangements.installed(view) {
    for pane in state.roots.values { pane.report() }
  }
"#,
            );
        }
        out.push_str(
            r#"  reportSearchOwners(view)
  for controller in view.controllers.values {
    if let content = controller.viewIfLoaded as? SceneContent, content.window != nil {
      view.scheduleOwnerReport(content)
    }
  }
}
"#,
        );
    }
    if hooks.owner.owner_keyboard && hooks.window_host {
        out.push_str(
            r#"@MainActor func usesOwnerKeyboard(_ view: SessionView) -> Bool { true }
@MainActor func refreshOwnerKeyboards(_ view: SessionView) {
  refreshMountedOwners(view)
}
"#,
        );
    }
    if hooks.owner.keep_height {
        out.push_str("@MainActor func keepsViewportHeight(_ view: SessionView) -> Bool { true }\n");
    }
    if hooks.snap {
        out.push_str(include_str!("../../../swift/SnapAreas.swift"));
    }
    let needs_credit = (hooks.gestures && hooks.owner.reorder_credit)
        || ((hooks.snap || hooks.field) && hooks.owner.scroll_credit)
        || (hooks.owner.element_scroll && (hooks.owner.inset_padding || hooks.owner.scroll_credit));
    if needs_credit && hooks.scroll && hooks.viewport {
        out.push_str(
            r#"struct ReorderClearance: Equatable { let edges: UIEdgeInsets }
@MainActor func reorderCredit(_ view: SessionView, _ id: UInt32) -> UIEdgeInsets {
  view.scrollInsets.applied[id]?.reorder.edges ?? .zero
}
"#,
        );
    } else {
        if hooks.scroll && hooks.viewport {
            out.push_str("struct ReorderClearance: Equatable { @inline(__always) init(edges: UIEdgeInsets) {} }\n");
        }
        if hooks.gestures
            || hooks.owner.element_scroll
            || hooks.snap
            || (hooks.field && hooks.scroll)
        {
            out.push_str("@inline(__always) func reorderCredit(_ view: SessionView, _ id: UInt32) -> UIEdgeInsets { .zero }\n");
        }
    }
    if hooks.owner.inset_padding && hooks.scroll && hooks.viewport {
        if !owner {
            out.push_str(
                r#"@MainActor func refreshScrollTerms(_ view: SessionView) {
  view.applyScrollInsets(cover: view.viewportCover, barChanges: [])
}
"#,
            );
        }
        if hooks.owner.dynamic_inset_padding {
            out.push_str(
                r#"@MainActor func refreshUnpublishedPadding(_ view: SessionView) {
  view.applyScrollInsets(cover: view.viewportCover, barChanges: [])
}
"#,
            );
        }
        out.push_str(r#"@MainActor func usesScrollPadding(_ view: SessionView) -> Bool { true }
@MainActor func stripBacking(_ view: UIView, _ frame: CGRect) -> CGRect {
  (view as? ViewportScroll)?.stripFrame(frame) ?? frame
}
@MainActor func stripClipWidth(_ view: UIView, _ width: CGFloat) -> CGFloat {
  guard let strip = view as? ViewportScroll else { return width }
  return width - strip.stripInsets.left - strip.stripInsets.right
}
@MainActor func scrollPaddingHook(_ view: SessionView, _ revision: UInt64, _ node: UInt32) -> ExactScrollClearance? {
  guard let session = view.session else { return nil }
  var insets = ExactScrollClearance()
  return exact_session_scroll_clearance(session, revision, node, &insets) ? insets : nil
}
"#);
    }
    if hooks.scroll
        && hooks.viewport
        && (hooks.owner.scroll_policy || hooks.resident || hooks.development)
        && !hooks.canvas
    {
        out.push_str(include_str!("../../../swift/ScrollPolicy.swift"));
        if hooks.owner.scroll_content_inset || hooks.resident || hooks.development {
            out.push_str(
                r#"@MainActor func appliedScrollMarginWidth(_ view: SessionView, _ id: UInt32) -> CGFloat {
  guard let margin = view.scrollInsets.applied[id]?.policy?.content else { return 0 }
  return margin.left + margin.right
}
"#,
            );
        }
    }
    if owner && hooks.scroll {
        out.push_str(r#"@MainActor func usesScrollTerms(_ view: SessionView) -> Bool { true }
@MainActor func refreshScrollTerms(_ view: SessionView, within owner: UIView? = nil) {
  view.applyReportedInsets(within: owner)
}
@MainActor func scrollTermsHook(_ view: SessionView, _ revision: UInt64, _ node: UInt32) -> ExactScrollTerms? {
  guard let session = view.session else { return nil }
  var terms = ExactScrollTerms()
  return exact_session_scroll_terms(session, revision, node, &terms) ? terms : nil
}
"#);
    }
    if !hooks.window_host || !(hooks.modal_sheets || owner) {
        return;
    }
    out.push_str("@MainActor func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView) {\n  guard let c = content as? SceneContent else { return }\n");
    if hooks.modal_sheets {
        out.push_str("  view.sceneContentDidLayout(c)\n");
    }
    if owner {
        out.push_str("  view.scheduleOwnerReport(c)\n");
    }
    out.push_str("}\n");
    if hooks.modal_sheets {
        out.push_str("@MainActor func scheduleModalBoundsSyncHook(_ view: SessionView) { view.scheduleModalBoundsSync() }\n");
    }
    let fit: Vec<_> = fitted_routes(&hooks.route_detents).collect();
    if !fit.is_empty() {
        if hooks.appearance {
            out.push_str(include_str!("../../../swift/FitSheet.swift"));
            let _ = writeln!(
                out,
                r#"@MainActor func paintFitSheet(_ host: SessionView, _ id: UInt32) {{
  guard !host.modals.navigation.isEmpty, let entry = host.entryByNode[id],
    entry.modal_group != 0, entry.presentation != ScenePresentation.fullscreen.rawValue, ({fit:?} as [UInt32]).contains(entry.route),
    let content = host.controllers[entry.visit]?.viewIfLoaded,
    let frame = host.snapshot?.node(id)?.frame
  else {{ return }}
  applyFitSheetGround(content, frame, host.layers[id] ?? host.views[id]?.layer)
}}"#
            );
        }
        let _ = writeln!(
            out,
            r#"@MainActor func refreshFitDetents(_ view: SessionView, _ geometry: [UInt32]) {{
  guard !view.modals.navigation.isEmpty else {{ return }}
  for id in geometry {{
    guard let entry = view.entryByNode[id], entry.modal_group != 0,
      ({fit:?} as [UInt32]).contains(entry.route),
      let nav = view.modals.navigation[entry.modal_group],
      !nav.isBeingDismissed else {{ continue }}
    nav.sheetPresentationController?.invalidateDetents()
  }}
}}"#
        );
    }
    if owner {
        out.push_str("@MainActor func acceptsOwner(_ view: SessionView, _ route: UInt32) -> Bool { route != 0 }\n");
    }
}

fn no_chrome_badges(out: &mut String) {
    out.push_str(
        "@MainActor @inline(__always) func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}\n\
         @MainActor @inline(__always) func refreshChromeBadges(_ host: SessionView, _ touched: Set<UInt32>?, _ ancestors: Set<UInt32>?) {}\n",
    );
}

/// Give isolated fold tests the same hooks as a linked app.
pub fn emit_fold_hooks(appearance: bool) -> String {
    let mut out = String::from("import UIKit\n");
    let hooks = super::SwiftHooks {
        fold_env: true,
        typography: true,
        appearance,
        ..Default::default()
    };
    hooks.emit_fold_hooks_body(&mut out);
    hooks.emit_scroll_links(&mut out);
    out
}

impl super::SwiftHooks {
    pub(crate) fn select_chrome_badges(&mut self, chrome: bool, sources: &mut Vec<PathBuf>) {
        self.chrome_badges = chrome && self.appearance;
        if self.chrome_badges {
            sources.push(crate::root().join("apple/swift/ChromeBadge.swift"));
            if self.owner.inspector && self.window_host {
                sources.push(crate::root().join("apple/swift/InspectorPaint.swift"));
            }
        }
    }

    pub(crate) fn select_chrome_extras(
        &mut self,
        chrome: bool,
        plan: &exact_plan::Plan,
        reloadable: bool,
        sources: &mut Vec<PathBuf>,
    ) {
        self.select_chrome_badges(chrome, sources);
        self.chrome_readouts = chrome && (reloadable || crate::selection::status_role(plan));
        if self.chrome_readouts {
            sources.push(crate::root().join("apple/swift/ChromeReadout.swift"));
        }
    }

    fn sidebar_lists(&self) -> bool {
        self.grouped_rows
            && self.owner.inspector
            && self.window_host
            && self.route_split
            && self.chrome_badges
    }

    pub(crate) fn select_list_paint(
        &mut self,
        plan: &exact_plan::Plan,
        dynamic: bool,
        sources: &mut Vec<PathBuf>,
    ) {
        self.pinned_headers =
            self.appearance && (dynamic || crate::selection::pinned_headers(plan));
        self.grouped_rows = self.appearance
            && (dynamic
                || plan
                    .bindings
                    .iter()
                    .any(|b| exact_core_plan::presentation::grouped_row(&b)));
        if self.pinned_headers {
            sources.push(crate::root().join("apple/swift/SectionHeaders.swift"));
        }
        if self.grouped_rows {
            sources.push(crate::root().join("apple/swift/GroupedLines.swift"));
            self.delete_rows =
                self.snap && (dynamic || exact_core_plan::presentation::has_grouped_delete(plan));
            if self.delete_rows {
                sources.push(crate::root().join("apple/swift/DeleteDismissal.swift"));
            }
            if self.sidebar_lists() {
                sources.push(crate::root().join("apple/swift/SidebarList.swift"));
            }
        }
    }

    pub(super) fn emit_scroll_base(&self, out: &mut String, scroll: &str) {
        if !self.appearance {
            return;
        }
        if self.grouped_rows {
            let end = exact_core_plan::presentation::UIKIT_GROUPED_ROW_INSET;
            let _ = writeln!(out, "let groupedSeparatorEnd: CGFloat = {end}");
            // Only a scene with image records can name a list symbol.
            out.push_str(if self.images {
                include_str!("../../../image-pipeline/GroupedSymbol.swift")
            } else {
                "@inline(__always) func groupedSymbol(_ snapshot: Snapshot, _ child: ExactSceneNode) -> Bool { false }\n"
            });
            if !self.sidebar_lists() {
                out.push_str("struct SidebarLists {}\n");
            } else if !self.images {
                out.push_str(
                    r#"extension SessionView {
  @inline(__always) func currentImageSource(_ snapshot: Snapshot, _ id: UInt32) -> String { "" }
}
"#,
                );
            }
        } else {
            out.push_str(r#"struct GroupedLines {
  @inline(__always) func apply(_ host: SessionView, _ snapshot: Snapshot, _ touched: Set<UInt32>, _ ancestors: Set<UInt32>) {}
  @inline(__always) func retire(_ id: UInt32, _ departing: Bool) {}
}
"#);
        }
        let mut base = scroll;
        for (name, selected) in [
            ("DeleteScroll", self.delete_rows),
            ("SectionScroll", self.pinned_headers),
        ] {
            if selected {
                let _ = writeln!(out, "typealias {name}Base = {base}");
                base = name;
            }
        }
        let _ = writeln!(out, "typealias SceneScrollBase = {base}");
        if !self.pinned_headers {
            out.push_str("@inline(__always) func applySectionHeaders(_ host: SessionView, _ snapshot: Snapshot, _ owners: Set<UInt32>, _ touched: Set<UInt32>) {}\n");
        }
    }

    fn emit_fold_hooks_body(&self, out: &mut String) {
        let paint_lookup = if self.appearance {
            "host.layers[node]"
        } else {
            "nil"
        };
        let paint_layers = if self.appearance {
            "frames.compactMap { id in !replaced.contains(id) ? view.layers[id].map { (id, $0) } : nil }"
        } else {
            "[]"
        };
        let capture_layers = if self.appearance {
            "view.layers"
        } else {
            "[:]"
        };
        let height_policy = if self.transform {
            ", heightPolicy: { id in (view.snapshot?.row(id, .transform) as ExactSceneTransform?).map { ($0.transitions & 16) == 0 && ($0.transitions & 8) != 0 } ?? false }"
        } else {
            ""
        };
        let _ = write!(
            out,
            "@MainActor func prepareFoldHost(_ view: SessionView) {{ FoldHost.ensure(on: view) }}\n\
             @MainActor func sendViewportSample(_ view: SessionView, _ session: UnsafeMutableRawPointer, _ size: CGSize, _ font: Float, _ insets: ExactSafeAreaInsets, _ changed: Bool) -> Int32? {{ FoldHost.ensure(on: view).sendSample(session: session, view: view, size: size, font: font, insets: insets, changed: changed) }}\n\
             @MainActor func engineSplitColumnFrames(_ view: SessionView, activeCols: [UInt32], height: CGFloat) -> [CGRect] {{ FoldHost.columnFrames(session: view.session, activeCols: activeCols, height: height) }}\n\
             @MainActor func settleFoldDisplay(_ view: SessionView) {{ FoldHost.attached(to: view)?.settleDisplayed() }}\n\
             @MainActor func closeFoldHost(_ view: SessionView) {{ FoldHost.detach(from: view) }}\n\
             @MainActor func foldInstantFrame(_ view: SessionView, _ id: UInt32, _ object: UIView, _ target: UIView) -> Bool {{ FoldHost.attached(to: view)?.instantFrame(id, object, target) ?? false }}\n\
             @MainActor func foldFrameView(_ view: SessionView, _ id: UInt32, _ object: UIView, _ apply: () -> Void) {{ if let host = FoldHost.attached(to: view) {{ host.recordViewFrame(id, object, apply) }} else {{ apply() }} }}\n\
             @MainActor func cancelFoldAnimations(_ host: SessionView, _ layer: CALayer, verticalOnly: Bool) {{ FoldHost.attached(to: host)?.cancelFoldAnimations(on: layer, verticalOnly: verticalOnly) }}\n\
             @MainActor func cancelFoldViewAnimations(_ host: SessionView, _ view: UIView) {{ FoldHost.attached(to: host)?.cancelFoldAnimations(on: view.layer, verticalOnly: false) }}\n\
             @MainActor func cancelFoldPaintTree(_ host: SessionView, _ layer: CALayer) {{ FoldHost.attached(to: host)?.cancelPaintTree(layer) }}\n\
             @MainActor func captureFoldPaint(_ view: SessionView, enabled: Bool) {{ FoldHost.attached(to: view)?.capturePaint(for: view, enabled: enabled, views: view.views, layers: {capture_layers}) }}\n\
             @MainActor func applyFoldLayout(_ view: SessionView, enabled: Bool, frames: [UInt32], replaced: Set<UInt32>, layout: () -> Void) {{\n\
               guard let host = FoldHost.attached(to: view) else {{ return layout() }}\n\
               host.applyLayout(view, enabled: enabled, replaced: replaced, layout: layout, viewForNode: {{ view.views[$0] }}{height_policy}) {{\n\
                 {paint_layers}\n\
               }}\n\
             }}\n"
        );
        if self.gestures {
            let _ = write!(
                out,
                "@MainActor func syncFoldGestureDrag(_ session: GestureSessionHost, _ recognizer: ExactGestureBridge, height: CGFloat) {{\n\
                   guard let host = session.sessionView, let node = UInt32(exactly: recognizer.nodeId) else {{ return }}\n\
                   let active = height.isFinite && height >= 0 && (recognizer.state == .began || recognizer.state == .changed)\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: node, view: recognizer.view, active: active, paint: {paint_lookup})\n\
                 }}\n\
                 @MainActor func cancelFoldGestureHeight(_ session: GestureSessionHost, _ view: UIView, _ paint: CALayer?) {{\n\
                   guard let host = session.sessionView, let fold = FoldHost.attached(to: host) else {{ return }}\n\
                   fold.cancelFoldAnimations(on: view.layer, verticalOnly: true)\n\
                   if let paint {{ fold.cancelFoldAnimations(on: paint, verticalOnly: true) }}\n\
                 }}\n\
                 @MainActor func clearFoldGestureDrag(_ session: GestureSessionHost, _ recognizer: AnyObject) {{\n\
                   guard let host = session.sessionView else {{ return }}\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: 0, view: nil, active: false, paint: nil)\n\
                 }}\n\
                 @MainActor func syncFoldHeightDrag(_ recognizer: ExactHeightDrag, node: UInt32, view: UIView?, active: Bool) {{\n\
                   guard let host = recognizer.session?.sessionView else {{ return }}\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: node, view: view, active: active, paint: active ? {paint_lookup} : nil)\n\
                 }}\n"
            );
        }
    }

    pub(super) fn emit_viewport_hooks(&self, out: &mut String) {
        if self.fold_env {
            self.emit_fold_hooks_body(out);
        }
        if self.field && self.scroll {
            out.push_str(
                r#"@MainActor func revealEditor(_ owner: SessionView, _ scroll: UIScrollView, _ previous: CGFloat?, _ clearance: CGFloat) {
  KeyboardHost.revealCaret(in: scroll, owner: owner, previous: previous, clearance: clearance)
}
"#,
            );
        }
        if self.field || self.fold_env || self.native_views {
            if self.keyboard_geometry {
                out.push_str(
                    r#"@MainActor func prepareKeyboardHost(_ screen: ScreenController) {
  KeyboardHost.ensure(on: screen) { view in
    guard let session = view.session else { return }
    let result = exact_session_keyboard_settled(session, FoldHost.sampleKeyboardHeight(of: view))
    if result > 0 { view.take() }
    if result < 0 { view.refuse(view.sessionError()) }
  }
}
"#,
                );
            } else {
                out.push_str("@MainActor @inline(__always) func prepareKeyboardHost(_ screen: ScreenController) { KeyboardHost.ensure(on: screen) }\n");
            }
            out.push_str(
                "@MainActor @inline(__always) func recordKeyboardLayout(_ screen: ScreenController, _ base: CGRect, _ minY: CGFloat?) { KeyboardHost.recordLayout(on: screen, base: base, minY: minY)\n",
            );
            if self.owner.keyboard_tracking {
                out.push_str(
                    "  if KeyboardEdges.update(screen.view) { keyboardGuideMoved(screen) }\n",
                );
            }
            out.push_str(
                "}\n\
                 @MainActor @inline(__always) func observedKeyboardOverlap(_ host: UIView) -> CGRect? { KeyboardHost.overlapRect(in: host) }\n",
            );
        }
    }
}

pub const SCROLL_EDGE_HOOKS: &str = "\
@MainActor @inline(__always) func scrollEdgeFaceHook(_ view: SessionView, _ id: UInt32) { ScrollEdgeHost.sync(id, on: view) }\n\
@MainActor @inline(__always) func retireScrollEdgeHook(_ view: SessionView, _ id: UInt32, _ child: UIView?, _ departing: Bool) { ScrollEdgeHost.attached(to: view)?.retire(id, child, keepingDisplay: departing) }\n\
@MainActor @inline(__always) func resetRecycledScrollEdge(_ view: SessionView, _ id: UInt32, _ child: UIView) { ScrollEdgeHost.attached(to: view)?.resetRecycled(id, child) }\n\
@MainActor @inline(__always) func closeScrollEdgeHost(_ view: SessionView) { ScrollEdgeHost.detach(from: view) }\n";

pub(crate) fn attach_effect_hosts(
    plan: &exact_plan::Plan,
    canvas: bool,
    resident: bool,
    dynamic_core: bool,
    uses_transform: bool,
    sources: &mut Vec<PathBuf>,
) -> (bool, bool, bool) {
    let reloadable = resident || dynamic_core;
    if !canvas && (reloadable || exact_core_plan::uses_text_selection(plan)) {
        if reloadable || exact_core_plan::uses_selectable_paragraph(plan) {
            sources.push(crate::root().join("apple/selection/SelectableParagraph.swift"));
        }
        if reloadable || exact_core_plan::uses_selection_group(plan) {
            sources.push(crate::root().join("apple/swift/TextSelection.swift"));
            sources.push(crate::root().join("apple/swift/TextSelectionLayout.swift"));
        }
    }
    if !canvas && (reloadable || exact_core_link::plan_uses_gradient(plan)) {
        sources.push(crate::root().join("apple/gradient/NativeGradient.swift"));
        sources.push(crate::root().join("apple/gradient/UIKitGradient.swift"));
    }
    if reloadable || exact_core_link::plan_uses_border_patterns(plan) {
        sources.push(crate::root().join(BORDER_PATTERNS));
    }
    let box_shadow = !canvas && (reloadable || exact_core_link::plan_uses_box_shadow(plan));
    let transform = !canvas && (reloadable || uses_transform);
    let scroll_edge = !canvas && (reloadable || exact_core_link::plan_uses_scroll_edge(plan));
    for (enabled, path) in [
        (box_shadow, "apple/shadow/BoxShadowHost.swift"),
        (transform, "apple/transform/TransformHost.swift"),
        (transform, "apple/transform/TransitionTiming.swift"),
        (scroll_edge, "apple/scroll-edge/ScrollEdgeHost.swift"),
    ] {
        if enabled {
            sources.push(crate::root().join(path));
        }
    }
    (box_shadow, transform, scroll_edge)
}

pub(crate) fn select_menus(
    out: &mut String,
    sources: &mut Vec<PathBuf>,
    chrome: bool,
    menus: bool,
    contexts: bool,
    images: bool,
) {
    if menus {
        sources.push(crate::root().join("apple/swift/BarMenu.swift"));
        out.push_str("@MainActor @inline(__always) func settleBarSelection(_ host: SessionView, _ accepted: Bool) { BarPop.settle(host, accepted) }\n");
        out.push_str("@MainActor func menuSymbol(_ host: SessionView, _ scene: Snapshot, _ id: UInt32) -> UIImage? {\n");
        if contexts && images {
            out.push_str(
                "var ids = [id] + scene.children(id)\nreturn host.buttonSymbol(scene, &ids)?.1\n",
            );
        } else {
            out.push_str("return nil\n");
        }
        out.push_str("}\n");
    } else if chrome {
        out.push_str("@MainActor @inline(__always) func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? { nil }\n");
    }
    if menus && contexts {
        sources.push(crate::root().join("apple/swift/LinkMenu.swift"));
    } else {
        out.push_str("@inline(__always) func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n");
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod geometry_tests;
