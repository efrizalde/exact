#[path = "common/encode.rs"]
mod encode;
mod models;
#[path = "models/packing.rs"]
mod packing;
#[path = "models/skin.rs"]
mod skin;

use exact_game_asset::model::ModelRecord;
use exact_game_asset::{Catalogue, Kind, Model};
use exact_game_asset_bake::{bake, Inputs, Memo, Named, Seeds};

fn inputs() -> Inputs {
    Inputs {
        root: "assets".into(),
        files: vec![
            ("triangle.glb".into(), models::triangle("", "")),
            ("triangle.glb.import".into(), b"group \"orchard\"".to_vec()),
        ],
        declared: vec![],
        named: vec![Named {
            path: "triangle.glb".into(),
            kind: Kind::Model,
            file: "models.scene".into(),
            line: 1,
        }],
        hz: 60,
    }
}

#[test]
fn a_model_has_a_catalogue_place_and_its_declared_group() {
    let input = inputs();
    let b = bake(&input, &Memo::default(), Seeds::default()).unwrap_or_else(|r| panic!("{}", r[0]));
    let c = Catalogue::read(&b.catalogue).unwrap();
    let e = c.find(Model::named("triangle.glb").0).unwrap();
    assert_eq!(e.kind, Kind::Model);
    assert_eq!(e.size, [3, 3]);
    assert_eq!(e.group, exact_game_core::data::fnv1a(b"orchard"));
    assert!(b.ledger.contains("kind model"));
    let mut moved = input;
    moved.root = "another-directory".into();
    let again = bake(&moved, &b.memo, Seeds::default()).unwrap_or_else(|r| panic!("{}", r[0]));
    assert_eq!(b.catalogue, again.catalogue);
    assert_eq!(b.records, again.records);
    #[cfg(debug_assertions)]
    assert_eq!(again.work.decoded, 0);
}

#[test]
fn two_models_share_one_baked_picture_and_layer() {
    let mut input = inputs();
    input.files[0].1 = models::textured("paint.png", true);
    input
        .files
        .push(("second.glb".into(), input.files[0].1.clone()));
    input.files.push((
        "paint.png".into(),
        encode::rgba_png(2, 2, &[128, 64, 32, 255].repeat(4)),
    ));
    input.named.push(Named {
        path: "second.glb".into(),
        kind: Kind::Model,
        file: "models.scene".into(),
        line: 2,
    });
    let b = bake(&input, &Memo::default(), Seeds::default()).unwrap_or_else(|r| panic!("{}", r[0]));
    let c = Catalogue::read(&b.catalogue).unwrap();
    let pictures: Vec<_> = (0..c.len())
        .filter_map(|i| c.entry(i))
        .filter(|e| e.kind == Kind::ModelPicture)
        .collect();
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].layer, 0);
    assert_eq!(pictures[0].size, [256; 2]);
    assert_eq!(b.records.len(), 2);
    #[cfg(debug_assertions)]
    assert_eq!(b.work.decoded, 3);
    let again = bake(&input, &b.memo, Seeds::default()).unwrap_or_else(|r| panic!("{}", r[0]));
    assert_eq!(again.records, b.records);
    #[cfg(debug_assertions)]
    assert_eq!(again.work.decoded, 0);
    for e in (0..c.len())
        .filter_map(|i| c.entry(i))
        .filter(|e| e.kind == Kind::Model)
    {
        let bytes = &b.records.iter().find(|r| r.0 == e.digest).unwrap().1;
        let m = ModelRecord::read(bytes).unwrap();
        assert_eq!(m.picture(0), Some(pictures[0].handle));
    }
}

