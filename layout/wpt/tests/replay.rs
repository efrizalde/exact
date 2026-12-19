//! The browser replay: every admitted document and the converter's reading of
//! it, run in the pinned headless browser from the verified bytes alone.

use crate::{input, input::Files, reading};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The headless browser named by `EXACT_WPT_BROWSER`, resolved once against
/// the workspace root, where the hourly prerequisite also tests it.
pub fn browser() -> Option<PathBuf> {
    let browser = std::env::var_os("EXACT_WPT_BROWSER")?;
    Some(resolve(&browser).unwrap_or_else(|reason| panic!("{reason}")))
}

fn resolve(browser: &OsStr) -> Result<PathBuf, String> {
    let path = input::checkout_path(Path::new(browser));
    let executable = fs::metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0);
    if executable {
        Ok(path)
    } else {
        Err(format!(
            "EXACT_WPT_BROWSER resolves to {}, which is not an executable file",
            path.display()
        ))
    }
}
/// Replays each page and the converter's reading of it, serving the browser
/// nothing but `files` and the readings. Returns the replay's record.
pub fn replay(browser: &Path, files: &Files, pages: &[(&str, &str)]) -> String {
    let mut stdin = Vec::new();
    let mut frame = |path: &str, bytes: &[u8]| {
        stdin.extend_from_slice(path.as_bytes());
        stdin.push(0);
        stdin.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        stdin.extend_from_slice(bytes);
    };
    for (path, bytes) in files {
        frame(path, bytes);
    }
    for (path, html) in pages {
        let served = reading::path(path);
        assert!(!files.contains_key(&served), "{served} is in the checkout");
        frame(&served, html.as_bytes());
    }
    let mut child = Command::new("bun")
        .arg("tests/browser.mjs")
        .arg(browser)
        .args(pages.iter().map(|(path, _)| path))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the browser replay with Bun");
    let mut pipe = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || pipe.write_all(&stdin));
    let output = child.wait_with_output().expect("browser replay output");
    writer
        .join()
        .unwrap()
        .expect("send the verified files to the replay");
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "browser replay failed");
    String::from_utf8(output.stdout).expect("UTF-8 replay record")
}

#[test]
fn seeded_browser_resolves_against_the_workspace_and_must_be_a_file() {
    let workspace = input::checkout_path(Path::new(""));
    let reason = resolve(OsStr::new("layout")).unwrap_err();
    assert!(reason.contains("not an executable file"), "{reason}");
    assert!(resolve(OsStr::new("layout/wpt/README.md")).is_err());
    let shell = workspace.join("scripts/gate");
    assert_eq!(resolve(OsStr::new("./scripts/gate")), Ok(shell));
}

#[cfg(test)]
mod seeds {
    use super::*;
    use crate::{evaluate, Font};

    const HARNESS: &str = concat!(
        r#"<script src="/resources/testharness.js"></script>"#,
        r#"<script src="/resources/testharnessreport.js"></script>"#,
        r#"<script src="/resources/check-layout-th.js"></script>"#,
    );
    const AHEM: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">"#;
    const READY: &str = "document.fonts.ready.then(()=>checkLayout('#t'))";

    struct Seed {
        name: &'static str,
        /// The document the browser grades.
        original: String,
        /// A document the converter reads as it read the original before the
        /// repair this seed stands for, so the seed outlives the repair.
        believed: String,
        /// A declaration the converter once emitted and now refuses: written
        /// into the believed reading, replacing exactly one occurrence.
        edit: Option<(&'static str, &'static str)>,
        status: &'static str,
    }

    fn page(root: &str, head: &str, body: &str, check: &str) -> String {
        format!("<!DOCTYPE html><html{root}>{HARNESS}{head}<body>{body}<script>{check}</script></body></html>")
    }

