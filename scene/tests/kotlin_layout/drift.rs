use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) struct Getter {
    pub name: String,
    pub offset: usize,
    pub ty: String,
}

fn record_fields(row: &Value, native: bool) -> Vec<(String, &str, usize)> {
    let extras = row["native_fields"].as_array().filter(|_| native);
    row["fields"]
        .as_array()
        .unwrap()
        .iter()
        .chain(extras.into_iter().flatten())
        .flat_map(|field| {
            let (name, ty) = (field[0].as_str().unwrap(), field[1].as_str().unwrap());
            if matches!(ty, "str" | "list") {
                vec![(format!("{name}_offset"), "u32", 1), (format!("{name}_count"), "u32", 1)]
            } else {
                vec![(
                    name.to_owned(),
                    ty,
                    field[2].get("repeat").and_then(Value::as_u64).unwrap_or(1) as usize,
                )]
            }
        })
        .collect()
}

fn name(parts: &[&str]) -> String {
    let mut words = parts.iter().flat_map(|p| p.split('_'));
    let mut name = words.next().unwrap().to_owned();
    for word in words {
        let mut letters = word.chars();
        name.push(letters.next().unwrap().to_ascii_uppercase());
        name.push_str(letters.as_str());
    }
    name
}

type Records = BTreeMap<&'static str, &'static RecordLayout>;

fn leaves(
    rust: &Records,
    declared: &BTreeMap<&str, &Value>,
    native: bool,
    record: &RecordLayout,
    base: usize,
    path: &mut Vec<String>,
    getters: &mut Vec<Getter>,
) {
    let fields = record_fields(declared[record.name], native);
    assert_eq!(fields.len(), record.fields.len(), "{}", record.name);
    let mut end = 0;
    let mut gaps = Vec::new();
    for ((field, ty, count), layout) in fields.into_iter().zip(record.fields) {
        assert_eq!(field, layout.name);
        if layout.offset > end {
            gaps.push((format!("before_{field}"), end, layout.offset - end));
        }
        end = layout.offset + layout.width;
        path.push(field);
        let offset = base + layout.offset;
        if let Some(child) = rust.get(ty) {
            assert_eq!(child.stride * count, layout.width);
            for i in 0..count {
                if count > 1 {
                    path.push(i.to_string());
                }
                leaves(rust, declared, native, child, offset + i * child.stride, path, getters);
                if count > 1 {
                    path.pop();
                }
            }
        } else {
            getters.push(Getter {
                name: name(&path.iter().map(String::as_str).collect::<Vec<_>>()),
                offset,
                ty: ty.to_owned(),
            });
        }
        path.pop();
    }
    if end < record.stride {
        gaps.push(("tail".into(), end, record.stride - end));
    }
    assert!(
        gaps.iter()
            .map(|(name, at, len)| (name.as_str(), *at, *len))
            .eq(record.padding.iter().copied()),
        "{}: named padding differs from Rust layout",
        record.name
    );
}

pub(super) fn expected() -> Vec<(&'static RecordLayout, Vec<Getter>)> {
    let table = catalogue();
    let tables = table["tables"].as_array().unwrap();
    let native = tables.iter().any(|row| row["feature"] == "native");
    let declared: BTreeMap<_, _> =
        [&table["records"], &table["tables"], &table["focus_extension"]["records"]]
            .into_iter()
            .flat_map(|rows| rows.as_array().unwrap())
            .map(|row| (row["name"].as_str().unwrap(), row))
            .collect();
    let rust: Records = RECORD_LAYOUTS
        .iter()
        .chain(exact_scene::focus_record_layouts::FOCUS_RECORD_LAYOUTS)
        .filter(|r| !cfg!(exact_audio) || r.name != "AudioPlayback")
        .map(|r| (r.name, r))
        .collect();
    assert!(
        declared.keys().eq(rust.keys()),
        "the selected table and Rust must publish the same records"
    );
    rust.values()
        .map(|&record| {
            let mut getters = Vec::new();
            leaves(&rust, &declared, native, record, 0, &mut Vec::new(), &mut getters);
            (record, getters)
        })
        .collect()
}

