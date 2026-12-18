use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "d0d4bf64dca484147b59f05c3cfafceddc827f8afdd55eae8b138ffc46cb4c87",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "89d5bfb13cd38a1bd09340568bac232b8b55bdefe0576f732481631073de5ed6",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "b4c1992304de43bae4fbb964f984c3199e97036f7114c342d768047ccb02999f",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "e217f2cf01598c84eb6f68e0cc2632cb0b92087f589e82db351002702d756591",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "3e9f5a9474aabcaf197aa75ae4aa5e47636c64d16f3c8b4ebdc324482ad8a778",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "37a373b2468801e5234efc197f36771e948a87b295c90b4af137b058db6ca6c7",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "d9dfa7591836081159743d46580bc0f2397892f1a957e89391479a8ddef21480",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "a28f98ba81f84ed627e7b988f55a28d9023182e33426896f9b35a226978eccd2",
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
            "6cf103e5829d8760f03104796aee6c83aaaa2e7099dec63d3a74ac2f639f6d3d",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "2b554cade327f166a50d5f3ecb47115149053c4cafb06da375e6f7ffdbfb3bf6",
        ),
        (
            "feOrder",
            "2f5b5278f1d6cc9dec9d29323fbd96270313ea31bca3f89a33ec5cf9c5a344b3",
        ),
        (
            "textX",
            "a78ffaf2c57d5f5a0dc4fbbda3958758aee9fb77913d0974c4599697d5ec7801",
        ),
        (
            "textY",
            "70403572e10e4915a144fd6e7e708f5bbbb352d6a9a8a83d7e6a10f1a9b96c07",
        ),
        (
            "textDx",
            "87261e720a52fedb0dc9036174189ed1c11b50c1a12b7f5feb32e258167ce33a",
        ),
        (
            "textDy",
            "9d054e7548604ff95e4285214e551a904fe355ed82fdf910276e5a458998ef36",
        ),
    ];
    let lights = [
        (
            "lightX",
            "77b7e697e7b52818e7b3d82bce738e84fc4349b31f4376ea1a9f8e3ea892f3d1",
        ),
        (
            "lightY",
            "78886c72cc2c3a2a2fc89fea9d319c625841d893bed0142bcfed60c352f0ea86",
        ),
        (
            "lightZ",
            "22485d2d42a659b8e8cdc3d9a92b1b1f8e38b9a9b69be18a3da79b8412fe9448",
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
