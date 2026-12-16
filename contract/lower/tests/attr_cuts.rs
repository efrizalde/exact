#[path = "attr_cuts/legacy.rs"]
mod legacy;
#[path = "attr_cuts/press.rs"]
mod press;

use contract_lower::{LowerError, Profile, Sites};
use exact_kernel_style::StyleId;
use exact_plan::Plan;
use sha2::{Digest, Sha256};

fn lower(view: &str, mapped: bool) -> Result<Plan, Vec<LowerError>> {
    compile(&format!("component App\n  view\n    {view}\n"), mapped)
}

fn compile(source: &str, mapped: bool) -> Result<Plan, Vec<LowerError>> {
    compile_with_sites(source, mapped).map(|(plan, _)| plan)
}

fn compile_with_sites(
    source: &str,
    mapped: bool,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let file = contract_syntax::parse(source).unwrap();
    let checked =
        contract_types::check_all(&file, mapped, contract_lower::tags::style, None).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    contract_lower::lower_all(&checked, &analysis, None, mapped, Profile::Web, None)
}

const SVG: &str = "svg width=32 height=32\n      ";
const FILTER: &str = "svg width=32 height=32\n      defs\n        filter id=\"effect\"\n          ";
const SVG_WORDS: &[(&str, &str, &str, &str)] = &[
    ("feOffset", "feDx", "dx", "2"),
    ("feOffset", "feDy", "dy", "2"),
    ("feMorphology", "feRadius", "radius", "\"2\""),
    ("feDisplacementMap", "feScale", "scale", "2"),
    ("feConvolveMatrix", "feOrder", "order", "\"2\""),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightX",
        "x",
        "2",
    ),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightY",
        "y",
        "2",
    ),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightZ",
        "z",
        "2",
    ),
    ("text \"words\"", "textX", "x", "\"2\""),
    ("text \"words\"", "textY", "y", "\"2\""),
    ("text \"words\"", "textDx", "dx", "\"2\""),
    ("text \"words\"", "textDy", "dy", "\"2\""),
];

fn svg(tag: &str, word: &str, value: &str) -> String {
    let container = if tag.starts_with("text") { SVG } else { FILTER };
    format!("{container}{tag} {word}={value}")
}

fn digest(view: &str, mapped: bool) -> String {
    sha(&lower(view, mapped).unwrap())
}

fn sha(plan: &Plan) -> String {
    format!("{:x}", Sha256::digest(plan.encode()))
}

fn refused(view: &str, hint: &str, mapped: bool) {
    let Err(errors) = lower(view, mapped) else {
        panic!("{view} compiled; expected a refusal naming {hint}");
    };
    assert!(
        errors.iter().any(|e| e.message.contains(hint)),
        "{view}\nexpected {hint:?}, got {errors:?}"
    );
}

// Plans emitted by the legacy spellings in their matching SVG contexts.
const SVG_DIGESTS: &[&str] = &[
    "c537842f8833e4ceaac6e843ed52aec7430d32a57720612110af210404874e60",
    "d4f64e66d0733fe397d8b2793d854f4e7f48fe8abeb75c26e6fee356ffcdfb84",
    "7ec024ffeabf901c951f0aea10dea7d121900aa0d02db570c16710c269ceecf1",
    "bcea56eab8065bdf51ad3da13b474fb9177b32116a645f523997d50198994d0d",
    "c2ef29bb63c8579a00b7272186193bfaedb9e034bc980ca14c6f099dbceb6afb",
    "056225505ec9ed4e976510a4c4bf260b27eec53cbceac28c8e78881eed85f57b",
    "ef2c85c5177cba8264e65736632985242c311b0b19437935efaf9c0b08f64e02",
    "fce4af5973d18d263f76cc04c42271f7d950142adbf6c79318fdfab5ce5c7da5",
    "795763176cf12697d6e9d11f172b3df1f245dd96323d963930de7341e9b1be3a",
    "06af7e814132d156761d5cc60692d71d8c1b02c7fd6cc2ec7c0930d5ed603cff",
    "2f6c6ecaf96c172be49db0cf5e6f0a1a4c07c3d27f18ef4fe82f5e44129485fb",
    "317e3e2eac5006194763c36169864dd549670abdb3478cb70d797ef35cd86ade",
];