#[test]
fn identical_models_in_different_folders_keep_their_own_picture_when_warm() {
    let mut input = inputs();
    input.files.clear();
    input.named.clear();
    for (folder, colour) in [("a", [255, 0, 0, 255]), ("b", [0, 255, 0, 255])] {
        let path = format!("{folder}/model.glb");
        input
            .files
            .push((path.clone(), models::textured("paint.png", true)));
        input.files.push((
            format!("{folder}/paint.png"),
            encode::rgba_png(2, 2, &colour.repeat(4)),
        ));
        input.named.push(Named {
            path,
            kind: Kind::Model,
            file: "models.scene".into(),
            line: 1,
        });
    }
    let cold = bake(&input, &Memo::default(), Seeds::default()).unwrap();
    let warm = bake(&input, &cold.memo, Seeds::default()).unwrap();
    assert_eq!(cold.catalogue, warm.catalogue);
    assert_eq!(cold.records, warm.records);
    let c = Catalogue::read(&warm.catalogue).unwrap();
    for folder in ["a", "b"] {
        let e = c
            .find(Model::named(&format!("{folder}/model.glb")).0)
            .unwrap();
        let record = &warm.records.iter().find(|r| r.0 == e.digest).unwrap().1;
        assert_eq!(
            ModelRecord::read(record).unwrap().picture(0),
            Some(exact_game_core::data::fnv1a(
                format!("{folder}/paint.png#colour").as_bytes()
            ))
        );
    }
}

#[test]
#[cfg(debug_assertions)]
fn unsupported_filters_name_the_supported_export_setting() {
    for (name, input) in models::unsupported_filters() {
        let error = exact_game_asset_bake::gltf::bake(&input, "triangle.glb")
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(error.message.contains("LINEAR_MIPMAP_LINEAR"), "{error:?}");
        assert!(error.message.contains("LINEAR"), "{error:?}");
    }
}

