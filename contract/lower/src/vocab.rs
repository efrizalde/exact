//! What the compiler admits, listed from its own lookups (LLP 1086 D3).
//!
//! `tags.rs`'s `tag`, `attr`, `renamed` and `html_tag` are `match`
//! expressions with no table to iterate; `build.rs` scans their arms'
//! patterns into candidates, and this module keeps the ones the live lookup
//! admits, so the list cannot claim a name the compiler refuses. The style
//! names are a table, `style_names::STYLE_NAMES` (LLP 1081 D8), read whole. The rules
//! no lookup lists (the `head` fields, the attributes admitted only on some
//! tags, compile-time attributes, the two open sets) are named here beside them.

use crate::tags::{self, AttrTarget, Tag};
use contract_syntax::{Attr, Expr, Span};
use exact_kernel_style::{PropId, StyleCodec, StyleId};

/// A prop's literal value grammar, shared by its refusal and `contract vocab`.
pub fn accepts(prop: PropId) -> Option<&'static str> {
    match prop {
        PropId::LiftInset => Some("inset(<px>) with an optional round <px> radius"),
        PropId::LiftBackground => Some("auto, transparent, or an Exact background or grouped background role"),
        PropId::DropAccept => Some("one literal x-exact/<name> with a drop action"),
        PropId::DropReject => Some("a list of local item ids excluded by dropAccept"),
        PropId::NavigationDetent => Some("space-separated large, medium, finite positive point heights, or percentages of the sheet's maximum height above 0% and at most 100%; fit-content alone or as fit-content large; otherwise ascending, point heights and percentages (or medium) not mixed, large last"),
        PropId::Target => Some("empty, _blank, _self, _parent or _top (HTML's keywords, in any case), or a window's name, which does not start with _ and is not window-<n> (the agent's label for a window without a name)"),
        PropId::ParagraphDirs => Some("ltr, rtl or auto, HTML's dir words: written, one word for every line; bound, one per source line in order, separated by white space, a line past the last word taking the last"),
        _ => None,
    }
}

/// Host support shared by the text and JSON vocabulary entries.
pub fn host_note(name: &str) -> Option<&'static str> {
    match name {
        "intersect" | "intersect-margin" => Some(
            "The web and macOS deliver `intersect`. Use it on a virtualized row or a keyed marker as in `contract vocab responsive-columns`. IntersectionObserver reports on mount and on entry or exit at threshold 0, relative to the nearest scroller or the viewport. The optional final IntersectionObserverEntry has isIntersecting (bool) and intersectionRatio (number). `intersect-margin` sets rootMargin with one to four literal px or % lengths and defaults to 0px. For paging on iOS, put `reachend=` on a `list virtualized=true` with one direct keyed `for`. Use `scroll=` for offsets.",
        ),
        "wakelock" => Some(
            r#""screen" requests an awake display while the element is mounted and displayed on a visible route. An ancestor with `display: none`, a closed `dialog` or a route a stack keeps under its top hides it; a sheet over its route does not. "none" withdraws the request. Standalone UIKit apps and Android keep the display awake while a foreground window's session holds a request. In standalone AppKit apps, a visible window counts even when another app has focus. Hiding, fully covering or miniaturizing the window withdraws its contribution. Tests read the session request with `expect wakelock held` or `expect wakelock released`. The web refuses this property at target admission (LLP 1172.008.001)."#,
        ),
        "orientationlock" => Some(
            r#"A request can narrow the manifest's `orientation`. Contract accepts "portrait", "landscape", their "-primary" and "-secondary" forms, "natural", "any", "current" and "none". A literal outside the manifest's allowed orientations or a lock written inside a dialog or popover fails the bake. UIKit and Android refuse this property at target admission (LLP 1172.008.001)."#,
        ),
        _ => None,
    }
}

pub use exact_kernel_style::detents::{detent_out_of_order, detent_word};

include!(concat!(env!("OUT_DIR"), "/vocab.rs"));

/// An attribute consumed before the tag/attribute lookup, with no runtime row of its own.
pub struct CompileAttr {
    /// The spelling on an element.
    pub name: &'static str,
    /// The authored value grammar, with an example.
    pub accepts: &'static str,
    /// Where the attribute applies.
    pub only: &'static str,
    /// Its effect and restrictions beyond the value grammar.
    pub note: &'static str,
}

