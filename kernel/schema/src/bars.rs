//! Stateless route header and navigation bar projection rules (LLP 1115.001 D11).
//!
//! Pure `#![no_std]` (`alloc`) policy shared by `exact-kernel` and
//! `exact-core-engine` without depending on stateful `Kernel`, `StyleProps`,
//! or `PropList`.

use alloc::vec::Vec;

/// Bit-packed node facts read by the navigation bar rule, with heading level
/// stored at bit offset [`fact::LEVEL`].
pub mod fact {
    use crate::NodeType;

    /// A text whose role is `heading`.
    pub const HEADING: u32 = 1;
    /// An `input type="search"`.
    pub const SEARCH: u32 = 1 << 1;
    /// Its role is `tablist`.
    pub const TABLIST: u32 = 1 << 2;
    /// It hears `press`.
    pub const PRESS: u32 = 1 << 3;
    /// A button whose invocation opens a popover or modal dialog.
    pub const OPENS: u32 = 1 << 4;
    /// Its `id` matches the navigation root's Back control (`navigationBack`).
    pub const BACK: u32 = 1 << 5;
    /// A `header`.
    pub const HEADER: u32 = 1 << 6;
    /// Unshown: `display: none` or non-visible `visibility`.
    pub const HIDDEN: u32 = 1 << 7;
    /// A route that says `navigationBar="none"`.
    pub const NO_BAR: u32 = 1 << 8;
    /// The author wrote `appearance: none` on it (LLP 1075.003 §9.10).
    pub const AUTHORED: u32 = 1 << 9;
    /// Its role is `status`: a readout the bar shows as an unpressed item.
    pub const STATUS: u32 = 1 << 10;
    /// A `popover` or `dialog`: top-layer content excluded from the bar.
    pub const LAYER: u32 = 1 << 11;
    /// A button that says `disabled=true`.
    pub const DISABLED: u32 = 1 << 12;
    /// A site's `nav`, including one inside a menu.
    pub const NAV: u32 = 1 << 13;
    /// An `href` or `role="link"`.
    pub const LINK: u32 = 1 << 14;
    /// A plain box (`View`) that may wrap or separate bar items.
    pub const BOX: u32 = 1 << 15;
    /// Plain text that can supply a native subtitle after the heading.
    pub const PLAIN_TEXT: u32 = 1 << 16;
    /// Document metadata has no place in the route's content order.
    pub const METADATA: u32 = 1 << 17;
    /// Heading `aria-level` (1..=6) shift; 0 when unspecified (ARIA default 2).
    pub const LEVEL: u32 = 18;

    /// Borrowed node attributes needed to compute navigation bar facts without
    /// constructing `StyleProps` or `PropList`.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct BarAttrs<'a> {
        /// Node kind.
        pub node_type: Option<NodeType>,
        /// `accessibilityRole` string, if present.
        pub role: Option<&'a str>,
        /// `accessibilityHeadingLevel`, if present.
        pub heading_level: Option<i64>,
        /// `type` attribute string (e.g. `"search"`, `"button"`).
        pub control_type: Option<&'a str>,
        /// `semanticTag` string (e.g. `"header"`, `"nav"`, `"dialog"`).
        pub semantic_tag: Option<&'a str>,
        /// Whether `href` is present.
        pub has_href: bool,
        /// Whether `popover` is present.
        pub has_popover: bool,
        /// Node `id` attribute string, if present.
        pub id: Option<&'a str>,
        /// `navigationBar` string, if present.
        pub navigation_bar: Option<&'a str>,
        /// Whether `display: none`.
        pub display_none: bool,
        /// Whether `appearance: none` was explicitly authored.
        pub authored_appearance_none: bool,
        /// Whether `disabled=true`.
        pub disabled: bool,
        /// Whether the node hears `press`.
        pub press: bool,
        /// Whether the node opens a popover or modal dialog.
        pub opens: bool,
        /// Navigation root's `navigationBack` id, if any.
        pub back: Option<&'a str>,
    }

    /// Compute the bit-packed bar facts for one node from its borrowed attributes.
    pub fn from_attrs(a: BarAttrs<'_>) -> u32 {
        let heading = a.node_type == Some(NodeType::Text) && a.role == Some("heading");
        let level = match a.heading_level {
            Some(level @ 1..=6) if heading => level as u32,
            _ => 0,
        };
        [
            (a.node_type.is_some_and(NodeType::is_metadata), METADATA),
            (heading, HEADING),
            (
                a.node_type == Some(NodeType::Text) && a.role.is_none() && !a.has_href,
                PLAIN_TEXT,
            ),
            (
                a.node_type == Some(NodeType::TextInput) && a.control_type == Some("search"),
                SEARCH,
            ),
            (a.role == Some("tablist"), TABLIST),
            (a.role == Some("status"), STATUS),
            (a.semantic_tag == Some("nav"), NAV),
            (a.has_href || a.role == Some("link"), LINK),
            (a.has_popover || a.semantic_tag == Some("dialog"), LAYER),
            (a.press, PRESS),
            (a.opens, OPENS),
            (a.back.is_some() && a.id == a.back, BACK),
            (a.semantic_tag == Some("header"), HEADER),
            (a.display_none, HIDDEN),
            (a.authored_appearance_none, AUTHORED),
            (a.navigation_bar == Some("none"), NO_BAR),
            (a.node_type == Some(NodeType::View), BOX),
            (
                (a.node_type == Some(NodeType::Pressable)
                    || (a.node_type == Some(NodeType::Control)
                        && a.control_type == Some("button")))
                    && a.role == Some("button")
                    && a.disabled,
                DISABLED,
            ),
        ]
        .into_iter()
        .fold(
            level << LEVEL,
            |facts, (on, bit)| if on { facts | bit } else { facts },
        )
    }
}

