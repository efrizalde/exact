use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "0a3467364a5eba457e8f109e70160cc72db9fd7cae0355f146ee6191898ba231",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "9f73451564b4e60c225264fd6e9b3965b53e5b3f5e3fd79ee55751c376da28fb",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "96473d489cea6e2d38596edaa4984d136c5b1dfa8f821629250553177cc5619e",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "77da2f733ed685a84cf4390780c8a0bd32eb0a0d7e3df160aa1d32b37c4cb077",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "561716389f6273f80605832ed2c91fda074d6d6e4c98412e0a9093952b421735",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "b2649df0ed1308aa41ce5f84d4c7882ff59814bbb400e9061a831594b3ae877c",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "918505d1193eef30f399fb10645067f733d34f3b884426d1fc259f315817ab7e",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "163453e65711e915cedb6ef78d55ab681a9abae68cd3fdceeecdf0892f3d6b7c",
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
            "afc95961e71c82a3ca03069cb6ebb744334d487c11d70ea071a3f2c1a18a6b19",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "61e270624d191b16763143afe4d647845706d24fb4eef07ee71529aeae45db36",
        ),
        (
            "feOrder",
            "d70c881fc65f1085852f73d4352afa656fdbfac7053598e63f8d76b7e1578b48",
        ),
        (
            "textX",
            "137d77be64ca11d955f3d49f9a5e6617202c8a7f1125b30cc3f58678d2245817",
        ),
        (
            "textY",
            "021db7f369887d6743dcb4960fcdc258327ca7ef106909f469ff1afd4db85e9e",
        ),
        (
            "textDx",
            "ad2356dfb336be1f2cccca4ed236e08e7425e0628b7c81fe165e380c1adc5c95",
        ),
        (
            "textDy",
            "f2ac6e917fc649a8e624349ac06bf330bc41233469aa412d2e14580eba811e36",
        ),
    ];
    let lights = [
        (
            "lightX",
            "b3b1dfe7d9e8e9ae863c0af6ac09d1075647cc331734d3ca19d58f8dbe9344f5",
        ),
        (
            "lightY",
            "f40eeffd93dc05fdbde772e5e64b989fbbe768c6b2a5ca202125d8f9d3dbaf02",
        ),
        (
            "lightZ",
            "6e5bec50b692fc99d850f0ee6616ce432433ed84da01bd6199f83569888c2ce9",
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
