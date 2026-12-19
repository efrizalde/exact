use super::{fs, html, plain_length_publications, publish, Path, SHEET};
use std::collections::BTreeMap;

#[test]
fn unwritten_child_lengths_keep_their_publications() {
    let cases = [
        ("child-number", include_str!("child-number.contract")),
        ("child-choice", include_str!("child-choice.contract")),
        ("loop-choice", include_str!("loop-choice.contract")),
    ];
    let expected = include_str!("child-lengths.sha256")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (digest, path) = line.split_once("  ").unwrap();
            (path.to_owned(), digest.to_owned())
        })
        .collect::<BTreeMap<_, _>>();
    let actual = cases
        .into_iter()
        .flat_map(|(name, source)| {
            plain_length_publications(source)
                .into_iter()
                .map(move |(path, digest)| (format!("{name}/{path}"), digest))
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual, expected, "complete child-length publications");
}

#[test]
fn window_and_screen_keep_their_css_fallbacks() {
    let source = r#"
component App
  view
    column padding-left="var(--exact-bar-inset-start, 3px)" padding-right="var(--exact-bar-inset-end, 5px)"
      height="var(--exact-window-content-safe-area-inset-top, 1px)" width="var(--exact-screen-safe-area-inset-right, 9px)"
"#;
    for development in [false, true] {
        let (dir, result) = publish(source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let document = html(dir.path());
        for (name, fallback) in [
            ("window-content-safe-area-inset-top", 1),
            ("screen-safe-area-inset-right", 9),
            ("bar-inset-start", 3),
            ("bar-inset-end", 5),
        ] {
            assert!(document.contains(&format!("var(--exact-{name}, {fallback}px)")));
            assert!(!document.contains(&format!("--exact-{name}:")));
        }
    }
}

#[test]
fn responsive_font_sizes_are_css_in_both_publications() {
    let size = "min(1rem, clamp(12px, 3vw, 22px))";
    let source = format!("component App:\n  view:\n    text \"Diary\" font-size=\"{size}\"\n");
    for development in [false, true] {
        let (dir, result) = publish(&source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let document = html(dir.path());
        assert!(
            document.contains(&format!("font-size:{size};")),
            "{document}"
        );
    }
}

#[test]
fn sheet_stops_publish_from_a_root_mounted_child() {
    let source = SHEET.replace(
        "component Sheet:\n",
        "component Root:\n  view:\n    Sheet()\n\ncomponent Sheet:\n",
    );
    for development in [false, true] {
        let (dir, result) = publish(&source, development);
        assert_eq!(
            result.exit_code, 0,
            "development={development}: {:?}",
            result.findings
        );
        let document = html(dir.path());
        assert!(document.contains("height:400px"), "{document}");
        assert!(document.contains("height:200px"), "{document}");
    }
}

#[test]
fn pixel_viewports_bound_the_cold_row_count() {
    for development in [false, true] {
        for (height, count) in [("64px", 3), ("1e24px", 10)] {
            let document = windowed_list(height, "32", development);
            assert_eq!(
                document.matches(" data-window-item=\"").count(),
                count,
                "{height}, development={development}: cold row count"
            );
        }
    }
}

#[test]
fn pixel_row_heights_set_the_cold_rail_and_window() {
    for development in [false, true] {
        let document = windowed_list("80px", r#""40px""#, development);
        let rail = "data-k=\"window-rail\" style=\"position:relative;overflow-anchor:none;flex:none;height:";
        let (_, style) = document.split_once(rail).expect("cold list rail");
        let height = style.split_once('"').unwrap().0;
        let count = document.matches(" data-window-item=\"").count();
        assert_eq!(
            (height, count),
            ("400px", 3),
            "development={development}: cold rail height and windowed row count"
        );
    }
}

fn windowed_list(port: &str, row: &str, development: bool) -> String {
    let source = format!(
        r#"component Dimensions:
  view:
    column testId="holder":
      list listStyle="none" virtualized=true height="{port}":
        for row in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] key=row:
          box testId="window-row" height={row}
"#
    );
    let (dir, result) = publish(&source, development);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    html(dir.path())
}

pub(super) fn option_lengths() -> impl Iterator<Item = (String, String)> {
    [
        ("arithmetic", "", "1 + 1"),
        ("writable", "", "count + 1"),
        ("derived", "  derive n = count + 1\n", "n"),
        ("interpolated", "  derive n = count + 1\n", "n"),
        ("trapping", "", "range(count)"),
    ]
    .into_iter()
    .flat_map(|(kind, derive, payload)| {
        [0, 1].map(move |selected| {
            let unit = if kind == "interpolated" { "" } else { "px" };
            let fallback = if kind == "trapping" { "90px" } else { "invalidpx" };
            let choice = format!(
                "match some({payload}) {{ case some(value) => count == 1 ? \"60{unit}\" : \"30{unit}\", case none => \"{fallback}\" }}"
            );
            let (declaration, width) = if kind == "trapping" {
                (String::new(), format!("({choice})"))
            } else {
                let width = if kind == "interpolated" {
                    "`${length}px`"
                } else {
                    "length"
                };
                (format!("{derive}  derive length = {choice}\n"), width.into())
            };
            let (refuse, button) = if kind == "trapping" {
                (
                    "  action refuse:\n    count = 0 - 1\n",
                    "      button press=refuse testId=\"refuse\":\n        text \"Refuse\"\n      text `${count}` testId=\"count\"\n",
                )
            } else {
                ("", "")
            };
            (
                format!("option-{kind}-{selected}"),
                format!(
                    r#"component Dimensions:
  state count = {selected}
{declaration}  action toggle:
    count = 1 - count
{refuse}  view:
    column testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
{button}      box testId="length" width={width}
"#
                ),
            )
        })
    })
}

#[test]
fn svg_pattern_lengths_reach_the_tile_attributes() {
    for (mode, development) in [("release", false), ("development", true)] {
        let (temp, result) = publish(include_str!("pattern.contract"), development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let page = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
        let pattern = page
            .split_once("<pattern ")
            .unwrap()
            .1
            .split('>')
            .next()
            .unwrap();
        assert!(
            pattern.contains("width=\"18") && pattern.contains("height=\"18"),
            "{pattern}"
        );
        if let Some(out) = std::env::var_os("EXACT_DIMENSION_SHEET") {
            fs::write(Path::new(&out).join(format!("pattern-{mode}.html")), page).unwrap();
        }
    }
}
