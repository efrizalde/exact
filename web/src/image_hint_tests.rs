use std::path::Path;

fn publish(attrs: &str, stateful: bool) -> Result<String, String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello/app.json"),
        dir.path().join("app.json"),
    )
    .unwrap();
    let state = if stateful {
        "  state source: string = \"/hero.png\"\n  action swap\n    source = \"/next.png\"\n"
    } else {
        ""
    };
    let source = if stateful { "source" } else { "\"/hero.png\"" };
    let button = if stateful {
        "\n      button press=swap\n        text \"Swap\""
    } else {
        ""
    };
    std::fs::write(
        dir.path().join("app.contract"),
        format!(
            "component Hints\n{state}  view\n    column\n      image {source} {attrs}{button}\n"
        ),
    )
    .unwrap();
    let result = crate::build_unmeasured(&crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    if result.exit_code != 0 {
        return Err(format!("{:?}", result.findings));
    }
    Ok(std::fs::read_to_string(dir.path().join("site/index.html")).unwrap())
}

fn accepts(html: &str, loading: &str, priority: Option<&str>) -> bool {
    let image = html
        .split("<img")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    image.matches(" loading=").count() == 1
        && image.contains(&format!(" loading=\"{loading}\""))
        && image.contains(" decoding=\"async\"")
        && match priority {
            Some(p) => {
                image.matches(" fetchpriority=").count() == 1
                    && image.contains(&format!(" fetchpriority=\"{p}\""))
            }
            None => !image.contains("fetchpriority="),
        }
}

#[test]
#[ignore = "hourly: authored image hints and defaults"]
fn authored_image_hints_and_defaults() {
    for stateful in [false, true] {
        for loading in ["lazy", "eager"] {
            for priority in ["high", "low", "auto"] {
                let html = publish(
                    &format!("loading=\"{loading}\" fetchpriority=\"{priority}\""),
                    stateful,
                )
                .unwrap();
                assert!(accepts(&html, loading, Some(priority)), "{html}");
            }
        }
        assert!(accepts(&publish("", stateful).unwrap(), "lazy", None));
    }
}

#[test]
fn seeded_eager_hero_emitted_lazy_and_unsaid_priority_are_refused() {
    let hero = publish("loading=\"eager\" fetchpriority=\"high\"", false).unwrap();
    assert!(accepts(&hero, "eager", Some("high")));
    assert!(
        hero.contains(r#"<link rel="preload" as="image" href="/hero.png" fetchpriority="high">"#),
        "literal fetchpriority=high hero image must emit head preload: {hero}"
    );
    assert!(!accepts(
        &hero.replace("loading=\"eager\"", "loading=\"lazy\""),
        "eager",
        Some("high")
    ));
    // LLP 1240.006 D2: fetchpriority="high" without explicit loading defaults to loading="eager"
    // in both static HTML and stateful live VDOM JS; fetchpriority="low" stays loading="lazy".
    for stateful in [false, true] {
        let inferred = publish("fetchpriority=\"high\"", stateful).unwrap();
        assert!(
            accepts(&inferred, "eager", Some("high")),
            "stateful={stateful}: {inferred}"
        );
        if !stateful {
            assert!(
                inferred.contains(
                    r#"<link rel="preload" as="image" href="/hero.png" fetchpriority="high">"#
                ),
                "static hero must emit head preload: {inferred}"
            );
        }
        let low = publish("fetchpriority=\"low\"", stateful).unwrap();
        assert!(
            accepts(&low, "lazy", Some("low")),
            "stateful={stateful}: {low}"
        );
        assert!(
            !low.contains(r#"rel="preload""#),
            "low priority must not preload: {low}"
        );
    }
    // Verify live VDOM JS emission (`props::expression_scoped`) also derives loading:'eager'
    // when fetchpriority="high" is authored without explicit loading on a transactional/routed view.
    {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello/app.json"),
            dir.path().join("app.json"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("app.contract"),
            "routes nav\n  home \"/\" render=build\ncomponent LiveHero\n  state show: bool = true\n  action toggle\n    show = !show\n  view\n    column\n      if show\n        image \"/hero.png\" fetchpriority=\"high\"\n      button press=toggle\n        text \"Toggle\"\n",
        )
        .unwrap();
        let res = crate::build_unmeasured(&crate::Build {
            app: dir.path().into(),
            out: dir.path().join("site"),
            development: false,
            fragment: None,
        });
        assert_eq!(res.exit_code, 0, "{:?}", res.findings);
        let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
        assert!(
            html.contains("loading:'eager'"),
            "live VDOM must emit loading:'eager': {html}"
        );
    }
    let unsaid = publish("", false).unwrap();
    assert!(accepts(&unsaid, "lazy", None));
    assert!(!unsaid.contains(r#"rel="preload""#));
    assert!(!accepts(
        &unsaid.replace("<img", "<img fetchpriority=\"auto\""),
        "lazy",
        None
    ));
}

#[test]
fn seeded_invalid_image_hint_does_not_compile() {
    for (name, allowed) in [
        ("loading", ["lazy", "eager"].as_slice()),
        ("fetchpriority", ["high", "low", "auto"].as_slice()),
        ("decoding", ["sync", "async", "auto"].as_slice()),
    ] {
        let error = publish(&format!("{name}=\"invalid\""), false).unwrap_err();
        assert!(allowed.iter().all(|v| error.contains(v)), "{error}");
    }
}

#[test]
fn image_decoding_and_native_edges_preserve_source_and_loading() {
    for value in ["sync", "async", "auto"] {
        let html = publish(
            &format!(
                r#"decoding="{value}" -exact-safe-area-extend="top start end" object-fit="cover""#
            ),
            true,
        )
        .unwrap();
        let tag = html
            .split_once("<img ")
            .unwrap()
            .1
            .split('>')
            .next()
            .unwrap();
        assert_eq!(tag.matches("decoding=").count(), 1, "{tag}");
        assert!(tag.contains(&format!(r#"decoding="{value}""#)), "{tag}");
        assert!(
            tag.contains("src=\"/hero.png\"") && tag.contains("loading=\"lazy\""),
            "{tag}"
        );
        assert!(!tag.contains("safe-area-extend"));
        assert!(!html.contains("decoding:'async'"), "duplicate live default");
    }
    for bad in ["", "sideways", "top top", "top none"] {
        let error = publish(&format!(r#"-exact-safe-area-extend="{bad}""#), false).unwrap_err();
        assert!(error.contains("safe-area-extend"), "{error}");
    }
}
