use std::{env, fs, process};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!(
            "usage: exact-core-link <app.plan> <core-links.rs> [--images] [--tier2] [--app-module-development] | --font-stacks <app.plan> <out.json> | <query>... <app.plan>\nqueries: --has-images --has-image-events --has-tier2 --has-clock --has-wall-clock --has-wakelock --has-root-settings --has-app-sources --has-video --has-video-controls --has-transforms --has-gradients --has-scroll-snap --has-layout-motion --has-list-reveals --has-field-commands --has-list-placement --has-clipboard-writer=<app.json> --has-hrefs --has-vectors --has-fonts --has-font-typography --material-sp --has-color-scheme --has-accent-color --has-colour-roles --has-dialogs --has-date-picker --has-routes --tier2-text --has-paragraphs --has-field-sizing"
        );
        process::exit(2);
    }
    if args[1].starts_with("--has-") || matches!(args[1].as_str(), "--tier2-text" | "--material-sp")
    {
        let plan = read_plan(args.last().unwrap());
        let mut answers = Vec::new();
        for query in &args[1..args.len() - 1] {
            let flag = match query.as_str() {
                "--has-image-events" => exact_core_link::plan_uses_image_events(&plan),
                "--has-images" => exact_core_link::plan_uses_images(&plan),
                "--has-wakelock" => exact_core_plan::wakelock_required(&plan),
                "--has-root-settings" => plan.root_settings_required(),
                "--has-clock" => !exact_core_plan::never_wakes(&plan),
                "--has-wall-clock" => exact_origin_state::time::reads_wall_clock(&plan),
                "--has-video" => exact_core_link::plan_uses_video(&plan),
                "--has-video-controls" => exact_core_link::plan_uses_video_controls(&plan),
                "--has-transforms" => exact_core_link::plan_uses_android_transforms(&plan),
                "--has-gradients" => exact_core_link::plan_uses_gradient(&plan),
                "--has-scroll-snap" => exact_core_plan::native_tables::uses_scroll_snap(&plan),
                "--has-list-placement" => exact_core_plan::lists::places(&plan),
                "--has-layout-motion" => exact_core_plan::presentation::uses_layout_motion(&plan),
                "--has-list-reveals" => exact_core_plan::list_seek_required(&plan),
                "--has-field-commands" => exact_core_link::plan_uses_field_commands(&plan),
                flag if flag.starts_with("--has-clipboard-writer=") => {
                    let path = std::path::Path::new(flag.split_once('=').unwrap().1);
                    exact_core_link::app_clipboard_writer(&plan, path).unwrap_or_else(|e| fail(e))
                }
                "--has-hrefs" => exact_core_link::plan_uses_hrefs(&plan),
                "--has-app-sources" => exact_core_plan::has_app_sources(&plan),
                "--has-vectors" => exact_core_link::plan_uses_vectors(&plan),
                "--has-fonts" => exact_core_link::plan_uses_custom_fonts(&plan),
                "--has-font-typography" => exact_core_link::plan_uses_android_typography(&plan),
                "--material-sp" => {
                    answers.push(material_sp(&plan));
                    continue;
                }
                "--has-color-scheme" => exact_core_link::plan_uses_color_scheme(&plan),
                "--has-accent-color" => exact_core_link::plan_uses_accent_color(&plan),
                "--has-colour-roles" => exact_core_link::plan_uses_colour_roles(&plan),
                "--has-date-picker" => exact_core_plan::needs_date_picker(&plan),
                "--has-dialogs" => exact_core_link::plan_uses_dialogs(&plan),
                "--has-field-sizing" => exact_core_link::plan_uses_growing_textarea(&plan),
                "--has-paragraphs" => exact_core_link::plan_uses_paragraphs(&plan),
                "--has-routes" => plan.router.is_some(),
                "--has-tier2" => exact_core_link::plan_needs_tier2_text(&plan),
                "--tier2-text" => {
                    let promotions = exact_core_link::plan_tier2_text_promotions(&plan);
                    if !promotions.is_empty() {
                        let diagnostic =
                            exact_core_link::format_tier2_promotion_diagnostic(&promotions);
                        eprintln!("exact-core-link: {diagnostic}");
                    }
                    !promotions.is_empty()
                }
                _ => {
                    eprintln!("unknown plan query: {query}");
                    process::exit(2);
                }
            };
            answers.push(if flag { "1" } else { "0" }.to_owned());
        }
        println!("{}", answers.join(" "));
        return;
    }
    if args.len() == 4 && args[1] == "--font-stacks" {
        let plan = read_plan(&args[2]);
        if let Some(json) = exact_core_link::serialize_custom_font_stacks(&plan) {
            write(&args[3], json);
            println!("1");
        } else {
            println!("0");
        }
        return;
    }
    let plan = read_plan(&args[1]);
    let images = args.iter().skip(3).any(|a| a == "--images");
    let tier2 = args.iter().skip(3).any(|a| a == "--tier2");
    let emitted = if args[3..].iter().any(|s| s == "--app-module-development") {
        exact_core_link::emit_module_development(&plan, images, tier2)
    } else {
        match (images, tier2) {
            (true, true) => exact_core_link::emit_images_tier2(&plan),
            (true, false) => exact_core_link::emit_images(&plan),
            (false, true) => exact_core_link::emit_tier2(&plan),
            (false, false) => exact_core_link::emit(&plan),
        }
    };
    let source =
        emitted.unwrap_or_else(|refusal| fail(format_args!("core link refused: {refusal}")));
    write(&args[2], source);
}

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    process::exit(1)
}

fn write(path: &str, bytes: impl AsRef<[u8]>) {
    fs::write(path, bytes).unwrap_or_else(|e| fail(format_args!("write {path}: {e}")));
}

fn read_plan(input: &str) -> exact_plan::Plan {
    let bytes = fs::read(input).unwrap_or_else(|e| fail(format_args!("read {input}: {e}")));
    exact_plan::Plan::decode(&bytes).unwrap_or_else(|e| fail(format_args!("decode {input}: {e}")))
}

fn material_sp(plan: &exact_plan::Plan) -> String {
    let links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    let named = |binding| exact_core_plan::names_text_style(plan, &binding, links);
    if plan.bindings.iter().any(named) {
        exact_core::style_ir::named::MATERIAL_SP
            .map(|n| n.to_string())
            .join(",")
    } else {
        "0".into()
    }
}

#[test]
fn only_named_text_selects_material_samples() {
    let samples = |node| {
        let source = format!("component App:\n  state flag = true\n  view:\n    {node}\n");
        material_sp(&contract::compile(&source).unwrap())
    };
    for node in [
        r#"text "a""#,
        r#"text "a" font-size=16"#,
        r#"text "a" font-size="1rem""#,
    ] {
        assert_eq!(samples(node), "0", "{node}");
    }
    for node in [
        r#"h1 "a""#,
        r#"text "a" font="-exact-title1""#,
        r#"text "a" font-size="min(-exact-title1, 32px)""#,
        r#"text "a" font-size=(flag ? "-exact-caption2" : "12px")"#,
    ] {
        assert_eq!(samples(node), "11,12,14,16,20,22,24,28,32,36,44", "{node}");
    }
}