/// A tree the navigation bar rule can read.
pub trait Tree {
    /// One of its nodes.
    type Node: Copy + PartialEq;
    /// The node's facts ([`fact`]).
    fn facts(&self, node: Self::Node) -> u32;
    /// Its children, in order.
    fn children(&self, node: Self::Node) -> Vec<Self::Node>;
}

/// LLP 1153 D8: a site's header holds a `nav` anywhere, or more than one
/// link outside a popover or dialog.
pub fn site_header<T: Tree>(tree: &T, header: T::Node) -> bool {
    fn holds<T: Tree>(tree: &T, node: T::Node, menu: bool, links: &mut u32) -> bool {
        tree.children(node).into_iter().any(|child| {
            let facts = tree.facts(child);
            let menu = menu || facts & fact::LAYER != 0;
            if facts & fact::LINK != 0 && !menu {
                *links += 1;
            }
            facts & fact::NAV != 0 || *links > 1 || holds(tree, child, menu, links)
        })
    }
    holds(tree, header, false, &mut 0)
}

/// A header-shaped route's header, as a bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderShape<N> {
    /// The `header`.
    pub header: N,
    /// Its one heading: the bar's title. None for a header with no heading,
    /// whose bar has no title.
    pub heading: Option<N>,
    /// The first visible text after the heading outside an item.
    pub subtitle: Option<N>,
    /// The heading's level: 1 is the screen's own title (UIKit's large
    /// title), any other an inline one; 0 with no heading.
    pub level: u32,
    /// The items before the heading, in order: its buttons and readouts
    /// (`role="status"`).
    pub leading: Vec<N>,
    /// The items after it, in order.
    pub trailing: Vec<N>,
    /// Every button of the header, the stack's Back control among them
    /// (which is in neither list where the platform's own Back stands for
    /// it). A readout is not one: nothing presses it.
    pub items: Vec<N>,
    /// Its `input type="search"`, the first.
    pub search: Option<N>,
    /// Its `tablist`, the first: the title's segments.
    pub segments: Option<N>,
    /// The pressable around the heading, which a tap on the title presses.
    pub tap: Option<N>,
}

/// What a route shows of the platform's bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    /// The route's `header`, projected: its heading the title, its buttons
    /// the items, and the platform's Back when it is pushed.
    Header = 0,
    /// The platform's Back alone, with no title: a pushed route with no
    /// bar of its own.
    Back = 1,
    /// No bar.
    Hidden = 2,
}

