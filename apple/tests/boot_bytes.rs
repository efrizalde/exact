#[test]
fn a_worker_owns_the_input_until_decode_finishes() {
    const MIB: usize = 1024 * 1024;
    for len in [0, 31, MIB + 3] {
        let mut input = (0..len).map(|i| i as u8).collect::<Vec<_>>();
        let plan = exact_apple_session::BootBytes::from(input.as_slice());
        input.fill(0);
        drop(input);
        std::thread::spawn(move || {
            assert_eq!(plan.len(), len);
            assert!(plan.iter().enumerate().all(|(i, &b)| b == i as u8));
            #[cfg(target_os = "macos")]
            if len > MIB {
                // Probe both ends, including the three bytes on the final page.
                let pages = [plan.as_ptr(), plan[MIB..].as_ptr()];
                let probe =
                    |p: *const u8| unsafe { libc::msync(p.cast_mut().cast(), 1, libc::MS_ASYNC) };
                for page in pages {
                    assert_eq!(probe(page), 0);
                }
                drop(plan);
                for page in pages {
                    assert_eq!(probe(page), -1);
                    assert_eq!(
                        std::io::Error::last_os_error().raw_os_error(),
                        Some(libc::ENOMEM)
                    );
                }
            }
        })
        .join()
        .unwrap();
    }
}
