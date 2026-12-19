//! Every roster package's slices generate together: a Kotlin or Swift package build declares
//! each enum and shape its slices reach once in the types file, and each slice's argument
//! types, callback handles and interface once in that slice's file, and nothing else; a
//! single-slice file declares exactly what its slice reaches and owns (LLP 1172.008 E3, P9).
//!
//! The Kotlin leg compiles every multi-slice package's generated files, with the runtime
//! types, in one Kotlin compiler run found as `kotlin_tools` says.
#![forbid(unsafe_code)]

mod kotlin_tools;

use exact_module_registry::all_roster_packages;
use exact_module_schema::codegen::{
    generate_kotlin, generate_kotlin_package, generate_rust, generate_swift6,
    generate_swift6_package, reachable_types, GeneratedFile,
};
use exact_module_schema::{CallbackDecl, ModuleSchema, TypeRef};
use std::collections::BTreeMap;

/// Roster packages that declare more than one slice.
const MULTI_SLICE_PACKAGES: usize = 7;
/// Roster slices whose siblings reach a type they do not.
const SLICES_WITH_FOREIGN_TYPES: usize = 6;

fn slices(schema: &ModuleSchema) -> Vec<&str> {
    schema.slices.iter().map(|s| s.name.as_str()).collect()
}

/// The top-level type names a generated Kotlin, Swift or Rust file declares, in order.
fn declared_names(content: &str) -> Vec<&str> {
    const KEYWORDS: [&str; 10] = [
        "enum class ",
        "data class ",
        "object ",
        "interface ",
        "public enum ",
        "public struct ",
        "public protocol ",
        "pub enum ",
        "pub struct ",
        "pub trait ",
    ];
    content
        .lines()
        .filter_map(|line| KEYWORDS.iter().find_map(|k| line.strip_prefix(k)))
        .map(|rest| {
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect()
}

/// Every name declared more than once across `files`, with the files that declare it.
fn duplicate_declarations(files: &[GeneratedFile]) -> Vec<String> {
    let mut seen: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for file in files {
        for name in declared_names(&file.content) {
            seen.entry(name).or_default().push(&file.relative_path);
        }
    }
    (seen.into_iter())
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(name, paths)| format!("{name} in {}", paths.join(", ")))
        .collect()
}

fn type_names(schema: &ModuleSchema, slices: &[&str]) -> Vec<String> {
    let types = reachable_types(schema, slices);
    (types.enums.iter().map(|e| e.name.clone()))
        .chain(types.shapes.iter().map(|s| s.name.clone()))
        .collect()
}

/// Types the other slices of `schema` reach and `slice` does not.
fn foreign_types(schema: &ModuleSchema, slice: &str) -> Vec<String> {
    let own = type_names(schema, &[slice]);
    let others: Vec<&str> = slices(schema).into_iter().filter(|s| *s != slice).collect();
    (type_names(schema, &others).into_iter())
        .filter(|n| !own.contains(n))
        .collect()
}

/// Types `file`, generated for `slice`, declares although only other slices reach them.
fn p9_violations(schema: &ModuleSchema, slice: &str, file: &GeneratedFile) -> Vec<String> {
    let foreign = foreign_types(schema, slice);
    (declared_names(&file.content).into_iter())
        .filter(|n| foreign.iter().any(|f| f == n))
        .map(|n| format!("{} declares {n}", file.relative_path))
        .collect()
}

/// `s` with its first letter upper-cased, as the generators name operations.
fn upper_first(s: &str) -> String {
    let mut chars = s.chars();
    (chars.next().into_iter().map(|c| c.to_ascii_uppercase()))
        .chain(chars)
        .collect()
}

/// `id` in Pascal case, splitting at each character that is not a letter or digit.
fn pascal(id: &str) -> String {
    (id.split(|c: char| !c.is_ascii_alphanumeric()))
        .map(upper_first)
        .collect()
}

/// The argument types, callback handles and interface a Kotlin or Swift file of `slice`
/// declares, derived from the slice's operations.
fn slice_names(schema: &ModuleSchema, slice: &str) -> Vec<String> {
    let prefix = pascal(&schema.package_id);
    let mut names = Vec::new();
    for op in schema.operations.iter().filter(|o| o.slice == slice) {
        let op_name = upper_first(&op.name);
        names.push(format!("{prefix}_{op_name}Args"));
        for cb in &op.callbacks {
            names.push(format!(
                "{prefix}_{op_name}_{}Callback",
                upper_first(&cb.name)
            ));
        }
    }
    names.push(format!("{prefix}{}Slice", pascal(slice)));
    names
}

/// The argument structs and trait a Rust file of `slice` declares.
fn rust_slice_names(schema: &ModuleSchema, slice: &str) -> Vec<String> {
    let mut names: Vec<String> = (schema.operations.iter())
        .filter(|o| o.slice == slice)
        .map(|op| format!("{}Args", upper_first(&op.name)))
        .collect();
    let module = format!("{}_{slice}", schema.package_id);
    names.push(format!("{}Shim", pascal(&module)));
    names
}

/// How `file`'s declarations differ from `expected`: each expected name declared other
/// than once, and each name declared that is not expected.
fn audit(file: &GeneratedFile, expected: &[String]) -> Vec<String> {
    let declared = declared_names(&file.content);
    let mut failures = Vec::new();
    for name in expected {
        let count = declared.iter().filter(|d| **d == name.as_str()).count();
        if count != 1 {
            failures.push(format!("{} declares {name} {count}x", file.relative_path));
        }
    }
    for name in declared {
        if !expected.iter().any(|e| e == name) {
            failures.push(format!("{} declares unexpected {name}", file.relative_path));
        }
    }
    failures
}

/// What is wrong with one package build of every slice of `schema`: the types file holds
/// exactly the reached enums and shapes (and is absent when there are none), and each slice
/// file exactly its slice's argument types, callback handles and interface.
fn package_failures(schema: &ModuleSchema, files: &[GeneratedFile]) -> Vec<String> {
    let all = slices(schema);
    let types = type_names(schema, &all);
    let mut failures: Vec<String> = duplicate_declarations(files);
    let is_swift = files
        .first()
        .is_some_and(|f| f.relative_path.ends_with(".swift"));
    let (dir, ext) = if is_swift {
        ("generated/swift", "swift")
    } else {
        ("generated/kotlin", "kt")
    };
    let prefix = pascal(&schema.package_id);
    let mut expected_paths = Vec::with_capacity(all.len() + usize::from(!types.is_empty()));
    let types_path = (!types.is_empty()).then(|| format!("{dir}/{prefix}_types.{ext}"));
    if let Some(ref p) = types_path {
        expected_paths.push(p.clone());
    }
    for slice in &all {
        expected_paths.push(format!("{dir}/{prefix}_{slice}.{ext}"));
    }
    let actual_paths: Vec<&str> = files.iter().map(|f| f.relative_path.as_str()).collect();
    let expected_refs: Vec<&str> = expected_paths.iter().map(String::as_str).collect();
    if actual_paths != expected_refs {
        failures.push(format!(
            "{}: expected files {expected_refs:?}, got {actual_paths:?}",
            schema.package_id
        ));
    }
    let by_path: BTreeMap<&str, &GeneratedFile> = files
        .iter()
        .map(|f| (f.relative_path.as_str(), f))
        .collect();
    if let Some(ref p) = types_path {
        if let Some(file) = by_path.get(p.as_str()) {
            failures.extend(audit(file, &types));
        } else {
            failures.push(format!("{}: missing {p}", schema.package_id));
        }
    }
    for slice in &all {
        let p = format!("{dir}/{prefix}_{slice}.{ext}");
        if let Some(file) = by_path.get(p.as_str()) {
            failures.extend(audit(file, &slice_names(schema, slice)));
        } else {
            failures.push(format!("{}: missing {p}", schema.package_id));
        }
    }
    failures
}

/// What is wrong with the single-slice Kotlin, Swift and Rust files of `slice`: each
/// declares exactly the types the slice reaches and the names it owns.
fn single_slice_failures(schema: &ModuleSchema, slice: &str) -> Vec<String> {
    let types = type_names(schema, &[slice]);
    let with = |own: Vec<String>| -> Vec<String> { types.iter().cloned().chain(own).collect() };
    let mut failures = audit(
        &generate_kotlin(schema, slice).unwrap(),
        &with(slice_names(schema, slice)),
    );
    let swift = generate_swift6(schema, slice, "ExactModules").unwrap();
    failures.extend(audit(&swift, &with(slice_names(schema, slice))));
    let rust = generate_rust(schema, slice).unwrap();
    failures.extend(audit(&rust, &with(rust_slice_names(schema, slice))));
    failures
}

fn kotlin_package(schema: &ModuleSchema) -> Vec<GeneratedFile> {
    generate_kotlin_package(schema, &slices(schema)).unwrap()
}

fn swift_package(schema: &ModuleSchema) -> Vec<GeneratedFile> {
    generate_swift6_package(schema, &slices(schema), "ExactModules").unwrap()
}

#[test]
fn every_package_build_declares_each_type_and_interface_once() {
    let mut multi = Vec::new();
    let mut failures = Vec::new();
    for item in all_roster_packages() {
        let schema = &item.schema;
        for files in [kotlin_package(schema), swift_package(schema)] {
            failures.extend(package_failures(schema, &files));
        }
        if schema.slices.len() > 1 {
            multi.push(schema.package_id.clone());
        }
    }
    assert_eq!(failures, Vec::<String>::new());
    println!("{} multi-slice packages: {multi:?}", multi.len());
    assert_eq!(multi.len(), MULTI_SLICE_PACKAGES, "{multi:?}");
    for id in ["@exact/media", "@exact/webview"] {
        assert!(multi.iter().any(|m| m == id), "{id} is not multi-slice");
    }
}

#[test]
fn every_single_slice_file_declares_exactly_what_its_slice_reaches_and_owns() {
    let mut failures = Vec::new();
    let mut with_foreign = Vec::new();
    let mut files = 0;
    for item in all_roster_packages() {
        let schema = &item.schema;
        for slice in slices(schema) {
            failures.extend(single_slice_failures(schema, slice));
            files += 3;
            if !foreign_types(schema, slice).is_empty() {
                with_foreign.push(format!("{}:{slice}", schema.package_id));
            }
        }
    }
    assert_eq!(failures, Vec::<String>::new());
    println!("{files} single-slice files audited");
    println!(
        "{} slices with foreign types: {with_foreign:?}",
        with_foreign.len()
    );
    assert_eq!(
        with_foreign.len(),
        SLICES_WITH_FOREIGN_TYPES,
        "{with_foreign:?}"
    );
    for slice in ["@exact/webview:embed", "@exact/media:camera"] {
        assert!(with_foreign.iter().any(|s| s == slice), "{slice}");
    }
}

/// Seed (W1): a package build missing one argument type, one callback handle or one
/// interface, or declaring a type no slice reaches, is refused naming it.
#[test]
fn seeded_missing_and_extra_declarations_are_refused() {
    let packages = all_roster_packages();
    let media = &packages
        .iter()
        .find(|p| p.schema.package_id == "@exact/media")
        .unwrap()
        .schema;
    for (files, from, to) in [
        (
            kotlin_package(media),
            "object ExactMedia_TakePhotoArgs {",
            "object ExactMedia_TakePhotoArgz {",
        ),
        (
            swift_package(media),
            "public struct ExactMedia_TakePhotoArgs:",
            "public struct ExactMedia_TakePhotoArgz:",
        ),
    ] {
        let mut seeded = files.clone();
        let camera = seeded.last_mut().unwrap();
        assert_eq!(camera.content.matches(from).count(), 1, "{from}");
        camera.content = camera.content.replace(from, to);
        let path = camera.relative_path.clone();
        let refused = package_failures(media, &seeded);
        println!("seed refused: {refused:?}");
        assert_eq!(
            refused,
            [
                format!("{path} declares ExactMedia_TakePhotoArgs 0x"),
                format!("{path} declares unexpected ExactMedia_TakePhotoArgz"),
            ]
        );
    }

    // An unreached schema enum (`AudioCodec`) added to the types file.
    let mut seeded = kotlin_package(media);
    seeded[0]
        .content
        .push_str("enum class AudioCodec(val wire: String) {\n    AAC(\"aac\");\n}\n");
    let refused = package_failures(media, &seeded);
    assert_eq!(
        refused,
        ["generated/kotlin/ExactMedia_types.kt declares unexpected AudioCodec"]
    );

    // A callback handle removed, on a schema whose operation declares a callback.
    let mut with_callback = media.clone();
    with_callback.operations[0].callbacks.push(CallbackDecl {
        name: "onProgress".into(),
        args: vec![],
        result: TypeRef::Unit,
        budget_ms: 50,
        allowed_reentrant_ops: vec![],
    });
    let mut handles = 0;
    let handle = (slices(&with_callback).into_iter())
        .flat_map(|slice| slice_names(&with_callback, slice))
        .find(|n| n.ends_with("Callback"))
        .expect("operation with callback must generate a Callback handle");
    for mut files in [
        kotlin_package(&with_callback),
        swift_package(&with_callback),
    ] {
        let owner = files
            .iter_mut()
            .find(|f| declared_names(&f.content).contains(&handle.as_str()))
            .unwrap();
        owner.content = owner.content.replace(&handle, &format!("{handle}Gone"));
        let want = format!("{} declares {handle} 0x", owner.relative_path);
        let refused = package_failures(&with_callback, &files);
        assert!(refused.contains(&want), "{refused:?}");
        handles += 1;
    }
    println!("callback handle seed refused in {handles} package builds");
    assert_eq!(handles, 2);
}

#[test]
fn unknown_and_repeated_slice_names_are_refused_for_every_package() {
    for item in all_roster_packages() {
        let schema = &item.schema;
        let first = schema.slices[0].name.as_str();
        let id = &schema.package_id;
        assert!(generate_kotlin(schema, "no-such-slice").is_err(), "{id}");
        assert!(
            generate_swift6(schema, "no-such-slice", "M").is_err(),
            "{id}"
        );
        assert!(generate_rust(schema, "no-such-slice").is_err(), "{id}");
        assert!(generate_kotlin_package(schema, &[first, "no-such-slice"]).is_err());
        assert!(generate_swift6_package(schema, &["no-such-slice"], "M").is_err());
        assert!(generate_kotlin_package(schema, &[first, first]).is_err());
        assert!(generate_swift6_package(schema, &[first, first], "M").is_err());
        assert!(generate_kotlin_package(schema, &[]).is_err());
    }
}

/// Seed (W1): a package build whose every slice file also carries the types file's
/// declarations is refused in every multi-slice package that generates a type.
#[test]
fn seeded_types_in_every_slice_file_are_refused_in_every_package() {
    let mut refused = Vec::new();
    let mut generating = 0;
    for item in all_roster_packages() {
        let schema = &item.schema;
        if schema.slices.len() < 2 {
            continue;
        }
        for mut files in [kotlin_package(schema), swift_package(schema)] {
            if files.len() == schema.slices.len() {
                continue;
            }
            generating += 1;
            let types = files[0].content.clone();
            for file in &mut files[1..] {
                file.content = format!("{types}{}", file.content);
            }
            let failures = package_failures(schema, &files);
            if !failures.is_empty() {
                refused.push(failures[0].clone());
            }
        }
    }
    println!(
        "seed refused in {} of {generating} builds: {refused:?}",
        refused.len()
    );
    assert_eq!(refused.len(), generating);
    assert_eq!(generating, 2 * MULTI_SLICE_PACKAGES);
}

/// Seed (W1): a single-slice file generated without reachability filtering is refused for
/// every slice whose siblings reach a type it does not.
#[test]
fn seeded_unfiltered_single_slice_files_are_refused_by_the_p9_check() {
    let mut refused = 0;
    for item in all_roster_packages() {
        let schema = &item.schema;
        let every_type = kotlin_package(schema);
        for slice in slices(schema) {
            let mut file = generate_kotlin(schema, slice).unwrap();
            file.content = format!("{}{}", every_type[0].content, file.content);
            if !p9_violations(schema, slice, &file).is_empty() {
                refused += 1;
            }
        }
    }
    println!("seed refused for {refused} slices");
    assert_eq!(refused, SLICES_WITH_FOREIGN_TYPES);
}

/// Compiles the runtime types and `files` (by package) with `-Werror` in one Kotlin
/// compiler run; the compiler's report when it refuses.
fn compile(name: &str, files: &[(String, GeneratedFile)]) -> Result<(), String> {
    let dir = kotlin_tools::scratch(name);
    let mut sources = vec![kotlin_tools::runtime()];
    for (package, file) in files {
        let path = dir.join("src").join(package).join(&file.relative_path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &file.content).unwrap();
        sources.push(path);
    }
    let lib = kotlin_tools::kotlin_lib();
    let classpath = [kotlin_tools::jar(&lib, "kotlin-stdlib-")];
    let output = kotlin_tools::kotlinc(&classpath, &["-Werror"], &dir.join("classes"), &sources);
    let _ = std::fs::remove_dir_all(&dir);
    if output.status.success() {
        Ok(())
    } else {
        Err(kotlin_tools::report(&output))
    }
}

/// The first multi-slice roster package two of whose slices reach one type, with that type.
fn shared_type(packages: &[ModuleSchema]) -> (&ModuleSchema, String) {
    for schema in packages {
        let all = slices(schema);
        for (i, a) in all.iter().enumerate() {
            let reached = type_names(schema, &[a]);
            for b in &all[i + 1..] {
                if let Some(t) = type_names(schema, &[b])
                    .into_iter()
                    .find(|t| reached.contains(t))
                {
                    return (schema, t);
                }
            }
        }
    }
    panic!("no roster package has two slices that reach one type")
}

/// The multi-slice package builds compile; a package's single-slice files, compiled
/// together as one app would, are refused for the type two of its slices share.
#[test]
#[ignore = "needs a JDK and a Kotlin compiler"]
fn multi_slice_kotlin_packages_compile_and_their_single_slice_files_together_do_not() {
    let multi: Vec<ModuleSchema> = all_roster_packages()
        .into_iter()
        .map(|item| item.schema)
        .filter(|schema| schema.slices.len() > 1)
        .collect();
    assert_eq!(multi.len(), MULTI_SLICE_PACKAGES);
    let package_files: Vec<(String, GeneratedFile)> = multi
        .iter()
        .flat_map(|schema| {
            let id = schema.package_id.replace(['@', '/'], "_");
            kotlin_package(schema)
                .into_iter()
                .map(move |f| (id.clone(), f))
        })
        .collect();
    let generated = package_files.len();
    compile("package-codegen-kotlin", &package_files).unwrap();
    println!("compiled {generated} files of {} packages", multi.len());

    // Seed (W1): the single-slice files of a package whose slices share a type, as an app
    // linking both compiled them before package builds.
    let (schema, shared) = shared_type(&multi);
    let single_files: Vec<(String, GeneratedFile)> = slices(schema)
        .into_iter()
        .map(|slice| {
            (
                "single".to_string(),
                generate_kotlin(schema, slice).unwrap(),
            )
        })
        .collect();
    let refused = compile("package-codegen-kotlin-seed", &single_files).unwrap_err();
    // The compiler reports each redeclaration with the declaration on the next line.
    let lines: Vec<&str> = refused.lines().collect();
    let redeclared: Vec<&str> = (lines.windows(2))
        .filter(|pair| pair[0].ends_with("error: redeclaration:"))
        .flat_map(|pair| declared_names(pair[1]))
        .collect();
    println!(
        "seed refused for {} `{shared}`: {redeclared:?}",
        schema.package_id
    );
    assert!(
        redeclared.contains(&shared.as_str()),
        "{shared} not redeclared: {refused}"
    );
}