impl Bar {
    /// LLP 1115.000 D5.2, D5.3: the bar is decided route by route.
    pub fn of(asked_none: bool, header: bool, pushed: bool, back_button: bool) -> Bar {
        if asked_none {
            return Bar::Hidden;
        }
        if header {
            return Bar::Header;
        }
        if pushed && back_button {
            Bar::Back
        } else {
            Bar::Hidden
        }
    }
}

const UNSHOWN: u32 = fact::LAYER | fact::HIDDEN | fact::METADATA;

/// Whether any shown node under `node` is a heading.
pub fn holds_heading<T: Tree>(tree: &T, node: T::Node) -> bool {
    tree.children(node).into_iter().any(|child| {
        let facts = tree.facts(child);
        facts & UNSHOWN == 0 && (facts & fact::HEADING != 0 || holds_heading(tree, child))
    })
}

struct Walk<N> {
    headings: Vec<N>,
    subtitle: Option<N>,
    unplaced: bool,
    leading: Vec<N>,
    trailing: Vec<N>,
    items: Vec<N>,
    search: Option<N>,
    segments: Option<N>,
    tap: Option<N>,
}

impl<N: Copy + PartialEq> Walk<N> {
    fn place(&mut self, item: N) {
        match self.headings.is_empty() {
            true => self.leading.push(item),
            false => self.trailing.push(item),
        }
    }

    fn walk<T: Tree<Node = N>>(&mut self, tree: &T, node: N, back_is_platforms: bool) {
        for child in tree.children(node) {
            let facts = tree.facts(child);
            if facts & UNSHOWN != 0 {
                continue;
            }
            if facts & fact::HEADING != 0 {
                self.headings.push(child);
            } else if facts & fact::SEARCH != 0 {
                self.unplaced |= self.search.is_some();
                self.search.get_or_insert(child);
            } else if facts & fact::TABLIST != 0 {
                self.unplaced |= self.segments.is_some();
                self.segments.get_or_insert(child);
            } else if facts & (fact::PRESS | fact::OPENS) != 0
                || (facts & (fact::DISABLED | fact::LINK) != 0 && !holds_heading(tree, child))
            {
                if self.tap.is_none() && facts & fact::PRESS != 0 && holds_heading(tree, child) {
                    self.tap = Some(child);
                    self.walk(tree, child, back_is_platforms);
                    continue;
                }
                self.items.push(child);
                if back_is_platforms && facts & fact::BACK != 0 {
                    continue;
                }
                self.place(child);
            } else if facts & fact::STATUS != 0 && !holds_heading(tree, child) {
                self.place(child);
            } else {
                if !self.headings.is_empty() && facts & fact::PLAIN_TEXT != 0 {
                    self.subtitle.get_or_insert(child);
                }
                self.unplaced |= facts & fact::BOX == 0;
                self.walk(tree, child, back_is_platforms);
            }
        }
    }
}

/// The header of `route` as a bar shows it, or `None` for a route that is
/// not header-shaped.
pub fn header_shape<T: Tree>(
    tree: &T,
    route: T::Node,
    back_is_platforms: bool,
) -> Option<HeaderShape<T::Node>> {
    let (header, facts) = tree.children(route).into_iter().find_map(|node| {
        let facts = tree.facts(node);
        (facts & fact::METADATA == 0).then_some((node, facts))
    })?;
    if facts & fact::HEADER == 0 {
        return None;
    }
    let mut walk = Walk {
        headings: Vec::new(),
        subtitle: None,
        unplaced: false,
        leading: Vec::new(),
        trailing: Vec::new(),
        items: Vec::new(),
        search: None,
        segments: None,
        tap: None,
    };
    walk.walk(tree, header, back_is_platforms);
    let (heading, level) = match walk.headings[..] {
        [heading] => match tree.facts(heading) >> fact::LEVEL {
            level @ 1..=6 => (Some(heading), level),
            _ => (Some(heading), 2),
        },
        [] if !walk.unplaced
            && (!walk.items.is_empty()
                || !walk.leading.is_empty()
                || walk.search.is_some()
                || walk.segments.is_some()) =>
        {
            let (back, rest): (Vec<T::Node>, Vec<T::Node>) = core::mem::take(&mut walk.leading)
                .into_iter()
                .partition(|item| tree.facts(*item) & fact::BACK != 0);
            walk.leading = back;
            walk.trailing.splice(0..0, rest);
            (None, 0)
        }
        _ => return None,
    };
    Some(HeaderShape {
        header,
        heading,
        subtitle: walk.subtitle,
        level,
        leading: walk.leading,
        trailing: walk.trailing,
        items: walk.items,
        search: walk.search,
        segments: walk.segments,
        tap: walk.tap,
    })
}

