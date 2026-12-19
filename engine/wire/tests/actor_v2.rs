//! Acceptance & seeded tests for P15-generated `actor_v2` Rust and JS codecs
//! (LLP 1192 D1, LLP 1210.003 D2).

use exact_engine_wire::{
    Ack, DecodeBudget, Envelope, GrantCredit, Message, OwnerLife, Prepare, RetireCarrier,
    StatelessCall, StatelessReply, StreamDeltaMsg, WireError, PAGE_MODULE, VERSION,
};

#[test]
fn envelope_and_all_v2_messages_round_trip_exactly() {
    let budget = DecodeBudget::default();
    let env = Envelope {
        version: VERSION,
        correlation: 11,
        grant_id: 22,
        stream_id: 33,
        seq: 1,
        account_partition_epoch: 44,
        shape_id: 55,
        ordering_key: "notes:primary".into(),
        payload: vec![1, 2, 3, 4],
    };
    let bytes = env.encode().expect("encode envelope");
    let decoded = Envelope::decode(&bytes, &budget).expect("decode envelope");
    assert_eq!(decoded, env);
    assert_eq!(bytes.capacity(), bytes.len());
    let mut scratch = vec![0xab];
    env.encode_into(&mut scratch).unwrap();
    assert_eq!(&scratch[1..], bytes);
    assert_eq!(scratch[0], 0xab);

    let messages = vec![
        Message::StreamDeltaMsg(StreamDeltaMsg {
            seq: 7,
            ordering_key: "k".into(),
            shape_id: 9,
            account_partition_epoch: 3,
            payload: vec![9, 8, 7],
        }),
        Message::GrantCredit(GrantCredit {
            stream_id: 33,
            add_items: 16,
            add_bytes: 65_536,
        }),
        Message::RetireCarrier(RetireCarrier {
            carrier_generation: 4,
        }),
        Message::Prepare(Prepare {
            op_id: 101,
            attempt_id: 2,
            idempotency_key: "idem-101".into(),
        }),
        Message::Ack(Ack {
            op_id: 101,
            attempt_id: 2,
            ok: true,
            detail: "committed".into(),
        }),
        Message::StatelessCall(StatelessCall {
            correlation: 99,
            grant_id: 1,
            export_name: "sum".into(),
            args_bytes: vec![0x10, 0x20],
        }),
        Message::StatelessReply(StatelessReply {
            correlation: 99,
            ok: true,
            value_bytes: vec![0x30],
            error_text: String::new(),
        }),
    ];
    for msg in messages {
        let encoded = msg.encode().expect("encode message");
        assert_eq!(encoded.capacity(), encoded.len());
        scratch.truncate(1);
        msg.encode_into(&mut scratch).unwrap();
        assert_eq!(&scratch[1..], encoded);
        assert_eq!(scratch[0], 0xab);
        let back = Message::decode(&encoded, &budget).expect("decode message");
        assert_eq!(back, msg);
    }
}

#[test]
fn seeded_version_disagreement_trailing_bytes_and_budget_overflow_refused() {
    let budget = DecodeBudget::default();
    let env = Envelope {
        version: VERSION,
        correlation: 1,
        grant_id: 2,
        stream_id: 3,
        seq: 4,
        account_partition_epoch: 5,
        shape_id: 6,
        ordering_key: "k".into(),
        payload: vec![7, 8],
    };
    let mut bytes = env.encode().unwrap();

    // Seed 1: version disagreement (v1 frame) refused without panic.
    let mut wrong_ver = bytes.clone();
    wrong_ver[0] = 1;
    wrong_ver[1] = 0;
    assert_eq!(
        Envelope::decode(&wrong_ver, &budget),
        Err(WireError::VersionDisagreement {
            expected: VERSION,
            got: 1
        })
    );

    // Seed 2: trailing byte refused.
    bytes.push(0xFF);
    assert_eq!(
        Envelope::decode(&bytes, &budget),
        Err(WireError::TrailingBytes { remaining: 1 })
    );

    // Seed 3: unknown message id and enum variant refused.
    let bad_msg = [VERSION.to_le_bytes()[0], VERSION.to_le_bytes()[1], 99];
    assert_eq!(
        Message::decode(&bad_msg, &budget),
        Err(WireError::UnknownMessage(99))
    );
    assert_eq!(
        OwnerLife::decode(250),
        Err(WireError::UnknownVariant {
            enum_name: "OwnerLife",
            value: 250
        })
    );

    // Seed 4: oversized length prefix refused by DecodeBudget before allocation.
    let mut bomb = env.encode().unwrap();
    let key_len_offset = 2 + 8 * 5 + 4;
    bomb[key_len_offset..key_len_offset + 4].copy_from_slice(&(10_000u32).to_le_bytes());
    assert!(matches!(
        Envelope::decode(&bomb, &budget),
        Err(WireError::Budget(_))
    ));
}

