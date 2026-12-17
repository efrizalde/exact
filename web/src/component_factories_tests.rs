use super::tests::extract_scripts;
use crate::{build_unmeasured, Build};
use std::path::Path;

#[test]
fn reused_component_preserves_conditional_length_units() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"name":"Quotes","app":{"id":"com.example.quotes","name":"Quotes"}}"#,
    )
    .unwrap();
    let source = r#"component App:
  state points = 12
  action enlarge:
    points = 20
  view:
    column:
      button "Enlarge" press=enlarge font-size="1.25rem"
      Quote(points=points)
      Quote(points=16)

component Quote(points: number):
  view:
    column:
      text "Headline" font-size=(points >= 16 ? "1.125rem" : "0.625rem")
      text "Spacing" letter-spacing=(points >= 16 ? "2px" : "0.1em")
      text "Gap" row-gap=(points >= 16 ? "1em" : "0.5rem")
      text "Left padding" padding-left=(points >= 16 ? "2rem" : "1rem")
      text "Three arms" font-size=(points >= 20 ? "1.25rem" : points >= 16 ? "0.9375rem" : "0.8125rem")
      text "Nested first arm" font-size=(points < 20 ? (points < 16 ? "0.8125rem" : "0.9375rem") : "1.25rem")
      text "Signed spacing" letter-spacing=(points >= 16 ? "-0.1em" : "-0.05em")
      text "Zero arm" letter-spacing=(points >= 16 ? "0" : "0.125rem")
      text "Zero last" letter-spacing=(points < 16 ? "0.125rem" : "0")
      text "Viewport height" font-size=(points >= 16 ? "3vh" : "2vh")
      text "Viewport units" font-size=(points >= 16 ? "2vw" : "1vw")
      text "Percentage padding" padding-left=(points>=16 ? "50%" : "10px")
      text "Character width" padding-left=(points >= 16 ? "2ch" : "1ch")
      text "Calculated size" font-size=(points >= 16 ? "calc(1rem + 4px)" : "calc(1rem - 4px)")
      text "Pixel sizes" font-size=(points >= 16 ? "14px" : "12px")
      text "Numeric" font-size=points
      text "Unitless" font-size=(points >= 16 ? "0" : "-0")
      text "Template" width=`${points}px`
      text "Percentage" width=`${points}%`
      text "Padding" padding-left=`${points}%`
"#;
    let publish = |source: &str, out: &Path| {
        std::fs::write(app.path().join("app.contract"), source).unwrap();
        build_unmeasured(&Build {
            app: app.path().to_path_buf(),
            out: out.to_path_buf(),
            development: false,
            fragment: None,
        })
    };
    let out = app.path().join("dist");
    let result = publish(source, &out);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        html.contains(".e1{display:flex;box-sizing:border-box;font-size:1.25rem;appearance:auto;}")
    );
    let js = extract_scripts(&html);
    assert!(js.contains("function _c0("), "component factory");
    let style = |label: &str| {
        let before_text = js.split_once(&format!(r#"}},text:"{label}""#)).unwrap().0;
        before_text.rsplit_once("attrs:{style:").unwrap().1
    };
    let cases = [
        (
            "Headline",
            [
                "font-size:0.625rem;",
                "font-size:1.125rem;",
                "font-size:1.125rem;",
            ],
        ),
        (
            "Spacing",
            [
                "letter-spacing:0.1em;",
                "letter-spacing:2px;",
                "letter-spacing:2px;",
            ],
        ),
        ("Gap", ["row-gap:0.5rem;", "row-gap:1em;", "row-gap:1em;"]),
        (
            "Left padding",
            [
                "padding-left:1rem;",
                "padding-left:2rem;",
                "padding-left:2rem;",
            ],
        ),
        (
            "Three arms",
            [
                "font-size:0.8125rem;",
                "font-size:0.9375rem;",
                "font-size:1.25rem;",
            ],
        ),
        (
            "Nested first arm",
            [
                "font-size:0.8125rem;",
                "font-size:0.9375rem;",
                "font-size:1.25rem;",
            ],
        ),
        (
            "Signed spacing",
            [
                "letter-spacing:-0.05em;",
                "letter-spacing:-0.1em;",
                "letter-spacing:-0.1em;",
            ],
        ),
        (
            "Zero arm",
            [
                "letter-spacing:0.125rem;",
                "letter-spacing:0px;",
                "letter-spacing:0px;",
            ],
        ),
        (
            "Zero last",
            [
                "letter-spacing:0.125rem;",
                "letter-spacing:0px;",
                "letter-spacing:0px;",
            ],
        ),
        (
            "Viewport height",
            ["font-size:2vh;", "font-size:3vh;", "font-size:3vh;"],
        ),
        (
            "Viewport units",
            ["font-size:1vw;", "font-size:2vw;", "font-size:2vw;"],
        ),
        (
            "Percentage padding",
            [
                "padding-left:10px;",
                "padding-left:50%;",
                "padding-left:50%;",
            ],
        ),
        (
            "Character width",
            [
                "padding-left:8px;",
                "padding-left:16px;",
                "padding-left:16px;",
            ],
        ),
        (
            "Calculated size",
            [
                "font-size:calc(-4px + 1rem);",
                "font-size:calc(4px + 1rem);",
                "font-size:calc(4px + 1rem);",
            ],
        ),
        (
            "Pixel sizes",
            ["font-size:12px;", "font-size:14px;", "font-size:14px;"],
        ),
    ];
    let styles = cases.map(|(label, _)| format!("($p) => {}", style(label)));
    let output = std::process::Command::new("bun")
        .args(["-e", &format!(
            "const styles = [{}]; console.log(JSON.stringify(styles.map(style => [12, 16, 20].map(points => style([points])))));",
            styles.join(","),
        )])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Vec<[String; 3]> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual.len(), cases.len());
    for ((label, expected), actual) in cases.into_iter().zip(actual) {
        assert_eq!(actual, expected, "{label} at 12, 16 and 20 points");
    }
    assert_eq!(
        style("Numeric"),
        "'font-size:'+(($p[0])===0?'0':($p[0])+'px')+';'"
    );
    assert_eq!(
        style("Unitless"),
        r#"'font-size:'+(((($p[0]>=16)?"0":"-0"))===0?'0':((($p[0]>=16)?"0":"-0"))+'px')+';'"#
    );
    assert_eq!(style("Template"), "('width:'+((v)=>{if(!Number.isFinite(v)||v<0)throw Error('Invalid width');return v})($p[0])+'px;')");
    assert_eq!(style("Percentage"), "('width:'+((v)=>{if(!Number.isFinite(v)||v<0)throw Error('Invalid width');return v})($p[0])+'%;')");
    assert_eq!(
        style("Padding"),
        r#"'padding-left:'+(((String($p[0])+"%"))===0?'0':((String($p[0])+"%"))+'px')+';'"#
    );

    let invalid = source.replace(
        r#"points >= 16 ? "1.125rem""#,
        "points >= 99 ? invalidLength()",
    ) + "\nfn invalidLength() -> string = \"1rem; color:red\"\n";
    let result = publish(&invalid, &app.path().join("invalid"));
    assert_ne!(result.exit_code, 0);
    assert!(
        result.findings.iter().any(|finding| {
            finding.id == "web.static-required" && finding.message.contains("style: FontSize")
        }),
        "{:?}",
        result.findings
    );
}