/// The header a route's bar is projected from in the app: its shape
/// ([`header_shape`]) unless `navigationBar="none"`, hidden, `appearance: none`,
/// or top-layer.
pub fn header_bar<T: Tree>(
    tree: &T,
    route: T::Node,
    back_is_platforms: bool,
) -> Option<HeaderShape<T::Node>> {
    if tree.facts(route) & fact::NO_BAR != 0 {
        return None;
    }
    header_shape(tree, route, back_is_platforms).filter(|shape| {
        tree.facts(shape.header) & (fact::HIDDEN | fact::AUTHORED | fact::LAYER) == 0
    })
}

/// Whether a `rel` value holds `token`: HTML's set of space-separated
/// tokens, compared ASCII case-insensitively.
pub fn rel_has(rel: &str, token: &str) -> bool {
    rel.split(|c: char| c.is_ascii_whitespace())
        .any(|t| t.eq_ignore_ascii_case(token))
}

/// The live-time formats accepted by `<time format="...">` (LLP 1126 D6).
pub const TIME_FORMATS: &[&str] = &[
    "relative",
    "timer",
    "countdown",
    "date-short",
    "date-medium",
    "date-long",
    "date-full",
    "time-short",
    "time-medium",
];

/// Whether a grouped list row authored box styles that require its own box.
pub fn authored_row_box(written: crate::StyleMask, column: bool) -> bool {
    [
        crate::StyleId::Height,
        crate::StyleId::BackgroundColor,
        crate::StyleId::BorderRadiusTopLeft,
        crate::StyleId::BorderRadiusTopRight,
        crate::StyleId::BorderRadiusBottomLeft,
        crate::StyleId::BorderRadiusBottomRight,
    ]
    .iter()
    .any(|&id| written.has(id))
        || column
            && (written.has(crate::StyleId::AlignItems)
                || written.has(crate::StyleId::JustifyContent))
}

