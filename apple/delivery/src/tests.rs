use super::*;

#[test]
fn first_pixel_releases_the_launch_reply_even_on_refusal() {
    let mut host = AppleDeliveryHost {
        session: None,
        reply: vec![0; 4096],
        error: String::new(),
    };
    // SAFETY: The host is exclusively borrowed and its reply has no readers.
    assert!(!unsafe { exact_delivery_mark_first_pixel(std::ptr::from_mut(&mut host).cast(), 0) });
    assert_eq!(host.reply.capacity(), 0);
}
