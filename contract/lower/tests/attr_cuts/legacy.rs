use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "1a6754ff3ef31447d82fab2582135b8cd051886b4d4cf76692982f01749975fd",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "b5fc90cdee047aa922a998b90ec4500cbeb2884282fc45bb8d8c460c24a84412",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "649892453a3b2619aabf9a4050655e431a2a1fc0adee712eae6e84c3fd191976",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "97f7defcc4965490068369fd502445581fe96f0925397d7014c1ea4c4ae91d86",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "69c3c8ada1673902b8229b410ad6565fe36f41d12b5b98d5cd48b24f0bcd48b4",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "d3a2bc305b6642b72c950e7749324ac4bf56fba2193b1d6d2d33f17a78a9b640",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "2752e494ea863cbc1480c0a3a845d00b7d922d72a50fd0e32bcc4b95d80efe69",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "a9dd8c5aff52cd156c6e54e2b52b76c6bb33c7ee65d34fe0461cc2c59a74588a",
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
            "63706347fd18098eeedfefe917e9465d27bc54c2b8d6cfa79448de5e4410fe0c",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "22cb0db46b72cc2258fe69711d1dbb976427712e30cf73d9c11020f5f92520a0",
        ),
        (
            "feOrder",
            "cdc1d8cf5cb72eba87cb6ac92c9bf2917e2d04abafaa0e6d94673d2a3208c47b",
        ),
        (
            "textX",
            "4d280d7d744cdbbc69cabcde20bb6e4b04693ec23875b69951109a3ef34b7beb",
        ),
        (
            "textY",
            "526881998b2fe1281efe62e4b1425c0e9f9f46a5d0a97026c31ee9c63f55141e",
        ),
        (
            "textDx",
            "ebd70b38ea6e12fe777e136cf0574d9fd0cb19b2ad78df4fea52085e4195541f",
        ),
        (
            "textDy",
            "de07e77861f17106d7db82eebd89f124bb307b831b1d978f475f2143f2c45f0f",
        ),
    ];
    let lights = [
        (
            "lightX",
            "8d1294f3b6e2600daaa32f226b6a35626bc88f9cf51e1a30ce6c425cbfe4043e",
        ),
        (
            "lightY",
            "f94fd904247820b52139c9df650a5a4041da6d5baf659f2b18da0f35fe142e34",
        ),
        (
            "lightZ",
            "4700aee288e1c268d0a07a87cb94194919388cc5fca78d574ca3c7dbe857c9a4",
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
