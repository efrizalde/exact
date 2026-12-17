use super::xrgb;

#[test]
fn seeded_xrgb_rejects_swapped_channels_and_an_extra_frame_copy() {
    let pixels = [0xff12_3456, 0xff98_76ab];
    let expected = [0x56, 0x34, 0x12, 0xff, 0xab, 0x76, 0x98, 0xff];
    let accepts = |bytes: &[u8]| {
        bytes == expected
            && (cfg!(target_endian = "big") || bytes.as_ptr() == pixels.as_ptr().cast())
    };
    assert!(!accepts(&pixels.map(u32::to_be_bytes).concat()));
    if cfg!(target_endian = "little") {
        assert!(!accepts(&expected));
    }
    assert!(accepts(&xrgb(&pixels)));
    assert!(xrgb(&[]).is_empty());
}
