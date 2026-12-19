use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "0e182be7003a3f6bd69a3e5f5de525a9bde3656c26b5f2a0619e82c95d850e5b",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "a112fe89bc4770073b8ea1f275e3b81d0b963ed45f93105be9790e1843bdc2d9",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "9b88dc0a05acbbdd537971c516fa497da3fc6db9d001d7f9f0d79235ef87be8e",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "99674edc265cf53cb1f239d66515f4109089d071a96bda87f66d3eea3834d56e",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "bc6f5c879e96f27451c9dcc15167aa550c541df911fb0663a1a26a9709fe89a0",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "45e5c28b5390af52c0700b3df7a5290fc0361ed0c89b753226f6caab8307b64e",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "657c5e72632e8236657f3946456ee7040d2c15964ca089f12eb0ce2f8f83a6d1",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "79f614c3034ad1b6b4a9044ce13b24b910bb833ca76a70a8ba1648e5294fbdae",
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
            "d6adff72a1a50af1a861e7c562a0029954ccaf7717bc21c8fed380ada29d90fc",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "bab45770fde54b73846474cc0a85a0c35f377d1ca8bcc8f650c82dc9ac96ea69",
        ),
        (
            "feOrder",
            "91c71b3d433887f9fd57379cf8ae10b1dae7dbba4c6b655267954f8bddf76687",
        ),
        (
            "textX",
            "3c7ea6d6b3a26655e31c1c81ff5a8e87be3ed6be66547c153684cdce77f7ccde",
        ),
        (
            "textY",
            "275c41395709e9aa578414507aa38ff4b36c2f90fc2511b145dad765079930e9",
        ),
        (
            "textDx",
            "c855b525102161cd2de0c16d4d8bc656ff37df2973fd9aaccae14e5699a37776",
        ),
        (
            "textDy",
            "01d33e9dcd98f31f82d9e34ff38e3d2de398235c45e270bb6f9035122b8c6dfa",
        ),
    ];
    let lights = [
        (
            "lightX",
            "d0e3b8476534a451531c2d82e75917fc2d3f1728005817ebbec7f346b8ce2a14",
        ),
        (
            "lightY",
            "37b9ecade45220417580445e9c28bd024cdba8ff78ac16d73d47d9be431400fc",
        ),
        (
            "lightZ",
            "65cf804cd14127054719dd23440c6f7fdf0a416f4f98c611f3225a3a68bdc71f",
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