#[test]
#[cfg(debug_assertions)]
fn embedded_images_get_different_advice_than_missing_or_malformed_uris() {
    let (json, bin) = models::split(&models::textured("paint.png", true));
    for (source, expected) in [
        ("", "expected text"),
        (r#""uri":42"#, "expected text"),
        (r#""uri":42,"bufferView":0"#, "expected text"),
        (
            r#""bufferView":0,"mimeType":"image/png""#,
            "re-export the model with a relative PNG URI for the embedded image",
        ),
    ] {
        let mut input = inputs();
        let bytes = models::glb(&json.replace(r#""uri":"paint.png""#, source), bin.clone());
        let direct = exact_game_asset_bake::gltf::bake(&bytes, "triangle.glb")
            .err()
            .unwrap();
        input.files[0].1 = bytes;
        let errors = bake(&input, &Memo::default(), Seeds::default())
            .err()
            .unwrap();
        assert!(errors[0].file.ends_with("triangle.glb"));
        for fault in [&direct, &errors[0].fault] {
            assert_eq!(fault.id, "A-model");
            assert_eq!(fault.message, expected, "image source {source}");
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn missing_bad_and_unmapped_pictures_refuse_with_file_and_fix() {
    let mut input = inputs();
    input.files[0].1 = models::textured("paint.png", true);
    let errors = bake(&input, &Memo::default(), Seeds::default())
        .err()
        .unwrap();
    assert_eq!(errors[0].fault.id, "A-model-picture");
    assert!(errors[0].file.ends_with("triangle.glb"));
    input.files.push(("paint.png".into(), vec![0; 40]));
    let errors = bake(&input, &Memo::default(), Seeds::default())
        .err()
        .unwrap();
    assert_eq!(errors[0].fault.id, "A-model-picture");
    assert!(errors[0].file.ends_with("paint.png"));
    let b = models::textured("paint.png", false);
    let e = exact_game_asset_bake::gltf::bake(&b, "triangle.glb")
        .err()
        .unwrap();
    assert!(e.message.contains("TEXCOORD_0"));
    let e = exact_game_asset_bake::gltf::bake(b"{}", "triangle.gltf")
        .err()
        .unwrap();
    assert!(e.message.contains("export option"));
}

#[test]
fn a_binary_triangle_bakes_to_a_flattened_model() {
    let bytes = models::triangle("", "");
    let baked = exact_game_asset_bake::gltf::bake(&bytes, "models/triangle.glb")
        .expect("binary glTF bakes");
    let model = ModelRecord::read(&baked.record).unwrap();
    assert_eq!(model.counts(), [3, 3, 1, 1, 1, 0]);
    assert_eq!(model.part(0).unwrap().bounds, [[0.0; 3], [1.0, 1.0, 0.0]]);
}

#[test]
fn float_rgb_colours_are_clamped_and_gain_alpha() {
    let baked =
        exact_game_asset_bake::gltf::bake(&models::float_colours(), "triangle.glb").unwrap();
    let r = ModelRecord::read(&baked.record).unwrap();
    for v in r.vertices().chunks_exact(36) {
        assert_eq!(&v[24..28], &[0, 255, 128, 255]);
    }
}

#[test]
#[cfg(debug_assertions)]
fn hostile_binary_models_are_refused_before_the_record_is_written() {
    for (name, bytes) in models::hostile() {
        let e = exact_game_asset_bake::gltf::bake(&bytes, "triangle.glb")
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        let code = if name == "joint past unsupported skeleton" {
            "A-model-joint"
        } else {
            "A-model"
        };
        assert_eq!(e.id, code);
        assert!(!e.fix.is_empty());
    }
    println!("model-verdicts={:016x}", skin::model_digest());
}

#[test]
fn static_copies_flatten_to_one_material_part_and_keep_socket_transforms() {
    let (json, bin) = models::split(&models::triangle("", ""));
    let nodes = (0..2601)
        .map(|i| format!(r#"{{"mesh":0,"name":"socket{i}","translation":[{i},0,0]}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let roots = (0..2601)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let json = json
        .replace("\"nodes\":[{\"mesh\":0}]", &format!("\"nodes\":[{nodes}]"))
        .replace("\"nodes\":[0]", &format!("\"nodes\":[{roots}]"));
    let b = exact_game_asset_bake::gltf::bake(&models::glb(&json, bin), "copies.glb").unwrap();
    let r = ModelRecord::read(&b.record).unwrap();
    assert_eq!(r.counts(), [7803, 7803, 1, 1, 2601, 0]);
    assert_eq!(r.part(0).unwrap().bounds[1], [2601.0, 1.0, 0.0]);
    assert_eq!(r.node(2600).unwrap().matrix[12], 2600.0);
}

#[test]
fn mirrored_nodes_reverse_winding_and_use_the_inverse_normal_transform() {
    let b = exact_game_asset_bake::gltf::bake(
        &models::triangle("", ",\"scale\":[-2,3,4],\"translation\":[1,2,3]"),
        "mirror.glb",
    )
    .unwrap();
    let r = ModelRecord::read(&b.record).unwrap();
    assert_eq!(
        r.part(0).unwrap().bounds,
        [[-1.0, 2.0, 3.0], [1.0, 5.0, 3.0]]
    );
    let indices: Vec<_> = r
        .indices()
        .chunks_exact(4)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
        .collect();
    assert_eq!(indices, [0, 2, 1]);
    let matrix = models::triangle("", ",\"matrix\":[-2,0,0,0,0,3,0,0,0,0,4,0,1,2,3,1]");
    let m = exact_game_asset_bake::gltf::bake(&matrix, "mirror.glb").unwrap();
    assert_eq!(m.record, b.record);
    let (json, mut bin) = models::split(&models::triangle(
        "",
        ",\"matrix\":[0,-2,0,0,-3,0,0,0,0,0,4,0,1,2,3,1]",
    ));
    for row in bin[36..72].chunks_exact_mut(12) {
        for (chunk, value) in row.chunks_exact_mut(4).zip([2.0f32, 3.0, 4.0]) {
            chunk.copy_from_slice(&value.to_le_bytes());
        }
    }
    let rotated =
        exact_game_asset_bake::gltf::bake(&models::glb(&json, bin), "mirror.glb").unwrap();
    let r = ModelRecord::read(&rotated.record).unwrap();
    // Inverse scale gives (-1, 1, 1); a quarter turn about Z gives (-1, -1, 1).
    let unit = 1.0f32 / 3.0f32.sqrt();
    let expected: Vec<_> = [-unit, -unit, unit]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    for vertex in r.vertices().chunks_exact(36) {
        assert_eq!(&vertex[12..24], expected);
    }
}

#[test]
#[ignore = "an external corpus is supplied by EXACT_MODEL_CORPUS"]
fn external_models_bake() {
    let root = std::path::PathBuf::from(std::env::var("EXACT_MODEL_CORPUS").unwrap());
    let output = std::env::var("EXACT_MODEL_RECORDS")
        .ok()
        .map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }
    let mut pending = vec![root.clone()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "glb") {
                files.push(path);
            }
        }
    }
    files.sort();
    let start = std::time::Instant::now();
    let (mut total, mut pictures, mut refused) =
        (0usize, std::collections::BTreeSet::new(), Vec::new());
    for path in &files {
        let relative = path.strip_prefix(&root).unwrap().to_str().unwrap();
        let bytes = std::fs::read(path).unwrap();
        match exact_game_asset_bake::gltf::bake(&bytes, relative) {
            Err(e) => refused.push(format!("{relative}: {} {}", e.id, e.message)),
            Ok(m) => {
                let record = ModelRecord::read(&m.record).unwrap();
                total += m.record.len();
                pictures.extend(m.pictures);
                println!(
                    "MODEL {relative} bytes={} counts={:?}",
                    m.record.len(),
                    record.counts()
                );
                if let Some(output) = &output {
                    let target = output.join(relative).with_extension("exar");
                    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                    std::fs::write(target, &m.record).unwrap();
                }
            }
        }
    }
    println!(
        "CORPUS models={} bytes={total} pictures={} elapsed={:?} refusals={}",
        files.len(),
        pictures.len(),
        start.elapsed(),
        refused.len()
    );
    assert!(refused.is_empty(), "{}", refused.join("\n"));
    let mut input = Inputs {
        root: "art".into(),
        files: Vec::new(),
        named: Vec::new(),
        declared: Vec::new(),
        hz: 60,
    };
    for (i, path) in files.iter().enumerate() {
        let path_name = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        input
            .files
            .push((path_name.clone(), std::fs::read(path).unwrap()));
        input
            .files
            .push((format!("{path_name}.import"), b"group \"corpus\"".to_vec()));
        input.named.push(Named {
            path: path_name,
            kind: Kind::Model,
            file: "models".into(),
            line: i as u32 + 1,
        });
    }
    for picture in pictures {
        let path = root.join(&picture.path);
        match std::fs::read(&path) {
            Ok(bytes) => input.files.push((picture.path, bytes)),
            // Let the bake name each model that references the missing picture.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("{}: {e}", path.display()),
        }
    }
    let start = std::time::Instant::now();
    let baked = bake(&input, &Memo::default(), Seeds::default()).unwrap_or_else(|errors| {
        let messages: Vec<_> = errors.iter().map(ToString::to_string).collect();
        panic!("{}", messages.join("\n"));
    });
    println!(
        "CORPUS_FULL elapsed={:?} records={} bytes={} decoded={}\n{}",
        start.elapsed(),
        baked.records.len(),
        baked.records.iter().map(|r| r.1.len()).sum::<usize>(),
        baked.work.decoded,
        baked.ledger
    );
    let c = Catalogue::read(&baked.catalogue).unwrap();
    let mut layers = [0; 3];
    for e in (0..c.len())
        .filter_map(|i| c.entry(i))
        .filter(|e| e.kind == Kind::ModelPicture)
    {
        layers[(e.size[0].ilog2() - 8) as usize] =
            layers[(e.size[0].ilog2() - 8) as usize].max(e.layer + 1);
    }
    println!("CORPUS_LAYERS {layers:?}");
    packing::report(&baked);
    if let Some(output) = output {
        std::fs::write(output.join("catalogue"), &baked.catalogue).unwrap();
        std::fs::write(output.join("ledger"), &baked.ledger).unwrap();
        let records = output.join("records");
        std::fs::create_dir_all(&records).unwrap();
        for (digest, bytes) in baked.records {
            std::fs::write(records.join(format!("{digest:016x}")), &bytes).unwrap();
        }
    }
}