fn getters(source: &str) -> BTreeMap<&str, (&str, BTreeMap<&str, &str>)> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("object Scene"))
        .filter_map(|line| line.strip_suffix(" {"))
        .map(|record| {
            let prefix = format!("object Scene{record} {{\n");
            let body = source.split_once(&prefix).unwrap().1.split_once("\n}").unwrap().0;
            let constants = body
                .lines()
                .filter_map(|line| line.trim().strip_prefix("const val ")?.split_once(": Int = "))
                .collect();
            (record, (body, constants))
        })
        .collect()
}

fn constant(name: &str) -> String {
    let mut output = String::new();
    let mut lower = false;
    for ch in name.chars() {
        if !ch.is_ascii_alphanumeric() || lower && ch.is_ascii_uppercase() {
            output.push('_');
        }
        if ch.is_ascii_alphanumeric() {
            output.push(ch.to_ascii_uppercase());
        }
        lower = ch.is_ascii_lowercase();
    }
    output
}

fn check_selection(
    objects: &BTreeMap<&str, (&str, BTreeMap<&str, &str>)>,
    errors: &mut Vec<String>,
) {
    let arrays = &objects["Array"].1;
    let mut declarations = 0;
    for (id, _) in Array::SPELLINGS.split(' ').enumerate() {
        let id = u32::try_from(id).unwrap();
        if let Some(array) = Array::of(id) {
            // UIKit adds one array. Android numbers the following arrays without it.
            #[cfg(exact_audio)]
            let id = match array {
                Array::AudioPlayback => continue,
                _ => id - u32::from(id > Array::AudioPlayback as u32),
            };
            declarations += 1;
            let kotlin = constant(&format!("{array:?}"));
            if arrays.get(kotlin.as_str()).and_then(|number| number.parse().ok()) != Some(id) {
                errors.push(format!("SceneArray.{kotlin} should be {id} on Android"));
            }
        }
    }
    if arrays.len() != declarations {
        errors.push("Kotlin and Rust publish different numbers of scene arrays".into());
    }
    let tiers = objects["AndroidTier"].0;
    for kind in catalogue()["kinds"].as_array().unwrap() {
        let kind_name = constant(kind["name"].as_str().unwrap());
        let tier = constant(kind["tier"]["android"].as_str().unwrap());
        let expected = format!("SceneKind.{kind_name} -> SceneTier.{tier}");
        if !tiers.lines().any(|line| line.trim() == expected) {
            errors
                .push(format!("SceneKind.{kind_name} is missing its declared Android tier {tier}"));
        }
    }
}

