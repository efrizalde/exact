//! Wire examples shared by the Notes Assistant clients (LLP 1210.000).
use crate::{ComponentSignature, EnvelopeManifest, JsonlCompiler, ScreenBuilder};

pub fn manifest() -> EnvelopeManifest {
    EnvelopeManifest {
        linked_primitives: vec!["column".into(), "text".into(), "button".into()],
        forma_tokens: vec!["surface.primary".into()],
        components: vec![ComponentSignature {
            name: "NoteComposer".into(),
            props: vec![],
            slots: vec!["header".into()],
            schema_hash: 0x4e4f_5445_0001,
        }],
        server_actions: vec!["save_note".into()],
        server_action_params: Default::default(),
    }
}

fn build(section: &str, version: u32) -> ScreenBuilder {
    let mut screen = ScreenBuilder::new(
        "notes-assistant-feed",
        "Assistant Feed",
        manifest().envelope_digest(),
    );
    let root = screen.column(u16::MAX);
    let composer = screen.island(root, "NoteComposer", "header", None);
    screen.text(composer, &format!("{section} Notes v{version}"));
    screen.text(root, "Next note");
    screen
}

pub fn screen(section: &str, version: u32) -> Vec<u8> {
    build(section, version).encode_skeleton(version).1
}

pub fn stream(section: &str, version: u32) -> Vec<u8> {
    use exact_sdui_wire::{try_encode_frame, Frame, Profile};
    let builder = build(section, version);
    let init = builder.encode_init();
    let (skeleton_id, data) = builder.encode_skeleton(version);
    let done = try_encode_frame(Profile::FirstParty, &Frame::Done { skeleton_id }).unwrap();
    exact_sdui_wire::encode_stream([init.as_slice(), data.as_slice(), done.as_slice()])
}

pub fn mortgage() -> Vec<u8> {
    let mortgage_jsonl = concat!(
        "{\"op\":\"init\",\"id\":\"notes-calc\",\"title\":\"Mortgage Estimate\"}\n",
        "{\"op\":\"cell\",\"id\":\"loan\",\"kind\":\"number\",\"value\":400000}\n",
        "{\"op\":\"cell\",\"id\":\"years\",\"kind\":\"number\",\"value\":30}\n",
        "{\"op\":\"calc\",\"id\":\"r\",\"expr\":\"0.065 / 12\"}\n",
        "{\"op\":\"calc\",\"id\":\"pmt\",\"expr\":\"loan * r * pow(1 + r, years * 12) / (pow(1 + r, years * 12) - 1)\"}\n",
        "{\"op\":\"series\",\"id\":\"amort\",\"var\":\"y\",\"from\":1,\"to\":\"years\",\"max\":60,\"x\":\"y\",\"y\":\"loan * (1 - y / years)\"}\n",
        "{\"op\":\"node\",\"id\":\"caption-loan\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Loan amount: ${loan}\"}\n",
        "{\"op\":\"node\",\"id\":\"n1\",\"parent\":\"root\",\"kind\":\"slider\",\"cell\":\"loan\",\"min\":50000,\"max\":1000000,\"step\":10000,\"fmt\":\"USD\"}\n",
        "{\"op\":\"node\",\"id\":\"caption-years\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Term: {years} years\"}\n",
        "{\"op\":\"node\",\"id\":\"n1b\",\"parent\":\"root\",\"kind\":\"slider\",\"cell\":\"years\",\"min\":10,\"max\":30,\"step\":5}\n",
        "{\"op\":\"node\",\"id\":\"n2\",\"parent\":\"root\",\"kind\":\"kpi\",\"label\":\"Monthly\",\"ref\":\"pmt\",\"fmt\":\"USD\"}\n",
        "{\"op\":\"node\",\"id\":\"n3\",\"parent\":\"root\",\"kind\":\"chart\",\"mark\":\"area\",\"series\":\"amort\",\"fmt\":\"USD\"}\n",
        "{\"op\":\"done\"}\n"
    );
    let (x3wd_frames, degraded) = JsonlCompiler::compile_document(mortgage_jsonl).unwrap();
    assert_eq!(degraded, 0);
    x3wd_frames.into_iter().rev().nth(1).unwrap().bytes
}
