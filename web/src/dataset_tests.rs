use crate::expr::Helper;

fn calls_and_declarations(script: &str, fixture: &str) -> Vec<String> {
    let mut missing = Vec::new();
    for name in Helper::ALL
        .iter()
        .copied()
        .filter_map(name)
        .chain(["urlEncode", "$dataObject"])
    {
        if !script.contains(&format!("{name}(")) {
            missing.push(format!("{fixture}: expected a call to {name}"));
        }
        if !script.contains(&format!("const {name}="))
            && !script.contains(&format!("function {name}("))
        {
            missing.push(format!("{fixture}: no definition for {name}"));
        }
    }
    missing
}

fn name(helper: Helper) -> Option<&'static str> {
    Some(match helper {
        Helper::Equal => "equal",
        Helper::Slice => "$slice",
        Helper::Number => "$num",
        Helper::Parsed => "$parsed",
        Helper::Fixed => "$fixed",
        Helper::Decimal => "$decimal",
        Helper::Range => "$range",
        Helper::Date => "$date",
        Helper::Day => "$day",
        Helper::Time => "$time",
        Helper::Sort => "$sort",
        Helper::EscapeHtml => "$escapeHtml",
        Helper::Data => "$dataValue",
        Helper::SelectIds
        | Helper::StringExtent
        | Helper::CheckedConcat
        | Helper::CheckedText
        | Helper::CheckedJoin
        | Helper::CheckedList
        | Helper::RangeLimit
        | Helper::Finite => return None,
    })
}

#[test]
fn generated_dataset_expressions_carry_their_helpers() {
    let cases = Helper::ALL
        .iter()
        .copied()
        .filter_map(|helper| {
            Some(match helper {
                Helper::Equal => r#"( [count] == [1] ? "one" : "many" )"#,
                Helper::Slice => "slug.slice(0, 1)",
                Helper::Number => "parseNumber(slug)",
                Helper::Parsed => "parseNumber(Row(text=slug).text)",
                Helper::Fixed => "count.toFixed(2)",
                Helper::Decimal => r#"formatNumber(count, "decimal")"#,
                Helper::Range => "range(count).length",
                Helper::Date => r#"formatDate(count, 0, "iso")"#,
                Helper::Day => r#"formatDay(count, 0, 0, "section")"#,
                Helper::Time => r#"formatTime(count, 60, "short")"#,
                Helper::EscapeHtml => "escapeHtml(slug)",
                Helper::Sort => "sortBy([count, 1], x => x).length",
                Helper::Data => "slug",
                Helper::SelectIds
                | Helper::StringExtent
                | Helper::CheckedConcat
                | Helper::CheckedText
                | Helper::CheckedJoin
                | Helper::CheckedList
                | Helper::RangeLimit
                | Helper::Finite => return None,
            })
        })
        .collect::<Vec<_>>();
    let fields = cases
        .iter()
        .enumerate()
        .map(|(index, expression)| format!("data-word{index}={expression}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut words = (0..cases.len())
        .map(|i| format!("word{i}"))
        .collect::<Vec<_>>();
    words.push("segment".into());
    let source = format!(
        r#"routes nav:
  tab home "/" render=build

type Row = {{
  text: string,
}}

component App:
  state count = 1
  state slug = "old"
  action change:
    count = 2
    slug = "with space"
  view:
    main:
      button press=change:
        text "Change"
      section {fields} data-segment=encodeRouteSegment(slug)
"#
    );
    let mut failures = Vec::new();
    for development in [false, true] {
        let label = format!("development={development}");
        let (_dir, mut request) = crate::regressions_tests::fixture(&source);
        request.development = development;
        let manifest = serde_json::json!({
            "name": "Expression helpers",
            "app": {"id": "dev.exact.fixture.data-helpers", "name": "Expression helpers"},
            "data": words,
        });
        std::fs::write(request.app.join("app.json"), manifest.to_string()).unwrap();
        let result = crate::build_unmeasured(&request);
        assert_eq!(result.exit_code, 0, "{label}: {:?}", result.findings);
        let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
        let scripts = html
            .split("<script")
            .skip(1)
            .filter_map(|part| {
                let (attributes, rest) = part.split_once('>')?;
                (!attributes.contains("application/json"))
                    .then(|| rest.split_once("</script>").unwrap().0)
            })
            .filter(|script| script.contains("$dataValue("))
            .collect::<Vec<_>>();
        assert_eq!(
            scripts.len(),
            1,
            "{label}: one script evaluates the generated dataset"
        );
        let script = scripts[0];
        failures.extend(calls_and_declarations(script, &label));
        let binding = "const urlEncode=";
        assert_eq!(
            script.matches(binding).count(),
            1,
            "{label}: seed reaches the encoder"
        );
        let seeded = script.replacen(binding, "const unusedEncode=", 1);
        assert!(calls_and_declarations(&seeded, &label)
            .iter()
            .any(|why| why.ends_with("no definition for urlEncode")));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn an_attribute_can_select_a_scalar_from_a_filtered_record_list() {
    let source = r#"type Choice = {
  id: number,
  label: string,
}
component App:
  state target = 1
  action change:
    target = target + 1
  view:
    column:
      button "Next" press=change
      text "Color" data-choice=([Choice(id=1,label="red"), Choice(id=2,label="blue")].filter(c => c.id == target).map(c => c.label).join(""))
"#;
    let (_dir, request) = crate::regressions_tests::fixture(source);
    let manifest = serde_json::json!({
        "name":"Choices", "app":{"id":"dev.test.choices","name":"Choices"},"data":["choice"]
    });
    std::fs::write(request.app.join("app.json"), manifest.to_string()).unwrap();
    let result = crate::build_unmeasured(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("data-choice=\"red\""));
}
