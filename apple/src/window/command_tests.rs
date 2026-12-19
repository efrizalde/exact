use super::{host_command_wire, HostCommand};

#[test]
fn fixed_width_commands_keep_each_argument_with_its_command() {
    let [x, y] = [23.5, -0.25].map(f32::to_bits);
    let commands = [
        HostCommand::Focus(9),
        HostCommand::Share(Some(Box::new(exact_core_engine::ShareRequest {
            origin: None,
            title: String::new(),
            text: "X".into(),
            url: None,
            pictures: Vec::new(),
        }))),
        HostCommand::RevealInsets(7, [1, 2, 3, 4]),
        HostCommand::ScrollBy(u32::MAX, [x, y]),
        HostCommand::SetPageZoom(1.1_f64.to_bits()),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (2, 9),
        (53, 0),
        (12, b'X' as u32),
        (15, 1),
        (48, 7),
        (49, 1),
        (50, 2),
        (51, 3),
        (52, 4),
        (54, u32::MAX),
        (55, x),
        (56, y),
        (74, 0x9999_999a),
        (75, 0x3ff1_9999),
        (3, 0),
    ]));
}

#[test]
fn an_opened_url_keeps_each_scalar_between_its_start_and_open_words() {
    let commands = [
        HostCommand::OpenUrl("a:é".into()),
        HostCommand::OpenUrl(String::new()),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (57, 0),
        (58, u32::from('a')),
        (58, u32::from(':')),
        (58, u32::from('é')),
        (59, 0),
        (57, 0),
        (59, 0),
        (3, 0),
    ]));
}

#[test]
fn replacements_keep_live_and_explicit_ranges_separate() {
    use exact_core_engine::{ReplacementSelection, TextReplacement};
    let commands = [
        HostCommand::ReplaceText(
            9,
            Box::new(TextReplacement {
                text: "🌊".into(),
                range: None,
                selection: ReplacementSelection::Preserve,
            }),
        ),
        HostCommand::ReplaceText(
            5,
            Box::new(TextReplacement {
                text: String::new(),
                range: Some([0, 2]),
                selection: ReplacementSelection::End,
            }),
        ),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (61, 9),
        (64, u32::from('🌊')),
        (65, 0),
        (61, 5),
        (62, 0),
        (63, 2),
        (65, 3),
        (3, 0),
    ]));
}

#[test]
fn selection_and_document_clear_leave_replacement_words_to_both_apple_hosts() {
    use exact_core_engine::{RangeMode, TextRange};
    let range = TextRange {
        offsets: [1, 3],
        mode: RangeMode::Backward,
        generation: 17,
        revision: (2_u64 << 32) | 4,
    };
    let commands = [
        HostCommand::TextRange(9, Box::new(range)),
        HostCommand::RemoveAllRanges,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (67, 9),
        (68, 17),
        (69, 4),
        (70, 2),
        (71, 1),
        (72, 3),
        (73, 2),
        (66, 0),
    ]));
}