/// Attributes that affect expansion or the compiler's default sheet.
pub const COMPILE_ATTRS: &[CompileAttr] = &[
    CompileAttr {
        name: "class",
        accepts: "a style name: `class=Card`, or `class=(cond ? A : B)`",
        only: "an element",
        note: "Names a `style` in this file. Its rows apply before the node's own attributes; the node's own attributes win within each state layer.",
    },
    CompileAttr {
        name: contract_syntax::anatomy::PART,
        accepts: "a non-empty string literal: `part=\"surface\"`",
        only: "an element of the component's own view",
        note: "Names a part declared in the component's `parts` section, with one node per part. The part's groups constrain the rows its classes bring; native controls take the control group alone. No part attribute reaches the runtime plan.",
    },
    CompileAttr {
        name: crate::grouped::CARD_INSET,
        accepts: "a nonnegative number literal such as `cardInset=8`",
        only: "a list with `listStyle=\"inset-grouped\"` or `listStyle=\"grouped\"`",
        note: "Sets both side margins of inset-grouped cards. Omit it for automatic margins or use zero to put the cards at the list's content edges. The grouped style keeps its platform margins.",
    },
    CompileAttr {
        name: crate::row_look::ROW_LOOK,
        accepts: "`-exact-row-look=\"platform\"`",
        only: "an element; takes effect when it is a grouped list's row",
        note: "Yields background, border, padding and box-shadow rows to the grouped list's platform row. Elsewhere the element keeps its own look.",
    },
];

/// An attribute consumed before the ordinary lookup, if this name is one.
pub fn compile_attr(name: &str) -> Option<&'static CompileAttr> {
    COMPILE_ATTRS.iter().find(|a| a.name == name)
}

/// Attributes restricted by tag or collection shape; the `head` fields
/// are [`tags::HEAD_FIELDS`].
pub const CONTEXTUAL: &[(&str, &str)] = &[
    ("keyboardgeometrychange", "the root `main`"),
    ("datetime", "`time`"),
    ("format", "`time`"),
    ("start", "`progress` with `end`"),
    ("end", "`progress` with `start`"),
    ("sandbox", "`iframe`"),
    ("src", "`iframe` or `video`"),
    ("load", "`iframe`, `image` or a native module"),
    ("message", "`iframe`, `canvas` or a native module"),
    ("document", "`scroll`"),
    // @ref LLP 1115.000 D5.5 — `nodes.rs` refuses it elsewhere.
    (
        "historyswipe",
        "the navigation root (the first root, with `navigationKey`); a `HistorySwipeEvent` for each step of the history swipe macOS tracks, nothing on other hosts",
    ),
    (
        "reachstart",
        "`list virtualized=true` with one direct `for`",
    ),
    ("reachend", "`list virtualized=true` with one direct `for`"),
    ("text-transform", "any tag but `input` and `textarea`"),
    (
        "transform",
        "SVG elements, including `svg` and SVG `text`, with the whole property; a box takes a `translate`, `rotate`, `scale` list in that order, which lowers to those rows",
    ),
    (
        "selectionchange",
        "`text`, plain text `input` or `textarea`",
    ),
    ("beforeinput", "plain text `input` or `textarea`"),
    ("name", "`input type=\"radio\"` or `iframe`"),
    ("markup", "`text` or `textarea`"),
    ("-exact-lift-shape", "a draggable link"),
    ("-exact-lift-background", "a draggable link"),
    ("draggable", "`link` with `href` and `dataTransfer`"),
    ("dataTransfer", "`link` with `href` and `draggable`"),
    ("dragstart", "a draggable `link` with `dataTransfer`"),
    ("dragend", "a draggable `link` with `dataTransfer`"),
    // @ref LLP 1098 D1, D2 — the media session's, `media::check_session`.
    ("metadata", "`audio` or `video`"),
    ("seekbackward", "an `audio` or `video` with `metadata=`"),
    ("seekforward", "an `audio` or `video` with `metadata=`"),
    ("seekto", "an `audio` or `video` with `metadata=`"),
    ("previoustrack", "an `audio` or `video` with `metadata=`"),
    ("nexttrack", "an `audio` or `video` with `metadata=`"),
    ("stop", "an `audio` or `video` with `metadata=`"),
    (
        "seekbackwardOffset",
        "an `audio` or `video` with `metadata=`",
    ),
    (
        "seekforwardOffset",
        "an `audio` or `video` with `metadata=`",
    ),
    // @ref LLP 1020.002 D1, D2, D5, D6, D7, D9, §9 — a browser shell's (`frames.rs`).
    // @ref LLP 1153 D7 — a table cell's (`tables::check`).
    ("colspan", "`th` or `td`, a whole number from 1 to 1000"),
    ("rowspan", "`th` or `td`, a whole number from 0 (the rest of its row group) to 65534"),
    ("scope", "`th`: \"col\" or \"row\""),
    ("partition", "`iframe`"),
    ("zoom", "`iframe`"),
    ("currententrychange", "`iframe`"),
    ("navigatesuccess", "`iframe`"),
    ("navigateerror", "`iframe`"),
    ("newwindow", "`iframe`"),
    ("download", "`iframe`"),
    ("capture", "`iframe`"),
    ("userpromptopened", "`iframe`"),
    ("apple.allowsBackForwardNavigationGestures", "`iframe`"),
    ("apple.allowsMagnification", "`iframe`"),
    ("apple.inactiveSchedulingPolicy", "`iframe`"),
];

