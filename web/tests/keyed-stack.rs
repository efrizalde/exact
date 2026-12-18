use std::{fs, path::PathBuf};

const FIXTURE: &str = include_str!("fixtures/covered-request.contract");
const PRESS: &str = r#"            if visit.name == "start":
              button press=increment testId="increment":
                text "Increment"
              text `${count}` testId="count""#;
const LINKS: &str = r#"      link href="/home" testId="home":
        text "Home"
      link href="/detail" testId="detail":
        text "Detail"
      link href="/away" testId="away":
        text "Away""#;
const LOOP: &str = "      for tab in nav.tabs key=tab.name";

fn substitute(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

fn query(source: &str) -> String {
    substitute(
        source,
        "      text top(nav).name testId=\"route\"",
        "      text top(nav).name testId=\"route\"\n      text searchParam(top(nav), \"q\") testId=\"query\"",
    )
}

fn indent(source: &str, spaces: &str) -> String {
    source
        .lines()
        .map(|line| format!("{spaces}{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn cases() -> Vec<(&'static str, String)> {
    let link = substitute(FIXTURE, PRESS, &format!("{PRESS}\n              link href=visit.url testId=\"permalink\":\n                text \"Permalink\""));
    let duplicate = substitute(
        FIXTURE,
        PRESS,
        &PRESS
            .lines()
            .skip(1)
            .map(|line| &line[2..])
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let duplicate = substitute(
        &duplicate,
        "column navigationKey=`${visit.id}`",
        "column navigationKey=`${visit.id}` testId=`pane-${visit.name}`",
    );
    let shell = query(&substitute(
        FIXTURE,
        LINKS,
        &format!(
            "      if top(nav).name == \"start\":\n{}",
            indent(LINKS, "  ")
        ),
    ));
    let key = substitute(FIXTURE, PRESS,
        &format!("{PRESS}\n              for row in [1] key=(row / (1 - count)):\n                text \"Row\" testId=\"row\""));
    let covered = substitute(
        FIXTURE,
        LINKS,
        r#"      button press=increment testId="increment":
        text "Increment"
      text `${count}` testId="count"
      link href="/" testId="start":
        text "Start""#,
    );
    let (root, _) = covered.split_once(LOOP).unwrap();
    let covered = format!(
        r##"{root}      if top(nav).name == "start":
  {LOOP}:
          for visit in tab.stack key=visit.id:
            column navigationKey=`${{visit.id}}` height=32 background-color="#345678" testId=`pane-${{visit.name}}`:
              text visit.name
"##
    );
    let shared_css = substitute(
        &covered,
        "if top(nav).name == \"start\"",
        "if top(nav).name == \"start\" && true",
    );
    let retained = |n| {
        substitute(&shared_css, "              text visit.name", &format!(
        "              for row in range({n}) key=row:\n                text `${{visit.name}} ${{row}}` testId=\"paint-row\""
    ))
    };
    let small = retained(8);
    let large = retained(64);
    let alias = substitute(
        FIXTURE,
        "  state count = 0",
        "  state count = 0\n  derive tabs = nav.tabs",
    );
    let alias = substitute(&alias, LOOP, "      for tab in tabs key=tab.name");
    let hash_view = substitute(FIXTURE, LINKS, &format!(
        "{LINKS}\n      if top(nav).fragment == \"x\":\n        text \"hashed\" testId=\"hashed\"\n      text top(nav).url testId=\"entry-url\""
    ));
    let top_links = r#"      if top(nav).name == "detail":
        button press=increment:
          text "Increment"
        link href=`${top(nav).url}#${top(nav).id}` testId="entry-link":
          text "Here""#;
    let identity_link = substitute(FIXTURE, LINKS, &format!("{LINKS}\n{top_links}"));
    let slot_link = substitute(
        FIXTURE,
        "  state count = 0",
        "  state count = 0\n  state suffix = 0",
    );
    let slot_link = substitute(&slot_link, LINKS, &format!(
        "{LINKS}\n      link href=`#${{top(nav).fragment}}-${{suffix}}` testId=\"hash-link\":\n        text \"Hash\""
    ));
    let hash_seed = substitute(&hash_view, "top(nav).fragment", "\"\"");
    let slot_seed = substitute(&slot_link, "top(nav).fragment", "\"\"");
    let string_key = substitute(
        FIXTURE,
        "for visit in tab.stack key=visit.id",
        "for visit in tab.stack key=`${visit.id}`",
    );
    let minimal_hash = r#"routes nav:
  tab start "/" render=request
component App:
  view:
    column:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          text visit.name
      if top(nav).fragment == "x":
        text "hashed" testId="hashed"
      text top(nav).url testId="entry-url"
      text searchParam(top(nav), "q") testId="query"
"#;
    let minimal_href = r#"routes nav:
  tab start "/" render=request
  tab home "/home" render=request:
    detail "/detail" render=request
component App:
  view:
    column:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          text visit.name
      link href=`${top(nav).url}#${top(nav).id}` testId="entry-link":
        text "Here"
      link href=top(nav).fragment testId="hash-link":
        text "Hash"
"#;
    vec![
        ("visit-href", link),
        ("duplicate-site", duplicate),
        ("query-shell", shell),
        ("query-link", query(FIXTURE)),
        ("row-key", key),
        ("covering-guard", covered),
        ("covering-css", shared_css),
        ("covering-8", small),
        ("covering-64", large),
        ("derive-alias", alias),
        ("covered-original", FIXTURE.into()),
        ("hash-minimal", minimal_hash.into()),
        ("href-minimal", minimal_href.into()),
        ("hash-view", hash_view),
        ("hash-view-seed", hash_seed),
        ("href-identity", identity_link),
        ("href-slot", slot_link),
        ("href-slot-seed", slot_seed),
        ("string-key", string_key),
    ]
}

#[test]
#[ignore = "publishes the release fixtures for the keyed stack browser checks"]
fn publish_keyed_stack_cases() {
    let output = PathBuf::from(std::env::var_os("EXACT_KEYED_STACK_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    for (name, source) in cases() {
        let out = output.join(name);
        fs::create_dir_all(&out).unwrap();
        fs::write(temp.path().join("app.contract"), source).unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {
            app: temp.path().to_owned(),
            out: out.join("site"),
            development: false,
            fragment: None,
        });
        let verdict = serde_json::json!({
            "accepted": result.exit_code == 0,
            "findings": result.findings,
        });
        fs::write(
            out.join("publication.json"),
            serde_json::to_vec(&verdict).unwrap(),
        )
        .unwrap();
    }
}
