#[test]
fn reply_only_list_maximum_stays_within_its_brotli_ceiling() {
    use std::fs;
    let rows: toml::Value =
        toml::from_str(include_str!("../ratchets/list_maximum_reply.toml")).unwrap();
    let limit = rows["list_maximum_reply"]["brotli_delta"]
        .as_integer()
        .unwrap() as usize;
    let fixture = include_str!("../tests/fixtures/list-maximum-reply.contract");
    assert_eq!(fixture.matches("Row[2]").count(), 2);
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Bounds","app":{"id":"dev.exact.bounds","name":"Bounds"}}"#,
    )
    .unwrap();
    let publish = |name: &str, source: &str, development| {
        let out = dir.path().join(name);
        fs::write(app.join("app.contract"), source).unwrap();
        let built = crate::build_unmeasured(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        fs::read(out.join("index.html")).unwrap()
    };
    let unbounded = fixture.replace("Row[2]", "Row[]");
    for (mode, development) in [("release", false), ("development", true)] {
        let before = publish(&format!("{mode}-unbounded"), &unbounded, development);
        let bounded = publish(&format!("{mode}-bounded"), fixture, development);
        let base = super::brotli_bytes(&before).unwrap();
        let size = super::brotli_bytes(&bounded).unwrap();
        let added = size.saturating_sub(base);
        eprintln!(
            "{mode}: raw {} -> {}, Brotli {base} -> {size} (+{added})",
            before.len(),
            bounded.len(),
        );
        if !development {
            let within_limit = |delta| delta <= limit;
            assert!(within_limit(added), "release Brotli delta exceeds {limit}");
            let mut seed = bounded;
            seed.extend_from_slice(
                b"<!-- 377106d75b735c96e821bac7af85ea64d74947c42b406ec210b2aa32d7407c1f -->",
            );
            let grown = super::brotli_bytes(&seed).unwrap().saturating_sub(base);
            assert!(
                !within_limit(grown),
                "seeded growth must exceed the ceiling"
            );
            eprintln!("seeded release Brotli delta +{grown} exceeds +{limit}");
        }
    }
}

#[test]
fn a_baked_reply_names_the_bounded_list_in_its_refusal() {
    use crate::app_data::rust_plan::Entry;
    use exact_plan::Value;

    let plan = contract::compile(
        "component App\n  resource rows = count() as shape number[2] else empty()\n  view\n    text rows.length.toString()\n",
    )
    .unwrap();
    let entry = Entry::new(&plan).unwrap();
    assert!(entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 2])))
        .is_ok());
    let error = entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 3])))
        .unwrap_err();
    assert_eq!(error.id, "web.rust-bake-type");
    assert!(
        error
            .detail
            .contains("list: list length 3 exceeds the declared maximum 2"),
        "{error:?}"
    );
}

#[test]
fn a_generated_route_cannot_replace_a_referenced_asset() {
    for path in ["assets/item/index.html", "assets/Item/index.html"] {
        refuse_asset_overlapping_a_route(path);
    }
}

#[test]
fn a_route_directory_cannot_overlap_a_referenced_file() {
    for (asset, route) in [
        ("icon", "ICON"),
        ("É", "é"),
        ("ς", "σ/bar"),
        ("e\u{301}", "é/bar"),
        ("k", "K"),
    ] {
        refuse_asset_overlap(
            asset,
            &format!("  item \"/assets/{route}\" render=build\n"),
            None,
            &format!("Publication paths overlap: assets/{asset} and assets/{route}/index.html"),
        );
    }
}

#[test]
fn folded_names_ignore_case_and_canonical_equivalence_only() {
    use crate::output::folded;
    assert_eq!(folded("assets/\u{e9}.png"), folded("ASSETS/e\u{301}.PNG"));
    assert_eq!(folded("\u{212b}"), folded("\u{c5}"));
    // Uppercasing keeps these apart (SS and the capital sharp s); case folding does not.
    assert_eq!(folded("assets/\u{df}.png"), folded("assets/\u{1e9e}.png"));
    assert_ne!(folded("e.png"), folded("\u{e9}.png"));
    assert_ne!(folded("\u{e9}"), folded("\u{e8}"));
}

#[test]
fn unicode_case_aliases_cannot_replace_referenced_assets() {
    // Canonically equivalent spellings name one file where the filesystem ignores the
    // difference: a precomposed letter and its base letter with a combining accent.
    for (name, alias) in [
        ("É.png", "é.png"),
        ("ς.png", "σ.png"),
        ("µ.png", "μ.png"),
        ("e\u{301}.png", "\u{e9}.png"),
        ("E\u{301}.png", "\u{e9}.png"),
        ("\u{df}.png", "\u{1e9e}.png"),
    ] {
        let hashed_a = crate::assets::hashed_path(
            &format!("assets/{name}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        let hashed_b = crate::assets::hashed_path(
            &format!("assets/{alias}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        refuse_asset_overlap(
            name,
            "",
            Some(alias),
            &format!("Publication paths overlap: {hashed_a} and {hashed_b}"),
        );
    }
}

fn refuse_asset_overlap(name: &str, route: &str, alias: Option<&str>, reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join("assets").join(name);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    let extra_view = alias.map_or_else(String::new, |alias| {
        std::fs::write(app.join("assets").join(alias), "referenced bytes").unwrap();
        format!("      image \"assets/{alias}\" alt=\"Alias\"\n")
    });
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
{route}component App
  view
    column
      image "assets/{name}" alt="Item"
      text top(nav).url
{extra_view}"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(reason)),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}

fn refuse_asset_overlapping_a_route(path: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join(path);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
  item "/assets/item" render=build
component App
  view
    image "{path}" alt="Item"
"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(&format!(
                "Generated document overlaps referenced asset {path}"
            ))),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}