/// The compiler and target emitters share the collection-edge refusal.
pub fn collection_edge_refusal(event: &str) -> String {
    format!("`{event}` belongs to a virtualized list (LLP 1010). Write `list virtualized=true` with one direct keyed `for`. Only a non-empty collection reports edges. A plain list lays out all its children and has no collection window. For a plain feed or masonry on the web or macOS, place an `intersect=` marker after the columns as in `contract vocab responsive-columns`.\nview intersect=loadMore intersect-margin=\"0px 0px 800px 0px\"\n  height=1")
}

/// What `transform` is on a box (LLP 1055.000 D5), printed by `contract
/// vocab` and, with a clause naming the value's own fault, as the refusal.
pub const BOX_TRANSFORM_REFUSAL: &str = "`transform` on a box is the individual `translate`, `rotate` and `scale` properties: a value made of those functions, each at most once, in that order (CSS applies the rows translate, then rotate, then scale: CSS Transforms 2 §6.1) lowers to the rows it equals, so `transform=\"translate(0px, 25px)\"` is `translate=\"0px 25px\"`, `transform=\"scale(0.8)\"` is `scale=0.8`, and `transform=\"translate(10px) rotate(45deg) scale(1.5)\"` is all three; `none` is no row. The rest of the property is deferred on a box (LLP 1055.000 D5) and accepted only on SVG elements: `matrix`, a skew, a per-axis or 3D scale, a 3D function, a function repeated, functions in another order (`scale(2) translate(10px)` is not `translate(10px) scale(2)`), and a bound string the compiler cannot read";

/// What a button with no `buttonStyle` is on each host (LLP 1115.000 D15,
/// D14.5), in one sentence for both places that print it. The hosts hold the
/// defaults themselves: `ButtonFace.unsaid` on Apple's, `bordered` wherever
/// another host reads the prop.
macro_rules! button_default {
    () => {
        "with no `buttonStyle` a button is the platform's default: plain tinted text on iOS (as `UIButton(type: .system)` and `Button` are), a push button on macOS, bordered on the web (a bare text button there reads as unstyled)"
    };
}

/// Printed under `contract vocab buttonStyle`.
pub const BUTTON_DEFAULT_NOTE: &str = button_default!();