fn check(source: &str) -> Result<(), String> {
    let objects = getters(source);
    let mut errors = Vec::new();
    check_selection(&objects, &mut errors);
    for (record, expected) in expected() {
        let name = record.name;
        let Some((body, constants)) = objects.get(name) else {
            errors.push(format!("missing Scene{name}"));
            continue;
        };
        let number = |key: &str| constants.get(key).and_then(|n| n.parse::<usize>().ok());
        for (key, wanted) in [("STRIDE", record.stride), ("ALIGNMENT", record.align)] {
            if number(key) != Some(wanted) {
                errors.push(format!("Scene{name}.{key} does not equal Rust {wanted}"));
            }
        }
        for field in record.fields {
            if number(&format!("OFFSET_{}", field.name.to_ascii_uppercase())) != Some(field.offset)
            {
                errors.push(format!("Scene{name}.{} offset differs from Rust", field.name));
            }
        }

        let actual: BTreeMap<_, _> = body
            .lines()
            .zip(body.lines().skip(1))
            .filter_map(|(sig, body)| {
                let sig = sig.trim().strip_prefix("fun ")?;
                let (method, rest) = sig.split_once('(')?;
                let ty = rest.split_once("): ")?.1.strip_suffix(" =")?;
                let terms = body.split_once("rowOffset(index, STRIDE, ")?.1.split_once("))")?.0;
                let offset = terms.split(" + ").try_fold(0, |sum, term| {
                    if let Ok(delta) = term.parse::<usize>() {
                        return Some(sum + delta);
                    }
                    let (record, key) = term.strip_prefix("Scene")?.split_once('.')?;
                    let value: usize = objects.get(record)?.1.get(key)?.parse().ok()?;
                    Some(sum + value)
                })?;
                Some((method, (ty, offset)))
            })
            .collect();
        for field in &expected {
            let ty = match field.ty.as_str() {
                "u32" | "ColourRole" => "UInt",
                "u64" => "ULong",
                "i64" => "Long",
                "f32" => "Float",
                ty => panic!("unhandled published field type {ty}"),
            };
            match actual.get(field.name.as_str()) {
                None => errors.push(format!("Scene{name}.{} getter is missing", field.name)),
                Some(&(found, offset)) if (found, offset) != (ty, field.offset) => {
                    errors.push(format!(
                        "Scene{name}.{}: Kotlin {found} at {offset}; Rust {ty} at {}",
                        field.name, field.offset
                    ))
                }
                _ => {}
            }
        }
        for method in actual.keys() {
            if !expected.iter().any(|field| field.name == *method) {
                errors.push(format!("Scene{name}.{method} is not a declared field"));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

pub(super) fn seed(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    source.replacen(anchor, replacement, 1)
}

#[test]
fn kotlin_layout_matches_rust_and_refuses_omitted_getter_offset_and_stride() {
    let (source, _) = kotlin();
    assert!(!source.contains("SceneAudioPlayback"));
    assert!(!source.contains("AUDIO_PLAYBACK"));
    check(&source).unwrap();
    let missing = "    fun generation(range: SceneReader.Range<SceneNode>, index: Int): UInt =\n        range.bytes.getInt(rowOffset(index, STRIDE, SceneNode.OFFSET_GENERATION)).toUInt()\n";
    let mutant = seed(&source, missing, "");
    let order = "object ScenePaintOrder {\n    const val STRIDE: Int = 24";
    let mutant = seed(&mutant, order, &order.replace("24", "20"));
    let getter = "rowOffset(index, STRIDE, ScenePaintOrder.OFFSET_RANK)";
    let mutant = seed(&mutant, getter, "rowOffset(index, STRIDE, ScenePaintOrder.OFFSET_NODE)");
    let children = getters(&source)["Array"].1["CHILDREN"].parse::<u32>().unwrap();
    let array = format!("const val CHILDREN: Int = {children}");
    let mutant = seed(&mutant, &array, &format!("const val CHILDREN: Int = {}", children + 1));
    let errors = check(&mutant).unwrap_err();
    assert!(errors.contains("SceneNode.generation getter is missing"), "{errors}");
    assert!(errors.contains("ScenePaintOrder.STRIDE does not equal Rust 24"), "{errors}");
    assert!(errors.contains("ScenePaintOrder.rank: Kotlin Long at 0; Rust Long at 8"), "{errors}");
    assert!(
        errors.contains(&format!("SceneArray.CHILDREN should be {children} on Android")),
        "{errors}"
    );
    println!("{errors}");
}

#[cfg(target_os = "android")]
#[test]
fn kotlin_layout_android_artifact_matches_verified_source() {
    let actual = include_str!(concat!(env!("OUT_DIR"), "/SceneGenerated.kt"));
    assert_eq!(actual, kotlin().0);
    check(actual).unwrap();
}

#[test]
fn kotlin_layout_refuses_a_stale_tier_projection() {
    let (source, _) = kotlin();
    let mutant =
        seed(&source, "SceneKind.BOX -> SceneTier.NOTHING", "SceneKind.BOX -> SceneTier.LAYER");
    let error = check(&mutant).unwrap_err();
    assert!(
        error.contains("SceneKind.BOX is missing its declared Android tier NOTHING"),
        "{error}"
    );
}
