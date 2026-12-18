use exact_plan::{
    builder::PlanBuilder, input::PlanInput, table_id::ALL_MASK, LocalesRow, Plan, PlanError, StrId,
    TextsRange, TextsRow, TypeKind,
};

fn build_large_localized_plan() -> Plan {
    let mut b = PlanBuilder::new(1, 1);
    let str_ty = b.primitive(TypeKind::String);
    let init = b.constant(&exact_plan::Value::str("en"));
    let locale_slot = b.slot("locale", str_ty, init);
    let mut plan = b.finish().unwrap();
    plan.locale = Some(locale_slot);

    let locale_name = StrId(plan.strings.len() as u32);
    plan.strings.push("en");
    let empty = StrId(plan.strings.len() as u32);
    plan.strings.push("");

    let start = plan.texts.len() as u32;
    for i in 0..2500usize {
        let key = StrId(plan.strings.len() as u32);
        plan.strings.push(format!("k.{i:05}"));
        let text = StrId(plan.strings.len() as u32);
        if i % 64 == 0 {
            plan.strings.push(format!(
                "Long message #{i} for {{name}}: {}",
                "localized copy block ".repeat(10)
            ));
        } else {
            plan.strings
                .push(format!("Message #{i} for {{name}} in section {}", i / 16));
        }
        plan.texts.push(TextsRow { key, text });
    }
    plan.locales.push(LocalesRow {
        name: locale_name,
        rtl: false,
        format: empty,
        texts: TextsRange { start, len: 2500 },
    });
    plan.validate().unwrap();
    plan
}

#[test]
fn mapped_plan_borrows_prevalidated_string_spans_across_length_boundaries() {
    let plan = build_large_localized_plan();
    let bytes: &'static [u8] = plan.encode().leak();

    let input = PlanInput::decode_mapped::<ALL_MASK>(bytes).unwrap();
    let decoded = input.plan();
    assert!(decoded.strings.is_lent());
    let range = bytes.as_ptr_range();
    for id in 0..decoded.strings.len() {
        let s = decoded.str(StrId(id as u32));
        assert_eq!(s, plan.str(StrId(id as u32)));
        assert!(range.contains(&s.as_ptr()), "string {id} not borrowed");
    }
    assert_eq!(
        decoded.localized("en", "k.01234"),
        plan.localized("en", "k.01234")
    );
    assert_eq!(decoded.encode(), bytes);
}

#[test]
fn mapped_and_owned_decoders_refuse_corrupted_utf8_identically() {
    let plan = build_large_localized_plan();
    let mut bad = plan.encode();
    let needle = b"k.01500";
    let at = bad.windows(needle.len()).position(|w| w == needle).unwrap();
    bad[at] = 0xff;
    let leaked: &'static [u8] = bad.clone().leak();

    assert_eq!(
        PlanInput::decode::<ALL_MASK>(&bad).err(),
        Some(PlanError::BadUtf8)
    );
    assert_eq!(
        PlanInput::decode_mapped::<ALL_MASK>(leaked).err(),
        Some(PlanError::BadUtf8)
    );
    // Truncate immediately after the damaged string; earlier UTF-8 refusal still wins.
    assert_eq!(
        PlanInput::decode::<ALL_MASK>(&bad[..at + needle.len() + 2]).err(),
        Some(PlanError::BadUtf8)
    );
    assert_eq!(
        PlanInput::decode_mapped::<ALL_MASK>(&leaked[..at + needle.len() + 2]).err(),
        Some(PlanError::BadUtf8)
    );
}
