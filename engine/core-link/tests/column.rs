//! A session booted without a host is in the column its caller gives it (LLP 1190 C7;
//! `rules/RULES.md` P12): its style links and its layout read that one column, and
//! nothing reads the process's switch (`exact_kernel_style::style::metrics::set_column`). This
//! target holds this test alone: the switch is the process's, and another test here
//! would see it move.
use exact_core::layout_seam::{Constraints, SessionInputs};
use exact_core::style_ir::{named::FontStart, StyleValue};
use exact_core_plan::{Session, StyleColumn as Column};
use exact_kernel_style::style::metrics::set_column;
use exact_kernel_style::style::relative::column_index;

/// A heading, whose weight and leading a column decides (the web's starts it at 700 and a
/// Mac's at 400 with a leading of its own), and a box whose left margin is a base length
/// each column gives its own value.
const SOURCE: &str = "component App\n  view\n    column width=200\n      h1 \"Title\" testId=\"title\"\n      h2 \"Subtitle\" font=\"-exact-headline\" testId=\"subtitle\"\n      text \"Reference\" font=\"-exact-headline\" testId=\"reference\"\n      view margin-left=\"space.xs\" testId=\"sample\"\n";

/// The box's left margin and the weight and leading the heading starts from, as the
/// session computed them.
fn shown(session: &Session) -> (StyleValue, FontStart) {
    let style = |name| {
        let id = session.target(name).unwrap();
        session.core().computed_style(id).unwrap()
    };
    assert_eq!(style("subtitle").text.start, style("reference").text.start);
    (style("sample").margin[3], style("title").text.start)
}

const PROCESS: [Column; 6] = [
    Column::Mac,
    Column::Ios,
    Column::Web,
    Column::Neutral,
    Column::Material,
    Column::Terminal,
];

#[test]
fn a_hostless_session_is_in_the_column_it_is_given() {
    let plan = contract::compile(SOURCE).unwrap();
    let rotation = contract::compile(
        "component App:\n  state turned = false\n  view:\n    text \"Arrow\" rotate=(turned ? \"90deg\" : \"none\")\n",
    )
    .unwrap();
    let space = Constraints::new(320 * 64, 640 * 64);
    // What a session of each column shows, by the inputs an engine gives its session.
    let own = |column: Column| {
        let inputs = SessionInputs::with_column(9, column_index(column)).unwrap();
        let links = exact_core_link::dynamic(column);
        shown(&exact_core_plan::boot_selected(&plan, inputs, space, "/", 0., links).unwrap())
    };
    let (web, ios, mac) = (own(Column::Web), own(Column::Ios), own(Column::Mac));
    let lengths = [4, 5, 6].map(|points| StyleValue::Length(points * 64));
    assert_eq!([web.0, ios.0, mac.0], lengths);
    assert_eq!((web.1.weight, mac.1.weight), (700, 400));
    assert_ne!(web.1.leading, mac.1.leading);
    // Each session is booted in its column while the process shows every column in turn.
    for process in PROCESS {
        set_column(process);
        let uikit = exact_core_link::emit_uikit(&rotation, false, false, true, false);
        let portable = exact_core_link::emit(&rotation);
        let native = [false, true].map(|selected| {
            exact_core_link::emit_native(&rotation, false, false, selected, false).is_ok()
        });
        assert_eq!(
            (uikit.is_ok(), portable.is_ok(), native),
            (true, false, [false, false]),
            "{process:?}"
        );
        assert!(
            exact_core_link::emit(&plan).is_ok(),
            "fixed-font heading must emit without unreachable weight branch under {process:?}"
        );
        for (column, expected) in [(Column::Web, web), (Column::Ios, ios), (Column::Mac, mac)] {
            let session = exact_core_link::boot(&plan, 1, space, column).unwrap();
            assert_eq!(shown(&session), expected, "{column:?} under {process:?}");
            let session = exact_core_link::boot_at(&plan, 2, space, "/", 0., column).unwrap();
            assert_eq!(shown(&session), expected, "{column:?} under {process:?}");
        }
    }
}