/// What a tag means beyond its node, where the hosts make more of it than
/// the web: `contract vocab <tag>` prints it under the tag.
pub const TAG_NOTES: &[(&str, &str)] = &[
    (
        "iframe",
        "Publish a web preview with an absolute HTTPS or loopback HTTP src, a title and a literal sandbox. Set web_previews.origin in app.json for a bound URL or allow-same-origin. With allow-scripts and allow-same-origin, the preview receives an exact-preview-connect message and replies through its transferred port. A partition needs a native browser host.",
    ),
    ("time", "HTML time: `datetime` is an instant in epoch milliseconds from a source's numeric field, e.g. `datetime=event.at`. Parse date strings in the data module. For the current instant, use `datetime=(wall.epochAtZero + performanceNow())`, where `wall` is an `exactTime()` resource (see `contract vocab date`). `format` is a literal named presentation: relative, timer, countdown, date-short, date-medium (default), date-long, date-full, time-short or time-medium. The platform formats it in the viewer locale and time zone. Relative time advances on minute boundaries; timer and countdown advance each second on the runner clock, with no app task. Apple timers use the platform's unpadded first field (`0:05`, `1:00:00`). A timer counts away from either side of its instant; countdown stops at zero. On snapshots, timer uses `Text(date, style: .timer)`, countdown uses `Text(timerInterval: entryDate...instant, countsDown: true)` to stop at zero, and calendar formats draw the kernel’s formatted string without ticking. Children are fallback content when the host cannot format the instant. A standalone live time reserves its box at its font: two localized units for relative time, one extra hour digit for timer, and the first displayed shape for countdown. An inline time among other runs in a text reflows as on the web. Ticking formats use tabular digits by default."),
    ("head", "The document's metadata; it draws nothing. `title` is the whole document title (the app's name is not added to it), `description` the description meta, `image` the share image (og:image), `canonical` the canonical URL, `robots` the robots meta. A rendered page writes them as HTML with the OpenGraph and Twitter tags, `canonical` and `image` absolute against the manifest's `app.origin`. `status` is a literal 404, 410 or 503: a rendered page's HTTP status (a location the router sends to its notfound route is 404 unless its head says 410). `edited=true` says the document has unsaved changes. Put a head anywhere in a route's view, under an `if`, its fields bound or templates (head title=`${p.name} | Pokédex`): the innermost head of the shown route wins, field by field, and a covered route's head does not count. docs/contract-for-humans.md"),
    ("scroll", "A box whose content scrolls inside its bound: give it one (a `height`, or `flex=1 min-height=0` in a flex column that has one). In a route it is the navigation bar's scroller (`navigationScroll` on the route names another by its `id`). `scroll document` (or `document=(expr)`) makes it the web page's own scroll: the page scrolls, not the box, so the mobile browser's toolbar collapses and `#id` anchors, printing and scroll restoration work. A website's pages each use one; in a stack that keeps its routes mounted (`for e in stack(nav)`), each route keeps its own place in the page's scroll. Natively it scrolls as without `document`. docs/patterns/site/app.contract"),
    ("section", "In a `list`, a group of rows. In a grouped list (`listStyle=\"inset-grouped\"`) a `header` child holding one `text` is the section's title, drawn in the list's header style, and a `footer` child holding one `text` the note under its rows: `section` / `header` / `text \"Results\"`, then its `row`s, then `footer` / `text \"Tap an option to vote.\"`. A `header` in a section is never the navigation bar. Its `box-shadow` belongs to the card around its rows, with the platform's corners, excluding its header and footer; a section without a card takes no shadow. Outside a list it is HTML's section. docs/recipes/grouped-form.md"),
    ("progress", "HTML progress: `value` and optional `max` (1 by default) make a determinate bar; with neither it is the platform activity indicator. `start` and `end` instead name epoch millisecond instants: the runner advances the bar from 0 to 1 over that interval, clamps before and after it, and executes no app task. Write both, with end after start; do not combine them with value or max. It remains a native control with no children; name it with aria-label."),
    // @ref LLP 1153 D7
    ("table", "HTML table: a `table` holds an optional `caption`, then `thead`, `tbody` and `tfoot` row groups or `tr`s directly (each run of which is a `tbody` of its own, as HTML's parser makes it); a `tr` holds `th` (a header cell, bold and centred; `scope=\"col\"` or `\"row\"`, and `aria-sort` on a sortable column's) and `td` cells, each with `colspan` and `rowspan` (`rowspan=0` is the rest of its row group). Rows and cells may come from a `for`. On the web these are the elements themselves, laid out by the browser's table algorithm. On iOS, macOS, Linux and Android the kernel places the cells as HTML's table algorithm does and lays them out as a grid of `auto` columns, the table as wide as its columns. Where columns share width (a span wider than the columns it covers, a table narrower than its content) a grid shares it equally and the browser in proportion to the columns' widths, so unequal columns can differ from the web's by a few points (LLP 1153 D7.3). macOS, Linux and Windows expose the table, its rows and its cells by their roles; iOS announces the table as a data table, its rows and cells with no role of their own. docs/contract-for-humans.md"),
    ("dl", "HTML description list: groups of one or more `dt` (the terms) then one or more `dd` (their descriptions). Laid out as HTML's UA sheet lays it out on every host: each a block, a `dd` indented 40px at its start, the list 1em from what is above and below it."),
    (
        "header",
        // @ref LLP 1116.003 D2.2, LLP 1115.000 D5.2, D5.3 —
        // NavigationBarIOS.swift's `HeaderShape`, `NavigationRules.bar`;
        // LLP 1153 D8, the web's site header (navigation.js `siteHeader`).
        "on iOS a route's `header` is its navigation bar when it is the route's first child after any `head` metadata, is shown, and holds exactly one heading (`text role=\"heading\"`), whatever the stack's other routes have. The heading is the title, large at `aria-level=1`, else inline; buttons that press, open a popover, show a dialog (`commandfor` with `command=\"show-modal\"`, pressing nothing else) or say `disabled=true` (dimmed, as UIKit's), and `link`s (dimmed when `disabled=true` or `href` is empty), are the bar's items, leading before the heading and trailing after it (on iOS 26 and later neighbours share one glass capsule; `buttonStyle=\"glass\"` gives an item its own); the first text after the heading is the subtitle; a readout (`role=\"status\"`, which nothing presses: a dot and a monospaced \"Clock\" beside the title) is an item placed as a button is, its custom view drawn as written (its fonts, colours and dot) and read by VoiceOver as static text; one `input type=\"search\"` is the bar's search field and one `role=\"tablist\"` its segmented title; the root's `navigationBack` control is the system Back button. The rest of the header is hidden (warning `lower-header-unplaced`). A header with no heading is the bar with no title when the bar places all of it (buttons, links, readouts, a search field, a tablist, and plain boxes around or between them): its buttons and links trail, and the root's `navigationBack` control leads. A header with no heading that holds anything else (a text, a picture), or with two headings, is no bar and is drawn in the page as written (warning `lower-header-no-bar`), and so is one a box down from the route, such as a screen component's root `column` holding it inside the route column that uses it: put `navigationKey` on that root (warning `lower-header-nested`). A heading header at the head of an app with no navigation route (a keyed screen inside a keyed navigation root) stays in the page on iOS: add a navigation root holding a separately keyed screen whose first child is the header, or give the header `appearance=\"none\"` to keep it drawn as written (warning `lower-header-routeless`). A pushed route with no bar of its own (no header, or one that is no bar) still gets a bar holding the system Back button alone, with no title; a stack's first route with none has no bar. A route that draws its own chrome says `navigationBar=\"none\"`: no bar, and the edge swipe still goes back. A route whose scroller starts with a full-bleed picture says `navigationBar=\"transparent\"`: the bar as before, drawn clear at the top of the scroller, whose content starts under it as under a fixed transparent header on the web, with the bar's material coming as the content scrolls; without either, a `navigationBack` control drawn in a pushed route's page is a second Back under the bar's (warning `lower-back-twice`). On the Mac the same header is the window's title bar and toolbar (LLP 1115.002 D2): the heading is the window's title, with no large title; the buttons and links are toolbar items, one whose popover is a menu a menu item; a `role=\"tablist\"` of text tabs is the centred segments; the search input is the toolbar's search field. There a header holding anything a toolbar has no place for (a picture, a second text, a readout, a pressable title, a button drawn as a box) is drawn in the page as written, whole. On the web a route's header is the app bar, sticky at the top of the page (docs/recipes/web-look.md); one holding a `nav`, a popover's too, or more than one `link` outside a menu (a `popover` or `dialog`, whose links are its button's) is a site's header and is drawn as written with no bar, as is any that says `appearance=\"none\"`, which is how to write a site's header. docs/recipes/navigation-stack.md",
    ),
    (
        "button",
        // @ref LLP 1115.000 D15 — the default, then what an author says in its place.
        concat!(
            button_default!(),
            ". Say what the action is and leave the look: `buttonStyle=\"filled\"` on the screen's main action (Save, Add, Send), `\"bordered\"` on one that must read as a button, nothing on a secondary or inline one (Cancel, Edit, an empty state's), and `destructive=true` on one that deletes, which iOS draws in the system red. In a `header` it is a bar item, in a `dialog role=\"alertdialog\"` an alert's action, and as a grouped `list`'s row a cell: each the platform's already. A background, border or radius of your own makes it your box, the same on every host (`contract vocab appearance`)"
        ),
    ),
];

