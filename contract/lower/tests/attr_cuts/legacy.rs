use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "1f27c2c8abe9daee13aeba90779eff1bd6b4bc466f1b9b2915e6f9c7d507f050",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "db86893a171b00a526494833b1a7b364c611b70749c25a7b509ae6cf2acabaae",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "c04cc417b8fcd69804dd0eb0f553ee3744b349b915f9c7749c0e4360986ccef3",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "a818f77fefc5979eaac8f4fd922ffb9c828475a75f4db454698271b11b0bade1",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "be606d7758f29b44768975c4e5298a7c73629e2c31aa21e1bd75373fd03373c3",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "894e0d4e375347cecab44957b6b0f0c4907938857458cda80dc4484dacdf4c38",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "821a1840a52ecb80fc74d08ee7ab2ebd49c63b54bd84badb837536a00612470f",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "be1b9de86ad4b6af29a05d7aa89478ebd33e20cf458c375e53c031106d260359",
        ),
    ];
    for mapped in [false, true] {
        let outcomes: Vec<_> = legacy
            .iter()
            .filter_map(|(view, expected)| match lower(view, mapped) {
                Ok(plan) if sha(&plan) == *expected => None,
                Ok(plan) => Some(format!("{view}: {} != {expected}", sha(&plan))),
                Err(errors) => Some(format!("{view}: {errors:?}")),
            })
            .collect();
        assert!(outcomes.is_empty(), "{}", outcomes.join("\n"));
        refused(
            "button \"OK\" -exact-press-opacity-to=0.5",
            "`:active`",
            mapped,
        );
    }
}

#[test]
fn grouped_list_requires_list_style_directly() {
    for style in ["inset-grouped", "grouped", "plain"] {
        let view = format!("list listStyle=\"{style}\"");
        for mapped in [false, true] {
            let plan = lower(&view, mapped).unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| row.kind == BindingKind::Prop && row.id == PropId::ListStyle as u16)
                .unwrap();
            assert!(row.written, "{view}");
        }
    }
}

#[test]
fn proposed_replacements_select_different_bindings() {
    for (old, new) in [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "image \"/icon.png\" accent-color=\"red\"",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "image \"symbol:add\" color=\"red\"",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "button \"OK\" accent-color=\"red\"",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "svg width=32 height=32 color=\"red\"",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "button \"OK\" appearance=\"none\"\n      :active\n        opacity=0.5",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "video \"/clip.mp4\" wakelock=\"screen\"",
        ),
    ] {
        for mapped in [false, true] {
            assert_ne!(digest(old, mapped), digest(new, mapped), "{old}\n{new}");
        }
    }
}

#[test]
fn tint_keeps_motion_and_the_shared_and_disabled_values() {
    let source = r#"keyframes Tint
  from -exact-tint-color="red"
  to -exact-tint-color="blue"

style Ink
  -exact-tint-color="red"

component App
  state muted = true
  view
    image "/icon.png" class=Ink disabled=muted transition="-exact-tint-color 1s" animation="Tint 1s"
      :disabled
        -exact-tint-color="gray"
"#;
    for mapped in [false, true] {
        assert_eq!(
            sha(&compile(source, mapped).unwrap()),
            "9ee272955f62f212aede549c7e30c6667e6d7870e9b62350628fcc1d3f18ddae",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "cea8e76a40919f6c400a0bc0b2ecc852c344fb752277f2392aad58feaf67d874",
        ),
        (
            "feOrder",
            "27f60a3bc58eead43438d2ca30ef895f191a21c9c1e76b6ce650fb49ed61b335",
        ),
        (
            "textX",
            "5feae487df92adeb25eda1494a1d016f18816f67370bff8f4cea5a58b321a3cd",
        ),
        (
            "textY",
            "98ecdd0ed9b72e0d42880b089db86083b206c637cd2cd8858fcb1990a3fd1511",
        ),
        (
            "textDx",
            "271a61b7df0ec7902ad395550573c871518a9ec41818df11c59d35c8248d7ad3",
        ),
        (
            "textDy",
            "7459a4cd779d55b1b4f804a179293dfa28fbe7af45a8a1c53666cfc936bfbb5a",
        ),
    ];
    let lights = [
        (
            "lightX",
            "bb2c801e7a0bfda008313a898c36bba2fbda7d40a37fb4353dad764b26fbf3e5",
        ),
        (
            "lightY",
            "765182feef201c047af49c1289fbcfe6f904c8834bb4ce7fa3d811a4f5e8f52a",
        ),
        (
            "lightZ",
            "22d8f5433ad9f40ba2ae62723062c182e19784c39b1d7993b78501042d92b1fb",
        ),
    ];
    for mapped in [false, true] {
        for (old, prior) in text {
            assert_eq!(
                digest(&format!("text \"Words\" {old}=\"2\""), mapped),
                prior,
                "{old}"
            );
        }
        for (old, prior) in lights {
            assert_eq!(digest(&svg("feOffset", old, "2"), mapped), prior, "{old}");
        }
    }
}
