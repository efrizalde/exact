use super::*;

#[test]
fn mac_fonts_release_on_rejection_and_after_worker_measurement() {
    use std::sync::mpsc::{channel, Sender};
    use std::thread::{current, ThreadId};

    type Events = Sender<(&'static str, ThreadId)>;
    unsafe extern "C" fn release(ctx: *mut c_void) {
        let sender = Box::from_raw(ctx.cast::<Events>());
        let _ = sender.send(("drop", current().id()));
    }
    unsafe extern "C" fn measure(
        ctx: *mut c_void,
        _: *const exact_scene::MeasureRun,
        _: usize,
        _: *const exact_scene::MeasureParagraph,
        _: *const u8,
        _: usize,
        _: f32,
        out: *mut Metrics,
    ) {
        let _ = (*ctx.cast::<Events>()).send(("measure", current().id()));
        *out = Metrics {
            width: 80.,
            height: 20.,
            baseline: 16.,
        };
    }
    let bytes = contract::compile("component App:\n  view:\n    text \"Hello\"\n")
        .unwrap()
        .encode();
    for plan in [&[][..], &bytes[..]] {
        let (tx, rx) = channel::<(&'static str, ThreadId)>();
        let session = unsafe {
            exact_worker_create_mac_fonts(
                plan.as_ptr(),
                plan.len(),
                1,
                320.,
                480.,
                13.,
                Box::into_raw(Box::new(tx)).cast(),
                release,
                measure,
                ptr::null_mut(),
            )
        };
        let (first, owner) = rx.recv_timeout(Duration::from_secs(4)).unwrap();
        unsafe { exact_worker_free(session) };
        if plan.is_empty() {
            assert_eq!((first, owner), ("drop", current().id()));
        } else {
            assert_eq!(first, "measure");
            assert_ne!(owner, current().id());
            loop {
                let (event, thread) = rx.recv_timeout(Duration::from_secs(4)).unwrap();
                assert_eq!(thread, owner);
                if event == "drop" {
                    break;
                }
            }
        }
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }
}

#[cfg(exact_native)]
#[test]
fn worker_preserves_field_height_and_intrinsic_width_requests() {
    use exact_scene::text::{
        AxisOffer, Measurement, Paragraph, ResolvedStyle, TextRun, WhiteSpace,
    };
    unsafe extern "C" fn echo(
        _: *mut c_void,
        _: *const exact_scene::MeasureRun,
        _: usize,
        paragraph: *const exact_scene::MeasureParagraph,
        _: *const u8,
        _: usize,
        width: f32,
        out: *mut Metrics,
    ) {
        unsafe {
            (*out).width = width;
            (*out).height = (*paragraph).single_line_field as f32;
        }
    }
    unsafe extern "C" fn unused(_: *mut c_void) {
        unreachable!()
    }
    let worker = ContextStyledMeasure {
        ctx: ptr::null_mut(),
        measure: echo,
        drop_fn: unused,
    };
    let style = ResolvedStyle::initial();
    let mut request = Measurement {
        runs: &[TextRun::new("same sample", style)],
        paragraph: Paragraph::initial(style),
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        atoms: Default::default(),
        exclusions: &[],
    };
    assert_eq!(worker.measure(&request).height, 0.);
    assert_eq!(worker.measure_field(&request).height, 0.);
    assert_eq!(worker.measure_single_line_field(&request).height, 1.);
    assert_eq!(worker.measure(&request).width.to_bits(), (-0_f32).to_bits());
    request.paragraph.white_space = WhiteSpace::Nowrap;
    assert_eq!(worker.measure(&request).width, f32::INFINITY);
    request.width = AxisOffer::Definite(-0.);
    assert_eq!(worker.measure(&request).width.to_bits(), 0);
}