#[test]
fn generated_js_module_matches_rust_wire_bytes_byte_for_byte() {
    let env = Envelope {
        version: VERSION,
        correlation: 123,
        grant_id: 456,
        stream_id: 789,
        seq: 1,
        account_partition_epoch: 2,
        shape_id: 7,
        ordering_key: "notes".into(),
        payload: vec![1, 2, 3, 255],
    };
    let rust_env_bytes = env.encode().unwrap();
    let rust_msg_bytes = Message::GrantCredit(GrantCredit {
        stream_id: 789,
        add_items: 8,
        add_bytes: 4096,
    })
    .encode()
    .unwrap();

    let reply = Message::StatelessReply(StatelessReply {
        correlation: 99,
        ok: false,
        value_bytes: vec![0, 255],
        error_text: "échec".into(),
    })
    .encode()
    .unwrap();
    let dir = std::env::temp_dir().join(format!("exact-wire-v2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mod_path = dir.join("wire.mjs");
    let test_path = dir.join("check.mjs");
    std::fs::write(&mod_path, PAGE_MODULE).unwrap();
    std::fs::write(
        &test_path,
        format!(
            r#"
import {{ VERSION, OwnerLife, encodeEnvelope, decodeEnvelope, encodeMessage, decodeMessage }} from "./wire.mjs";
const expectedEnv = new Uint8Array({rust_env_bytes:?});
const expectedMsg = new Uint8Array({rust_msg_bytes:?});
const env = decodeEnvelope(expectedEnv);
if (env.version !== VERSION || env.ordering_key !== "notes" || env.seq !== 1n) {{
  throw new Error("env decode mismatch");
}}
const empty = decodeEnvelope(encodeEnvelope({{ ...env, ordering_key: "", payload: new Uint8Array(0) }}));
if (empty.ordering_key !== "" || !(empty.payload instanceof Uint8Array) || empty.payload.length !== 0) {{
  throw new Error("empty fields changed");
}}
const reEnv = encodeEnvelope(env);
if (reEnv.length !== expectedEnv.length || reEnv.some((b, i) => b !== expectedEnv[i])) {{
  throw new Error("env re-encode mismatch");
}}
const msg = decodeMessage(expectedMsg);
if (msg.kind !== "GrantCredit" || msg.body.add_items !== 8) {{
  throw new Error("msg decode mismatch");
}}
const reMsg = encodeMessage(msg.kind, msg.body);
if (reMsg.length !== expectedMsg.length || reMsg.some((b, i) => b !== expectedMsg[i])) {{
  throw new Error("msg re-encode mismatch");
}}
const reply = new Uint8Array({reply:?});
const {{ kind, body }} = decodeMessage(reply);
const encoded = encodeMessage(kind, body);
if (body.error_text !== "échec" || encoded.length !== reply.length || encoded.some((b, i) => b !== reply[i])) {{
  throw new Error("reply payload or text changed");
}}
if (OwnerLife.Retired !== 4) throw new Error("OwnerLife mismatch");
"#
        ),
    )
    .unwrap();

    let out = std::process::Command::new("bun")
        .arg(&test_path)
        .output()
        .expect("run bun wire parity check");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "bun wire parity failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn encode_into_reuses_buffers_handles_empty_fields_and_keeps_buf_clean_on_budget_error() {
    use exact_engine_wire::{CumulativeBudget, MAX_TEXT};

    let budget = DecodeBudget::default();
    let empty_env = Envelope {
        version: VERSION,
        correlation: 0,
        grant_id: 0,
        stream_id: 0,
        seq: 0,
        account_partition_epoch: 0,
        shape_id: 0,
        ordering_key: String::new(),
        payload: Vec::new(),
    };
    let mut scratch = Vec::new();
    empty_env.encode_into(&mut scratch).unwrap();
    assert_eq!(scratch, empty_env.encode().unwrap());
    assert_eq!(Envelope::decode(&scratch, &budget).unwrap(), empty_env);

    // Repeated buffer reuse across all 7 message variants including empty fields.
    let messages = [
        Message::StreamDeltaMsg(StreamDeltaMsg {
            seq: 0,
            ordering_key: String::new(),
            shape_id: 0,
            account_partition_epoch: 0,
            payload: Vec::new(),
        }),
        Message::GrantCredit(GrantCredit {
            stream_id: u64::MAX,
            add_items: u32::MAX,
            add_bytes: u32::MAX,
        }),
        Message::RetireCarrier(RetireCarrier {
            carrier_generation: u64::MAX,
        }),
        Message::Prepare(Prepare {
            op_id: 1,
            attempt_id: 2,
            idempotency_key: String::new(),
        }),
        Message::Ack(Ack {
            op_id: 1,
            attempt_id: 2,
            ok: false,
            detail: String::new(),
        }),
        Message::StatelessCall(StatelessCall {
            correlation: 7,
            grant_id: 8,
            export_name: String::new(),
            args_bytes: Vec::new(),
        }),
        Message::StatelessReply(StatelessReply {
            correlation: 7,
            ok: false,
            value_bytes: Vec::new(),
            error_text: "refused".into(),
        }),
    ];
    for msg in &messages {
        scratch.clear();
        msg.encode_into(&mut scratch).unwrap();
        let expected = msg.encode().unwrap();
        assert_eq!(scratch, expected);
        assert_eq!(Message::decode(&scratch, &budget).unwrap(), *msg);

        // Truncating at every byte offset must fail cleanly without panic.
        for cut in 0..expected.len() {
            assert!(
                matches!(
                    Message::decode(&expected[..cut], &budget),
                    Err(WireError::Truncated | WireError::Budget(_))
                ),
                "cut={cut} len={}",
                expected.len()
            );
        }
    }

    // Budget refusal must leave caller's buffer untouched.
    let mut untouched = vec![0xaa, 0xbb];
    let oversized_msg = Message::Prepare(Prepare {
        op_id: 1,
        attempt_id: 1,
        idempotency_key: "x".repeat(MAX_TEXT + 1),
    });
    assert!(matches!(
        oversized_msg.encode_into(&mut untouched),
        Err(WireError::Budget(_))
    ));
    assert_eq!(untouched, vec![0xaa, 0xbb]);

    let oversized_env = Envelope {
        ordering_key: "y".repeat(MAX_TEXT + 1),
        ..empty_env.clone()
    };
    assert!(matches!(
        oversized_env.encode_into(&mut untouched),
        Err(WireError::Budget(_))
    ));
    assert_eq!(untouched, vec![0xaa, 0xbb]);

    let oversized_payload = Envelope {
        payload: vec![0; budget.max_bytes + 1],
        ..empty_env.clone()
    };
    assert!(matches!(
        oversized_payload.encode_into(&mut untouched),
        Err(WireError::Budget(_))
    ));
    assert_eq!(untouched, [0xaa, 0xbb]);

    // Malformed bool and UTF-8 bytes are refused cleanly.
    let mut bad_bool = Message::Ack(Ack {
        op_id: 1,
        attempt_id: 2,
        ok: true,
        detail: "ok".into(),
    })
    .encode()
    .unwrap();
    bad_bool[3 + 8 + 8] = 2;
    assert_eq!(
        Message::decode(&bad_bool, &budget),
        Err(WireError::InvalidBool(2))
    );

    let mut bad_utf8 = Envelope {
        ordering_key: "ab".into(),
        ..empty_env
    }
    .encode()
    .unwrap();
    let text_start = 2 + 8 * 5 + 4 + 4;
    bad_utf8[text_start] = 0xff;
    assert_eq!(
        Envelope::decode(&bad_utf8, &budget),
        Err(WireError::InvalidUtf8)
    );

    // CumulativeBudget exact boundary vs overflow.
    let mut tracker = CumulativeBudget::sandboxed_widget();
    tracker.charge_bytes(131_072).unwrap();
    assert_eq!(tracker.charge_bytes(1).unwrap_err().field, "max_bytes");
}