#[test]
fn svg_legacy_spellings_are_refused_on_their_svg_owners() {
    for mapped in [false, true] {
        assert_eq!(SVG_WORDS.len(), SVG_DIGESTS.len());
        for (&(tag, old, new, value), prior) in SVG_WORDS.iter().zip(SVG_DIGESTS) {
            refused(&svg(tag, old, value), &format!("`{new}`"), mapped);
            assert_eq!(digest(&svg(tag, new, value), mapped), *prior, "{old}");
        }
    }
}

#[test]
fn computed_svg_props_keep_their_plan_beside_motion() {
    let source = r#"keyframes Move
  from x=4
  to x=8

component App
  state offset = 2
  view
    svg width=32 height=32
      defs
        filter id="effect"
          feOffset dx=offset dy="2" result="shifted"
      rect x=10 y=10 width=12 height=12 filter="url(#effect)" animation="Move 1s" transition="opacity 1s"
"#;
    for mapped in [false, true] {
        let (plan, sites) = compile_with_sites(source, mapped).unwrap();
        assert_eq!(
            sha(&plan),
            "b40187e0f8bc0f69d3dd7a53f83e93e9042d672d7f8703d82330074e9d099d62",
        );
        if mapped {
            let sites = sites.unwrap();
            for (id, name, column) in [
                (StyleId::Animation, "animation", 63),
                (StyleId::Transition, "transition", 83),
            ] {
                let written = sites
                    .nodes
                    .iter()
                    .flat_map(|node| &node.rows)
                    .find_map(|(row, origin)| (*row == id).then(|| origin.written()).flatten())
                    .unwrap();
                assert_eq!(
                    (&*written.name, written.span.line, written.span.col),
                    (name, 12, column)
                );
            }
        }
    }
}

#[test]
fn prose_blocks_accept_paragraph_attributes() {
    for mapped in [false, true] {
        for view in [
            "p \"Words\" markup=\"markdown\" text-box=\"trim-both cap alphabetic\"",
            "blockquote\n      p \"Quoted words\" text-box-trim=\"trim-start\"",
            "ul\n      li\n        p \"Words\"",
            "ol\n      li\n        p \"Words\"",
        ] {
            lower(view, mapped).unwrap_or_else(|errors| panic!("{view}: {errors:?}"));
        }
        refused(
            "p\n      text \"Words\" text-box-trim=\"trim-start\"",
            "on an inline `text` run",
            mapped,
        );
    }
}

#[test]
fn paragraphs_cannot_be_inline_runs() {
    for mapped in [false, true] {
        for block in ["text", "p"] {
            refused(
                &format!("{block}\n      p \"One\"\n      p \"Two\""),
                "holds `text`, `strong`, `em` or `time` runs",
                mapped,
            );
        }
    }
}

#[test]
fn strong_and_em_compile_as_inline_runs_and_name_controls() {
    for mapped in [false, true] {
        for view in [
            "p\n      text \"Read \"\n      strong \"carefully\"\n      text \" and \"\n      em \"now\"",
            "p\n      strong\n        em \"very\"",
            "strong \"Standalone emphasis\"",
            "em \"Standalone stress\"",
            "button\n      strong \"Confirm\"",
            "link href=\"/help\"\n      em \"Details\"",
        ] {
            lower(view, mapped).unwrap_or_else(|errors| panic!("{view}: {errors:?}"));
        }
        refused(
            "p\n      strong \"Words\" color-scheme=\"dark\"",
            "color-scheme",
            mapped,
        );
        refused(
            "strong \"Words\" text-box-trim=\"trim-start\"",
            "text-box-trim",
            mapped,
        );
        // A run nested in a run is the paragraph's run too.
        for nested in [
            "p\n      strong\n        text \"Words\" text-box-trim=\"trim-start\"",
            "p\n      em\n        text \"Words\" text-box-trim=\"trim-start\"",
            "p\n      strong \"Words\" text-box-trim=\"trim-start\"",
        ] {
            refused(nested, "on an inline `text` run", mapped);
        }
        refused(
            "em\n      image \"/icon.png\"",
            "holds `text`, `strong`, `em` or `time` runs",
            mapped,
        );
    }
}

