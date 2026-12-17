use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "5f328063b60345f3e2c8c1ff00cee245f84be23193756743fb44a4d72eb671fd",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "1c733171b19ab27c8a9df625795e4693117e077faf4bd33e3b72657204969c43",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "38c5f7666b2b9b666ac149410b2dfab25e50da71f4ad85e4ec35091e7742e8dc",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "9a3a8f350804c395c755954b3b62e7ba91633a105dad54a33860c7ac328034b6",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "f3e5a68455e5de91c20715c177edcc2c76f59c8d01ca42652b954ff9f944eecb",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "c9ecdfa55ea28ed00889b7986127dc0000db28c14660fa9e2ec319ea3460cc27",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "ff0c1adec38c9bdfbc81cc32f0664f932c4c58a733621850b8d890cabfffca58",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "048347c87131dfe434aab70e77d9af46090a7e423748e8ee153644d789ec72a2",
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
            "050b6c8d240389bc11299be0ebd7b1ca698c0619d4523c435169b915fa9746c1",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "8dc43ea1b9bf37da2e5316db6bfc2e14a3cab8caec72973db2bfaac11add2c2b",
        ),
        (
            "feOrder",
            "abf7c426ab92cc89c92a996ba6d0a16f61c43a0492a07414adfdd533d6f726c5",
        ),
        (
            "textX",
            "1e60cb3e5120bcd789d98a370cb573709976e2678a2e45a3fb068143e2d7bb02",
        ),
        (
            "textY",
            "44a3eadab805b82275a3df6429f31d9a553aa47ffead293958bdbba5b1b56e34",
        ),
        (
            "textDx",
            "e1f6394f7da949af4b53553c6f874dfb5f76f6df6dad765445e4d58bedaa66c9",
        ),
        (
            "textDy",
            "2eae926018c85367f5c2e47a84d952d1e346911a0ad51b7ef98467ab376cbfed",
        ),
    ];
    let lights = [
        (
            "lightX",
            "e39559de600adf28d69eef60404192ff402550b843b132f483040965ac080c64",
        ),
        (
            "lightY",
            "493a2b385addfd3a3eeba68b9d39dc95c40b6bfb0f751cf056afc170f58e7b8f",
        ),
        (
            "lightZ",
            "a3cc57f5c01c5f6db41055849bac5cba420cc3de22087906ac13727341470b5c",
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