/// A tag's note, if it has one ([`TAG_NOTES`]).
pub fn tag_note(name: &str) -> Option<&'static str> {
    TAG_NOTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, note)| *note)
}

/// A link offer binds these public field names to private kernel columns.
pub const TRANSFER_FIELDS: [(&str, PropId); 7] = [
    ("text", PropId::TransferText),
    ("html", PropId::TransferHtml),
    ("type", PropId::TransferType),
    ("data", PropId::TransferData),
    ("pictures", PropId::TransferPictures),
    ("files", PropId::TransferFiles),
    ("names", PropId::TransferNames),
];

/// The open set of tags: app modules and declared package views.
pub const MODULE_NOTE: &str = concat!(
    "a hyphenated tag (`map-view`) is a native module, admitted by app.json's `modules` ",
    "or a direct dependency's exact.json `views`; an app module's other attributes are its props; ",
    "a package view accepts only its declared props and events besides standard box attributes ",
    "and the nine common events press, change, hover, focus, blur, keydown, submit, load and message",
);

/// The open set of attributes: `data-*`.
pub const DATA_NOTE: &str = "`data-<word>` is the app's own word on any element, admitted when app.json's `data` declares the word";

fn sorted(names: &[&'static str]) -> Vec<&'static str> {
    let mut names = names.to_vec();
    names.sort_unstable();
    names.dedup();
    names
}

/// Tags handled by [`tags::tag`], by name; the parser expands headings before this lookup.
pub fn tags() -> Vec<(&'static str, Tag)> {
    sorted(TAG_CANDIDATES)
        .into_iter()
        .filter_map(|n| tags::tag(n).map(|t| (n, t)))
        .collect()
}

/// Attributes handled by [`tags::attr`]: its scanned arms and the style
/// names (`style_names::STYLE_NAMES`, LLP 1081 D8). Attributes consumed
/// earlier are [`COMPILE_ATTRS`].
pub fn attrs() -> Vec<(&'static str, AttrTarget)> {
    attrs_ref().to_vec()
}

pub(crate) fn attrs_ref() -> &'static [(&'static str, AttrTarget)] {
    static ATTRS: std::sync::OnceLock<Vec<(&'static str, AttrTarget)>> = std::sync::OnceLock::new();
    ATTRS.get_or_init(|| {
        // A part's declaration (`::placeholder color`) is no attribute to write:
        // `contract vocab ::placeholder` describes the block. Nor is lowering's
        // own row for `:active`'s `opacity` (LLP 1121 D8).
        let styles: Vec<&'static str> = crate::style_names::STYLE_NAMES
            .iter()
            .map(|(n, ..)| *n)
            .filter(|n| !n.starts_with("::") && *n != crate::states::PRESS_OPACITY_TO)
            .collect();
        sorted(&[ATTR_CANDIDATES, &styles].concat())
            .into_iter()
            .filter(|n| *n != "alertPart")
            .filter_map(|n| tags::attr(n).map(|t| (n, t)))
            .collect()
    })
}

/// The CSS longhand attribute name for a single style row id, cached from the
/// immutable vocabulary table.
pub(crate) fn style_longhand(id: StyleId) -> Option<&'static str> {
    attrs_ref().iter().find_map(|(name, target)| {
        matches!(target, AttrTarget::Styles(ids) if ids == &[id]).then_some(*name)
    })
}