#[test]
fn authatt2_retired_spellings_are_refused_with_replacements() {
    for mapped in [false, true] {
        // DOM `keydown` replaces Exact-only `key=` handler.
        let key_old = "component App\n  action hear(k: string)\n  view\n    input key=hear aria-label=\"Key\"\n";
        let key_new = "component App\n  action hear(k: string)\n  view\n    input keydown=hear aria-label=\"Key\"\n";
        let Err(errors) = compile(key_old, mapped) else {
            panic!("`key=` handler compiled");
        };
        assert!(
            errors.iter().any(|e| e.message.contains("`keydown`")),
            "{errors:?}"
        );
        let plan = compile(key_new, mapped).unwrap();
        assert_eq!(plan.handlers.len(), 1);
        assert_eq!(plan.handlers[0].event, exact_plan::EventKind::Key);

        // `:active { scale=... }` replaces `-exact-press-scale`.
        refused("button \"OK\" -exact-press-scale=0.97", ":active", mapped);
        refused("button \"OK\" press-scale=0.97", ":active", mapped);
        let press_plan = lower("button \"OK\"\n      :active\n        scale=0.97", mapped).unwrap();
        assert!(press_plan.nodes.iter().any(|n| n.bindings.iter().any(|id| {
            let b = press_plan.binding(id);
            b.kind == exact_plan::BindingKind::Style && b.id == StyleId::PressScale as u16
        })));
        refused(
            "button \"OK\"\n      :active\n        scale=0",
            "positive scale",
            mapped,
        );

        // Inverted-boolean AVKit media aliases name HTML's standard attributes with inversion warning.
        refused(
            "video \"/clip.mp4\" allowsPictureInPicturePlayback=false",
            "disablepictureinpicture",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" allowsPictureInPicturePlayback=false",
            "inverted boolean",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" entersFullScreenWhenPlaybackBegins=false",
            "playsinline",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" entersFullScreenWhenPlaybackBegins=false",
            "inverted boolean",
            mapped,
        );
        assert!(contract_lower::tags::renamed("allowsPictureInPicturePlayback").is_none());
        assert!(contract_lower::tags::renamed("entersFullScreenWhenPlaybackBegins").is_none());

        // Standalone `list listStyle="..."` replaces `list appearance="auto"`.
        refused(
            "list appearance=\"auto\"\n      section\n        text \"Row\"",
            "listStyle",
            mapped,
        );
        refused(
            "list appearance=\"none\" listStyle=\"inset-grouped\"\n      section\n        text \"Row\"",
            "appearance=\"none\"",
            mapped,
        );
        refused(
            "column listStyle=\"plain\"\n      text \"Row\"",
            "listStyle",
            mapped,
        );
        for style in ["inset-grouped", "grouped", "plain"] {
            let plan = lower(
                &format!("list listStyle=\"{style}\"\n      section\n        text \"Row\""),
                mapped,
            )
            .unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| {
                    row.kind == exact_plan::BindingKind::Prop
                        && row.id == exact_kernel_style::PropId::ListStyle as u16
                })
                .unwrap();
            assert!(row.written, "{style}");
        }
    }
    // `alertPart` and retired spellings are absent from authorable vocab.
    let listed: Vec<&str> = contract_lower::vocab::attrs()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for retired in [
        "key",
        "-exact-press-scale",
        "allowsPictureInPicturePlayback",
        "entersFullScreenWhenPlaybackBegins",
        "alertPart",
    ] {
        assert!(
            !listed.contains(&retired),
            "`{retired}` still in vocab::attrs()"
        );
    }
    assert!(listed.contains(&"keydown"));
    let tags: Vec<&str> = contract_lower::vocab::tags()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(tags.contains(&"strong") && tags.contains(&"em"));
}

