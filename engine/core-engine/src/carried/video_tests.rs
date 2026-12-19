#[test]
fn video_controls_do_not_change_playback_or_source_flags() {
    use exact_core::scene_delta::columns::{link, Value};
    use exact_core_plan::vocab::PropId;
    let mut held = None;
    let write = link(|_, _| unreachable!()).write;
    for id in [PropId::Muted, PropId::Playsinline] {
        write(&mut held, id as u16, Some(&Value::Bool(true))).unwrap();
    }
    // Paused by default, muted, inline, bundled source.
    let base = 1 | 4 | 8 | 16;
    for (value, expected) in [(None, base), (Some(true), base | 32), (Some(false), base)] {
        write(
            &mut held,
            PropId::Controls as u16,
            value.map(Value::Bool).as_ref(),
        )
        .unwrap();
        assert_eq!(
            super::video_flags(held.as_deref().unwrap(), "demo.mp4"),
            expected
        );
    }
}

#[test]
fn video_flags_keep_source_and_playback_independent() {
    use exact_core::scene_delta::columns::{link, Value};
    use exact_core_plan::vocab::PropId;
    let mut held = None;
    let write = link(|_, _| unreachable!()).write;
    for (key, value, paused) in [
        (PropId::Autoplay, false, 1),
        (PropId::Autoplay, true, 0),
        (PropId::Paused, true, 1),
        (PropId::Paused, false, 0),
        (PropId::Autoplay, false, 0),
    ] {
        write(&mut held, key as u16, Some(&Value::Bool(value))).unwrap();
        for (src, source) in [
            ("", 0),
            ("assets/clip.wav", 16),
            ("assets/a:b.mp4", 16),
            ("app:/assets/song.mp3", 0),
            ("HTTP://example.org/clip.wav", 0),
            ("https://example.org/movie.mp4", 0),
        ] {
            assert_eq!(
                super::video_flags(held.as_deref().unwrap(), src),
                paused | source,
                "{key:?}={value} {src}"
            );
        }
    }
}