/// Every old spelling with the name it became.
pub fn renamed() -> Vec<(&'static str, &'static str)> {
    sorted(RENAMED_CANDIDATES)
        .into_iter()
        .filter_map(|n| tags::renamed(n).map(|t| (n, t)))
        .collect()
}

/// Every HTML element Contract spells differently, with what to write.
pub fn html_tags() -> Vec<(&'static str, &'static str)> {
    sorted(HTML_CANDIDATES)
        .into_iter()
        .filter_map(|n| tags::html_tag(n).map(|t| (n, t)))
        .collect()
}

/// The longhand rows a CSS shorthand attribute (`border`, `border-top`, …,
/// `text-decoration`) sets, in the order it lowers them.
pub fn shorthand_rows(name: &str) -> &'static [StyleId] {
    crate::shorthands::rows(name)
}

/// An enum row's keywords an author may write: the schema's, less its
/// `refused` (LLP 1043.000 §3 D1).
pub fn authored_names(row: StyleId) -> Vec<&'static str> {
    let refused = row.refused_enum_names();
    row.enum_names()
        .iter()
        .copied()
        .filter(|n| !refused.contains(n))
        .collect()
}

/// A style row's wire codec, by the schema's spelling (`dimension`,
/// `colorValue`, `enum`).
pub fn codec(row: StyleId) -> String {
    let name = format!("{:?}", row.codec());
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_ascii_lowercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// What a `transition` names (`transition-property`, LLP 1002): `all`,
/// `border-color`, and each property the engine moves, a path's `d` among
/// them (LLP 1055.000 D15).
pub fn transition_properties() -> Vec<&'static str> {
    use exact_motion::Property;
    let mut names = vec!["all", "border-color"];
    names.extend(
        Property::ALL
            .into_iter()
            .chain([Property::D])
            .filter(|p| *p != Property::ShadowColor)
            .map(|p| p.name()),
    );
    names
}