    fn seeds() -> Vec<Seed> {
        let simple = |head: &str, body: &str| page("", head, body, "checkLayout('#t')");
        let same = |name, original: String, status| Seed {
            name,
            believed: original.clone(),
            original,
            edit: None,
            status,
        };
        let control = simple(
            "",
            r#"<div id="t" style="width:20px;height:10px" data-expected-width="20"></div>"#,
        );
        let scroll_item = |overflow| {
            simple(
                "",
                &format!(
                    r#"<p>Flex item</p><div style="display:flex;width:40px">
                    <div id="t" style="overflow:{overflow}" data-expected-width="80">
                    <div style="width:80px;height:20px"></div></div></div>"#
                ),
            )
        };
        let auto_repeat = page(
            "",
            "",
            crate::findings::track_resizing::AUTO_REPEAT,
            crate::findings::track_resizing::RESIZE,
        );
        let static_position = page(
            "",
            AHEM,
            r#"<div style="position:relative;width:100px;font:10px/1 Ahem">12345<span id="t" style="position:absolute" data-offset-y="0">span</span>54321</div>"#,
            READY,
        );
        let gutter = page(
            r#" style="overflow-y:scroll;scrollbar-gutter:stable both-edges""#,
            "<style>body{margin:0}</style>",
            r#"<div id="t" style="width:calc(100vw - 6px)"></div>
               <div id="probe" style="overflow:scroll;width:200.5px;margin-left:0.5px;border-right:3px solid">
                 <div style="min-height:100px">Scrolling text</div></div>"#,
            "const gap = probe.offsetWidth - probe.clientWidth;
             let box = document.getElementById('t');
             box.setAttribute('data-expected-width', window.innerWidth - 2 * gap);
             checkLayout('#t');",
        );
        let viewport_query = simple(
            "<style>html{overflow-y:scroll}
             @media (width = 100vw) { #t { width:40px } }
             @media (height = 100vh) { #t { height:30px } }
             @media (width = 100vh) { #t { height:10px } }</style>",
            r#"<div id="t" data-expected-width="40" data-expected-height="30"></div>"#,
        );
        let empty_inline = |family: &str| {
            page(
                "",
                AHEM,
                &format!(
                    r#"<pre id="t" style="font:10px/1 Ahem" data-expected-width="784">X<span style="font:100px {family}"></span></pre>"#
                ),
                READY,
            )
        };
        let grid = |tracks: &str| {
            simple(
                "",
                &format!(
                    r#"<div style="display:grid;width:100px;grid-template-columns:{tracks}"><div id="t" data-expected-width="100"></div></div>"#
                ),
            )
        };
        // Both select two elements; the record tells one call from two.
        let pair = r#"<div class="t" style="height:10px" data-expected-height="10"></div><div class="t" id="u" data-expected-height="0"></div>"#;
        vec![
            same("control", control.clone(), "pass"),
            Seed {
                edit: Some(("margin-left:auto;", "margin-left:0px;")),
                ..same(
                    "margin-beside-float",
                    simple(
                        "",
                        r#"<div style="display:flow-root;width:90px">
                            <div style="float:left;width:20px;height:30px"></div>
                            <div id="t" style="display:flow-root;width:70px;height:10px;margin-left:auto"
                                data-expected-margin-left="20"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("justify-self:stretch;", "justify-self:normal;")),
                ..same(
                    "positioned-table-fit",
                    simple(
                        r#"<style>.box::before {content:'';display:block;width:10px;height:20px}</style>"#,
                        r#"<div style="width:40px;height:40px;position:relative"><div id="t" class="box" style="display:table;position:absolute;inset:5px;justify-self:stretch" data-expected-width="30" data-expected-height="20"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("caption-side:bottom;", "caption-side:top;")),
                ..same(
                    "caption-before-first-baseline",
                    simple("", crate::findings::TABLE_CAPTION),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("border-spacing:2px 2px;", "border-spacing:0;")),
                ..same(
                    "missing-outer-cell-spacing",
                    simple(
                        "",
                        r#"<table id="t" data-expected-width="6"><tr><td data-offset-x="2"></td></tr></table>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("display:table;", "display:block;")),
                ..same(
                    "table-fills-parent",
                    simple(
                        "",
                        r#"<div style="width:120px"><div id="t" style="display:table" data-expected-width="51"><div style="width:51px"></div></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "vertical-line-overflow",
                simple(
                    "",
                    &format!(
                        r#"<div id="t" style="position:relative;display:flex;flex-direction:column;align-items:baseline;width:200px">
                        <div style="writing-mode:vertical-lr;font:10px/10px monospace" data-offset-x="0">{}</div></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            same(
                "preformatted-viewport-overflow",
                simple(
                    "<style>body{overflow:scroll}</style>",
                    &format!(
                        r#"<pre>{}</pre><div id="t" style="position:relative"><div data-offset-y="0"></div></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            same(
                "preceding-block-overflow",
                simple(
                    "",
                    &format!(
                        r#"<p>{}</p><div id="t" data-expected-width="784"></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            Seed {
                name: "single-axis-minimum",
                original: scroll_item("clip hidden"),
                believed: scroll_item("hidden"),
                edit: None,
                status: "reading-differs",
            },
            same(
                "overlay-scrollbars",
                page(
                    r#" style="overflow:auto;scrollbar-gutter:stable both-edges""#,
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="overflow:scroll;width:100vw;height:50px"
                       data-expected-client-width="800" data-expected-client-height="50"></div>"#,
                    "checkLayout('#t')",
                ),
                "pass",
            ),
            same(
                "forced-viewport-scrollbars",
                page(
                    r#" style="overflow:scroll;scrollbar-gutter:stable both-edges""#,
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw;height:100vh"
                        data-expected-width="800" data-expected-height="600"></div>"#,
                    "checkLayout('#t')",
                ),
                "pass",
            ),
            same(
                "thin-overlay-scrollbars",
                simple(
                    "<style>html{scrollbar-width:thin}body{margin:0;overflow:scroll}</style>",
                    r#"<div id="t" style="overflow:scroll;scrollbar-width:thin;width:100vw;height:50px"
                        data-expected-client-width="800" data-expected-client-height="50">
                        <div style="width:900px;height:80px"></div></div>"#,
                ),
                "pass",
            ),
            Seed {
                name: "viewport-query-misses",
                original: viewport_query.clone(),
                believed: viewport_query.replace("100vw", "99vw"),
                edit: None,
                status: "reading-differs",
            },
            same("viewport-query", viewport_query, "pass"),
            Seed {
                name: "window-property-before-element",
                original: gutter.replace("probe", "screen"),
                believed: gutter.clone(),
                edit: None,
                status: "fails",
            },
            Seed {
                name: "both-edge-deduction",
                original: gutter.clone(),
                believed: gutter,
                edit: Some(("2 * gap", "gap")),
                status: "reading-differs",
            },
            Seed {
                name: "viewport-expectation",
                original: page(
                    "",
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw"></div>"#,
                    "t.setAttribute('data-expected-width', window.innerWidth); checkLayout('#t')",
                ),
                believed: simple(
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="width:100vw" data-expected-width="799"></div>"#,
                ),
                edit: None,
                status: "reading-differs",
            },
            same("resize-grid", auto_repeat.clone(), "pass"),
            Seed {
                edit: Some(("#sheet.narrow{width:min-content!important}", "")),
                ..same("frozen-grid-width", auto_repeat, "reading-differs")
            },
            same("one-call", page("", "", pair, "checkLayout('.t')"), "pass"),
            same(
                "inline-image-baselines",
                page("", AHEM, crate::findings::INLINE_IMAGES, READY),
                "pass",
            ),
            same(
                "vertical-scrollport",
                simple("", crate::findings::VERTICAL_SCROLLPORT),
                "pass",
            ),
            same(
                "sticky-scrollport",
                page(
                    "",
                    "",
                    crate::findings::STICKY_GRID,
                    crate::findings::CHANGE_SCROLLPORT,
                ),
                "pass",
            ),
            same(
                "sticky-grid-line",
                page(
                    "",
                    "",
                    crate::findings::STICKY_ROWS,
                    crate::findings::MOVE_STICKY_LINE,
                ),
                "pass",
            ),
            same(
                "stretched-column-text-overflow",
                simple(
                    "",
                    &format!(
                        r#"<div style="display:flex;flex-direction:column;width:200px">
                            <div id="t" style="max-width:60%" data-expected-width="120">{}</div>
                        </div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            Seed {
                edit: Some(("max-height:stretch;", "max-height:none;")),
                ..same(
                    "row-text-stretch-limit",
                    simple(
                        "",
                        r#"<div style="display:flex;width:150px;height:80px">
                            <div id="t" style="height:140px;max-height:stretch"
                                data-expected-height="80">A line of text</div>
                        </div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "anonymous-line-overflow",
                simple(
                    "",
                    &format!(
                        r#"{}<div><svg id="t" width="20" height="10" data-expected-client-width="20"></svg></div>"#,
                        "W".repeat(200)
                    ),
                ),
                "fails",
            ),
            same(
                "two-calls",
                page(
                    "",
                    "",
                    pair,
                    "checkLayout('.t:first-child', false);checkLayout('#u')",
                ),
                "pass",
            ),
            same("inline-static-position", static_position.clone(), "pass"),
            Seed {
                edit: Some(("display:inline;", "display:block;")),
                ..same("static-position", static_position, "reading-differs")
            },
            Seed {
                edit: Some(("Paragraph above the grid", "")),
                ..same(
                    "missing-paragraph",
                    simple(
                        "",
                        r#"<p>Paragraph above the grid</p>
                        <div id="t" style="position:absolute;display:grid;grid-template-columns:40px"
                            data-expected-width="40"></div>"#,
                    ),
                    "reading-differs",
                )
            },
            same(
                "float-below-viewport",
                simple(
                    "",
                    r#"<div>One line before the float</div>
                    <div id="t" style="float:left;width:50px;height:584px" data-expected-width="50"></div>"#,
                ),
                "fails",
            ),
            same(
                "label-above-inline-block",
                simple(
                    "",
                    r#"Label<br><div style="display:inline-block;position:relative;width:40px;height:575px">
                        <div id="t" style="width:50px;justify-self:safe end" data-offset-x="0"></div>
                    </div>"#,
                ),
                "fails",
            ),
            // The canvases fit on one line only if the space is lost. With
            // the space, the second line extends beyond the 600px viewport.
            same(
                "atomic-gap-wrap",
                simple(
                    "",
                    r#"<canvas width="392" height="300"></canvas> <canvas id="t" width="392" height="300" data-expected-width="392"></canvas>"#,
                ),
                "fails",
            ),
            Seed {
                name: "titled-sheets",
                original: simple(
                    r#"<style title="first">#t{width:20px}</style><style title="second">#t{width:40px}</style>"#,
                    r#"<div id="t" data-expected-width="20"></div>"#,
                ),
                believed: simple(
                    "<style>#t{width:40px}</style>",
                    r#"<div id="t" data-expected-width="20"></div>"#,
                ),
                edit: None,
                status: "reading-differs",
            },
            // Only a lone generic `monospace` takes the 13 px default size.
            same(
                "monospace-list",
                simple(
                    "<style>div{width:13px}</style>",
                    concat!(
                        r#"<pre id="t" style="font-family:Ahem, monospace" data-expected-margin-top="16">"#,
                        r#"<div style="font-family:serif, monospace;width:1em" data-expected-width="16"></div>"#,
                        r#"<div style="font-family:monospace, serif;width:1em" data-expected-width="16"></div>"#,
                        r#"<div style="font-family:monospace;width:1em" data-expected-width="13"></div></pre>"#,
                    ),
                ),
                "pass",
            ),
            // Pinning the row agrees with the first check but prevents the
            // item from moving down when the script switches to column flow.
            Seed {
                edit: Some(("grid-row-start:auto;", "grid-row-start:1;")),
                ..same(
                    "grid-flow-change",
                    format!(
                        "<!doctype html>{HARNESS}{}",
                        crate::findings::auto_placement::FLOW
                    ),
                    "reading-differs",
                )
            },
            Seed {
                edit: Some(("grid-column-start:2;", "grid-column-start:auto;")),
                ..same(
                    "bare-grid-span",
                    simple(
                        "",
                        r#"<div id="t" style="display:grid;grid-template-columns:30px 40px">
                        <div style="grid-column:2;grid-column:span / auto" data-expected-width="40"></div></div>"#,
                    ),
                    "reading-differs",
                )
            },
            Seed {
                name: "invalid-auto-repeat",
                original: grid("repeat(auto-fill, minmax(1fr, 20px))"),
                believed: grid("repeat(auto-fill, 20px)"),
                edit: Some((
                    "repeat(auto-fill, 20px)",
                    "repeat(auto-fill, minmax(1fr, 20px))",
                )),
                status: "reading-differs",
            },
            Seed {
                name: "empty-inline-font",
                original: empty_inline("serif"),
                believed: empty_inline("Ahem"),
                edit: None,
                status: "reading-differs",
            },
            Seed {
                name: "percentage-end-margin",
                original: simple(
                    "<style>body{margin:0}</style>",
                    r#"<div id="t" style="height:10px;margin-bottom:200%" data-expected-height="10"></div>"#,
                ),
                believed: control.clone(),
                edit: None,
                status: "fails",
            },
            Seed {
                name: "rtl-leftward-overflow",
                original: page(
                    r#" dir="rtl" style="overflow:auto""#,
                    "",
                    r#"<div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
                    "checkLayout('#t')",
                ),
                believed: control,
                edit: None,
                status: "fails",
            },
        ]
    }

    /// Each reader's example is admitted by a converter that misreads it, and
    /// the replay refuses it: the browser computes other boxes for the
    /// converter's reading, drops a declaration of it, or fails the original.
    #[test]
    #[ignore = "requires the pinned checkout in EXACT_WPT_DIR and EXACT_WPT_BROWSER"]
    fn seeded_reading_replay_refuses_each_misreading() {
        let browser = browser().expect("EXACT_WPT_BROWSER");
        let verified = input::load().unwrap_or_else(|reason| panic!("{reason}"));
        let mut files: Files = verified
            .into_iter()
            .filter(|(path, _)| path.starts_with("resources/") || path.starts_with("fonts/"))
            .collect();
        let face = files["fonts/Ahem.ttf"].clone();
        let font = Font::read(Some(&face)).unwrap();
        let mut pages = Vec::new();
        let mut expected = "file\tbrowser\tharness-tests\tcalls\n".to_owned();
        for seed in seeds() {
            let path = format!("css/exact-seed/{}.html", seed.name);
            let run = evaluate(&seed.believed, &path, &files, &font, |_| true);
            assert!(run.outcome.state() <= 1, "{}: {:?}", seed.name, run.outcome);
            let mut html = run.html.unwrap();
            if let Some((from, to)) = seed.edit {
                assert_eq!(html.matches(from).count(), 1, "{}: edit anchor", seed.name);
                html = html.replace(from, to);
            }
            let (tests, calls) = match seed.status {
                "fails" => (1, 1),
                _ => (run.reading.harness_tests, run.reading.calls),
            };
            expected.push_str(&format!("{path}\t{}\t{tests}\t{calls}\n", seed.status));
            files.insert(path.clone(), seed.original.into_bytes());
            pages.push((path, html));
        }
        let pages: Vec<_> = pages
            .iter()
            .map(|(p, h)| (p.as_str(), h.as_str()))
            .collect();
        assert_eq!(replay(&browser, &files, &pages), expected);

        // Only the supplied bytes are served: without the checker the
        // control page cannot complete, though the checkout holds it.
        files.remove("resources/check-layout-th.js");
        let record = replay(&browser, &files, &pages[..1]);
        assert_eq!(
            record.lines().nth(1),
            Some("css/exact-seed/control.html\tfails\t0\t0")
        );
    }
}
