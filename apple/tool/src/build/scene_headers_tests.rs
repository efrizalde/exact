use super::scene_headers;
use crate::build::{
    core_product::{Own, Selected},
    BuildAction,
};

#[test]
fn session_bridge_compiles_for_vectors_with_and_without_image_records() {
    let dir = tempfile::tempdir().unwrap();
    for images in [false, true] {
        let (h, _) = scene_headers(false, true, true, true, images, false);
        std::fs::write(dir.path().join("Scene.h"), h).unwrap();
        let source = dir.path().join("bridge.c");
        std::fs::write(
            &source,
            "#include \"Session.h\"\n#ifdef IMAGES\nvoid check(void) { (void)&exact_images_sizes; }\n#endif\n",
        )
        .unwrap();
        let mut cc = std::process::Command::new("cc");
        cc.args(["-fsyntax-only", "-DVECTORS", "-I../include", "-I"])
            .arg(dir.path());
        if images {
            cc.arg("-DIMAGES");
        }
        let out = cc.arg(&source).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn catalogues() -> impl Iterator<Item = [bool; 6]> {
    (0..64).map(|flags| [1, 2, 4, 8, 16, 32].map(|bit| flags & bit != 0))
}

#[test]
fn vector_headers_use_the_publishers_kind_ids_with_and_without_images() {
    for flags in catalogues() {
        let [admission, vectors, native, typography, images, tier2] = flags;
        if !vectors {
            continue;
        }
        let (_, swift) = scene_headers(admission, vectors, native, typography, images, tier2);
        macro_rules! kind {
            ($name:ident) => {
                if images {
                    exact_scene_images::Kind::$name as u32
                } else {
                    exact_scene::Kind::$name as u32
                }
            };
        }
        for (name, value) in [
            ("svg", kind!(Svg)),
            ("progress", kind!(Progress)),
            ("nativeview", kind!(NativeView)),
        ] {
            let expected = format!("case `{name}` = {value}");
            assert!(
                swift.lines().any(|line| line == expected),
                "missing {expected} for {flags:?}"
            );
        }
    }
}

#[test]
fn headers_match_the_active_tables_for_all_64_catalogues() {
    for flags in catalogues() {
        let [admission, vectors, native, typography, images, tier2] = flags;
        let (h, swift) = scene_headers(admission, vectors, native, typography, images, tier2);
        assert_eq!(h.contains("ExactSceneGlyphLines"), tier2, "{flags:?}");
        assert_eq!(
            swift.contains(".glyphlines") || swift.contains("case `glyphlines`"),
            tier2,
            "{flags:?}"
        );
        assert_eq!(h.contains("ExactSceneImageSource"), images, "{flags:?}");
        assert_eq!(h.contains("ExactSceneVector"), vectors, "{flags:?}");
    }
}

#[test]
fn audio_changes_only_the_audio_bit_of_each_native_schema_version() {
    let version = |swift: &str| {
        swift
            .lines()
            .find_map(|line| line.strip_prefix("let sceneSchema: UInt32 = "))
            .unwrap()
            .parse::<u32>()
            .unwrap()
    };
    for flags in catalogues() {
        let [admission, vectors, true, true, images, tier2] = flags else {
            continue;
        };
        let mode = if tier2 { Own::Tier2 } else { Own::Core };
        let mut own = Selected::of(&BuildAction::LinkOwn(mode));
        let [plain, audio] = [false, true].map(|enabled| {
            own.audio = enabled;
            let (header, swift) = own.scene_headers(admission, vectors, true, true, images);
            assert!(header.contains("drag_start"), "{flags:?}");
            assert_eq!(
                header.contains("ExactSceneAudioPlayback"),
                enabled,
                "{flags:?}"
            );
            version(swift)
        });
        assert_eq!(plain ^ audio, 1 << 16, "{flags:?}");
    }
}