/// What a native host does with a style row other than draw it as written
/// (LLP 1159.000 D2): the schema's `hosts` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleHost {
    /// `ios`, `macos`, `linux`, `windows` or `android`.
    pub host: &'static str,
    /// `box` (an element outside an `svg`) or `svg` where the entry is
    /// limited to one.
    pub on: Option<&'static str>,
    /// Not drawn at all, the node as if the row were unset; else drawn
    /// differently, as `why` says.
    pub none: bool,
    /// The sentence an author reads.
    pub why: &'static str,
}

/// A style row's entries in the `hosts` column, in the schema's order. None
/// means no gap is recorded, which is not a measurement.
pub fn style_hosts(row: StyleId) -> Vec<StyleHost> {
    STYLE_HOSTS
        .iter()
        .filter(|(field, ..)| *field == row.name())
        .map(|&(_, host, on, none, why)| StyleHost {
            host,
            on: (!on.is_empty()).then_some(on),
            none,
            why,
        })
        .collect()
}

/// A style row's default as the schema writes it, if it declares one; a
/// colour's zero is `transparent`.
pub fn default(row: StyleId) -> Option<&'static str> {
    let default = STYLE_DEFAULTS
        .iter()
        .find(|(field, _)| *field == row.name())
        .map(|(_, default)| *default)?;
    // An unset pressed colour paints nothing over the node's own (LLP 1061 D7).
    if matches!(row, StyleId::PressBackgroundColor | StyleId::PressColor) {
        return Some("none (the node's own)");
    }
    // Wire `auto` is authored `none` (CSS Sizing 4 `contain-intrinsic-height`).
    if row == StyleId::ContainIntrinsicHeight {
        return Some("none");
    }
    let colour = matches!(row.codec(), StyleCodec::ColorValue);
    Some(if colour && default == "0" {
        "transparent"
    } else {
        default
    })
}

/// Whether a style row takes a colour role by name (`-exact-label`, `Canvas`): the colour codecs that read one.
pub fn takes_roles(row: StyleId) -> bool {
    matches!(
        row.codec(),
        StyleCodec::ColorValue | StyleCodec::KeywordColor
    )
}

/// The colour roles the schema's table gives, as written: Exact's (`-exact-<name>`, listed by `<name>`), then CSS's
/// system colours (by their names). `contract vocab background-color` lists them (LLP 1116.009 D6: tip-splitter guessed one).
pub fn color_roles() -> (Vec<&'static str>, Vec<&'static str>) {
    let names = |css: bool| {
        exact_kernel_style::generated::COLOR_ROLES
            .iter()
            .filter(|r| exact_kernel_style::style::roles::is_css_system(r) == css)
            .map(|r| r.name)
            .collect()
    };
    (names(false), names(true))
}

