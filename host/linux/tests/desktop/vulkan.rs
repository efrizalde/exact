use super::*;

#[test]
fn seeded_canvas_vulkan_only_the_first_cpu_batch_gets_startup_time() {
    for adapter in [
        PhysicalDeviceType::CPU,
        PhysicalDeviceType::INTEGRATED_GPU,
        PhysicalDeviceType::DISCRETE_GPU,
        PhysicalDeviceType::VIRTUAL_GPU,
    ] {
        assert_eq!(draw_limit(adapter, false), Duration::from_secs(2));
        let first = if adapter == PhysicalDeviceType::CPU {
            8
        } else {
            2
        };
        assert_eq!(draw_limit(adapter, true), Duration::from_secs(first));
    }
}

#[test]
fn seeded_canvas_vulkan_pairs_the_commit_with_the_exact_texture_read() {
    let id = SubmissionId(5);
    let reply = |body| Reply {
        submission: id,
        generation: 1,
        body,
    };
    let read = |id, width, height, format, len| {
        reply(ReplyBody::Readback {
            id,
            width,
            height,
            format,
            bytes: vec![0; len],
        })
    };
    let valid = || read(9, 3, 1, Format::Rgba8Unorm, 12);
    let commit = || reply(ReplyBody::Committed);
    let expected = Some((9, Format::Rgba8Unorm, 3, 1));
    let run = |batches: Vec<Vec<Reply>>| {
        let mut iter = batches.into_iter();
        collect(id, 1, expected, Instant::now() + WAIT, || {
            iter.next().expect("extra poll")
        })
    };
    for pair in [[commit(), valid()], [valid(), commit()]] {
        let [a, b] = pair;
        let timing = reply(ReplyBody::PassTime {
            pass: 0,
            nanos: None,
        });
        assert_eq!(
            run(vec![vec![a], vec![], vec![timing, b]]).unwrap().len(),
            2
        );
    }
    for bad in [
        Reply {
            generation: 2,
            ..valid()
        },
        Reply {
            submission: SubmissionId(6),
            ..valid()
        },
        read(8, 3, 1, Format::Rgba8Unorm, 12),
        read(9, 1, 3, Format::Rgba8Unorm, 12),
        read(9, 3, 1, Format::Bgra8Unorm, 12),
        read(9, 3, 1, Format::Rgba8Unorm, 11),
        commit(),
        reply(ReplyBody::DeviceLost { generation: 1 }),
        reply(ReplyBody::Fault {
            command_index: Some(0),
            reason: "lost read".into(),
        }),
    ] {
        assert!(run(vec![vec![commit(), bad]]).is_err());
    }
    assert!(run(vec![vec![commit(), valid(), valid()]]).is_err());
    assert!(
        collect(id, 1, expected, Instant::now(), || panic!("expired"))
            .unwrap_err()
            .contains("timed out")
    );
}

#[test]
#[ignore = "requires Vulkan"]
fn seeded_canvas_vulkan_retires_targets_and_refuses_a_lost_session() {
    verify().unwrap();
    let mut broken = SHADERS.to_vec();
    broken[0] ^= 1;
    assert!(VulkanDevice::check_manifest(&broken).is_err());
    let shared = Rc::new(RefCell::new(Some(Gpu::open().unwrap())));
    for width in 1..=24 {
        let size = [width, 7];
        let index = access(&shared, |g| g.create(size)).unwrap();
        assert_eq!(shared.borrow().as_ref().unwrap().pixels, width * 7);
        drop(Target {
            gpu: shared.clone(),
            index,
            size,
        });
        assert_eq!(shared.borrow().as_ref().unwrap().pixels, 0);
    }
    let mut state = shared.borrow_mut();
    let gpu = state.as_mut().unwrap();
    gpu.create([1, 1]).unwrap();
    assert!(gpu
        .create([4096, 4096])
        .unwrap_err()
        .contains("16 megapixel"));
    gpu.device.lose_device();
    drop(state);
    assert!(access(&shared, |g| g.create([1, 1])).is_err());
    assert!(access(&shared, |_| Ok(())).unwrap_err().contains("ended"));
}
