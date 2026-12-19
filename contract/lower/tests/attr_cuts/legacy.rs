use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "86539b7ca9c9cdcd051eba69e25d02c959b6e222bab382c2e2d63f2f4969f5f7",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "539b727585b5e1d2893e237d60ced75851bceb2bdf08da2c98ff10c5ae22150c",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "6280b6aa92c90d6daea2e1edfc918d7300e52e3c764ed03a11c0880d186fa5eb",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "887550bbdecc61002be8edf3efc413587cd23a8768f4e294b1acbbcd548662a0",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "f16f6b5419deae29fc57f215a67eaeeb249f720b95c0606bdd891b34ab45d88b",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "b6b868a3cfcad5fe4fbdbc41ebb556fd4cf29301e21d691022761885e7e1c721",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "55848a9dc0d5a33a19b23dd74174e32cf59271d6b51fff0b8d3d36030f68339f",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "17e3b20ccd3b6f7a9094200f2fef65adc4e951398f6d463486d0e03166e1c8dc",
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
            "571028ae4c166076428b03ffe7bd4334bbc884bdfd672ff3c83667e8ef73e8c2",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "2815010ba683f8e72b9a99efd606060f3b39ce0d98c593f9f3fc244f8fcd8aa9",
        ),
        (
            "feOrder",
            "9accc17a6ac6b6c48ccf2c9a3963c147a90b088794dbb194137bf1aed7949a8d",
        ),
        (
            "textX",
            "7f432255effcc594e390d6204ba3a63caec70f31b6ce7b0b692de24cbd84ae99",
        ),
        (
            "textY",
            "7bfc96736316d9e09c12a887b3c64ac605a072678f689692cf5e79b4181ae9ea",
        ),
        (
            "textDx",
            "4bb229f0e5932152420741639590eaa505a14f2c1ca74a4ca1383490b67505a1",
        ),
        (
            "textDy",
            "51b0670ae994ca0b11dcebde246f082bf1c8aa714656e4bb6d342dbdcd8380ce",
        ),
    ];
    let lights = [
        (
            "lightX",
            "4d04bdddc3c4a9b602e78c3f5888f5c53ae2c006e84e519c540ddc94456c90ec",
        ),
        (
            "lightY",
            "fc1e14443ec2245f2d35b20c6a69a8fb63daa493d183da542c320da5ae75b885",
        ),
        (
            "lightZ",
            "b2fe495b90d385df33116de167670171bf6b707d760fc8460245c3c0e6dc8311",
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