/// A nested subtitle column's minimum height also needs its own views.
pub fn authored_subtitle_box(written: crate::StyleMask) -> bool {
    authored_row_box(written, true) || written.has(crate::StyleId::MinHeight)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeType;
    use alloc::vec;

    struct StaticTree {
        facts: Vec<u32>,
        children: Vec<Vec<usize>>,
    }

    impl StaticTree {
        fn new() -> Self {
            Self {
                facts: Vec::new(),
                children: Vec::new(),
            }
        }

        fn add(&mut self, attrs: fact::BarAttrs<'_>, children: Vec<usize>) -> usize {
            let id = self.facts.len();
            self.facts.push(fact::from_attrs(attrs));
            self.children.push(children);
            id
        }
    }

    impl Tree for StaticTree {
        type Node = usize;
        fn facts(&self, node: usize) -> u32 {
            self.facts[node]
        }
        fn children(&self, node: usize) -> Vec<usize> {
            self.children[node].clone()
        }
    }

    fn heading(level: i64) -> fact::BarAttrs<'static> {
        fact::BarAttrs {
            node_type: Some(NodeType::Text),
            role: Some("heading"),
            heading_level: Some(level),
            ..Default::default()
        }
    }

    fn link() -> fact::BarAttrs<'static> {
        fact::BarAttrs {
            node_type: Some(NodeType::Pressable),
            role: Some("link"),
            has_href: true,
            ..Default::default()
        }
    }

    fn button() -> fact::BarAttrs<'static> {
        fact::BarAttrs {
            node_type: Some(NodeType::Pressable),
            role: Some("button"),
            press: true,
            ..Default::default()
        }
    }

    fn header_attrs() -> fact::BarAttrs<'static> {
        fact::BarAttrs {
            node_type: Some(NodeType::View),
            semantic_tag: Some("header"),
            ..Default::default()
        }
    }

    fn view_attrs() -> fact::BarAttrs<'static> {
        fact::BarAttrs {
            node_type: Some(NodeType::View),
            ..Default::default()
        }
    }

    #[test]
    fn header_places_leading_trailing_and_grouped_links_with_buttons() {
        let mut t = StaticTree::new();
        let lead = t.add(link(), vec![]);
        let title = t.add(heading(2), vec![]);
        let act = t.add(button(), vec![]);
        let trail = t.add(link(), vec![]);
        let hidden = t.add(
            fact::BarAttrs {
                display_none: true,
                ..link()
            },
            vec![],
        );
        let group = t.add(view_attrs(), vec![act, trail, hidden]);
        let hdr = t.add(header_attrs(), vec![lead, title, group]);
        let route = t.add(view_attrs(), vec![hdr]);

        let shape = header_bar(&t, route, false).expect("header bar");
        assert_eq!(shape.heading, Some(title));
        assert_eq!(shape.level, 2);
        assert_eq!(shape.leading, vec![lead]);
        assert_eq!(shape.trailing, vec![act, trail]);
        assert_eq!(shape.items, vec![lead, act, trail]);
        assert_eq!(shape.subtitle, None);
    }

    #[test]
    fn header_link_does_not_leak_child_text_as_subtitle() {
        let mut t = StaticTree::new();
        let title = t.add(heading(2), vec![]);
        let label = t.add(
            fact::BarAttrs {
                node_type: Some(NodeType::Text),
                ..Default::default()
            },
            vec![],
        );
        let add = t.add(link(), vec![label]);
        let hdr = t.add(header_attrs(), vec![title, add]);
        let route = t.add(view_attrs(), vec![hdr]);

        let shape = header_bar(&t, route, false).expect("header bar");
        assert_eq!(shape.heading, Some(title));
        assert_eq!(shape.trailing, vec![add]);
        assert_eq!(shape.subtitle, None);
    }

    #[test]
    fn header_link_wrapping_heading_preserves_heading_and_avoids_duplicate_item() {
        let mut t = StaticTree::new();
        let title = t.add(heading(1), vec![]);
        let wrap = t.add(link(), vec![title]);
        let trail = t.add(link(), vec![]);
        let hdr = t.add(header_attrs(), vec![wrap, trail]);
        let route = t.add(view_attrs(), vec![hdr]);

        let shape = header_bar(&t, route, false).expect("header bar");
        assert_eq!(shape.heading, Some(title));
        assert_eq!(shape.level, 1);
        assert!(shape.leading.is_empty());
        assert_eq!(shape.trailing, vec![trail]);
        assert_eq!(shape.items, vec![trail]);
        assert_eq!(shape.tap, None);
    }

    #[test]
    fn header_link_with_back_id_yields_to_platform_back_when_pushed() {
        let mut t = StaticTree::new();
        let back = t.add(
            fact::BarAttrs {
                id: Some("back"),
                back: Some("back"),
                ..link()
            },
            vec![],
        );
        let title = t.add(heading(2), vec![]);
        let trail = t.add(link(), vec![]);
        let hdr = t.add(header_attrs(), vec![back, title, trail]);
        let route = t.add(view_attrs(), vec![hdr]);

        let pushed = header_bar(&t, route, true).expect("pushed header bar");
        assert!(pushed.leading.is_empty());
        assert_eq!(pushed.trailing, vec![trail]);
        assert_eq!(pushed.items, vec![back, trail]);

        let root = header_bar(&t, route, false).expect("root header bar");
        assert_eq!(root.leading, vec![back]);
        assert_eq!(root.trailing, vec![trail]);
    }

    #[test]
    fn untitled_header_with_only_a_link_projects_as_trailing_item() {
        let mut t = StaticTree::new();
        let add = t.add(link(), vec![]);
        let hdr = t.add(header_attrs(), vec![add]);
        let route = t.add(view_attrs(), vec![hdr]);

        let shape = header_bar(&t, route, false).expect("untitled header bar");
        assert_eq!(shape.heading, None);
        assert_eq!(shape.level, 0);
        assert!(shape.leading.is_empty());
        assert_eq!(shape.trailing, vec![add]);
        assert_eq!(shape.items, vec![add]);
    }
}
