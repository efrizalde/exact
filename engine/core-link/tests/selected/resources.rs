#[test]
fn a_reader_of_a_mutation_failure_selects_its_reply_diagnostic() {
    assert_failure_reader(include_str!(
        "../../../../apps/web-fixture/requests/app.contract"
    ));
}

#[test]
fn a_tail_failure_alone_selects_the_reply_diagnostic() {
    assert_failure_reader(
        r#"type Page = { token: string? }
source feed(c: string?) -> Page:
  url "https://requests.example/feed"
  method "POST"
  body json
component App:
  resource rows = feed(c) pages c: string next p => p.token limit 2
  view:
    text match failureMore(rows) { case some(f) => f.message, case none => "" }
"#,
    );
}

fn assert_failure_reader(source: &str) {
    let plan = contract::compile(source).unwrap();
    let mut links = exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web);
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    let emitted = exact_core_link::emit(&plan).unwrap();
    assert_eq!(
        emitted.contains(".with_pages()"),
        !plan.resource_pages.is_empty()
    );
    assert!(emitted.contains("exact_core_fetch::FAILURE_RECORDS"));
    let paginated = !plan.resource_pages.is_empty();
    assert_eq!(emitted.contains("exact_core_fetch::with_pages("), paginated);
    links.fetches = Some(exact_core_fetch::FETCHES);
    let mut pages = Vec::new();
    let admission = links
        .admit_with_sites(&plan, |site, key| {
            if key == "fetches.page-unlinked" {
                pages.push(site);
            }
        })
        .unwrap();
    assert_eq!(
        admission.missing.contains_key("fetches.page-unlinked"),
        paginated
    );
    assert_eq!(
        pages,
        plan.resource_pages
            .iter()
            .map(|p| exact_core_plan::AdmissionSite::Resource(p.resource))
            .collect::<Vec<_>>()
    );
    assert!(admission.missing.contains_key("fetches.failure-unlinked"));
}

#[test]
fn a_member_request_selects_its_reconciler() {
    let source = include_str!("../../../../apps/web-fixture/src3-items/app.contract");
    let plan = contract::compile(source).unwrap();
    let mut links = exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web);
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    assert!(exact_core_link::emit(&plan)
        .unwrap()
        .contains(".with_members()"));
    links.data = Some(exact_core_plan::READS);
    assert!(links
        .admit(&plan)
        .unwrap()
        .missing
        .contains_key("resources.members-unlinked"));
}

#[test]
fn ordinary_fetched_windows_omit_the_page_implementation() {
    let plan = contract::compile(
        r#"source feed() -> number[]:
  url "https://requests.example/feed"
component App:
  resource rows = feed() else empty()
  view:
    list virtualized=true estimated-item-height=24 height=96 width=120:
      for i in rows key=i:
        view height=24
"#,
    )
    .unwrap();
    let mask = super::generated_mask(&plan);
    assert_ne!(mask & exact_core_plan::WINDOWS, 0);
    assert_eq!(mask & exact_core_plan::PAGINATED, 0);
    assert!(!exact_core_link::emit(&plan)
        .unwrap()
        .contains(".with_pages()"));
}

#[test]
fn page_resources_and_scroll_actions_select_independent_links() {
    use exact_core_plan::{Links, PAGINATED, SCROLL_ACTIONS};
    let feed =
        "  resource rows = read(c) pages c: string next p => some(p) limit 2 as shape string\n";
    for (pages, resource) in [(false, ""), (true, feed)] {
        for (scroll, callback) in [
            (false, ""),
            (true, " scroll=moved"),
            (true, " scrollend=settled"),
        ] {
            let source = format!(
                r#"component App:
  state y = 0
{resource}  action moved(x: number, v: number, e: ScrollEvent):
    y = v
  action settled:
    y = 1
  view:
    scroll height=100{callback}:
      text "Label" height=200
"#
            );
            let plan = contract::compile(&source).unwrap();
            let links = Links {
                property_mask: super::generated_mask(&plan),
                ..exact_core_link::DYNAMIC
            };
            assert_eq!(links.selection() & SCROLL_ACTIONS != 0, scroll);
            assert_eq!(links.selection() & PAGINATED != 0, pages);
            assert_eq!(
                links.admitted_tables_mask() & exact_plan::table_id::PAGINATED_MASK != 0,
                pages
            );
        }
    }
}

#[test]
fn failure_handlers_alone_select_the_extension_and_scheduler() {
    let plain = r#"source store() -> number:
  url "https://requests.example/save"
component App:
  state note = ""
  mutation saved as shape number
  action save:
    send saved = store()
  view:
    column:
      button "Save" press=save
      text note
"#;
    let arm = plain.replace(
        "  action save:",
        "    on failed(e):\n      note = e.reason\n  action save:",
    );
    let plan = contract::compile(&arm).unwrap();
    let base = contract::compile(plain).unwrap();
    for (p, enabled) in [(&plan, true), (&base, false)] {
        let product = exact_core_link::emit(p).unwrap();
        for selected in [
            ".with_failures()",
            "Decoder::with_failures",
            "FAILURE_RECORDS",
            "SCHEDULED_HTTP_SENDS",
        ] {
            assert_eq!(
                product.contains(selected),
                enabled,
                "{selected} in {product}"
            );
        }
        assert_eq!(
            p.populated_tables_mask() & exact_plan::table_id::FAILURE_MASK != 0,
            enabled
        );
        let bytes = p.encode();
        assert_eq!(
            exact_plan::Plan::decode_admitted::<{ exact_plan::table_id::BASE_MASK }>(&bytes)
                .is_err(),
            enabled
        );
        assert_eq!(exact_plan::Plan::decode(&bytes).unwrap().encode(), bytes);
    }
    let mut invalid = plan.clone();
    invalid
        .mutation_failures
        .push(plan.mutation_failures[0].clone());
    assert!(invalid.validate().is_err());
    invalid.mutation_failures.pop();
    invalid.mutation_failures[0].action = plan.handlers[0].action;
    assert!(invalid.validate().is_err());
    assert_failure_reader(&arm);
}