/// The plan `list appearance="none"` lowered to before `listStyle` held the
/// projection choice (the base control's build of the same view).
const OWN_ROWS_DIGEST: &str = "fc154339087a0d574eff854025bf385597636b6fac9029e4e5e3353e83153426";

#[test]
fn a_lists_projection_is_its_list_style() {
    let rows = |plan: &Plan| {
        plan.nodes
            .iter()
            .flat_map(|node| node.bindings.iter())
            .map(|id| plan.binding(id))
            .any(|row| {
                row.kind == exact_plan::BindingKind::Prop
                    && row.id == exact_kernel_style::PropId::ListRows as u16
            })
    };
    let own = "list listStyle=\"none\" testId=\"feed\"\n      text \"Row\"\n      text \"Row\"";
    for mapped in [false, true] {
        // Rows of the author's own drawing: no cells, and the plan the old
        // spelling made, byte for byte.
        let plan = lower(own, mapped).unwrap();
        assert!(!rows(&plan));
        assert_eq!(sha(&plan), OWN_ROWS_DIGEST);
        // A list that says nothing is a list of cells, `appearance` or not
        // being no part of the choice.
        assert!(rows(
            &lower("list testId=\"feed\"\n      text \"Row\"", mapped).unwrap()
        ));
        for written in ["appearance=\"none\"", "appearance=\"auto\""] {
            refused(
                &format!("list {written}\n      text \"Row\""),
                "listStyle=\"none\"",
                mapped,
            );
        }
        refused(
            "column listStyle=\"none\"\n      text \"Row\"",
            "listStyle",
            mapped,
        );
        // A shared style chooses it too, and the list-owner check holds
        // after the class is expanded.
        for style in ["inset-grouped", "none"] {
            let source = format!("style Look\n  listStyle=\"{style}\"\n\ncomponent App\n  view\n    list class=Look\n      section\n        text \"Row\"\n");
            compile(&source, mapped).unwrap_or_else(|e| panic!("{style}: {e:?}"));
        }
        let Err(errors) = compile(
            "style Look\n  listStyle=\"inset-grouped\"\n\ncomponent App\n  view\n    column class=Look\n      text \"Row\"\n",
            mapped,
        ) else {
            panic!("a column took a list style");
        };
        assert!(
            errors.iter().any(|e| e.id == "lower-grouped-list"),
            "{errors:?}"
        );
    }
}

/// The press fixtures moved from `-exact-press-scale` to `:active` `scale`,
/// each with the plan the base control's build of its old spelling encoded:
/// the `:active` part written where the old row stood among the node's rows
/// lowers at that place.
const PRESS_FIXTURES: &[(&str, &str, &str)] = &[
    (
        "press",
        include_str!("fixtures/press.contract"),
        "252ea0fee36f860b6ff38eacff79ce790060608d762e683a9c32391b3b853c32",
    ),
    (
        "press-paint",
        include_str!("fixtures/press-paint.contract"),
        "2cb1c7fdfc26cafa65dddfda0bec3dfa8d0aac5be89ce3efd2b6c09b481c7e2e",
    ),
    (
        "rowsmore",
        include_str!("fixtures/rowsmore.contract"),
        "d57116bb1b6bdc1ac04f99274260df4c67013009901b3d1db4f34211a5f220f7",
    ),
    (
        "motion-feel",
        include_str!("../../corpus/motion-feel.contract"),
        "d3ff4e1f60ae2ed3ded2b25072adcafe49fd14d87b539c7536cbfda802bf4b03",
    ),
];

