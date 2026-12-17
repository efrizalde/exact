use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "56136ae9942ff7af21f33d331433fcf7f78b5007fee2f9ecc9bee60720a62acf",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "be7a0312db27978fc11b1b402ccf1593ec6e5f45b4e95802616b6def3324212f",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "0904482896f3fe723f9eea09fee4f207e5eeae6570db4bbdc2e94a2f0d249dcf",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "db5d62d8c11977caba24b63b764098b4ad6ca05c13cc43233fb56812aa192636",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "ede0c4ef7a8ec014340ac84c4d05a936de61309e66dcede6eba87497582defe7",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "f5541212c10d097fbd71964d454527cbdd2ad60154e2559d0750cd1ffe7d5870",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "f8301c47b92465e2cb332a09d2e21bdc323bfb3fb30077ebf82441ff06ed48dd",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "2c923b23244f353188ef7ce8a6f123c2095fcc1525e44bd3c67ca2aefcbc7603",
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
            "423576c15a045c534eb188d26dc851f1c27fd9b1802de46140d0152c8e084f52",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "c39e5d724e97657a1a0d3f066eb53bebe672cc0a77a9ae93f008990657c8ac94",
        ),
        (
            "feOrder",
            "cbf9cef4ffe89f462be9dda19cf1e8db3ce32fd7fc15d38469ae1ab36b2deac9",
        ),
        (
            "textX",
            "63a64ed87cb86910c76277e79ad3422c999daf3e3970222da406936b2628ba61",
        ),
        (
            "textY",
            "fd148c121b50c6ec79d91bf6ee9b6d83ce67b96e27e8a6a3f7c474a089547145",
        ),
        (
            "textDx",
            "155b3a7421f746ce14c3d2fff3ff94b6a33740b07d4f23872a055709de6ba908",
        ),
        (
            "textDy",
            "bec40e9f669ce14ce1b0db9cc2b5ee678864fc8bb9aaf9c8544c5231aac723a4",
        ),
    ];
    let lights = [
        (
            "lightX",
            "45b31e9b9bd3835f2a2e9041f92c69b04083caede057170444fc918e8994fef9",
        ),
        (
            "lightY",
            "f8ab05f00b25a6ba57a6a220854d0c2e71ead447025d6ab85cf91a611b1bb30a",
        ),
        (
            "lightZ",
            "098a2caac47389646addeff48119af2589fcde6bf3bfadabd35cc736679e387a",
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
