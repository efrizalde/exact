use std::{env, fmt::Write, fs, path::PathBuf};

#[path = "tests/support/selection_cases.rs"]
mod selection_cases;

fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let source = r##"component App:
  view:
    column flex=1:
      list listStyle="inset-grouped" height=220 testId="form":
        section:
          row testId="item":
            text "Name"
        section background-color="transparent":
          row testId="bare":
            text "Profile"
      list listStyle="inset-grouped" height=220 background-color="light-dark(#f2f2f7, #000000)" testId="custom":
        section:
          row:
            text "Setting"
      view background-color="light-dark(#ffffff, #1c1c1e)" border-radius=26 width=80 height=40 testId="authored"
"##;
    let form = contract::compile(source).unwrap();
    let theme = r##"theme:
  grouped-background = "#abcdee"
  secondary-grouped-background = "#c8102e"

"##;
    let themed = contract::compile(&format!("{theme}{source}")).unwrap();
    fs::write(output.join("apple-themed.plan"), themed.encode()).unwrap();
    fs::write(output.join("apple-form.plan"), form.encode()).unwrap();
    for (name, links) in [
        (
            "themed",
            exact_core_link::emit_appkit(&themed, false, false, false, false),
        ),
        (
            "mac",
            exact_core_link::emit_appkit(&form, false, false, false, false),
        ),
        (
            "ios",
            exact_core_link::emit_uikit(&form, false, false, false, false),
        ),
    ] {
        let links = links.unwrap();
        fs::write(output.join(format!("apple-form-{name}.rs")), links).unwrap();
    }

    let mut source = String::from("component App:\n  state n = 0\n  action pick(v: number):\n    n = v\n  view:\n    column:\n");
    for i in (0..320).rev().chain([42, 42]) {
        writeln!(source, "      button \"Pick\" press=pick({i})").unwrap();
    }
    let plan = contract::compile(&source).unwrap();
    fs::write(output.join("indexed.plan"), plan.encode()).unwrap();
    let links = exact_core_link::emit(&plan).unwrap();
    fs::write(output.join("indexed.links.rs"), links).unwrap();

    for (name, source) in [
        ("hello", "../../apps/hello/app.contract"),
        (
            "opacity-only",
            "../core-engine/tests/fixtures/opacity-only.contract",
        ),
        (
            "line-clamp",
            "../core-link/tests/fixtures/line-clamp.contract",
        ),
        ("colour", "../core-link/tests/fixtures/colour.contract"),
        ("list", "fixtures/list-product.contract"),
        (
            "display-fill",
            "../core-plan/tests/fixtures/display-length-fill.contract",
        ),
        (
            "display-nested",
            "../core-plan/tests/fixtures/display-length-nested.contract",
        ),
        ("route", "fixtures/route-product.contract"),
    ] {
        println!("cargo:rerun-if-changed={source}");
        let plan = contract::compile(&fs::read_to_string(source).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let links = if name == "line-clamp" {
            exact_core_link::emit_uikit(&plan, false, false, true, false)
        } else {
            exact_core_link::emit(&plan)
        }
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        fs::write(output.join(format!("{name}.plan")), plan.encode()).unwrap();
        fs::write(output.join(format!("{name}.links.rs")), links).unwrap();
    }
    for &(name, source, fragment, replacement) in selection_cases::CASES {
        let without = source.replace(fragment, replacement);
        for (variant, source) in [("with", source), ("without", without.as_str())] {
            let mut plan = if name == "theme" && variant == "with" {
                let folder = output.join("selection-theme");
                fs::create_dir_all(&folder).unwrap();
                fs::write(folder.join("app.contract"), source).unwrap();
                fs::write(
                    folder.join("app.forma"),
                    "forma themed\n\ntheme\n  ink = #123456 scheme=fixed\n",
                )
                .unwrap();
                contract::compile_path(&folder.join("app.contract"))
            } else {
                contract::compile(source)
            }
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            if name == "display-length" {
                let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
                builder.theme_entry("flex", "", "#123456");
                plan = builder.finish().unwrap();
            }
            if name == "metric" {
                if variant == "with" {
                    let at = plan
                        .strings
                        .iter()
                        .position(|word| word == "0.875em")
                        .unwrap();
                    plan.strings.set(at, "-exact-grouped-card-inset");
                }
                for binding in plan.bindings.to_mut().iter_mut() {
                    if binding.id == exact_schema::StyleId::MarginLeft as u16
                        && binding.kind == exact_plan::BindingKind::Style
                    {
                        binding.written = false;
                    }
                }
            }
            if name == "offset-basis" {
                // A sibling's token resolves to the relative child's literal inset.
                let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
                builder.theme_token("25%", "", "50%", 1, &[]);
                plan = builder.finish().unwrap();
            }
            let links = exact_core_link::emit(&plan).unwrap_or_else(|e| panic!("{name}: {e}"));
            fs::write(output.join(format!("{name}.{variant}.rs")), links).unwrap();
            if variant == "with" {
                fs::write(output.join(format!("{name}.plan")), plan.encode()).unwrap();
            }
        }
    }
}