/// `source` with each `:active` part holding only a `scale` folded back to
/// the retired row on the line above, the rows below it joined there: the
/// spelling the fixture had before it was migrated. Also how many it folded.
fn retired(source: &str) -> (String, usize) {
    let lines: Vec<&str> = source.lines().collect();
    let (mut out, mut folded, mut i) = (Vec::<String>::new(), 0, 0);
    while i < lines.len() {
        let depth = |l: &str| l.len() - l.trim_start().len();
        let part = matches!(lines[i].trim(), ":active" | ":active:")
            && lines
                .get(i + 1)
                .is_some_and(|l| l.trim().starts_with("scale="))
            && lines
                .get(i + 2)
                .is_some_and(|l| depth(l) == depth(lines[i]));
        if part {
            let value = lines[i + 1].trim().trim_start_matches("scale=");
            let owner = out.last_mut().expect("the owner's line");
            let base = owner.strip_suffix(':').unwrap_or(owner).to_string();
            *owner = format!(
                "{base} -exact-press-scale={value} {}",
                lines[i + 2].trim_start()
            );
            folded += 1;
            i += 3;
        } else {
            out.push(lines[i].to_string());
            i += 1;
        }
    }
    (out.join("\n") + "\n", folded)
}

#[test]
fn migrated_press_fixtures_keep_their_plans() {
    for mapped in [false, true] {
        for ((name, source, digest), parts) in PRESS_FIXTURES.iter().zip([1, 1, 2, 2]) {
            let plan = compile(source, mapped).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(sha(&plan), *digest, "{name}");
            // `contract migrate` writes the fixture from its retired
            // spelling and yields the exact same plan.
            let (before, folded) = retired(source);
            assert_eq!(folded, parts, "{name}: the retired rows");
            assert!(before.contains("-exact-press-scale="), "{name}");
            let after = contract_syntax::migrate::migrate(&before)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(sha(&compile(&after, mapped).unwrap()), *digest, "{name}");
        }
        // Seed: the part after the node's other rows, where the migrator
        // once put it, lowers after them: another plan, which the digest
        // check refuses.
        let (_, press, digest) = PRESS_FIXTURES[0];
        let (before, _) = retired(press);
        let line = "      button press=press -exact-press-scale=0.8 testId=\"shrinks\" width=200 height=80 background-color=\"#2563eb\" border-width=0 border-radius=12\n";
        assert_eq!(before.matches(line).count(), 1, "the seed's anchor");
        let trailing = before.replace(
            line,
            "      button press=press testId=\"shrinks\" width=200 height=80 background-color=\"#2563eb\" border-width=0 border-radius=12:\n        :active:\n          scale=0.8\n",
        );
        assert_ne!(sha(&compile(&trailing, mapped).unwrap()), digest);
    }
}

#[test]
fn time_names_a_link_from_datetime() {
    for mapped in [false, true] {
        lower(
            "link href=\"/schedule\"\n      time datetime=0 format=\"date-full\"",
            mapped,
        )
        .unwrap();
    }
}

#[test]
fn detail_search_requires_a_header_search_and_a_named_result_root() {
    let source = r#"column:
      header:
        input type="search" aria-label="Find" aria-controls="results" searchResultsPlacement="detail"
      column id="results":
        text "Results""#;
    for mapped in [false, true] {
        lower(source, mapped).unwrap();
        for bad in [
            source.replace("header:", "column:"),
            source.replace("\"search\"", "\"text\""),
            source.replace("\"detail\"", "\"sidebar\""),
            source.replace("aria-controls=\"results\"", ""),
            source.replace("aria-controls=\"results\"", "aria-controls=\" \""),
        ] {
            let errs = lower(&bad, mapped).err().expect("invalid placement");
            assert!(
                errs.iter()
                    .any(|e| e.message.contains("searchResultsPlacement")),
                "{errs:?}"
            );
        }
    }
}

#[test]
fn spring_loading_belongs_to_a_link_with_a_destination() {
    for mapped in [false, true] {
        let source = r#"component App
  state loading = true
  view:
    link href="/collections" springload=loading:
      text "Collections"
"#;
        compile(source, mapped).unwrap();
        for bad in [
            source.replace("link href=\"/collections\"", "view"),
            source.replace("href=\"/collections\" ", ""),
            source.replace("springload=loading", "springload=1"),
        ] {
            let errors = compile(&bad, mapped).err().expect("invalid spring loading");
            assert!(
                errors.iter().any(|e| e.message.contains("springload")),
                "{errors:?}"
            );
        }
    }
}
