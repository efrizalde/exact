use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "47acc3c12033f9693d71edc597f9294f471f3164509f24a6ecdde18fe3bc44a3",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "48817e52fb38cace412c057b1bf3c96da206931e426171523bfb8c243b0c5f96",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "048ba3a64a395a1706ed7bb6fdfb67fd751d0131e1cfd126c97d41ca2deb4a9c",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "435e1c32978ccc5c1a45458fd2cd72c922c3a397958a733fd3bdf847fb02bd00",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "e9ec109a68e9108a0166ba700920200824b33e2823f7eeb1cb7010e0b110dd88",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "4ac9e84b649cad1631b228eb5406158e59b90d8da91812696dabdd3ddb9b8ada",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "0447fd6491af30c2ebb8055ed3f117ae60532f5f6465f97713d92e74e870dd44",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "ec279a71c10960db924b17e60215ec25d1b5592fa3ce39174b177552b7a8afa4",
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
            "a6dbd8617979d4627aa71189a879918d6f790059f112b7d0df618c2ca26a5f8a",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "131ba6030822188a27951c484d5ec2fb1485babecf26385b850b72d71e8acf5b",
        ),
        (
            "feOrder",
            "e0d12f74857348353472a9e476d0fe5297d39c98e458b8c8c672ea5f402596a1",
        ),
        (
            "textX",
            "d58c4401254c985b3bced01a061afd3da25fd73bb3f2addb72357481acafadde",
        ),
        (
            "textY",
            "6fccf74d2f6a8f7942ee6813ef32e4a0072f5a939741dd08e2d64a0d84dbe45e",
        ),
        (
            "textDx",
            "cbe591529bf3bda142c7d9ee7c707106da32b2267427e37c4c8e18e254e06e6b",
        ),
        (
            "textDy",
            "d79fee9561ec5f3ee2a035281b112c2bc0e8b956f706ef4b4e4ff13dde3ffcca",
        ),
    ];
    let lights = [
        (
            "lightX",
            "01fa67b35c6fc3a464e18de4dd08e455eb583d973e114bc123f01ead1fdf395e",
        ),
        (
            "lightY",
            "9dbdb7f04a88bf08b3e114fc218a852d4dcf18c0a3dd7b0b69461c373de1e0a2",
        ),
        (
            "lightZ",
            "1a2da297274f6d9506c8c8cdb8769b9fae199e0730dc78395ef7f13bb9c639b7",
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