/// Whether `name` is in one of the open sets: a `data-*` attribute or a
/// native module's tag. A built-in name is not (`align-items` is hyphenated).
pub fn open_set(name: &str) -> Option<&'static str> {
    if name.starts_with("data-") {
        Some(DATA_NOTE)
    } else if crate::native::is_module_tag(name)
        && crate::lint::fragmentation(name).is_none()
        // An `aria-*` name is an attribute ARIA has or does not, never a module.
        && !name.starts_with("aria-")
    {
        Some(MODULE_NOTE)
    } else {
        None
    }
}

/// What the compiler says of a name that is neither a tag nor an attribute:
/// its own hints for an unknown tag and an unknown attribute (a renamed
/// spelling, an HTML element's Contract name, "did you mean").
pub fn refusal(name: &str) -> String {
    let span = Span::default();
    let tag = crate::lint::unknown_tag(name, span).message;
    let attr = Attr {
        name: name.into(),
        value: Expr::Bool(true, span),
        span,
        written: true,
    };
    let attr = crate::lint::unknown_attr("view", &attr).message;
    let mut hints: Vec<&str> = Vec::new();
    for (message, prefix) in [
        (&tag, format!("unknown tag `{name}`")),
        (&attr, format!("`view` has no attribute `{name}`")),
    ] {
        let hint = message.strip_prefix(&prefix).unwrap_or(message);
        if !hint.is_empty() && !hints.contains(&hint) {
            hints.push(hint);
        }
    }
    format!("`{name}` is not a tag or an attribute{}", hints.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scanned spelling resolves, or is a refusal the compiler names.
    #[test]
    fn every_candidate_resolves_or_is_a_refusal() {
        for name in TAG_CANDIDATES {
            assert!(
                tags::tag(name).is_some(),
                "tag `{name}` is scanned but refused"
            );
        }
        for name in ATTR_CANDIDATES {
            assert!(
                tags::attr(name).is_some(),
                "attribute `{name}` is scanned but refused"
            );
        }
        for name in RENAMED_CANDIDATES {
            assert!(tags::attr(name).is_none(), "renamed `{name}` is admitted");
            assert!(
                tags::renamed(name).is_some() || matches!(*name, "className" | "class" | "style"),
                "`{name}` is scanned in `renamed` but names nothing"
            );
        }
        for name in HTML_CANDIDATES {
            assert!(tags::tag(name).is_none(), "HTML `{name}` is admitted");
            assert!(tags::html_tag(name).is_some(), "`{name}` names nothing");
        }
    }

    /// Arm bodies are skipped: their value literals are never candidates.
    #[test]
    fn the_scan_reads_patterns_only() {
        for value in ["flex", "pre-wrap", "absolute", "font-size", "hidden"] {
            assert!(
                !TAG_CANDIDATES.contains(&value),
                "`{value}` scanned as a tag"
            );
            assert!(
                !RENAMED_CANDIDATES.contains(&value),
                "`{value}` scanned as renamed"
            );
        }
        for name in ["column", "feSpotLight", "rect", "clipPath", "head"] {
            assert!(TAG_CANDIDATES.contains(&name), "tag `{name}` missed");
        }
        assert!(
            ATTR_CANDIDATES.contains(&"press"),
            "attribute `press` missed"
        );
        // Style names are a table, not scanned arms (LLP 1081 D8).
        let listed: Vec<&str> = attrs().into_iter().map(|(n, _)| n).collect();
        for name in [
            "padding",
            "animation-play-state",
            "overscroll-behavior",
            "-exact-press-opacity",
        ] {
            assert!(listed.contains(&name), "attribute `{name}` missed");
        }
        assert!(RENAMED_CANDIDATES.contains(&"keyboardAvoiding"));
        assert!(HTML_CANDIDATES.contains(&"label"));
        assert_eq!(default(StyleId::PaddingTop), Some("0"));
        assert_eq!(default(StyleId::FlexDirection), Some("row"));
    }
}
