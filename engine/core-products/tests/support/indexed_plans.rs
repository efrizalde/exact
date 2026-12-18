use exact_plan::{asm::Asm, builder::PlanBuilder, Stdlib, TypeKind, Value};
use std::{fmt::Write, fs, path::Path};

/// Write release links whose bodies exceed the slice pattern cutoff, and a copy whose added
/// literal bodies also exceed the 4,096-body cap on compiled steps, with their plans.
pub fn write(output: &Path) {
    let mut source = String::from("component App:\n  state n = 0\n  action pick(v: number):\n    n = v\n  view:\n    column:\n      text (n == 0 ? \"Zero\" : n.toString())\n");
    for i in (0..320).rev().chain([42, 42]) {
        writeln!(source, "      button \"Pick\" press=pick({i})").unwrap();
    }
    // Separate two varying operands by enough shared code to exercise template lookup.
    let middle = " + n".repeat(20);
    for i in 0..8 {
        writeln!(
            source,
            "      button \"Pair\" press=pick({i}{middle} + {i})"
        )
        .unwrap();
    }
    let indexed = contract::compile(&source).unwrap();
    let mut builder = PlanBuilder::from_plan(indexed.clone());
    let num = builder.primitive(TypeKind::Number);
    for i in 0..4_100 {
        let body = builder.constant(&Value::Number(f64::from(i) + 0.5));
        builder.derive(&format!("d{i}"), num, body);
    }
    // Calls share one opcode but each needs its own selected handler.
    let mut calls = Asm::new();
    calls.number(1.5).call(Stdlib::Round).call(Stdlib::Floor);
    let body = builder.code(calls);
    builder.derive("rounded", num, body);
    let mut capped = builder.finish().unwrap();
    capped
        .code
        .to_mut()
        .resize(64 * 1024, exact_plan::Opcode::Return as u8);
    for (name, plan) in [("indexed", indexed), ("capped", capped)] {
        fs::write(output.join(format!("{name}.plan")), plan.encode()).unwrap();
        let links = exact_core_link::emit(&plan).unwrap();
        fs::write(output.join(format!("{name}.links.rs")), &links).unwrap();
        if name == "indexed" {
            let mut updates = links;
            exact_core_link::enable_plan_updates(&mut updates);
            fs::write(output.join("updates.links.rs"), updates).unwrap();
        }
    }
}
