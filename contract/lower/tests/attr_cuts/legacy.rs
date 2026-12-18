use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "eaae851e11a97dd2ba3e93822a22abc9de556641c917a7a485573bdd93d9abd7",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "affc7b14c7f6854c4b73b93a8f57b29c264065020e31932e5616c9761f861a5e",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "f5a5ca17e9780d2348ca26bdce74e3a26ddd40599c844fd84abd7a9a5a048a14",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "18bbd3131240ce2a984110e4e813aa8c25f2f2543d429cda7737c2d2f941a6fa",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "d54af91baeccf3564824c9392d738696e27e8ff274656038aecd941bab95f7df",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "4af23e219635897d5cfb4f407f4308306092dadae39173edd524d0fb50c53b47",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "257a0b89c46ecee5b286b8f4c03c99bd979bc6f7346b24f041ed79d418625d94",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "fe25a5d23479ea54f54971868f94adacb9f3ff0c1e993528e5d0dcaad6bce25c",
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
            "0afee751ae7cfe32d7bd768510fa229e039b92f7983e39f092bdcd9470cf88cf",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "3c821f57642b70ec4bae085b835305a4e8499a7a26c9b2e25023924ca4944653",
        ),
        (
            "feOrder",
            "5f7a9f9b68faeb361cb5acbae114e410a78f5da215bddfd21fe586c844d9fbae",
        ),
        (
            "textX",
            "b803fd9bbce42d9625af13caf20ddfc6d0b2c2924fd2f0e7d698c17690d9c4dd",
        ),
        (
            "textY",
            "65fc36ba2a3badafdd61d755ba915b550b9e2c5a3856b9da02ad2688c8da58f6",
        ),
        (
            "textDx",
            "bf2d433fa4f8c6de783c35304489e11f5da4e66ee250e6b7d77cefe8cfb9ff1a",
        ),
        (
            "textDy",
            "d9bc1d4d27bfc1b194688af90c624c889e8cadb32a02d08f8a58a320f33b010e",
        ),
    ];
    let lights = [
        (
            "lightX",
            "a5877203cfc23f496611251468cec70fa037ed087588dea85da95de753c5abde",
        ),
        (
            "lightY",
            "1e8c4d49fe68d29fecc69dd83b096315073e8945f09641787b46419d75f70095",
        ),
        (
            "lightZ",
            "3215a58901b330c4c6a5a99e02576712ca6ff50ef2b11a8ed9418a20e90ef71f",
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
